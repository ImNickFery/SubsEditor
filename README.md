# Subs Editor App — ۱۰۰٪ Pure Rust (`1.100.1` + `Slint 1.19.0`)

اپ ویرایش زیرنویس کاملاً **Pure Rust** (بدون Kotlin، بدون Java و بدون Gradle) برای **Android**، **Windows**، **macOS** و **Linux**، متصل مستقیم به هستهٔ [`Subs Editor`](file:///D:/Antigravity/Subs%20Editor) (`subcore` + `subbitmap` با Rust `1.100.1` و Edition `2024`).

## ساختار کرِیت‌ها (۱۰۰٪ Rust)

- [`crates/sub_media`](crates/sub_media/src/lib.rs) (`#![forbid(unsafe_code)]`، صفر وابستگی خارجی): هرم موج صوتی دولایه **`SWFM`** (`Peak` + `RMS`)، **VAD** تطبیقی با کف نویز، و تشخیص تغییر پلان **۶۴-بینی Chi-Squared**.
- [`crates/sub_app_core`](crates/sub_app_core/src/lib.rs) (`#![forbid(unsafe_code)]`، صفر وابستگی خارجی): `WindowSizeClass` ۵-کلاسه، `FocusSheddingTier`، **لاین‌های نامتقارن `48dp`/`20dp` برای هم‌پوشانی ASS**، `CueTelemetry`، `GlossaryRule`، `SnapshotRecord`، `CommandPalette` (`Ctrl+K`)، توضیحات **TalkBack/VoiceOver** و `AppController`.
- [`crates/sub_app_ui`](crates/sub_app_ui/src/lib.rs): پوستهٔ **Slint `1.19.0`** مشترک بین دسکتاپ (`main.rs`) و اندروید (`android_main` با `backend-android-activity-06`) شامل رندرر خالص Rust موج صوتی (`SharedPixelBuffer<Rgba8Pixel>`).
- [`ui/`](ui/main.slint): فایل‌های ماژولار Slint (`tokens.slint`، `cps_vu.slint`، `waveform.slint`، `project_hub.slint`، `editor.slint`).

## ساخت و اجرا

### دسکتاپ (Windows / macOS / Linux)
```powershell
cargo run -p sub_app_ui --bin subs-editor
```

### اندروید (APK خالص Rust — بدون Kotlin/Java)
```powershell
rustup target add aarch64-linux-android armv7-linux-androideabi
cargo install cargo-apk2
.\scripts\build-android.ps1
```

## وضعیت فعلی
- **کرِیت‌های هسته (`sub_media`, `sub_app_core`):** با **`cargo clippy -- -D warnings`** روی Rust `1.100.1` بدون خطا و هشدار تأیید شدند.
- **پیش‌نمایش تعاملی طراحی:** در [`prototype/index.html`](prototype/index.html) آماده است.
- **تست واقعی `sub_app_ui` (دانلود `slint 1.19.0`):** نیاز به دسترسی شبکه به `crates.io` و برای بیلد باینری ویندوز نیاز به **MSVC C++ Build Tools** و برای APK نیاز به **Android SDK/NDK + `cargo-apk2`** دارد.
