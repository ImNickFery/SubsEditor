//! Pure Rust HTTPS/HTTP online video streaming proxy (`ureq 3` + `rustls` + `webpki-roots`).
//!
//! Enables instant, zero-download online video preview & checking directly from pasted URLs:
//! - Direct HTTP/HTTPS files (`MP4`, `MKV`, `WebM`, `MOV`, `AVI`, `TS`, `FLV`, signed S3/R2/CDN links)
//! - Smart share-link resolvers (**Google Drive**, **Dropbox**, **OneDrive**, **Pixeldrain**)
//! - Full **HLS (`.m3u8`)** proxy with quality-aware master playlist selection, fMP4 `#EXT-X-MAP`,
//!   and `#EXT-X-KEY` URI rewriting
//! - Bounded **32 MB** aligned **256 KB** chunk cache (pins MP4 `moov` / MKV `Cues` header & tail
//!   for near-instant probing, frame grabs, and seeking; eliminates open-ended multi-GB overshoot)
//! - Automatic transient mid-stream block retries (up to 3 retries with backoff)
//! - Strict loopback security (`127.0.0.1:0`, random 128-bit session token, `http`/`https` only)

use std::collections::{HashMap, HashSet, VecDeque, hash_map::RandomState};
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;
use sub_app_core::PlaybackQuality;

const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 14; Mobile) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";

const BLOCK_SIZE: usize = 256 * 1024;
const MAX_CACHE_BYTES: usize = 32 * 1024 * 1024;
const MAX_CACHE_BLOCKS: usize = MAX_CACHE_BYTES / BLOCK_SIZE;
const MAX_REDIRECTS: usize = 10;
const STREAM_CHUNK: usize = 64 * 1024;
const MAX_PLAYLIST_BYTES: usize = 4 * 1024 * 1024;
const MAX_STREAM_RETRIES: usize = 3;

fn has_http_scheme(s: &str) -> bool {
    let t = s.trim();
    t.len() >= 7
        && (t[..7].eq_ignore_ascii_case("http://")
            || (t.len() >= 8 && t[..8].eq_ignore_ascii_case("https://")))
}

/// Returns `true` when `s` is an `http://` or `https://` remote URL (or local proxy URL).
pub fn is_remote_url(s: &str) -> bool {
    has_http_scheme(s)
}

/// Optional custom HTTP headers & in-memory Basic Auth credentials for protected video hosts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OnlineStreamHeaders {
    /// Optional `Referer` header.
    pub referer: String,
    /// Optional `Cookie` header.
    pub cookie: String,
    /// Optional custom `User-Agent` (empty = browser-compatible default UA).
    pub user_agent: String,
    /// Optional HTTP Basic Auth username (kept strictly in memory, never saved to disk).
    pub username: String,
    /// Optional HTTP Basic Auth password (kept strictly in memory, never saved to disk).
    pub password: String,
}

impl OnlineStreamHeaders {
    fn effective_user_agent(&self) -> String {
        let ua = self.user_agent.trim();
        if ua.is_empty() {
            DEFAULT_USER_AGENT.to_string()
        } else {
            ua.to_string()
        }
    }

    fn has_credentials(&self) -> bool {
        !self.username.is_empty() || !self.password.is_empty()
    }

    fn basic_auth_header(&self) -> Option<String> {
        if !self.has_credentials() {
            return None;
        }
        let raw = format!("{}:{}", self.username, self.password);
        Some(format!("Basic {}", base64_std_encode(raw.as_bytes())))
    }
}

/// Structured error kinds mapped to clear localized Persian/English user messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnlineErrorKind {
    /// Input string is empty or not a valid `http://` / `https://` URL.
    InvalidUrl,
    /// Server returned an HTML web page (watch page, login wall, expired share link).
    HtmlWebpage,
    /// DASH (`.mpd`) manifest is not yet supported by the minimal FFmpeg build.
    DashUnsupported,
    /// Server demanded HTTP Authentication (`401 Unauthorized`).
    AuthChallenge {
        /// Optional server-supplied `realm` label.
        realm: String,
        /// True when server explicitly requires `Digest` (not `Basic`).
        digest_only: bool,
        /// True when user already supplied username/password and server still rejected them.
        had_credentials: bool,
    },
    /// Server denied access (`403`).
    AuthRequired(u16),
    /// Remote file not found (`404` / `410`).
    NotFound(u16),
    /// Other HTTP error code.
    HttpStatus(u16),
    /// Connection or read timeout.
    Timeout,
    /// Generic network / TLS / I/O failure.
    Network(String),
}

impl OnlineErrorKind {
    /// Formats a clear, actionable message in Persian or English.
    pub fn localized_message(&self, is_persian: bool) -> String {
        match self {
            Self::InvalidUrl => {
                if is_persian {
                    "لینک نامعتبر است — فقط لینک‌های http:// یا https:// پشتیبانی می‌شوند".to_string()
                } else {
                    "Invalid URL — only http:// and https:// links are supported".to_string()
                }
            }
            Self::HtmlWebpage => {
                if is_persian {
                    "این لینک یک صفحه وب (HTML) است، نه فایل مستقیم ویدیو یا استریم HLS. لطفاً لینک مستقیم MP4/MKV/M3U8 را وارد کنید (یا Cookie/Referer را در بخش پیشرفته قرار دهید).".to_string()
                } else {
                    "This URL returned an HTML webpage instead of a direct video or HLS stream. Paste a direct MP4/MKV/M3U8 link (or supply Referer/Cookie in Advanced Headers).".to_string()
                }
            }
            Self::DashUnsupported => {
                if is_persian {
                    "پخش مستقیم مانیفست DASH (.mpd) هنوز فعال نیست؛ لطفاً لینک مستقیم MP4/MKV یا HLS (.m3u8) وارد کنید.".to_string()
                } else {
                    "DASH (.mpd) manifests are not supported yet; please use a direct MP4/MKV link or an HLS (.m3u8) stream.".to_string()
                }
            }
            Self::AuthChallenge {
                realm,
                digest_only,
                had_credentials,
            } => {
                if *digest_only {
                    if is_persian {
                        "این لینک از احراز هویت Digest استفاده می‌کند که فعلاً پشتیبانی نمی‌شود؛ فقط HTTP Basic پشتیبانی می‌شود.".to_string()
                    } else {
                        "This server requires HTTP Digest authentication, which is not yet supported (HTTP Basic is supported).".to_string()
                    }
                } else if *had_credentials {
                    if is_persian {
                        "نام کاربری یا رمز عبور اشتباه است (HTTP 401). دوباره بررسی کنید.".to_string()
                    } else {
                        "Invalid username or password (HTTP 401). Please try again.".to_string()
                    }
                } else if !realm.is_empty() {
                    if is_persian {
                        format!("این لینک نیاز به نام کاربری و رمز عبور دارد ({realm}).")
                    } else {
                        format!("This link requires a username and password ({realm}).")
                    }
                } else if is_persian {
                    "این لینک نیاز به نام کاربری و رمز عبور دارد.".to_string()
                } else {
                    "This link requires a username and password.".to_string()
                }
            }
            Self::AuthRequired(code) => {
                if is_persian {
                    format!("خطای دسترسی ({code}) — ممکن است لینک منقضی شده باشد یا نیاز به Referer / Cookie داشته باشد.")
                } else {
                    format!("Access denied (HTTP {code}) — the signed link may have expired or requires Referer / Cookie headers.")
                }
            }
            Self::NotFound(code) => {
                if is_persian {
                    format!("ویدیو روی سرور پیدا نشد (HTTP {code}).")
                } else {
                    format!("Video not found on server (HTTP {code}).")
                }
            }
            Self::HttpStatus(code) => {
                if is_persian {
                    format!("پاسخ ناموفق سرور (HTTP {code}).")
                } else {
                    format!("Server returned HTTP {code}.")
                }
            }
            Self::Timeout => {
                if is_persian {
                    "زمان اتصال به سرور تمام شد — اینترنت یا دسترس‌پذیری لینک را بررسی کنید.".to_string()
                } else {
                    "Connection timed out — check your network or verify the link is reachable.".to_string()
                }
            }
            Self::Network(msg) => {
                if is_persian {
                    format!("خطای شبکه: {msg}")
                } else {
                    format!("Network error: {msg}")
                }
            }
        }
    }
}

/// Verified online video session ready to play through our authenticated loopback proxy.
#[derive(Debug, Clone)]
pub struct ResolvedOnlineMedia {
    /// Original URL pasted by the user (persisted in Recent Projects).
    pub original_url: String,
    /// Normalized / redirected upstream URL after share-link resolution.
    #[allow(dead_code)]
    pub resolved_url: String,
    /// Local authenticated loopback URL passed to FFmpeg / `AMediaExtractor`.
    pub proxy_url: String,
    /// Clean human-readable filename extracted from URL or `Content-Disposition`.
    pub display_name: String,
    /// Remote `Content-Type` header value.
    #[allow(dead_code)]
    pub content_type: String,
    /// Total file size in bytes if known (0 for HLS / unknown).
    pub total_size: u64,
    /// Whether the remote server supports HTTP `Range` seeking.
    pub supports_seek: bool,
    /// Whether this source is an HLS (`.m3u8`) stream.
    pub is_hls: bool,
}

/// Strips invisible Unicode BiDi/zero-width characters commonly carried over when copying links
/// from Telegram, WhatsApp, or Persian chat messages.
fn strip_invisible_url_chars(raw: &str) -> String {
    raw.chars()
        .filter(|&c| {
            !matches!(
                c,
                '\u{200b}'..='\u{200f}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{feff}'
            )
        })
        .collect()
}

/// Extracts optional inline `user:pass@` authority credentials from an HTTP(S) URL, returning
/// `(clean_url_without_userinfo, Option<(username, password)>)` so secrets never stay in URLs.
pub fn extract_url_credentials(url: &str) -> (String, Option<(String, String)>) {
    let Some((scheme, rest)) = url.split_once("://") else {
        return (url.to_string(), None);
    };
    let split_idx = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..split_idx];
    let suffix = &rest[split_idx..];
    let Some((userinfo, hostport)) = authority.rsplit_once('@') else {
        return (url.to_string(), None);
    };
    if hostport.is_empty() {
        return (url.to_string(), None);
    }
    let (user_enc, pass_enc) = userinfo.split_once(':').unwrap_or((userinfo, ""));
    let user = percent_decode(user_enc);
    let pass = percent_decode(pass_enc);
    (format!("{scheme}://{hostport}{suffix}"), Some((user, pass)))
}

/// Computes normalized origin `(scheme, host, effective_port)` to prevent forwarding
/// `Authorization` headers across cross-origin redirects.
fn url_origin(url: &str) -> Option<(String, String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme_l = scheme.to_ascii_lowercase();
    let default_port = match scheme_l.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority
        .rsplit_once('@')
        .map(|x| x.1)
        .unwrap_or(authority);
    if hostport.is_empty() {
        return None;
    }
    if hostport.starts_with('[') {
        let end = hostport.find(']')?;
        let host = hostport[..=end].to_ascii_lowercase();
        let port = hostport[end + 1..]
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(default_port);
        return Some((scheme_l, host, port));
    }
    let (host, port) = if let Some((h, p)) = hostport.rsplit_once(':') {
        (h.to_ascii_lowercase(), p.parse::<u16>().ok().unwrap_or(default_port))
    } else {
        (hostport.to_ascii_lowercase(), default_port)
    };
    Some((scheme_l, host, port))
}

fn same_origin(a: &str, b: &str) -> bool {
    match (url_origin(a), url_origin(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

fn is_loopback_url(url: &str) -> bool {
    let Some((_, host, _)) = url_origin(url) else {
        return false;
    };
    let h = host.trim_end_matches('.');
    h == "localhost"
        || h == "0.0.0.0"
        || h == "[::1]"
        || h == "[::]"
        || h.starts_with("127.")
        || h.starts_with("[::ffff:127.")
}

fn is_allowed_proxy_target(target_url: &str, auth_origin_url: &str) -> bool {
    if !has_http_scheme(target_url) {
        return false;
    }
    if is_loopback_url(target_url) && !is_loopback_url(auth_origin_url) {
        return false;
    }
    true
}

/// Parses `WWW-Authenticate` header into `(realm, digest_only)`.
fn parse_www_authenticate(header_val: &str) -> (String, bool) {
    let lower = header_val.to_ascii_lowercase();
    let digest_only = lower.contains("digest") && !lower.contains("basic");
    let mut realm = String::new();
    if let Some(pos) = lower.find("realm=") {
        let after = header_val[pos + 6..].trim_start();
        if let Some(q) = after.strip_prefix('"') {
            if let Some(end) = q.find('"') {
                realm = q[..end].trim().to_string();
            }
        } else {
            realm = after
                .split([',', ';'])
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
        }
    }
    (realm, digest_only)
}

/// Cleans user-pasted URLs (including invisible Telegram/BiDi chars) and normalizes common
/// cloud-storage share links to direct downloads.
pub fn normalize_online_url(raw: &str) -> Result<String, OnlineErrorKind> {
    let mut s = strip_invisible_url_chars(raw).trim().to_string();
    // Strip wrapping quotes or angle brackets commonly copied from chat apps
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"'))
            || (s.starts_with('\'') && s.ends_with('\''))
            || (s.starts_with('<') && s.ends_with('>')))
    {
        s = s[1..s.len() - 1].trim().to_string();
    }
    if s.contains("&amp;") {
        s = s.replace("&amp;", "&");
    }
    if s.is_empty()
        || s.bytes().any(|b| b <= 0x20 || b == 0x7f)
        || (!s.starts_with("http://") && !s.starts_with("https://"))
    {
        return Err(OnlineErrorKind::InvalidUrl);
    }
    let after_scheme = s.split_once("://").map(|x| x.1).unwrap_or("");
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority
        .rsplit_once('@')
        .map(|x| x.1)
        .unwrap_or(authority)
        .to_ascii_lowercase();
    if host.is_empty() || !host.contains('.') && !host.starts_with("localhost") && !host.starts_with("127.") {
        return Err(OnlineErrorKind::InvalidUrl);
    }

    // Detect DASH manifests early with a clear message
    let path_only = after_scheme
        .split_once('/')
        .map(|x| x.1)
        .unwrap_or("")
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if path_only.ends_with(".mpd") {
        return Err(OnlineErrorKind::DashUnsupported);
    }

    // Google Drive share link -> direct download endpoint
    if (host == "drive.google.com" || host == "www.drive.google.com")
        && let Some(id) = extract_gdrive_file_id(&s)
    {
        return Ok(format!(
            "https://drive.usercontent.google.com/download?id={id}&export=download&confirm=t"
        ));
    }

    // Dropbox share link -> force raw direct download (`dl=1`)
    if (host == "dropbox.com" || host == "www.dropbox.com") && !s.contains("dl=1") {
        if s.contains("dl=0") {
            return Ok(s.replace("dl=0", "dl=1"));
        }
        let sep = if s.contains('?') { '&' } else { '?' };
        return Ok(format!("{s}{sep}dl=1"));
    }

    // Pixeldrain share link -> direct file API
    if (host == "pixeldrain.com" || host == "www.pixeldrain.com")
        && let Some(pos) = s.find("/u/")
    {
        let id = s[pos + 3..]
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("");
        if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Ok(format!("https://pixeldrain.com/api/file/{id}"));
        }
    }

    // OneDrive / 1drv.ms / SharePoint direct download hint
    if (host.ends_with("onedrive.live.com") || host.ends_with(".sharepoint.com"))
        && !s.contains("download=1")
    {
        let sep = if s.contains('?') { '&' } else { '?' };
        return Ok(format!("{s}{sep}download=1"));
    }

    Ok(s)
}

fn extract_gdrive_file_id(url: &str) -> Option<String> {
    if let Some(pos) = url.find("/file/d/") {
        let id = url[pos + 8..]
            .split(['/', '?', '#', '&'])
            .next()
            .unwrap_or("");
        if id.len() >= 10 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Some(id.to_string());
        }
    }
    if let Some(q) = url.split_once('?').map(|x| x.1) {
        for part in q.split('&') {
            if let Some(id) = part.strip_prefix("id=") {
                let id = id.split('#').next().unwrap_or(id);
                if id.len() >= 10
                    && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    return Some(id.to_string());
                }
            }
        }
    }
    None
}

/// Extracts Google Drive's large-file virus-scan confirmation form URL if Google serves HTML.
fn extract_gdrive_confirm_url(html: &str) -> Option<String> {
    if !html.contains("drive.usercontent.google.com/download") && !html.contains("download-form") {
        return None;
    }
    let get_attr = |name: &str| -> Option<String> {
        let needle = format!("name=\"{name}\"");
        let idx = html.find(&needle)?;
        let end_limit = html.floor_char_boundary(html.len().min(idx + 300));
        let slice = &html[idx..end_limit];
        let window = slice.split_once('>').map(|(before, _)| before).unwrap_or(slice);
        let val_pos = window.find("value=\"")? + 7;
        let end = window[val_pos..].find('"')?;
        Some(window[val_pos..val_pos + end].to_string())
    };
    let id = get_attr("id")?;
    let export = get_attr("export").unwrap_or_else(|| "download".to_string());
    let confirm = get_attr("confirm").unwrap_or_else(|| "t".to_string());
    let mut url = format!(
        "https://drive.usercontent.google.com/download?id={id}&export={export}&confirm={confirm}"
    );
    if let Some(uuid) = get_attr("uuid") {
        url.push_str("&uuid=");
        url.push_str(&uuid);
    }
    if let Some(at) = get_attr("at") {
        url.push_str("&at=");
        url.push_str(&at);
    }
    Some(url)
}

/// Extracts a clean display filename from a URL (stripping query tokens) or `Content-Disposition`.
pub fn extract_display_name(url: &str, content_disposition: Option<&str>) -> String {
    if let Some(cd) = content_disposition {
        for part in cd.split(';') {
            let trimmed = part.trim();
            if let Some(val) = trimmed
                .strip_prefix("filename*=")
                .and_then(|v| v.split("''").nth(1))
            {
                let decoded = percent_decode(val.trim_matches('"'));
                if !decoded.trim().is_empty() {
                    return decoded;
                }
            } else if let Some(val) = trimmed.strip_prefix("filename=") {
                let decoded = percent_decode(val.trim_matches('"'));
                if !decoded.trim().is_empty() {
                    return decoded;
                }
            }
        }
    }
    let no_frag = url.split('#').next().unwrap_or(url);
    let no_query = no_frag.split('?').next().unwrap_or(no_frag);
    let last = no_query.rsplit('/').next().unwrap_or("online_video.mp4");
    let decoded = percent_decode(last);
    if decoded.is_empty() || decoded == "download" || !decoded.contains('.') {
        let host = url
            .split_once("://")
            .map(|x| x.1)
            .unwrap_or(url)
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("stream");
        format!("{host}_video.mp4")
    } else {
        decoded
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Formats downloaded byte counts cleanly (`420 KB`, `4.2 MB`, `1.12 GB`).
pub fn format_stream_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{} KB", (b / KB).round() as u64)
    } else {
        format!("{bytes} B")
    }
}

const B64_STD_ALPHA: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard RFC 4648 base64 encoder with `=` padding (used for HTTP `Authorization: Basic`).
fn base64_std_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i] as u32;
        let b1 = input.get(i + 1).copied().unwrap_or(0) as u32;
        let b2 = input.get(i + 2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_STD_ALPHA[((triple >> 18) & 0x3f) as usize] as char);
        out.push(B64_STD_ALPHA[((triple >> 12) & 0x3f) as usize] as char);
        if i + 1 < input.len() {
            out.push(B64_STD_ALPHA[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(B64_STD_ALPHA[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

const B64_ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn base64url_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i] as u32;
        let b1 = input.get(i + 1).copied().unwrap_or(0) as u32;
        let b2 = input.get(i + 2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHA[((triple >> 18) & 0x3f) as usize] as char);
        out.push(B64_ALPHA[((triple >> 12) & 0x3f) as usize] as char);
        if i + 1 < input.len() {
            out.push(B64_ALPHA[((triple >> 6) & 0x3f) as usize] as char);
        }
        if i + 2 < input.len() {
            out.push(B64_ALPHA[(triple & 0x3f) as usize] as char);
        }
        i += 3;
    }
    out
}

fn b64_val(b: u8) -> Option<u32> {
    match b {
        b'A'..=b'Z' => Some((b - b'A') as u32),
        b'a'..=b'z' => Some((b - b'a' + 26) as u32),
        b'0'..=b'9' => Some((b - b'0' + 52) as u32),
        b'-' | b'+' => Some(62),
        b'_' | b'/' => Some(63),
        _ => None,
    }
}

fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|&b| b != b'=' && b != b'\r' && b != b'\n')
        .collect();
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    let mut i = 0;
    while i < clean.len() {
        let v0 = b64_val(clean[i])?;
        let v1 = b64_val(*clean.get(i + 1)?)?;
        out.push(((v0 << 2) | (v1 >> 4)) as u8);
        if let Some(&c2) = clean.get(i + 2) {
            let v2 = b64_val(c2)?;
            out.push((((v1 & 0x0f) << 4) | (v2 >> 2)) as u8);
            if let Some(&c3) = clean.get(i + 3) {
                let v3 = b64_val(c3)?;
                out.push((((v2 & 0x03) << 6) | v3) as u8);
            }
        }
        i += 4;
    }
    Some(out)
}

/// Resolves a relative URI against a base HTTP(S) URL cleanly (preserving query tokens).
pub fn resolve_relative_url(base: &str, reference: &str) -> String {
    let r = reference.trim();
    if has_http_scheme(r) {
        return r.to_string();
    }
    let Some((scheme, rest)) = base.split_once("://") else {
        return r.to_string();
    };
    if r.starts_with("//") {
        return format!("{scheme}:{r}");
    }
    if r.starts_with('?') {
        let base_no_q = base.split(['?', '#']).next().unwrap_or(base);
        return format!("{base_no_q}{r}");
    }
    if r.starts_with('#') {
        let base_no_f = base.split('#').next().unwrap_or(base);
        return format!("{base_no_f}{r}");
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if r.starts_with('/') {
        return format!("{scheme}://{authority}{r}");
    }
    let no_query = rest.split(['?', '#']).next().unwrap_or("");
    let path_part = no_query
        .strip_prefix(authority)
        .unwrap_or("/")
        .rsplit_once('/')
        .map(|(dir, _)| dir)
        .unwrap_or("");
    let mut stack: Vec<&str> = path_part.split('/').filter(|p| !p.is_empty()).collect();
    let (rel_path, rel_suffix) = if let Some(idx) = r.find(['?', '#']) {
        (&r[..idx], &r[idx..])
    } else {
        (r, "")
    };
    for seg in rel_path.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            stack.pop();
        } else {
            stack.push(seg);
        }
    }
    let trailing_slash = rel_path.ends_with('/') && !stack.is_empty();
    let slash_suffix = if trailing_slash { "/" } else { "" };
    if stack.is_empty() {
        format!("{scheme}://{authority}/{rel_suffix}")
    } else {
        format!(
            "{scheme}://{authority}/{}{slash_suffix}{rel_suffix}",
            stack.join("/")
        )
    }
}

/// Selects the best HLS variant URL from a master playlist for the target vertical resolution.
pub fn select_hls_variant(playlist: &str, base_url: &str, max_height: u32) -> Option<String> {
    if !playlist.contains("#EXT-X-STREAM-INF") {
        return None;
    }
    let mut candidates: Vec<(u32, u64, String)> = Vec::new();
    let mut pending_meta: Option<(u32, u64)> = None;

    for raw_line in playlist.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let mut height = 0u32;
            let mut bw = 0u64;
            for part in attrs.split(',') {
                let p = part.trim();
                if let Some(res) = p.strip_prefix("RESOLUTION=")
                    && let Some((_, h_s)) = res.split_once('x')
                {
                    height = h_s.trim().parse().unwrap_or(0);
                } else if let Some(b_s) = p.strip_prefix("BANDWIDTH=") {
                    bw = b_s.trim().parse().unwrap_or(0);
                }
            }
            pending_meta = Some((height, bw));
        } else if !line.starts_with('#')
            && let Some((h, bw)) = pending_meta.take()
        {
            candidates.push((h, bw, resolve_relative_url(base_url, line)));
        }
    }

    if candidates.is_empty() {
        return None;
    }
    // Prefer the highest rendition at or below `max_height`; otherwise pick the lowest available.
    let within_cap: Vec<&(u32, u64, String)> = candidates
        .iter()
        .filter(|(h, _, _)| *h > 0 && *h <= max_height)
        .collect();
    if let Some(best) = within_cap.into_iter().max_by_key(|(h, bw, _)| (*h, *bw)) {
        return Some(best.2.clone());
    }
    candidates
        .into_iter()
        .min_by_key(|(h, bw, _)| (if *h == 0 { u32::MAX } else { *h }, *bw))
        .map(|(_, _, u)| u)
}

/// Filters an HLS master playlist down to the chosen variant while preserving any separate
/// `#EXT-X-MEDIA` (e.g. audio/subtitle) renditions so FFmpeg keeps audio+video intact.
fn filter_hls_master_to_variant(
    playlist: &str,
    base_url: &str,
    chosen_variant_url: &str,
) -> Option<String> {
    if !playlist.contains("#EXT-X-MEDIA:") {
        return None;
    }
    let mut out = String::with_capacity(playlist.len());
    let mut pending_stream_inf: Option<&str> = None;
    let mut matched = false;

    for raw_line in playlist.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXT-X-STREAM-INF:") {
            pending_stream_inf = Some(line);
        } else if pending_stream_inf.is_some() {
            if line.starts_with('#') {
                // Ignore comments/tags between `#EXT-X-STREAM-INF:` and its variant URI line.
                continue;
            }
            if let Some(inf) = pending_stream_inf.take()
                && resolve_relative_url(base_url, line) == chosen_variant_url
            {
                out.push_str(inf);
                out.push('\n');
                out.push_str(line);
                out.push('\n');
                matched = true;
            }
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    matched.then_some(out)
}

/// Rewrites every media segment, `#EXT-X-MAP`, `#EXT-X-KEY`, and `#EXT-X-MEDIA` URI in an HLS
/// playlist to flow through our authenticated loopback proxy (keeping signed query tokens intact).
pub fn rewrite_hls_playlist(
    playlist: &str,
    base_url: &str,
    proxy_origin: &str,
    token: &str,
) -> String {
    let make_proxied = |target: &str, as_playlist: bool| -> String {
        let abs = resolve_relative_url(base_url, target);
        let enc = base64url_encode(abs.as_bytes());
        if as_playlist {
            format!("{proxy_origin}/s/{token}/hls?u={enc}")
        } else {
            format!("{proxy_origin}/s/{token}/seg?u={enc}")
        }
    };

    let rewrite_uri_attr = |line: &str, as_playlist: bool| -> String {
        let Some(pos) = line.find("URI=\"") else {
            return line.to_string();
        };
        let start = pos + 5;
        let Some(end_rel) = line[start..].find('"') else {
            return line.to_string();
        };
        let orig = &line[start..start + end_rel];
        let proxied = make_proxied(orig, as_playlist);
        format!("{}{}{}", &line[..start], proxied, &line[start + end_rel..])
    };

    let mut out = String::with_capacity(playlist.len() + 256);
    let mut next_uri_is_playlist = false;
    for raw_line in playlist.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trim = line.trim();
        if trim.is_empty() {
            out.push('\n');
            continue;
        }
        if trim.starts_with('#') {
            if trim.starts_with("#EXT-X-STREAM-INF:") {
                next_uri_is_playlist = true;
            }
            if trim.contains("URI=\"") {
                let is_pl_tag = trim.starts_with("#EXT-X-MEDIA:")
                    || trim.starts_with("#EXT-X-I-FRAME-STREAM-INF:");
                out.push_str(&rewrite_uri_attr(trim, is_pl_tag));
            } else {
                out.push_str(trim);
            }
            out.push('\n');
        } else {
            let abs = resolve_relative_url(base_url, trim);
            let is_pl = next_uri_is_playlist || is_hls_content_type_or_url(&abs, "");
            next_uri_is_playlist = false;
            out.push_str(&make_proxied(trim, is_pl));
            out.push('\n');
        }
    }
    out
}

/// Parses an HTTP `Range: bytes=...` header into `(start, Option<end_inclusive>)`.
pub fn parse_range_header(raw: &str, total_size: Option<u64>) -> Option<(u64, Option<u64>)> {
    let spec = raw.trim().strip_prefix("bytes=")?.trim();
    if spec.contains(',') {
        return None;
    }
    let (start_s, end_s) = spec.split_once('-')?;
    let start_s = start_s.trim();
    let end_s = end_s.trim();
    if start_s.is_empty() {
        // Suffix range (`bytes=-500`)
        let suffix: u64 = end_s.parse().ok()?;
        let total = total_size?;
        if suffix == 0 || total == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, Some(total - 1)));
    }
    let start: u64 = start_s.parse().ok()?;
    let end = if end_s.is_empty() {
        None
    } else {
        let e: u64 = end_s.parse().ok()?;
        if e < start {
            return None;
        }
        Some(e)
    };
    Some((start, end))
}

fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let (_, total_s) = header_val.rsplit_once('/')?;
    let total_s = total_s.trim();
    if total_s == "*" {
        return None;
    }
    total_s.parse().ok()
}

fn is_html_content_type(ct: &str) -> bool {
    let lower = ct.to_ascii_lowercase();
    lower.contains("text/html") || lower.contains("application/xhtml+xml")
}

fn is_hls_content_type_or_url(url: &str, ct: &str) -> bool {
    let lower_ct = ct.to_ascii_lowercase();
    if lower_ct.contains("mpegurl") || lower_ct.contains("vnd.apple.mpegurl") {
        return true;
    }
    let path_only = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    path_only.ends_with(".m3u8") || path_only.ends_with(".m3u")
}

/// Bounded 24 MB aligned 256 KB block cache with automatic header/tail pinning for fast seeking.
struct BlockCache {
    blocks: HashMap<(u64, u64), Vec<u8>>, // (session_id, block_index) -> bytes
    order: VecDeque<(u64, u64)>,
    pinned: HashSet<(u64, u64)>,
}

impl BlockCache {
    fn new() -> Self {
        Self {
            blocks: HashMap::new(),
            order: VecDeque::new(),
            pinned: HashSet::new(),
        }
    }

    fn clear_all(&mut self) {
        self.blocks.clear();
        self.order.clear();
        self.pinned.clear();
    }

    fn get(&mut self, key: (u64, u64)) -> Option<Vec<u8>> {
        let data = self.blocks.get(&key)?.clone();
        if let Some(pos) = self.order.iter().position(|k| *k == key) {
            self.order.remove(pos);
            self.order.push_back(key);
        }
        Some(data)
    }

    fn insert(&mut self, key: (u64, u64), data: Vec<u8>, pin: bool) {
        if data.len() > BLOCK_SIZE || self.blocks.contains_key(&key) {
            return;
        }
        while self.blocks.len() >= MAX_CACHE_BLOCKS {
            let evict_pos = self
                .order
                .iter()
                .position(|k| !self.pinned.contains(k))
                .unwrap_or(0);
            if let Some(evict) = self.order.remove(evict_pos) {
                self.blocks.remove(&evict);
                self.pinned.remove(&evict);
            } else {
                break;
            }
        }
        self.blocks.insert(key, data);
        if pin && self.pinned.len() < MAX_CACHE_BLOCKS / 2 {
            self.pinned.insert(key);
        }
        self.order.push_back(key);
    }
}

struct ActiveStream {
    session_id: u64,
    token: String,
    upstream_url: String,
    auth_origin_url: String,
    content_type: String,
    total_size: u64,
    supports_seek: bool,
    preferred_max_height: u32,
    headers: OnlineStreamHeaders,
    bytes_downloaded: Arc<AtomicU64>,
    in_flight_reads: Arc<AtomicU64>,
}

type SharedInFlightBlocks = Arc<(Mutex<HashSet<(u64, u64)>>, Condvar)>;

/// Shared process-wide loopback HTTP Range & HLS proxy backed by `ureq 3` + `rustls`.
pub struct OnlineStreamProxy {
    port: u16,
    agent: ureq::Agent,
    active: Arc<Mutex<Option<ActiveStream>>>,
    cache: Arc<Mutex<BlockCache>>,
    next_session_id: AtomicU64,
}

static GLOBAL_PROXY: OnceLock<Result<OnlineStreamProxy, String>> = OnceLock::new();

impl OnlineStreamProxy {
    /// Returns (and lazily starts) the singleton loopback proxy bound strictly to `127.0.0.1:0`.
    pub fn global() -> Result<&'static Self, String> {
        GLOBAL_PROXY
            .get_or_init(Self::spawn)
            .as_ref()
            .map_err(Clone::clone)
    }

    fn spawn() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Failed to bind local stream proxy: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Failed to read local proxy port: {e}"))?
            .port();

        #[allow(deprecated)]
        let crypto = Arc::new(rustls::crypto::ring::default_provider());
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(12)))
            .timeout_recv_response(Some(Duration::from_secs(20)))
            .timeout_per_read(Some(Duration::from_secs(25)))
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::Rustls)
                    .unversioned_rustls_crypto_provider(crypto)
                    .build(),
            )
            .build()
            .new_agent();

        let active = Arc::new(Mutex::new(None));
        let cache = Arc::new(Mutex::new(BlockCache::new()));
        let in_flight_blocks: SharedInFlightBlocks = Arc::new((Mutex::new(HashSet::new()), Condvar::new()));

        let active_bg = Arc::clone(&active);
        let cache_bg = Arc::clone(&cache);
        let ifb_bg = Arc::clone(&in_flight_blocks);
        let agent_bg = agent.clone();

        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(stream) = conn else {
                    continue;
                };
                let _ = stream.set_nodelay(true);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

                let act = Arc::clone(&active_bg);
                let cch = Arc::clone(&cache_bg);
                let ifb = Arc::clone(&ifb_bg);
                let ag = agent_bg.clone();
                std::thread::spawn(move || {
                    handle_client_conn(stream, ag, act, cch, ifb);
                });
            }
        });

        Ok(Self {
            port,
            agent,
            active,
            cache,
            next_session_id: AtomicU64::new(1),
        })
    }

    /// Total upstream media bytes downloaded for the currently active online video.
    pub fn bytes_downloaded(&self) -> u64 {
        self.active
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.bytes_downloaded.load(Ordering::Relaxed)))
            .unwrap_or(0)
    }

    /// Returns `true` when at least one upstream network read is currently in progress.
    pub fn is_buffering(&self) -> bool {
        self.active
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|st| st.in_flight_reads.load(Ordering::Relaxed) > 0))
            .unwrap_or(false)
    }

    /// Probes, validates, normalizes, and activates an online video URL on the loopback proxy.
    pub fn open_url(
        &self,
        raw_url: &str,
        mut headers: OnlineStreamHeaders,
        quality: PlaybackQuality,
    ) -> Result<ResolvedOnlineMedia, OnlineErrorKind> {
        let normalized = normalize_online_url(raw_url)?;
        let (clean_url, inline_creds) = extract_url_credentials(&normalized);
        if let Some((u, p)) = inline_creds
            && !headers.has_credentials()
        {
            headers.username = u;
            headers.password = p;
        }
        let mut target_url = clean_url.clone();
        let auth_origin_url = clean_url.clone();
        let ua = headers.effective_user_agent();
        let pref_h = match quality {
            PlaybackQuality::Eco => 480,
            PlaybackQuality::Balanced => 720,
            PlaybackQuality::High => 1080,
        };

        // Probe first 16 bytes via Range GET (more reliable than HEAD across CDNs & lets us sniff
        // `#EXTM3U` / accidental HTML even on 206 Partial Content responses).
        let (final_url, mut status, mut resp) = fetch_following_redirects(
            &self.agent,
            &target_url,
            &auth_origin_url,
            &headers,
            &ua,
            Some("bytes=0-15"),
        )?;

        // Some Google Drive links (>100 MB) return a small virus-scan HTML confirm form.
        if status == 200
            && final_url.contains("google")
            && is_html_content_type(
                resp.headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or(""),
            )
        {
            let mut html = String::new();
            let _ = resp
                .body_mut()
                .as_reader()
                .take(128 * 1024)
                .read_to_string(&mut html);
            if let Some(confirm_url) = extract_gdrive_confirm_url(&html) {
                let next = fetch_following_redirects(
                    &self.agent,
                    &confirm_url,
                    &auth_origin_url,
                    &headers,
                    &ua,
                    Some("bytes=0-15"),
                )?;
                target_url = next.0;
                status = next.1;
                resp = next.2;
            } else {
                return Err(OnlineErrorKind::HtmlWebpage);
            }
        } else {
            target_url = final_url;
        }

        // Some hosts reject tiny `Range: bytes=0-15` probes (400/403/405/416/500/501) — retry without Range.
        if matches!(status, 400 | 403 | 405 | 416 | 500 | 501) {
            let next = fetch_following_redirects(
                &self.agent,
                &target_url,
                &auth_origin_url,
                &headers,
                &ua,
                None,
            )?;
            target_url = next.0;
            status = next.1;
            resp = next.2;
        }

        match status {
            200 | 206 => {}
            401 => {
                let mut realm = String::new();
                let mut saw_basic = false;
                let mut saw_digest = false;
                for hdr_val in resp.headers().get_all("www-authenticate") {
                    if let Ok(s) = hdr_val.to_str() {
                        let lower = s.to_ascii_lowercase();
                        if lower.contains("basic") {
                            saw_basic = true;
                        }
                        if lower.contains("digest") {
                            saw_digest = true;
                        }
                        let (r, _) = parse_www_authenticate(s);
                        if realm.is_empty() && !r.is_empty() {
                            realm = r;
                        }
                    }
                }
                let digest_only = saw_digest && !saw_basic;
                return Err(OnlineErrorKind::AuthChallenge {
                    realm,
                    digest_only,
                    had_credentials: headers.has_credentials(),
                });
            }
            403 => return Err(OnlineErrorKind::AuthRequired(status)),
            404 | 410 => return Err(OnlineErrorKind::NotFound(status)),
            other => return Err(OnlineErrorKind::HttpStatus(other)),
        }

        let ct = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let cd = resp
            .headers()
            .get("content-disposition")
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let accept_ranges = resp
            .headers()
            .get("accept-ranges")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let content_range = resp
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let content_length = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0);

        if is_html_content_type(&ct) {
            return Err(OnlineErrorKind::HtmlWebpage);
        }

        // Check whether response is an HLS playlist (by URL/MIME or sniffing `#EXTM3U` magic).
        let ct_lower = ct.to_ascii_lowercase();
        let mut is_hls = is_hls_content_type_or_url(&target_url, &ct);
        if !is_hls
            && (ct_lower.contains("text/plain")
                || ct_lower.contains("octet-stream")
                || ct_lower.contains("application/x-"))
        {
            let mut sniff = [0u8; 16];
            let mut filled = 0usize;
            let mut rdr = resp.body_mut().as_reader();
            while filled < sniff.len() {
                match rdr.read(&mut sniff[filled..]) {
                    Ok(0) => break,
                    Ok(k) => filled += k,
                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let head = &sniff[..filled];
            let head_no_bom = head.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(head);
            let trimmed_start = head_no_bom
                .iter()
                .position(|b| !b.is_ascii_whitespace())
                .map(|i| &head_no_bom[i..])
                .unwrap_or(&[]);
            if trimmed_start.starts_with(b"#EXTM3U") {
                is_hls = true;
            } else if trimmed_start.len() >= 5
                && (trimmed_start[..5].eq_ignore_ascii_case(b"<html")
                    || trimmed_start.len() >= 6
                        && trimmed_start[..6].eq_ignore_ascii_case(b"<!doct"))
            {
                return Err(OnlineErrorKind::HtmlWebpage);
            }
        }
        drop(resp);

        // Never fall back to the tiny 16-byte probe Content-Length when upstream returns
        // `206 Partial Content` with `Content-Range: bytes 0-15/*` (unknown total length).
        let total_size = if is_hls {
            0
        } else if let Some(ref cr) = content_range {
            parse_content_range_total(cr).unwrap_or(0)
        } else if status == 206 {
            0
        } else {
            content_length
        };
        let supports_seek =
            is_hls || ((status == 206 || accept_ranges.contains("bytes")) && total_size > 0);

        let display_name = extract_display_name(&target_url, cd.as_deref());
        let safe_file_ext = safe_proxy_filename(&display_name, is_hls);
        let session_id = self.next_session_id.fetch_add(1, Ordering::SeqCst);
        let token = generate_session_token(session_id);
        let proxy_origin = format!("http://127.0.0.1:{}", self.port);

        let proxy_url = if is_hls {
            let enc = base64url_encode(target_url.as_bytes());
            format!("{proxy_origin}/s/{token}/hls?u={enc}")
        } else {
            format!("{proxy_origin}/s/{token}/media/{safe_file_ext}")
        };

        if let Ok(mut c) = self.cache.lock() {
            c.clear_all();
        }

        if let Ok(mut slot) = self.active.lock() {
            *slot = Some(ActiveStream {
                session_id,
                token,
                upstream_url: target_url.clone(),
                auth_origin_url,
                content_type: ct.clone(),
                total_size,
                supports_seek,
                preferred_max_height: pref_h,
                headers,
                bytes_downloaded: Arc::new(AtomicU64::new(0)),
                in_flight_reads: Arc::new(AtomicU64::new(0)),
            });
        }

        // Persist strictly the credential-free URL in Recent Projects / UI.
        Ok(ResolvedOnlineMedia {
            original_url: clean_url,
            resolved_url: target_url,
            proxy_url,
            display_name,
            content_type: ct,
            total_size,
            supports_seek,
            is_hls,
        })
    }
}

fn generate_session_token(session_id: u64) -> String {
    let h1 = RandomState::new().build_hasher().finish();
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(session_id);
    hasher.write_u32(std::process::id());
    let h2 = hasher.finish();
    format!("{h1:016x}{h2:016x}")
}

fn safe_proxy_filename(display_name: &str, is_hls: bool) -> String {
    if is_hls {
        return "playlist.m3u8".to_string();
    }
    let ext = display_name
        .rsplit_once('.')
        .map(|x| x.1.to_ascii_lowercase())
        .filter(|e| {
            matches!(
                e.as_str(),
                "mp4" | "mkv" | "webm" | "mov" | "avi" | "ts" | "flv" | "m4v" | "ogv" | "wmv" | "asf"
            )
        })
        .unwrap_or_else(|| "mp4".to_string());
    format!("video.{ext}")
}

fn map_ureq_err(err: ureq::Error) -> OnlineErrorKind {
    match err {
        ureq::Error::Timeout(_) => OnlineErrorKind::Timeout,
        ureq::Error::StatusCode(401) => OnlineErrorKind::AuthChallenge {
            realm: String::new(),
            digest_only: false,
            had_credentials: false,
        },
        ureq::Error::StatusCode(403) => OnlineErrorKind::AuthRequired(403),
        ureq::Error::StatusCode(c @ (404 | 410)) => OnlineErrorKind::NotFound(c),
        ureq::Error::StatusCode(c) => OnlineErrorKind::HttpStatus(c),
        other => OnlineErrorKind::Network(other.to_string()),
    }
}

fn fetch_following_redirects(
    agent: &ureq::Agent,
    start_url: &str,
    auth_origin_url: &str,
    headers: &OnlineStreamHeaders,
    ua: &str,
    range: Option<&str>,
) -> Result<(String, u16, ureq::http::Response<ureq::Body>), OnlineErrorKind> {
    let basic_auth = headers.basic_auth_header();
    let mut cur_url = start_url.to_string();
    for _ in 0..MAX_REDIRECTS {
        let mut req = agent
            .get(&cur_url)
            .header("User-Agent", ua)
            .header("Accept-Encoding", "identity");
        // Security & S3/R2 compatibility: only attach Authorization & Cookie on the exact original origin.
        let is_same_origin = same_origin(&cur_url, auth_origin_url);
        if let Some(ref auth) = basic_auth
            && is_same_origin
        {
            req = req.header("Authorization", auth.as_str());
        }
        if !headers.referer.trim().is_empty() {
            req = req.header("Referer", headers.referer.trim());
        }
        if !headers.cookie.trim().is_empty() && is_same_origin {
            req = req.header("Cookie", headers.cookie.trim());
        }
        if let Some(r) = range {
            req = req.header("Range", r);
        }
        let resp = req.call().map_err(map_ureq_err)?;
        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some(loc) = resp.headers().get("location").and_then(|v| v.to_str().ok())
        {
            cur_url = resolve_relative_url(&cur_url, loc);
            if !is_allowed_proxy_target(&cur_url, auth_origin_url) {
                return Err(OnlineErrorKind::InvalidUrl);
            }
            continue;
        }
        return Ok((cur_url, status, resp));
    }
    Err(OnlineErrorKind::Network("Too many redirects".to_string()))
}

fn send_simple_status(stream: &mut TcpStream, code: u16, reason: &str, msg: &str) {
    let body = msg.as_bytes();
    let hdr = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(hdr.as_bytes());
    let _ = stream.write_all(body);
}

fn handle_client_conn(
    mut stream: TcpStream,
    agent: ureq::Agent,
    active_slot: Arc<Mutex<Option<ActiveStream>>>,
    cache: Arc<Mutex<BlockCache>>,
    in_flight_blocks: SharedInFlightBlocks,
) {
    let mut reader = match stream.try_clone() {
        Ok(c) => BufReader::new(c),
        Err(_) => return,
    };
    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path_and_query = parts.next().unwrap_or("");
    if method != "GET" && method != "HEAD" {
        send_simple_status(&mut stream, 405, "Method Not Allowed", "GET/HEAD only");
        return;
    }

    let mut range_hdr: Option<String> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let t = line.trim_end_matches(['\r', '\n']);
        if t.is_empty() {
            break;
        }
        if let Some((k, v)) = t.split_once(':')
            && k.trim().eq_ignore_ascii_case("range")
        {
            range_hdr = Some(v.trim().to_string());
        }
    }

    let Some(rest) = path_and_query.strip_prefix("/s/") else {
        send_simple_status(&mut stream, 404, "Not Found", "unknown route");
        return;
    };
    let Some((req_token, sub_path)) = rest.split_once('/') else {
        send_simple_status(&mut stream, 404, "Not Found", "invalid route");
        return;
    };

    let (
        session_id,
        expected_token,
        upstream_url,
        auth_origin_url,
        content_type,
        total_size,
        supports_seek,
        pref_h,
        headers,
        bytes_dl,
        in_flight,
    ) = {
        let Ok(g) = active_slot.lock() else {
            return;
        };
        let Some(ref st) = *g else {
            send_simple_status(&mut stream, 404, "Not Found", "no active stream");
            return;
        };
        (
            st.session_id,
            st.token.clone(),
            st.upstream_url.clone(),
            st.auth_origin_url.clone(),
            st.content_type.clone(),
            st.total_size,
            st.supports_seek,
            st.preferred_max_height,
            st.headers.clone(),
            Arc::clone(&st.bytes_downloaded),
            Arc::clone(&st.in_flight_reads),
        )
    };

    if req_token != expected_token {
        send_simple_status(&mut stream, 403, "Forbidden", "invalid session token");
        return;
    }
    let ua = headers.effective_user_agent();
    let proxy_origin = stream
        .local_addr()
        .map(|a| format!("http://127.0.0.1:{}", a.port()))
        .unwrap_or_else(|_| "http://127.0.0.1".to_string());

    // Route 1: HLS playlist proxy & URI rewriter
    if let Some(q) = sub_path.strip_prefix("hls?u=") {
        let target_b64 = q.split('&').next().unwrap_or(q);
        let Some(decoded_bytes) = base64url_decode(target_b64) else {
            send_simple_status(&mut stream, 400, "Bad Request", "invalid hls target");
            return;
        };
        let Ok(hls_url) = String::from_utf8(decoded_bytes) else {
            send_simple_status(&mut stream, 400, "Bad Request", "invalid utf8 target");
            return;
        };
        if !is_allowed_proxy_target(&hls_url, &auth_origin_url) {
            send_simple_status(&mut stream, 403, "Forbidden", "disallowed hls target");
            return;
        }
        serve_hls_playlist(
            &mut stream,
            method == "HEAD",
            &agent,
            &hls_url,
            &auth_origin_url,
            &headers,
            &ua,
            &proxy_origin,
            &expected_token,
            pref_h,
            &bytes_dl,
            &in_flight,
        );
        return;
    }

    // Route 2: HLS segment / init map / encryption key passthrough
    if let Some(q) = sub_path.strip_prefix("seg?u=") {
        let target_b64 = q.split('&').next().unwrap_or(q);
        let Some(decoded_bytes) = base64url_decode(target_b64) else {
            send_simple_status(&mut stream, 400, "Bad Request", "invalid seg target");
            return;
        };
        let Ok(seg_url) = String::from_utf8(decoded_bytes) else {
            send_simple_status(&mut stream, 400, "Bad Request", "invalid utf8 target");
            return;
        };
        if !is_allowed_proxy_target(&seg_url, &auth_origin_url) {
            send_simple_status(&mut stream, 403, "Forbidden", "disallowed seg target");
            return;
        }
        serve_passthrough_stream(
            &mut stream,
            method == "HEAD",
            &agent,
            &seg_url,
            &auth_origin_url,
            &headers,
            &ua,
            range_hdr.as_deref(),
            &bytes_dl,
            &in_flight,
        );
        return;
    }

    // Route 3: Direct video file Range proxy with 32 MB chunk cache & single-flight dedup
    if sub_path.starts_with("media/") {
        serve_direct_cached(
            &mut stream,
            method == "HEAD",
            session_id,
            &active_slot,
            &agent,
            &upstream_url,
            &auth_origin_url,
            &content_type,
            total_size,
            supports_seek,
            &headers,
            &ua,
            range_hdr.as_deref(),
            &cache,
            &in_flight_blocks,
            &bytes_dl,
            &in_flight,
        );
        return;
    }

    send_simple_status(&mut stream, 404, "Not Found", "unknown path");
}

struct InFlightGuard(Arc<AtomicU64>);
impl InFlightGuard {
    fn enter(counter: &Arc<AtomicU64>) -> Self {
        counter.fetch_add(1, Ordering::Relaxed);
        Self(Arc::clone(counter))
    }
}
impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
fn serve_hls_playlist(
    stream: &mut TcpStream,
    head_only: bool,
    agent: &ureq::Agent,
    hls_url: &str,
    auth_origin_url: &str,
    headers: &OnlineStreamHeaders,
    ua: &str,
    proxy_origin: &str,
    token: &str,
    pref_h: u32,
    bytes_dl: &Arc<AtomicU64>,
    in_flight: &Arc<AtomicU64>,
) {
    let _g = InFlightGuard::enter(in_flight);
    let Ok((final_url, status, mut resp)) =
        fetch_following_redirects(agent, hls_url, auth_origin_url, headers, ua, None)
    else {
        send_simple_status(stream, 502, "Bad Gateway", "failed to fetch playlist");
        return;
    };
    if status != 200 {
        send_simple_status(stream, status, "Upstream Error", "playlist rejected");
        return;
    }
    let mut body = String::new();
    let _ = resp
        .body_mut()
        .as_reader()
        .take(MAX_PLAYLIST_BYTES as u64)
        .read_to_string(&mut body);
    bytes_dl.fetch_add(body.len() as u64, Ordering::Relaxed);

    // If this is a Master Playlist:
    // - Preserve separate `#EXT-X-MEDIA` audio/subtitle tracks if present (filtered to best video variant)
    // - Otherwise fetch the chosen media variant directly for the user's PlaybackQuality preset
    let (playlist_text, playlist_base) =
        if let Some(variant_url) = select_hls_variant(&body, &final_url, pref_h) {
            if let Some(filtered_master) =
                filter_hls_master_to_variant(&body, &final_url, &variant_url)
            {
                (filtered_master, final_url)
            } else {
                match fetch_following_redirects(agent, &variant_url, auth_origin_url, headers, ua, None) {
                    Ok((v_final, 200, mut v_resp)) => {
                        let mut v_body = String::new();
                        let _ = v_resp
                            .body_mut()
                            .as_reader()
                            .take(MAX_PLAYLIST_BYTES as u64)
                            .read_to_string(&mut v_body);
                        bytes_dl.fetch_add(v_body.len() as u64, Ordering::Relaxed);
                        (v_body, v_final)
                    }
                    _ => (body, final_url),
                }
            }
        } else {
            (body, final_url)
        };

    let rewritten = rewrite_hls_playlist(&playlist_text, &playlist_base, proxy_origin, token);
    let out = rewritten.as_bytes();
    let hdr = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        out.len()
    );
    if stream.write_all(hdr.as_bytes()).is_ok() && !head_only {
        let _ = stream.write_all(out);
    }
}

#[allow(clippy::too_many_arguments)]
fn serve_passthrough_stream(
    stream: &mut TcpStream,
    head_only: bool,
    agent: &ureq::Agent,
    url: &str,
    auth_origin_url: &str,
    headers: &OnlineStreamHeaders,
    ua: &str,
    range_hdr: Option<&str>,
    bytes_dl: &Arc<AtomicU64>,
    in_flight: &Arc<AtomicU64>,
) {
    let _g = InFlightGuard::enter(in_flight);
    let Ok((_final_url, status, mut resp)) =
        fetch_following_redirects(agent, url, auth_origin_url, headers, ua, range_hdr)
    else {
        send_simple_status(stream, 502, "Bad Gateway", "segment fetch failed");
        return;
    };
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream");
    let cl = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok());
    let cr = resp
        .headers()
        .get("content-range")
        .and_then(|v| v.to_str().ok());
    let reason = if status == 206 { "Partial Content" } else { "OK" };
    let mut hdr = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: {ct}\r\n");
    if let Some(v) = cr {
        hdr.push_str(&format!("Content-Range: {v}\r\n"));
    }
    if let Some(v) = cl {
        hdr.push_str(&format!("Content-Length: {v}\r\n"));
    }
    hdr.push_str("Connection: close\r\n\r\n");
    if stream.write_all(hdr.as_bytes()).is_err() || head_only {
        return;
    }
    let mut reader = resp.body_mut().as_reader();
    let mut buf = vec![0u8; STREAM_CHUNK];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                bytes_dl.fetch_add(n as u64, Ordering::Relaxed);
                if stream.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn serve_direct_cached(
    stream: &mut TcpStream,
    head_only: bool,
    session_id: u64,
    active_slot: &Arc<Mutex<Option<ActiveStream>>>,
    agent: &ureq::Agent,
    upstream_url: &str,
    auth_origin_url: &str,
    content_type: &str,
    total_size: u64,
    supports_seek: bool,
    headers: &OnlineStreamHeaders,
    ua: &str,
    range_hdr: Option<&str>,
    cache: &Arc<Mutex<BlockCache>>,
    in_flight_blocks: &SharedInFlightBlocks,
    bytes_dl: &Arc<AtomicU64>,
    in_flight: &Arc<AtomicU64>,
) {
    let _g = InFlightGuard::enter(in_flight);
    let known_total = (total_size > 0).then_some(total_size);

    if head_only {
        let ar = if supports_seek { "bytes" } else { "none" };
        let mut hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nAccept-Ranges: {ar}\r\n"
        );
        if total_size > 0 {
            hdr.push_str(&format!("Content-Length: {total_size}\r\n"));
        }
        hdr.push_str("Connection: close\r\n\r\n");
        let _ = stream.write_all(hdr.as_bytes());
        return;
    }

    let req_range = range_hdr.and_then(|r| parse_range_header(r, known_total));
    if supports_seek && let Some(total) = known_total {
        let is_partial = req_range.is_some();
        let (start, end_opt) = req_range.unwrap_or((0, None));
        if start >= total {
            let hdr = format!(
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(hdr.as_bytes());
            return;
        }
        let end = end_opt.unwrap_or(total - 1).min(total - 1);
        let resp_len = end - start + 1;
        let hdr = if is_partial {
            format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {resp_len}\r\nConnection: close\r\n\r\n"
            )
        } else {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\nContent-Length: {resp_len}\r\nConnection: close\r\n\r\n"
            )
        };
        if stream.write_all(hdr.as_bytes()).is_err() {
            return;
        }

        // Serve every seekable Range read strictly via bounded 256 KB cached blocks:
        // 1. NEVER sends open-ended multi-GB `Range: bytes=0-<EOF>` requests upstream, eliminating
        //    huge TCP send-window overshoot when FFmpeg probes/seeks/closes.
        // 2. Shares identical blocks across `probe_video`, frame grabs, video stream, and audio
        //    stream in RAM (cutting total bandwidth drastically!).
        let mut cursor = start;
        while cursor <= end {
            let blk_idx = cursor / (BLOCK_SIZE as u64);
            let blk_off = (cursor % (BLOCK_SIZE as u64)) as usize;
            let Some(blk) = fetch_cached_block(
                session_id,
                active_slot,
                blk_idx,
                total,
                agent,
                upstream_url,
                auth_origin_url,
                headers,
                ua,
                cache,
                in_flight_blocks,
                bytes_dl,
            ) else {
                break;
            };
            if blk_off >= blk.len() {
                break;
            }
            let mut off = blk_off;
            let mut left = (end - cursor + 1).min((blk.len() - off) as u64) as usize;
            while left > 0 {
                let piece = STREAM_CHUNK.min(left);
                if stream.write_all(&blk[off..off + piece]).is_err() {
                    return;
                }
                off += piece;
                left -= piece;
                cursor += piece as u64;
            }
        }
        return;
    }

    // Open-ended linear stream (no Range header or server without Range support)
    let start = req_range.map(|(s, _)| s).unwrap_or(0);
    let r_opt = if supports_seek && start > 0 {
        Some(format!("bytes={start}-"))
    } else {
        None
    };
    let Ok((_f, status, mut resp)) =
        fetch_following_redirects(agent, upstream_url, auth_origin_url, headers, ua, r_opt.as_deref())
    else {
        send_simple_status(stream, 502, "Bad Gateway", "upstream failed");
        return;
    };
    let ar = if supports_seek { "bytes" } else { "none" };
    let reason = if status == 206 { "Partial Content" } else { "OK" };
    let mut hdr = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nAccept-Ranges: {ar}\r\n"
    );
    if status == 206
        && let Some(cr) = resp.headers().get("content-range").and_then(|v| v.to_str().ok())
    {
        hdr.push_str(&format!("Content-Range: {cr}\r\n"));
    }
    if total_size > 0 && status == 200 {
        hdr.push_str(&format!("Content-Length: {total_size}\r\n"));
    } else if let Some(cl) = resp.headers().get("content-length").and_then(|v| v.to_str().ok()) {
        hdr.push_str(&format!("Content-Length: {cl}\r\n"));
    }
    hdr.push_str("Connection: close\r\n\r\n");
    if stream.write_all(hdr.as_bytes()).is_err() {
        return;
    }
    let mut reader = resp.body_mut().as_reader();
    let mut buf = vec![0u8; STREAM_CHUNK];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                bytes_dl.fetch_add(n as u64, Ordering::Relaxed);
                if stream.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
}

struct BlockFlightGuard {
    in_flight: SharedInFlightBlocks,
    key: (u64, u64),
}

impl Drop for BlockFlightGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.in_flight;
        if let Ok(mut set) = lock.lock() {
            set.remove(&self.key);
            cvar.notify_all();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fetch_cached_block(
    session_id: u64,
    active_slot: &Arc<Mutex<Option<ActiveStream>>>,
    blk_idx: u64,
    total_size: u64,
    agent: &ureq::Agent,
    upstream_url: &str,
    auth_origin_url: &str,
    headers: &OnlineStreamHeaders,
    ua: &str,
    cache: &Arc<Mutex<BlockCache>>,
    in_flight_blocks: &SharedInFlightBlocks,
    bytes_dl: &Arc<AtomicU64>,
) -> Option<Vec<u8>> {
    let key = (session_id, blk_idx);
    let blk_start = blk_idx * (BLOCK_SIZE as u64);
    if blk_start >= total_size {
        return None;
    }

    // Single-flight deduplication: wait if another stream thread (frame grab, waveform, audio,
    // video) is already fetching this exact 256 KB block instead of hitting the server twice.
    let _guard = {
        let (lock, cvar) = &**in_flight_blocks;
        let mut set = lock.lock().ok()?;
        loop {
            if let Ok(mut c) = cache.lock()
                && let Some(hit) = c.get(key)
            {
                return Some(hit);
            }
            if !set.contains(&key) {
                set.insert(key);
                break BlockFlightGuard {
                    in_flight: Arc::clone(in_flight_blocks),
                    key,
                };
            }
            let (next_set, timed_out) = cvar.wait_timeout(set, Duration::from_secs(20)).ok()?;
            set = next_set;
            if timed_out.timed_out() {
                return None;
            }
        }
    };

    let blk_end = (blk_start + BLOCK_SIZE as u64 - 1).min(total_size - 1);
    let expected = (blk_end - blk_start + 1) as usize;
    let mut data = Vec::with_capacity(expected);
    for attempt in 0..=MAX_STREAM_RETRIES {
        data.clear();
        let mut sub_reqs = 0usize;
        let mut ok_complete = true;
        while data.len() < expected && sub_reqs < 16 {
            sub_reqs += 1;
            let cur_start = blk_start + data.len() as u64;
            let range_str = format!("bytes={cur_start}-{blk_end}");
            let expected_cr_prefix = format!("bytes {cur_start}-");
            let remaining = expected - data.len();
            let (status, mut resp) = match fetch_following_redirects(
                agent,
                upstream_url,
                auth_origin_url,
                headers,
                ua,
                Some(&range_str),
            ) {
                Ok((_, 206, r)) => (206u16, r),
                // Only accept 200 OK when reading from byte 0 — never cache offset 0 into block > 0!
                Ok((_, 200, r)) if cur_start == 0 => (200u16, r),
                Ok((_, 200, _)) => return None,
                _ => {
                    ok_complete = false;
                    break;
                }
            };
            if status == 206
                && let Some(cr) = resp.headers().get("content-range").and_then(|v| v.to_str().ok())
                && !cr.trim_start().starts_with(&expected_cr_prefix)
            {
                return None;
            }
            let mut piece = Vec::with_capacity(remaining);
            if resp
                .body_mut()
                .as_reader()
                .take(remaining as u64)
                .read_to_end(&mut piece)
                .is_err()
                || piece.is_empty()
            {
                ok_complete = false;
                break;
            }
            data.extend_from_slice(&piece);
            if status == 200 {
                if data.len() < expected {
                    ok_complete = false;
                }
                break;
            }
        }
        if ok_complete && data.len() == expected {
            break;
        }
        if attempt < MAX_STREAM_RETRIES {
            std::thread::sleep(Duration::from_millis(200 * (attempt as u64 + 1)));
        }
    }
    if data.is_empty() {
        return None;
    }
    bytes_dl.fetch_add(data.len() as u64, Ordering::Relaxed);
    // Never cache a truncated block (even the final block) to avoid poisoning future reads.
    if data.len() < expected {
        return Some(data);
    }
    let still_active = active_slot
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|st| st.session_id))
        == Some(session_id);
    if still_active {
        let is_header_or_tail =
            blk_start < 4 * 1024 * 1024 || blk_end + 2 * 1024 * 1024 >= total_size;
        if let Ok(mut c) = cache.lock() {
            c.insert(key, data.clone(), is_header_or_tail);
        }
    }
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_common_share_links_and_rejects_bad_schemes() {
        assert!(matches!(
            normalize_online_url("file:///etc/passwd"),
            Err(OnlineErrorKind::InvalidUrl)
        ));
        assert!(matches!(
            normalize_online_url("javascript:alert(1)"),
            Err(OnlineErrorKind::InvalidUrl)
        ));
        assert!(matches!(
            normalize_online_url("https://cdn.example.com/movie/manifest.mpd"),
            Err(OnlineErrorKind::DashUnsupported)
        ));
        assert_eq!(
            normalize_online_url("  \"https://drive.google.com/file/d/1AbCdEfGhIjKlMnOp/view?usp=sharing\"  ").unwrap(),
            "https://drive.usercontent.google.com/download?id=1AbCdEfGhIjKlMnOp&export=download&confirm=t"
        );
        assert_eq!(
            normalize_online_url("https://www.dropbox.com/s/xyz/ep01.mkv?dl=0").unwrap(),
            "https://www.dropbox.com/s/xyz/ep01.mkv?dl=1"
        );
        assert_eq!(
            normalize_online_url("https://pixeldrain.com/u/Ab12Cd34").unwrap(),
            "https://pixeldrain.com/api/file/Ab12Cd34"
        );
        assert_eq!(
            normalize_online_url("https://cdn.example.com/ep.mp4?a=1&amp;b=2").unwrap(),
            "https://cdn.example.com/ep.mp4?a=1&b=2"
        );
    }

    #[test]
    fn extracts_gdrive_virus_scan_confirm_url() {
        let html = r#"<form id="download-form" action="https://drive.usercontent.google.com/download">
            <input type="hidden" name="id" value="1AbCdEfGhIjKlMnOp">
            <input type="hidden" name="export" value="download">
            <input type="hidden" name="confirm" value="t">
            <input type="hidden" name="uuid" value="abcd-1234">
        </form>"#;
        let url = extract_gdrive_confirm_url(html).expect("confirm url");
        assert!(url.contains("id=1AbCdEfGhIjKlMnOp"));
        assert!(url.contains("uuid=abcd-1234"));
    }

    #[test]
    fn base64url_and_relative_url_resolution_work() {
        let sample = "https://cdn.example.com/v1/ep/seg_001.ts?sig=abc+def==";
        let enc = base64url_encode(sample.as_bytes());
        assert!(!enc.contains('=') && !enc.contains('+') && !enc.contains('/'));
        let dec = String::from_utf8(base64url_decode(&enc).unwrap()).unwrap();
        assert_eq!(dec, sample);

        assert_eq!(
            resolve_relative_url(
                "https://cdn.example.com/series/ep1/master.m3u8?tok=1",
                "720p/index.m3u8?tok=2"
            ),
            "https://cdn.example.com/series/ep1/720p/index.m3u8?tok=2"
        );
        assert_eq!(
            resolve_relative_url(
                "https://cdn.example.com/series/ep1/720p/index.m3u8",
                "../key.bin"
            ),
            "https://cdn.example.com/series/ep1/key.bin"
        );
    }

    #[test]
    fn hls_master_selection_and_rewriting_preserve_maps_and_keys() {
        let master = "#EXTM3U\n\
            #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=854x480\n480p.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=2400000,RESOLUTION=1280x720\n720p.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=6000000,RESOLUTION=1920x1080\n1080p.m3u8\n";
        let picked = select_hls_variant(master, "https://x.test/v/master.m3u8", 720).unwrap();
        assert_eq!(picked, "https://x.test/v/720p.m3u8");

        let media = "#EXTM3U\n\
            #EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n\
            #EXT-X-MAP:URI=\"init.mp4\"\n\
            #EXTINF:4.0,\nseg0.m4s\n";
        let rewritten = rewrite_hls_playlist(media, "https://x.test/v/720p.m3u8", "http://127.0.0.1:9999", "TOK");
        assert!(rewritten.contains("http://127.0.0.1:9999/s/TOK/seg?u="));
        assert!(rewritten.contains("#EXT-X-KEY:METHOD=AES-128,URI=\"http://127.0.0.1:9999/s/TOK/seg?u="));
        assert!(rewritten.contains("#EXT-X-MAP:URI=\"http://127.0.0.1:9999/s/TOK/seg?u="));

        let master_with_audio = "#EXTM3U\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"Original\",URI=\"audio_en.m3u8\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=854x480,AUDIO=\"aud\"\n480p.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=2400000,RESOLUTION=1280x720,AUDIO=\"aud\"\n720p.m3u8\n";
        let kept = filter_hls_master_to_variant(
            master_with_audio,
            "https://x.test/v/master.m3u8",
            "https://x.test/v/720p.m3u8",
        )
        .expect("filtered master");
        assert!(kept.contains("audio_en.m3u8"));
        assert!(kept.contains("720p.m3u8"));
        assert!(!kept.contains("480p.m3u8"));
    }

    #[test]
    fn parse_range_handles_standard_open_and_suffix_ranges() {
        assert_eq!(parse_range_header("bytes=0-99", Some(1000)), Some((0, Some(99))));
        assert_eq!(parse_range_header("bytes=500-", Some(1000)), Some((500, None)));
        assert_eq!(parse_range_header("bytes=-200", Some(1000)), Some((800, Some(999))));
        assert_eq!(parse_range_header("bytes=200-100", Some(1000)), None);
    }

    static TEST_PROXY_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn end_to_end_local_range_proxy_and_html_rejection() {
        let _proxy_guard = TEST_PROXY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Tiny mock upstream server serving 16KB synthetic binary bytes with HTTP Range + 1 HTML route
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let payload: Vec<u8> = (0u32..16_384).map(|i| (i % 251) as u8).collect();
        let payload_bg = payload.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming().take(12) {
                let Ok(mut sock) = conn else { break };
                let mut reader = BufReader::new(sock.try_clone().unwrap());
                let mut req = String::new();
                if reader.read_line(&mut req).unwrap_or(0) == 0 {
                    continue;
                }
                let path = req.split_whitespace().nth(1).unwrap_or("");
                let mut range_h = None;
                loop {
                    let mut l = String::new();
                    if reader.read_line(&mut l).unwrap_or(0) == 0 {
                        break;
                    }
                    let t = l.trim();
                    if t.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = t.split_once(':')
                        && k.trim().eq_ignore_ascii_case("range")
                    {
                        range_h = Some(v.trim().to_string());
                    }
                }
                if path == "/page" {
                    let body = b"<html><body>Watch page</body></html>";
                    let h = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(h.as_bytes());
                    let _ = sock.write_all(body);
                } else if let Some((s, e_opt)) =
                    range_h.as_deref().and_then(|r| parse_range_header(r, Some(payload_bg.len() as u64)))
                {
                    let e = e_opt.unwrap_or(payload_bg.len() as u64 - 1);
                    let slice = &payload_bg[s as usize..=e as usize];
                    let h = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {s}-{e}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload_bg.len(),
                        slice.len()
                    );
                    let _ = sock.write_all(h.as_bytes());
                    let _ = sock.write_all(slice);
                }
            }
        });

        let proxy = OnlineStreamProxy::global().expect("proxy");
        // HTML webpage must be rejected clearly
        let err = proxy
            .open_url(
                &format!("http://127.0.0.1:{port}/page"),
                OnlineStreamHeaders::default(),
                PlaybackQuality::Balanced,
            )
            .unwrap_err();
        assert_eq!(err, OnlineErrorKind::HtmlWebpage);

        // Video URL succeeds with Range seek support and delivers exact byte slice via loopback proxy
        let resolved = proxy
            .open_url(
                &format!("http://127.0.0.1:{port}/movie.mp4"),
                OnlineStreamHeaders::default(),
                PlaybackQuality::Balanced,
            )
            .expect("resolved video");
        assert!(resolved.supports_seek);
        assert_eq!(resolved.total_size, payload.len() as u64);
        assert_eq!(resolved.display_name, "movie.mp4");

        let mut resp = proxy
            .agent
            .get(&resolved.proxy_url)
            .header("Range", "bytes=100-199")
            .call()
            .expect("range get");
        assert_eq!(resp.status().as_u16(), 206);
        let mut got = Vec::new();
        resp.body_mut().as_reader().read_to_end(&mut got).unwrap();
        assert_eq!(got, payload[100..200]);
    }

    #[test]
    fn strips_bidi_marks_extracts_credentials_and_checks_origin() {
        let dirty = "\u{200e}\u{200f}https://alice:p%40ss@cdn.example.com:8443/ep1.mkv?a=1\u{200b}\u{feff}";
        let norm = normalize_online_url(dirty).unwrap();
        assert_eq!(norm, "https://alice:p%40ss@cdn.example.com:8443/ep1.mkv?a=1");
        let (clean, creds) = extract_url_credentials(&norm);
        assert_eq!(clean, "https://cdn.example.com:8443/ep1.mkv?a=1");
        assert_eq!(creds, Some(("alice".to_string(), "p@ss".to_string())));

        assert_eq!(base64_std_encode(b"Aladdin:open sesame"), "QWxhZGRpbjpvcGVuIHNlc2FtZQ==");
        assert!(same_origin("https://cdn.example.com/a", "https://cdn.example.com:443/b"));
        assert!(!same_origin("https://cdn.example.com/a", "https://s3.amazonaws.com/b"));
        assert!(!same_origin("http://cdn.example.com/a", "https://cdn.example.com/a"));

        let (realm, digest) = parse_www_authenticate("Basic realm=\"Private Series\"");
        assert_eq!(realm, "Private Series");
        assert!(!digest);
        let (_, digest2) = parse_www_authenticate("Digest realm=\"API\"");
        assert!(digest2);
    }

    #[test]
    fn basic_auth_401_challenge_and_unknown_total_size_handled_cleanly() {
        let _proxy_guard = TEST_PROXY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let payload: Vec<u8> = (0u32..4_096).map(|i| (i % 199) as u8).collect();
        let payload_bg = payload.clone();
        let expected_auth = format!("Basic {}", base64_std_encode(b"sara:secret123"));
        std::thread::spawn(move || {
            for conn in listener.incoming().take(10) {
                let Ok(mut sock) = conn else { break };
                let mut reader = BufReader::new(sock.try_clone().unwrap());
                let mut req = String::new();
                if reader.read_line(&mut req).unwrap_or(0) == 0 {
                    continue;
                }
                let path = req.split_whitespace().nth(1).unwrap_or("");
                let mut auth_h = String::new();
                let mut range_h = None;
                loop {
                    let mut l = String::new();
                    if reader.read_line(&mut l).unwrap_or(0) == 0 {
                        break;
                    }
                    let t = l.trim();
                    if t.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = t.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("authorization") {
                            auth_h = v.trim().to_string();
                        } else if k.trim().eq_ignore_ascii_case("range") {
                            range_h = Some(v.trim().to_string());
                        }
                    }
                }
                if path == "/private.mp4" && auth_h != expected_auth {
                    let h = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"SeriesVault\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = sock.write_all(h.as_bytes());
                } else if path == "/wildcard.mp4" {
                    let slice = &payload_bg[..16];
                    let h = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Range: bytes 0-15/*\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = sock.write_all(h.as_bytes());
                    let _ = sock.write_all(slice);
                } else if let Some((s, e_opt)) =
                    range_h.as_deref().and_then(|r| parse_range_header(r, Some(payload_bg.len() as u64)))
                {
                    let e = e_opt.unwrap_or(payload_bg.len() as u64 - 1);
                    let slice = &payload_bg[s as usize..=e as usize];
                    let h = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {s}-{e}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload_bg.len(),
                        slice.len()
                    );
                    let _ = sock.write_all(h.as_bytes());
                    let _ = sock.write_all(slice);
                }
            }
        });

        let proxy = OnlineStreamProxy::global().expect("proxy");
        // 1. No credentials -> clean 401 AuthChallenge with realm
        let err = proxy
            .open_url(
                &format!("http://127.0.0.1:{port}/private.mp4"),
                OnlineStreamHeaders::default(),
                PlaybackQuality::Balanced,
            )
            .unwrap_err();
        assert_eq!(
            err,
            OnlineErrorKind::AuthChallenge {
                realm: "SeriesVault".to_string(),
                digest_only: false,
                had_credentials: false,
            }
        );

        // 2. Wrong password -> AuthChallenge with had_credentials = true
        let err_bad = proxy
            .open_url(
                &format!("http://127.0.0.1:{port}/private.mp4"),
                OnlineStreamHeaders {
                    username: "sara".into(),
                    password: "wrong".into(),
                    ..Default::default()
                },
                PlaybackQuality::Balanced,
            )
            .unwrap_err();
        assert_eq!(
            err_bad,
            OnlineErrorKind::AuthChallenge {
                realm: "SeriesVault".to_string(),
                digest_only: false,
                had_credentials: true,
            }
        );

        // 3. Valid credentials -> connects & serves exact slice; password not left in original_url
        let ok = proxy
            .open_url(
                &format!("http://sara:secret123@127.0.0.1:{port}/private.mp4"),
                OnlineStreamHeaders::default(),
                PlaybackQuality::Balanced,
            )
            .expect("authenticated open");
        assert!(!ok.original_url.contains("secret123"));
        let mut resp = proxy
            .agent
            .get(&ok.proxy_url)
            .header("Range", "bytes=32-95")
            .call()
            .expect("auth range get");
        assert_eq!(resp.status().as_u16(), 206);
        let mut got = Vec::new();
        resp.body_mut().as_reader().read_to_end(&mut got).unwrap();
        assert_eq!(got, payload[32..96]);

        // 4. `Content-Range: bytes 0-15/*` must NOT truncate total_size to 16 bytes
        let wild = proxy
            .open_url(
                &format!("http://127.0.0.1:{port}/wildcard.mp4"),
                OnlineStreamHeaders::default(),
                PlaybackQuality::Balanced,
            )
            .expect("wildcard open");
        assert_eq!(wild.total_size, 0);
        assert!(!wild.supports_seek);
    }
}
