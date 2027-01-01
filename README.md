<div align="center">
  <img src="assets/icon.png" alt="Subs Editor Icon" width="116" height="116" />
  <h1>🎬 Subs Editor</h1>
  <p>
    <strong>A 100% Pure Rust Cross-Platform Subtitle Studio for Android &amp; Desktop</strong><br />
    Powered by Rust <code>1.101.0</code> (Edition 2024) · Slint <code>1.19.1</code> · FFmpeg <code>9.1</code> · <code>SE-Core v0.1.3</code>
  </p>
  <p>
    <strong>🌐 English</strong> &nbsp;·&nbsp; <a href="README.fa.md">فارسی (Persian)</a> &nbsp;·&nbsp; <a href="https://github.com/ImNickFery/SubsEditor/releases/latest">⬇️ Latest Release (V0.2.3)</a>
  </p>
  <p>
    <a href="https://github.com/ImNickFery/SubsEditor/releases/latest"><img src="https://img.shields.io/badge/Release-V0.2.3-10b981?style=flat&labelColor=1e293b" alt="Release V0.2.3" /></a>
    <img src="https://img.shields.io/badge/Rust-1.101.0-f97316?style=flat&labelColor=1e293b&logo=rust&logoColor=white" alt="Rust 1.101.0" />
    <img src="https://img.shields.io/badge/UI-Slint%201.19.1-3b82f6?style=flat&labelColor=1e293b" alt="Slint 1.19.1" />
    <img src="https://img.shields.io/badge/FFmpeg-9.1-22c55e?style=flat&labelColor=1e293b&logo=ffmpeg&logoColor=white" alt="FFmpeg 9.1" />
    <img src="https://img.shields.io/badge/Android-All%20ABIs%20%2B%20Universal-3ddc84?style=flat&labelColor=1e293b&logo=android&logoColor=white" alt="Android All ABIs + Universal" />
    <img src="https://img.shields.io/badge/Signing-Hybrid%20PQC-8b5cf6?style=flat&labelColor=1e293b" alt="Hybrid PQC Signing" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPLv3-06b6d4?style=flat&labelColor=1e293b" alt="GPL-3.0-or-later" /></a>
  </p>
</div>

---

## ✨ What is Subs Editor?

**Subs Editor** is a fast, distraction-free, Android-first subtitle translation, styling, and timing workstation inspired by **Subtitle Edit** — engineered from scratch in **100% Pure Rust**.

From continuous video & audio playback, HiDPI Subtitle Edit–style emerald waveforms, rich HTML/ASS subtitle styling, and Unicode/Regex search & replace to Persian/Arabic BiDi typography, lossless FFmpeg remux/softsub muxing, and Android 15 native `PackageInstaller` auto-updates, every single layer is engineered natively with **Rust `1.101.0`**, **Slint `1.19.1`**, and **FFmpeg `9.1`**.

---

## 💻📱 Download & Install (Windows & Android)

Grab the latest release from [**GitHub Releases**](https://github.com/ImNickFery/SubsEditor/releases):

| Release File | Platform / Architecture | Best For |
|---|---|---|
| **`SubsEditor-V0.2.3-windows-x86_64-setup.exe`** | Windows 10 / 11 (64-bit Installer) | **Single `.exe` installer** bundling `SubsEditor.exe` + `ffmpeg.exe`, shortcuts, Windows *"Open with"* file associations &amp; full Subtitle Edit toolset |
| **`SubsEditor-V0.2.3-android-universal.apk`** | Android — All 4 ABIs (`arm64-v8a` + `armeabi-v7a` + `x86_64` + `x86`) | **Not sure which CPU you have?** Works on every Android device |
| **`SubsEditor-V0.2.3-android-arm64-v8a.apk`** | Android — 64-bit ARM (`arm64-v8a`) | Modern Android phones &amp; tablets *(smallest &amp; fastest)* |
| **`SubsEditor-V0.2.3-android-armeabi-v7a.apk`** | Android — 32-bit ARM (`armeabi-v7a`) | Older 32-bit Android phones |
| **`SubsEditor-V0.2.3-android-x86_64.apk`** | Android — 64-bit x86 (`x86_64`) | Android emulators (MuMuPlayer, WSA) &amp; x86_64 Chromebooks |
| **`SubsEditor-V0.2.3-android-x86.apk`** | Android — 32-bit x86 (`x86`) | 32-bit Android emulators &amp; Intel tablets |

> 💡 **Tip:** Future Android updates (`V0.2.3`, `V0.3.0`, …) are detected automatically and installed **directly inside the app** from the Home update banner or `Settings → Updates` (with cached APK reuse and native Android 10–15 system installer dialog).

---

## 🚀 Key Features

| Area | Highlights |
|---|---|
| 💻 **Windows &amp; Desktop Pro Studio** | Synchronized native **WASAPI / CoreAudio / ALSA** audio playback (`cpal 0.18`) locked to video &amp; waveform with Volume/Mute &amp; pitch-preserving `atempo` (`0.5×–5×`), native OS file/folder pickers (`rfd 0.18`), Desktop Command Ribbon, sticky cue table with inline `All / Empty / QC` filter &amp; double-click seek/play, **Fix Common Errors** (20 rules + Dry-Run preview), **Persian ZWNJ &amp; Orthography Studio**, **Multi-File Batch Convert**, **Two-Point / Visual Sync**, **ASSA Resolution Resampler**, **Statistics Dashboard**, 8 export codecs (`SRT/ASS/VTT/TTML/EBU-STL/SBV/JSON/TXT`), and full Subtitle Edit keyboard shortcuts (`Ctrl+S/O/F/H/G/Z/Y/M/B/Space`, `Ctrl+Shift+F/T/B`, `Alt+↑/↓`, `F9–F12`). |
| 🎨 **Dual Isolated UIs &amp; Deep Customization** | Instant lossless switching in `Settings → Look` between **Classic Studio** *(default, compact graphite)* and the 100% isolated **Modern Floating Studio** (floating capsule dock with specular rims, adaptive bottom sheets &amp; 3-step tracks). Both UIs support **4 Surface Themes** (**Dark / Dim Charcoal / AMOLED Pure Black / Soft Light**), **6 WCAG-calibrated Studio Accents** (**Emerald / Indigo / Cyan / Amber / Rose / Graphite**), **Corner Roundness** (`Sharp / Default / Soft`), **UI Scale** (`1.0× / 1.12× / 1.24×`), **Subtitle List Density** (`Compact / Balanced / Cozy`), **Video &amp; Waveform Height**, **4 Audio Waveform Palettes**, **Live Video Subtitle Overlay Size &amp; Backdrop Box**, and 4 layout swaps. |
| 🎨 **Rich HTML &amp; ASS Styling Studio** | Tag-shielded translation editor (clean Persian text with lossless preservation of `<font color>`, `<i>`, `<b>`, `<u>`, `{\an1..9}`, `\pos`, and `\fad`/`\blur`/`\clip` ASS FX), live 9-grid video overlay supporting simultaneous top/bottom cues, `Auto-Inherit Ref Style`, **ASS `[V4+ Styles]` Studio** with live 16:9 cinema-monitor previews, Smart Bulk Styling recipes (`Lyrics ♪`, `Signs [...]`, `Repair Broken Tags`, `Sync from Ref`), and cross-format export (`SRT ↔ ASS ↔ VTT` + TV-safe `Strip Styles`). |
| 📈 **HiDPI Centered-Playhead Waveform** | Dynamic 1:1 square-pixel HiDPI rendering (zero vertical stretching on tall 20:9 phones), **fixed center coral playhead (`00:45.621`) with smooth 1:1 touch waveform panning**, auto-gained emerald Peak + RMS audio envelope, **full-height normal cue blocks with local 2-lane splitting only for actual overlapping cues**, whole-cue body dragging (`MoveCue`) &amp; edge resizing with magnetic snapping, bottom Speech **VAD** strip, and inline **`- 1.0x +`** zoom (`0.5x–8.0x`). |
| 🎞️ **FFmpeg Video Tools (Remux · Multi-Softsub · Combined)** | Built-in single-pass lossless studio: **Remux** containers (`MKV ↔ MP4 ↔ MOV ↔ TS`, `-c copy`, `+faststart`), **Attach Multiple Softsubs** simultaneously (disk files or live project subtitle, auto language detection &amp; Windows-1256 → UTF-8 conversion, ISO 639-2 language, custom title &amp; `★ Default` flag), or run **Combined** (container swap + multi-softsub in one fast pass). |
| 🌍 **Simultaneous Bilingual Workflow** | View **Original (English)** and **Translation (Persian)** lines together in both **Browse** and **Translate** tabs. Picking any MKV embedded track or file as **Ref** auto-seeds aligned translation lines with exact timestamps. |
| ✍️ **Focused Translation Studio** | Live `100×56` mini-video preview card, full multi-line Reference card with 1-tap **Copy** &amp; **Inherit Style ✓**, **true multi-line Enter (`↵`) scrollable editor** with vertical **Prev/Next (`^ / v`)** stepper, 1-tap **Go to Line / Timecode (`#` / `Ctrl+G`)** with numeric keypad &amp; floating scrollbar `#line` indicator for 2,000+ line files, live Netflix **CPS / CPL VU meter**, surrounding dialogue context cards, and formatting bar (`ZWNJ`, `- `, `I`, `B`, `U`, `♪`, `Balance`, `Split`, `Auto/RTL/LTR`, `</>` Raw Markup). |
| ▶️ **Local &amp; Online Video + Audio Playback** | Hybrid Android `AMediaCodec` + FFmpeg `9.1` playback with `AudioTrack` PCM sync — plus **zero-download Online Video Streaming** via a pure Rust + `rustls` Range/HLS loopback proxy (`MP4`, `MKV`, `WebM`, `HLS .m3u8`, Google Drive, Dropbox, OneDrive, Pixeldrain, custom `Referer`/`Cookie`/`User-Agent`, and 32 MB chunk cache, and automatic ±20s sliding-window waveform + Speech VAD). |
| ⏱️ **Precision Timing, Shift &amp; FPS Sync** | Active Cue Strip right above the waveform in **Timing**, direct millisecond `Start` / `End` nudges (`±100ms`, `±500ms`) + Playhead `In / Out` snap, plus a full **Sync &amp; Shift** sheet (`All / From Active / Active Only`, custom `ms`, exact rational FPS conversion `23.976 ↔ 24 ↔ 25 ↔ 29.97`, `Fix Overlaps`, `Merge Next`, `Delete Cue` — all Undoable). |
| 🔍 **Search, Replace &amp; Unicode Regex** | Linear-time Unicode **Regex** (`$1, $2` capture groups), `Case`, `Whole Word`, and `</> Safe` (tag-ignoring) modes, live **Before → After Diff Preview**, 1-tap jump to hit, atomic Undoable **Replace All**, and 4 built-in presets (**Clean SDH**, **Strip Tags**, **Persian ZWNJ `می ← می‌`**, **Extra Spaces**). |
| 🔤 **Independent BiDi, Player Punctuation Preview &amp; Per-Language Fonts** | Run the UI in English (LTR) while translating Persian/Arabic (RTL) — or vice versa. Toggle **Media-Player RTL Punctuation Preview** anytime to simulate exact LTR-player placement of `-`, `؟`, and `.` live on video &amp; editor previews without altering saved text. Ships with 6 bundled Persian fonts (**Vazirmatn** default, **IRANSansX**, **Yekan Bakh**, **SF Arabic**, **Ravi**, **Far.Khodkar**). |
| 💾 **In-Place Save, Multi-Format Export &amp; Bulk Line Deletion** | 1-tap **Save Changes** directly onto your opened file (preserving exact format &amp; encoding, `Ctrl+S` on desktop) alongside **Export as New File** (`SRT`, `ASS`, `VTT`, copyable `TXT`). Remove lines in bulk from the drawer via **line-by-line checkboxes** or **From–To ranges** (`#100–#150`) with first/last verification and single-step **Undo**. |
| 🔄 **Pure Rust In-App Auto-Updater &amp; PQC Signing** | Non-blocking startup update check via `ureq 3.6` + `rustls`/`ring` over GitHub Releases / `update.json`, verified APK cache, and native Android 10–15 `PackageInstaller` dialog launch via `jni 0.22` in 100% Pure Rust. Signed with **Android v3.2 Hybrid Post-Quantum (`K0 RSA-4096` + `Classical RSA-4096` + `FIPS 204 ML-DSA`)**. |

---

## 🏗️ Workspace Architecture

```text
SubsEditor/
├── crates/
│   ├── sub_media/          # #![forbid(unsafe_code)] · SWFM 5-level Peak+RMS mipmap, VAD, shot cuts
│   ├── sub_app_core/       # #![forbid(unsafe_code)] · 2D WindowSizeClass, QC/CPS telemetry,
│   │                       #   HTML/ASS styling & bulk engine, Regex & Diff search, Shift/FPS, BiDi, updater
│   └── sub_app_ui/         # Shared Android (cdylib) + Desktop Slint 1.19.1 host
│                           #   media_engine (FFmpeg 9.1), playback_engine (Video + jni 0.22 AudioTrack),
│                           #   video_tools (Remux / Multi-Softsub / Combined), guide_data, file_io, updater_client (ureq 3.6)
├── ui/
│   ├── main.slint          # Root Window with Android 15 safe-area-insets, hierarchical Back handler & font imports
│   ├── tokens.slint        # Monochrome Graphite Dark tokens & shared models
│   ├── fonts/              # Bundled Persian TTFs (Vazirmatn, IRANSansX, Yekan Bakh, SF Arabic, Ravi, Far.Khodkar)
│   ├── components/         # Pure vector Path icons, CPS VU meter, WaveformTimeline, VideoSubtitleOverlay, CueStyleBar
│   └── screens/            # ProjectHub, Editor, GuideView, AboutSheet, StylesSheet, ImportSheet, ExportSheet,
│                           #   VideoToolsSheet, FileBrowserSheet, SyncSheet, SearchSheet, SettingsSheet
├── vendor/subs-editor-core/# Vendored SE-Core v0.1.3 (subcore & subbitmap: 30 formats, UTF-8/16/Win-1256, QC)
├── scripts/                # Local Pure Rust Android build helper
└── .github/workflows/
    └── release.yml         # Staged CI: Verify + Fetch FFmpeg 9.1 -> 4 Android ABIs -> Universal APK -> Release
```

---

## 🛠️ Building from Source

### Prerequisites
- **Rust `1.101.0`** (`edition = "2024"`)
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

# Build Android APK (arm64-v8a / armeabi-v7a / x86_64 / x86)
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android
cargo install cargo-apk2 --locked
cd crates/sub_app_ui && cargo apk2 build --release --lib --target aarch64-linux-android
```

---

## 🔐 CI/CD & Android v3.2 Hybrid Post-Quantum Signing

The staged pipeline ([`.github/workflows/release.yml`](.github/workflows/release.yml)) runs in four stages:
1. **Stage 1:** Strict `clippy -D warnings` + workspace &amp; core unit tests, in parallel with fetching &amp; caching FFmpeg `9.1` once.
2. **Stage 2:** Parallel Android matrix covering **all 4 ABIs** (`arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`) with bundled minimal FFmpeg `9.1` and Hybrid PQC v3.2 signing.
3. **Stage 3:** Assembles &amp; Hybrid-PQC-signs **`SubsEditor-<tag>-android-universal.apk`** containing all 4 ABIs in a single verified APK.
4. **Stage 4:** Publishes all 5 standard-named APKs + `update.json` to GitHub Releases.

---

## 📄 License

Released under the **GNU General Public License v3.0 or later ([`GPL-3.0-or-later`](LICENSE))**.
