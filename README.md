<div align="center">
  <img src="assets/icon.png" alt="Subs Editor Icon" width="112" height="112" />
  <h1>Subs Editor</h1>
  <p>
    <strong>A 100% Pure Rust cross-platform subtitle studio for Android, Windows, macOS, and Linux.</strong><br />
    Zero Kotlin. Zero Java. Zero Gradle. Built with Rust <code>1.100.1</code>, Edition <code>2024</code>, Slint <code>1.19</code>, and bundled minimal FFmpeg <code>9.1</code>.
  </p>
  <p>
    <strong>English</strong> &nbsp;·&nbsp; <a href="README.fa.md">فارسی (Persian)</a>
  </p>
  <p>
    <img src="https://img.shields.io/badge/Rust-1.100.1%20%7C%20Edition%202024-111112?style=flat-square&logo=rust" alt="Rust 1.100.1" />
    <img src="https://img.shields.io/badge/UI-Slint%201.19-111112?style=flat-square" alt="Slint 1.19" />
    <img src="https://img.shields.io/badge/Media-FFmpeg%209.1%20Minimal-111112?style=flat-square" alt="FFmpeg 9.1" />
    <img src="https://img.shields.io/badge/Android%20Signing-v3.2%20Hybrid%20ML--DSA%20%2B%20RSA--4096-111112?style=flat-square" alt="Hybrid PQC Signing" />
    <img src="https://img.shields.io/badge/License-GPL--3.0--or--later-111112?style=flat-square" alt="License GPL-3.0-or-later" />
  </p>
</div>

---

## Overview

**Subs Editor** is an Android-first, cross-platform subtitle translation and timing workstation inspired by Subtitle Edit, engineered from the ground up in **pure Rust**. Every layer — subtitle parsing, QC auditing, dual-envelope waveform mipmaps, adaptive VAD, shot-change detection, BiDi text direction, declarative UI, in-app updates, and Android `PackageInstaller` integration — runs natively without a single line of Kotlin or Java.

### Why Subs Editor?

- **Pure Monochrome Graphite Dark UI (WCAG 2.2 AA+):** Neutral graphite surfaces (`#0f0f10`–`#2c2c2f`) where color hue is reserved strictly for semantic QC signals (green OK, amber warning, red error).
- **Independent BiDi RTL / LTR Engine:** Translators can run the app interface in **English (LTR)** while translating **Persian / Arabic (RTL)** subtitles — or vice versa — with per-cue Unicode first-strong detection (ignoring ASS/SRT inline tags like `{\an8}` or `<i>`) and one-tap `Auto / RTL / LTR` override.
- **Per-Language Typography:** Separate font pickers for Persian UI, English UI, Persian subtitles, and English subtitles, bundled with 6 curated Persian typefaces (**Vazirmatn** default, **IRANSansX**, **Yekan Bakh**, **SF Arabic**, **Ravi**, and **Far.Khodkar**).
- **Ultra-Lightweight Bundled FFmpeg 9.1 (~4.6 MB):** Stripped static build focused strictly on subtitle workflows — exact RGBA video frame previews, 4 kHz PCM waveform & VAD extraction, and one-tap embedded MKV/MP4 subtitle track extraction.
- **2D Responsive Studio (`WindowSizeClass`):** Adapts cleanly across Compact Portrait phones (3 focused views: `Browse`, `Translate`, `Timing`), Compact Landscape, Medium foldables/tablets, and Expanded Studio (`840–1199dp` overlay inspector, `≥1200dp` push 4th-column inspector + 3 studio presets).
- **In-App Auto-Updater:** Checks GitHub Releases (or a custom `update.json` feed) on startup in the background, downloads the matching ABI binary with live progress, and launches Android's native `PackageInstaller` session directly from Rust via JNI.
- **Post-Quantum Hybrid Android Signing (v3.2):** CI signs release APKs with Android Build-Tools `37.0.0` + JDK `25` using **V3.0 Legacy K0 (RSA-4096)** + **V3.2 Hybrid Classical (RSA-4096)** + **V3.2 Hybrid PQC (FIPS 204 ML-DSA)** with dual `SigningCertificateLineage` proofs for seamless in-place upgrades.

---

## Workspace Architecture

```text
subs-editor-app/
├── crates/
│   ├── sub_media/          # #![forbid(unsafe_code)], 0 ext deps
│   │                       #   SWFM 5-level Peak+RMS waveform mipmap, adaptive VAD,
│   │                       #   64-bin luma Chi-Squared shot-change detector
│   ├── sub_app_core/       # #![forbid(unsafe_code)], 0 ext deps
│   │                       #   5-class 2D WindowSizeClass, FocusSheddingTier,
│   │                       #   48/20dp asymmetric overlapping ASS lanes, live QC/CPS
│   │                       #   telemetry, per-language fonts & BiDi engine, semver updater
│   └── sub_app_ui/         # Shared Desktop + Android (cdylib) Slint 1.19 host
│                           #   media_engine (FFmpeg 9.1), file_io (Import/Export/Browser),
│                           #   updater_client (ureq/rustls + Android JNI PackageInstaller)
├── ui/
│   ├── main.slint          # Root Window with Android 15 safe-area-insets & font imports
│   ├── tokens.slint        # Monochrome graphite design tokens & shared data structs
│   ├── fonts/              # Bundled TTFs: Vazirmatn, IRANSansX, Yekan Bakh, SF Arabic, Ravi, Far.Khodkar
│   ├── components/         # Pure vector Path icons, hardware-style CPS VU meter, Waveform timeline
│   └── screens/            # ProjectHub, Editor, SettingsSheet, ImportSheet, FileBrowserSheet, ExportSheet
├── vendor/subs-editor-core/# Self-contained subcore & subbitmap (30+ formats, UTF-8/UTF-16/Win-1256, QC)
├── assets/icon.png         # Official launcher icon
└── .github/workflows/
    └── release.yml         # Unified staged pipeline: Verify + Fetch FFmpeg -> Matrix Build -> Release
```

---

## Translator Workflow

1. **Import (`Open sub` / `From video`):**
   - Attach a video (`MP4`, `MKV`, `AVI`, `MOV`, `WebM`, `TS`) and optionally extract any embedded MKV subtitle track in one tap.
   - Attach an **Original / Reference** subtitle (auto-aligned by timestamp overlap directly above the active translation box).
   - Open an existing **Translated** subtitle with automatic format and encoding detection (`UTF-8`, `UTF-8 BOM`, `UTF-16`, `Windows-1256`).
2. **Translate & Spot:**
   - Live Netflix EN / FA QC telemetry (`CPS`, `CPL`, overlap, duration) with hardware-style VU bar and one-tap QC issue jumper.
   - Quick tools: `ZWNJ` (half-space), `Auto-Balance`, `Split`, `Undo/Redo`, `Lock Timing`, `Auto / RTL / LTR` direction, and `Mark In / Mark Out` spotting on the waveform.
3. **Export Anywhere:**
   - Choose format (`SRT`, `ASS`, `VTT`), encoding (`UTF-8`, `UTF-8 BOM`, `Windows-1256`), Persian/RTL player markers (`Clean`, `RLM`, `RLE+PDF`), filename, and any destination folder on device storage.

---

## Building from Source

### Prerequisites
- **Rust `1.100.1`** (`edition = "2024"`)
- **Desktop (Linux):** `pkg-config`, `cmake`, `libfontconfig1-dev`, `libfreetype6-dev`, `libxkbcommon-dev`, `libwayland-dev`, `libgl1-mesa-dev`
- **Desktop (Windows):** MSVC C++ Build Tools
- **Android:** Android SDK (`platform-tools`, `platforms;android-35`, `build-tools;37.0.0`), Android NDK (r30+ matching `skia-bindings` `libc++`), JDK 17 + JDK 25, and `cargo-apk2`

### Run on Desktop
```bash
cargo run --release -p sub_app_ui --bin subs-editor
```

### Run Core Tests & Strict Clippy
```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo test --manifest-path vendor/subs-editor-core/Cargo.toml --workspace --all-targets
```

### Build Android APK
```bash
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-apk2 --locked
cd crates/sub_app_ui
cargo apk2 build --release --lib --target aarch64-linux-android
```

---

## CI / CD & Hybrid Post-Quantum Signing

The unified staged workflow ([`.github/workflows/release.yml`](.github/workflows/release.yml)) runs in three stages:

1. **Stage 1 (Parallel):** `Verify (Clippy + Tests)` and `Fetch FFmpeg 9.1 (Once)` (cached and shared across all matrix jobs).
2. **Stage 2 (Parallel Matrix):** Cross-compiles minimal FFmpeg 9.1 + release binaries for `aarch64-linux-android`, `x86_64-linux-android`, `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`, `aarch64-apple-darwin`, and `x86_64-apple-darwin`.
3. **Stage 3 (Tags `v*` / Manual Dispatch):** Publishes signed binaries and `update.json` to GitHub Releases.

### Repository Secrets for Android v3.2 Hybrid PQC Signing

| Secret | Purpose |
|---|---|
| `ANDROID_K0_KEYSTORE_BASE64` / `ANDROID_K0_STORE_PASSWORD` | Legacy root signer (`V3.0`, RSA-4096) for Android ≤ 16 compatibility & lineage ancestry |
| `ANDROID_CLASSICAL_KEYSTORE_BASE64` / `ANDROID_CLASSICAL_STORE_PASSWORD` | Hybrid Classical signer (`V3.2`, RSA-4096) |
| `ANDROID_CLASSICAL_LINEAGE_BASE64` | `SigningCertificateLineage` from `K0 → Classical` |
| `ANDROID_PQC_KEYSTORE_BASE64` / `ANDROID_PQC_STORE_PASSWORD` | Hybrid Post-Quantum signer (`V3.2`, FIPS 204 `ML-DSA`) |
| `ANDROID_PQC_LINEAGE_BASE64` | `SigningCertificateLineage` from `K0 → PQC` |

---

## License

Licensed under the **GNU General Public License v3.0 or later ([`GPL-3.0-or-later`](LICENSE))**, compatible with Slint's open-source license and FFmpeg's LGPL-2.1+ minimal build.
