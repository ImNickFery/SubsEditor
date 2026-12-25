<div align="center">
  <img src="assets/icon.png" alt="Subs Editor Icon" width="116" height="116" />
  <h1>🎬 Subs Editor</h1>
  <p>
    <strong>A 100% Pure Rust Cross-Platform Subtitle Studio for Android &amp; Desktop</strong><br />
    Zero Kotlin · Zero Java · Zero Gradle · Powered by Rust <code>1.100.1</code>, Slint <code>1.19</code> &amp; Bundled FFmpeg <code>9.1</code>
  </p>
  <p>
    <strong>🌐 English</strong> &nbsp;·&nbsp; <a href="README.fa.md">فارسی (Persian)</a> &nbsp;·&nbsp; <a href="https://github.com/ImNickFery/subs-editor-app/releases/latest">⬇️ Latest Release (V0.1.0-t4)</a>
  </p>
  <p>
    <a href="https://github.com/ImNickFery/subs-editor-app/releases/latest"><img src="https://img.shields.io/badge/Version-V0.1.0--t4-10b981?style=flat&labelColor=1e293b" alt="Version V0.1.0-t4" /></a>
    <img src="https://img.shields.io/badge/Rust-1.100.1-f97316?style=flat&labelColor=1e293b&logo=rust&logoColor=white" alt="Rust 1.100.1" />
    <img src="https://img.shields.io/badge/UI-Slint%201.19-3b82f6?style=flat&labelColor=1e293b" alt="Slint 1.19" />
    <img src="https://img.shields.io/badge/FFmpeg-9.1-22c55e?style=flat&labelColor=1e293b&logo=ffmpeg&logoColor=white" alt="FFmpeg 9.1" />
    <img src="https://img.shields.io/badge/Android-All%20ABIs%20%2B%20Universal-3ddc84?style=flat&labelColor=1e293b&logo=android&logoColor=white" alt="Android All ABIs + Universal" />
    <img src="https://img.shields.io/badge/Signing-Hybrid%20PQC-8b5cf6?style=flat&labelColor=1e293b" alt="Hybrid PQC Signing" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPLv3-06b6d4?style=flat&labelColor=1e293b" alt="GPL-3.0-or-later" /></a>
  </p>
</div>

---

## ✨ What is Subs Editor?

**Subs Editor** is a fast, distraction-free, Android-first subtitle translation, styling, and timing workstation inspired by **Subtitle Edit** — engineered from scratch in **100% Pure Rust**.

From continuous video & audio playback, HiDPI Subtitle Edit–style emerald waveforms, rich HTML/ASS subtitle styling, and Unicode/Regex search & replace to Persian/Arabic BiDi typography, lossless FFmpeg remux/softsub muxing, and Android 15 native `PackageInstaller` auto-updates, every single layer runs natively with **zero Kotlin, zero Java, and zero Gradle**.

---

## 📱 Download & Install (Android)

Grab the latest signed APK from [**GitHub Releases**](https://github.com/ImNickFery/subs-editor-app/releases/latest):

| APK File | CPU Architecture | Best For |
|---|---|---|
| **`SubsEditor-V0.1.0-t4-android-universal.apk`** | All 4 ABIs (`arm64-v8a` + `armeabi-v7a` + `x86_64` + `x86`) | **Not sure which CPU you have?** Works on every Android device |
| **`SubsEditor-V0.1.0-t4-android-arm64-v8a.apk`** | 64-bit ARM (`arm64-v8a`) | Modern Android phones &amp; tablets *(smallest &amp; fastest)* |
| **`SubsEditor-V0.1.0-t4-android-armeabi-v7a.apk`** | 32-bit ARM (`armeabi-v7a`) | Older 32-bit Android phones |
| **`SubsEditor-V0.1.0-t4-android-x86_64.apk`** | 64-bit x86 (`x86_64`) | Android emulators (MuMuPlayer, WSA) &amp; x86_64 Chromebooks |
| **`SubsEditor-V0.1.0-t4-android-x86.apk`** | 32-bit x86 (`x86`) | 32-bit Android emulators &amp; Intel tablets |

> 💡 **Tip:** Future releases (`V0.1.0-t4`, `V0.1.0`, …) are detected automatically and installed **directly inside the app** from the Home update banner or `Settings → Updates` (with cached APK reuse and native Android 10–15 system installer dialog).

---

## 🚀 Key Features

| Area | Highlights |
|---|---|
| 🏠 **Modern Welcome Hub** | Twin hero cards (**Open Subtitle** &amp; **New Subtitle**), dedicated **Video Tools** card, live **Recent Files** with instant non-blocking background hydration, floating bottom navigation (`Settings · Home · Quick Guide`), and instant EN/FA switching. |
| 🎨 **Rich HTML &amp; ASS Styling Studio** | Tag-shielded translation editor (clean Persian text with lossless preservation of `<font color>`, `<i>`, `<b>`, `<u>`, `{\an1..9}`, `\pos`, and `\fad`/`\blur`/`\clip` ASS FX), live 9-grid video overlay supporting simultaneous top/bottom cues, `Auto-Inherit Ref Style`, **ASS `[V4+ Styles]` Studio** with live 16:9 cinema-monitor previews, Smart Bulk Styling recipes (`Lyrics ♪`, `Signs [...]`, `Repair Broken Tags`, `Sync from Ref`), and cross-format export (`SRT ↔ ASS ↔ VTT` + TV-safe `Strip Styles`). |
| 📈 **HiDPI Subtitle Edit–Style Waveform** | Dynamic 1:1 square-pixel HiDPI rendering (zero vertical stretching on tall 20:9 phones), auto-gained emerald Peak + RMS audio envelope, crisp millisecond red playhead pill (`00:45.621`), **full-height normal cue blocks with local 2-lane splitting only for actual overlapping cues**, direct drag resizing of active Start/End edges, bottom Speech **VAD** strip, and inline **`- 1.0x +`** zoom (`0.5x–8.0x`). |
| 🎞️ **FFmpeg Video Tools (Remux · Multi-Softsub · Combined)** | Built-in single-pass lossless studio: **Remux** containers (`MKV ↔ MP4 ↔ MOV ↔ TS`, `-c copy`, `+faststart`), **Attach Multiple Softsubs** simultaneously (disk files or live project subtitle, auto language detection &amp; Windows-1256 → UTF-8 conversion, ISO 639-2 language, custom title &amp; `★ Default` flag), or run **Combined** (container swap + multi-softsub in one fast pass). |
| 🌍 **Simultaneous Bilingual Workflow** | View **Original (English)** and **Translation (Persian)** lines together in both **Browse** and **Translate** tabs. Picking any MKV embedded track or file as **Ref** auto-seeds aligned translation lines with exact timestamps. |
| ✍️ **Focused Translation Studio** | Live `100×56` mini-video preview card, full multi-line Reference card with 1-tap **Copy** &amp; **Inherit Style ✓**, elevated editor card with vertical **Prev/Next (`^ / v`)** stepper, live Netflix **CPS / CPL VU meter**, surrounding dialogue context cards, and formatting bar (`ZWNJ`, `- `, `I`, `B`, `U`, `♪`, `Balance`, `Split`, `Auto/RTL/LTR`, `</>` Raw Markup). |
| ▶️ **Continuous Video + Audio Playback** | Pure Rust FFmpeg `9.1` RGBA video streaming paired with native Android `AudioTrack` PCM output via JNI — with `↺ 2s` rewind, `▶ / ⏸` play/pause, **`Play Cue`** (auto-stop at cue end), speed control (`0.75x–1.5x`), and automatic live cue tracking. |
| ⏱️ **Precision Timing, Shift &amp; FPS Sync** | Active Cue Strip right above the waveform in **Timing**, direct millisecond `Start` / `End` nudges (`±100ms`, `±500ms`) + Playhead `In / Out` snap, plus a full **Sync &amp; Shift** sheet (`All / From Active / Active Only`, custom `ms`, exact rational FPS conversion `23.976 ↔ 24 ↔ 25 ↔ 29.97`, `Fix Overlaps`, `Merge Next`, `Delete Cue` — all Undoable). |
| 🔍 **Search, Replace &amp; Unicode Regex** | Linear-time Unicode **Regex** (`$1, $2` capture groups), `Case`, `Whole Word`, and `</> Safe` (tag-ignoring) modes, live **Before → After Diff Preview**, 1-tap jump to hit, atomic Undoable **Replace All**, and 4 built-in presets (**Clean SDH**, **Strip Tags**, **Persian ZWNJ `می ← می‌`**, **Extra Spaces**). |
| 🔤 **Independent BiDi &amp; Per-Language Fonts** | Run the UI in English (LTR) while translating Persian/Arabic (RTL) — or vice versa. Ships with 6 bundled Persian fonts (**Vazirmatn** default, **IRANSansX**, **Yekan Bakh**, **SF Arabic**, **Ravi**, **Far.Khodkar**) and separate pickers for UI &amp; Subtitles. |
| 🔄 **Pure Rust In-App Auto-Updater &amp; PQC Signing** | Non-blocking startup update check via GitHub Releases / `update.json`, verified APK cache, and native Android 10–15 `PackageInstaller` dialog launch in 100% Pure Rust. Signed with **Android v3.2 Hybrid Post-Quantum (`K0 RSA-4096` + `Classical RSA-4096` + `FIPS 204 ML-DSA`)**. |

---

## 🏗️ Workspace Architecture

```text
subs-editor-app/
├── crates/
│   ├── sub_media/          # #![forbid(unsafe_code)] · SWFM 5-level Peak+RMS mipmap, VAD, shot cuts
│   ├── sub_app_core/       # #![forbid(unsafe_code)] · 2D WindowSizeClass, QC/CPS telemetry,
│   │                       #   HTML/ASS styling & bulk engine, Regex & Diff search, Shift/FPS, BiDi, updater
│   └── sub_app_ui/         # Shared Android (cdylib) + Desktop Slint 1.19 host
│                           #   media_engine (FFmpeg 9.1), playback_engine (Video + JNI AudioTrack),
│                           #   video_tools (Remux / Multi-Softsub / Combined), file_io, updater_client
├── ui/
│   ├── main.slint          # Root Window with Android 15 safe-area-insets & font imports
│   ├── tokens.slint        # Monochrome Graphite Dark tokens & shared models
│   ├── fonts/              # Bundled Persian TTFs (Vazirmatn, IRANSansX, Yekan Bakh, SF Arabic, Ravi, Far.Khodkar)
│   ├── components/         # Pure vector Path icons, CPS VU meter, WaveformTimeline, VideoSubtitleOverlay, CueStyleBar
│   └── screens/            # ProjectHub, Editor, StylesSheet, ImportSheet, ExportSheet,
│                           #   VideoToolsSheet, FileBrowserSheet, SyncSheet, SearchSheet, SettingsSheet
├── vendor/subs-editor-core/# Vendored subcore & subbitmap (30+ formats, UTF-8/16/Win-1256, QC)
├── scripts/                # Local Pure Rust Android build helper
└── .github/workflows/
    └── release.yml         # Staged CI: Verify + Fetch FFmpeg 9.1 -> 4 Android ABIs -> Universal APK -> Release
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
