<div align="center">
  <img src="assets/icon.png" alt="Subs Editor Icon" width="116" height="116" />
  <h1>🎬 Subs Editor</h1>
  <p>
    <strong>A 100% Pure Rust Cross-Platform Subtitle Studio for Android &amp; Desktop</strong><br />
    Zero Kotlin · Zero Java · Zero Gradle · Powered by Rust <code>1.100.1</code>, Slint <code>1.19</code> &amp; Bundled FFmpeg <code>9.1</code>
  </p>
  <p>
    <strong>🌐 English</strong> &nbsp;·&nbsp; <a href="README.fa.md">فارسی (Persian)</a> &nbsp;·&nbsp; <a href="https://github.com/ImNickFery/subs-editor-app/releases/latest">⬇️ Latest Release (v0.2.7)</a>
  </p>
  <p>
    <a href="https://github.com/ImNickFery/subs-editor-app/releases/latest"><img src="https://img.shields.io/badge/Version-v0.2.7-10b981?style=flat&labelColor=1e293b" alt="Version v0.2.7" /></a>
    <img src="https://img.shields.io/badge/Rust-1.100.1-f97316?style=flat&labelColor=1e293b&logo=rust&logoColor=white" alt="Rust 1.100.1" />
    <img src="https://img.shields.io/badge/UI-Slint%201.19-3b82f6?style=flat&labelColor=1e293b" alt="Slint 1.19" />
    <img src="https://img.shields.io/badge/FFmpeg-9.1-22c55e?style=flat&labelColor=1e293b&logo=ffmpeg&logoColor=white" alt="FFmpeg 9.1" />
    <img src="https://img.shields.io/badge/Signing-Hybrid%20PQC-8b5cf6?style=flat&labelColor=1e293b" alt="Hybrid PQC Signing" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPLv3-06b6d4?style=flat&labelColor=1e293b" alt="GPL-3.0-or-later" /></a>
  </p>
</div>

---

## ✨ What is Subs Editor?

**Subs Editor** is a fast, distraction-free, Android-first subtitle translation and timing workstation inspired by **Subtitle Edit** — engineered from scratch in **100% Pure Rust**.

From video & audio playback, Subtitle Edit–style emerald waveforms, and Unicode/Regex search & replace to Persian/Arabic BiDi typography, MKV track extraction, and Android `PackageInstaller` auto-updates, every single layer runs natively with **zero Kotlin, zero Java, and zero Gradle**.

---

## 🚀 Key Features

| Area | Highlights |
|---|---|
| 🏠 **Modern Welcome Hub** | Twin rounded hero cards (**Open Subtitle** &amp; **New Subtitle**), a dedicated **Video Tools** strip card right below, live **Recent Files**, floating pill navigation (`Settings · Home · Quick Guide`), and instant EN/FA switching. |
| 🎞️ **FFmpeg Video Tools (Remux · Multi-Softsub · Combined)** | Built-in single-pass lossless studio: **Remux** containers (`MKV ↔ MP4 ↔ MOV ↔ TS`, `-c copy`, `+faststart`), **Attach Multiple Softsubs** simultaneously (disk files or live project subtitle, auto language detection &amp; Windows-1256 → UTF-8 conversion, per-track ISO 639-2 language, custom title &amp; `★ Default` flag), or run **Combined** (container swap + multi-softsub in one fast pass) with live progress &amp; safe cancel. |
| 🌍 **Simultaneous Bilingual Workflow** | View **Original (English)** and **Translation (Persian)** lines together in both **Browse** and **Translate** tabs. Picking any MKV embedded track or file as **Ref** auto-seeds aligned translation lines with exact timestamps. |
| ✍️ **Focused Translation Studio** | Live `100×56` mini-video preview card, full multi-line Reference card with 1-tap **Copy**, elevated editor card with vertical **Prev/Next (`^ / v`)** stepper, live Netflix **CPS / CPL VU meter**, surrounding dialogue context cards, and formatting tools (`ZWNJ`, `- `, `I`, `B`, `♪`, `Balance`, `Split`, `Auto/RTL/LTR`). |
| 📈 **Subtitle Edit–Style Waveform** | Auto-gained emerald Peak + RMS envelope, crisp `MM:SS` top time ruler, translucent overlaid cue blocks, **direct drag resizing** of active cue Start/End edges, bottom Speech **VAD** strip, horizontal &amp; vertical scrollbars, and inline **`- 1.0x +`** zoom (`0.5x–8.0x`) in both **Browse** and **Timing**. |
| ▶️ **Continuous Video + Audio Playback** | Pure Rust FFmpeg `9.1` RGBA video streaming paired with native Android `AudioTrack` PCM output via JNI — with `↺ 2s` rewind, `▶ / ⏸` play/pause, **`Play Cue`** (auto-stop at cue end), speed control (`0.75x–1.5x`), and automatic live cue tracking. |
| ⏱️ **Precision Timing, Shift &amp; FPS Sync** | Direct millisecond `Start` / `End` nudges (`±100ms`, `±500ms`) + Playhead `In / Out` snap in **Timing**, plus a full **Sync &amp; Shift** sheet (`All / From Active / Active Only`, custom `ms`, exact rational FPS conversion `23.976 ↔ 24 ↔ 25 ↔ 29.97`, `Fix Overlaps`, `Merge Next`, `Delete Cue` — all Undoable). |
| 🔍 **Search, Replace &amp; Unicode Regex** | Full linear-time Unicode **Regex** (`$1, $2` capture groups), `Case`, `Whole Word`, and `</> Safe` (tag-ignoring) modes, live **Before → After Diff Preview**, 1-tap jump to hit, atomic Undoable **Replace All**, and 4 built-in translator presets (**Clean SDH**, **Strip Tags**, **Persian ZWNJ `می ← می‌`**, **Extra Spaces**). |
| 🔤 **Independent BiDi &amp; Per-Language Fonts** | Run the UI in English (LTR) while translating Persian/Arabic (RTL) — or vice versa. Ships with 6 bundled Persian fonts (**Vazirmatn** default, **IRANSansX**, **Yekan Bakh**, **SF Arabic**, **Ravi**, **Far.Khodkar**) and separate font pickers for UI &amp; Subtitles. |
| 📦 **Bundled FFmpeg 9.1 &amp; MKV Extractor** | Ultra-lightweight static FFmpeg `9.1` (`~4.6 MB`) bundled inside the APK — probe any `MKV`/`MP4`, extract any embedded subtitle track as **Main** or **Ref** in 1 tap, and export anywhere (`SRT`, `ASS`, `VTT`, `UTF-8`, `UTF-8 BOM`, `Windows-1256`, `Clean / RLM / RLE+PDF`). |
| 🔄 **In-App Auto-Updater &amp; PQC Signing** | Non-blocking startup update check via GitHub Releases / `update.json` with native Android `PackageInstaller` install. Signed with **Android v3.2 Hybrid Post-Quantum (`K0 RSA-4096` + `Classical RSA-4096` + `FIPS 204 ML-DSA`)** for seamless in-place upgrades. |

---

## 📱 Download & Install (Android)

Grab the latest signed APK from [**GitHub Releases**](https://github.com/ImNickFery/subs-editor-app/releases/latest):

- **`subs-editor-aarch64-linux-android.apk`** — Modern Android phones &amp; tablets (`arm64-v8a`)
- **`subs-editor-x86_64-linux-android.apk`** — Android emulators (MuMuPlayer, WSA, x86_64 tablets)

> 💡 **Tip:** Future releases can be downloaded and installed **directly inside the app** from the Home update banner or `Settings → Updates`.

---

## 🧭 Translator Quick Flow

1. **📂 Open or Create:** Tap **Open Subtitle** to load an `SRT`/`ASS`/`VTT` file or pick an `MKV`/`MP4` video and select an embedded track as **Main** (edit directly) or **Ref** (bilingual translation template) — or tap **New Subtitle** to start from scratch.
2. **🎧 Translate &amp; Time:** Use **Browse** for high-level navigation with video + inline waveform + bilingual cue list, **Translate** for line-by-line bilingual editing with mini-video &amp; `^ / v` stepper, and **Timing** for millisecond Start/End precision &amp; edge dragging.
3. **🔍 Polish &amp; Sync:** Tap the top-bar **🔍 Search** icon for Regex/SDH cleanup with live Diff previews, or the **⏱️ Sync** icon to shift timestamps, convert FPS, and fix overlaps.
4. **📤 Export Anywhere:** Tap **Export**, pick format (`SRT` / `ASS` / `VTT`), encoding (`UTF-8` / `Windows-1256`), RTL player markers, and save to any folder on your device.

---

## 🏗️ Workspace Architecture

```text
subs-editor-app/
├── crates/
│   ├── sub_media/          # #![forbid(unsafe_code)] · SWFM 5-level Peak+RMS mipmap, VAD, shot cuts
│   ├── sub_app_core/       # #![forbid(unsafe_code)] · 2D WindowSizeClass, QC/CPS telemetry,
│   │                       #   Regex & Diff search engine, scoped Shift/FPS, BiDi & fonts, updater
│   └── sub_app_ui/         # Shared Android (cdylib) + Desktop Slint 1.19 host
│                           #   media_engine (FFmpeg 9.1), playback_engine (Video + JNI AudioTrack),
│                           #   video_tools (Remux / Multi-Softsub / Combined), file_io, updater_client
├── ui/
│   ├── main.slint          # Root Window with Android 15 safe-area-insets & font imports
│   ├── tokens.slint        # Monochrome Graphite Dark tokens & shared models
│   ├── fonts/              # Bundled Persian TTFs (Vazirmatn, IRANSansX, Yekan Bakh, SF Arabic, Ravi, Far.Khodkar)
│   ├── components/         # Pure vector Path icons, CPS VU meter, Subtitle Edit WaveformTimeline
│   └── screens/            # ProjectHub, Editor, ImportSheet, ExportSheet, FileBrowserSheet,
│                           #   SyncSheet, SearchSheet, SettingsSheet
├── vendor/subs-editor-core/# Vendored subcore & subbitmap (30+ formats, UTF-8/16/Win-1256, QC)
└── .github/workflows/
    └── release.yml         # Staged CI: Verify + Fetch FFmpeg 9.1 -> Android Matrix -> Release
```

---

## 🛠️ Building from Source

### Prerequisites
- **Rust `1.100.1`** (`edition = "2024"`)
- **Desktop (Linux):** `pkg-config`, `cmake`, `libfontconfig1-dev`, `libfreetype6-dev`, `libxkbcommon-dev`, `libwayland-dev`, `libgl1-mesa-dev`
- **Desktop (Windows):** MSVC C++ Build Tools
- **Android:** Android SDK (`platform-tools`, `platforms;android-35`, `build-tools;37.0.0`), Android NDK (r30+), JDK 17 + JDK 25, and `cargo-apk2`

```bash
# Run strict Clippy & all unit tests
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo test --manifest-path vendor/subs-editor-core/Cargo.toml --workspace --all-targets

# Run on Desktop
cargo run --release -p sub_app_ui --bin subs-editor

# Build Android APK (arm64-v8a)
rustup target add aarch64-linux-android
cargo install cargo-apk2 --locked
cd crates/sub_app_ui && cargo apk2 build --release --lib --target aarch64-linux-android
```

---

## 🔐 CI/CD & Android v3.2 Hybrid Post-Quantum Signing

The unified pipeline ([`.github/workflows/release.yml`](.github/workflows/release.yml)) runs in three stages:
1. **Stage 1:** Strict `clippy -D warnings` + workspace &amp; core unit tests, in parallel with fetching &amp; caching FFmpeg `9.1` once.
2. **Stage 2:** Parallel Android matrix (`aarch64-linux-android` &amp; `x86_64-linux-android` — desktop targets available on-demand via `workflow_dispatch`).
3. **Stage 3:** Publishes signed APKs + `update.json` to GitHub Releases.

| GitHub Secret | Role |
|---|---|
| `ANDROID_K0_KEYSTORE_BASE64` / `ANDROID_K0_STORE_PASSWORD` | Legacy root signer (`V3.0`, RSA-4096) for backward compatibility &amp; lineage root |
| `ANDROID_CLASSICAL_KEYSTORE_BASE64` / `ANDROID_CLASSICAL_STORE_PASSWORD` | Hybrid Classical signer (`V3.2`, RSA-4096) |
| `ANDROID_CLASSICAL_LINEAGE_BASE64` | `SigningCertificateLineage` (`K0 → Classical`) |
| `ANDROID_PQC_KEYSTORE_BASE64` / `ANDROID_PQC_STORE_PASSWORD` | Hybrid Post-Quantum signer (`V3.2`, FIPS 204 `ML-DSA`) |
| `ANDROID_PQC_LINEAGE_BASE64` | `SigningCertificateLineage` (`K0 → PQC`) |

---

## 📄 License

Released under the **GNU General Public License v3.0 or later ([`GPL-3.0-or-later`](LICENSE))**.
