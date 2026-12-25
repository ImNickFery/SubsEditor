<div dir="rtl" align="right">

<div align="center">
  <img src="assets/icon.png" alt="آیکون ویرایشگر زیرنویس" width="116" height="116" />
  <h1>🎬 Subs Editor — استودیوی حرفه‌ای زیرنویس</h1>
  <p>
    <strong>ویرایشگر و مترجم کراس‌پلتفرم زیرنویس با ۱۰۰٪ Pure Rust برای اندروید و دسکتاپ</strong><br />
    بدون Kotlin · بدون Java · بدون Gradle · ساخته‌شده با Rust <code>1.100.1</code>، Slint <code>1.19</code> و FFmpeg <code>9.1</code> داخلی
  </p>
  <p>
    <a href="README.md">🌐 English</a> &nbsp;·&nbsp; <strong>فارسی</strong> &nbsp;·&nbsp; <a href="https://github.com/ImNickFery/subs-editor-app/releases/latest">⬇️ دانلود آخرین نسخه (v0.1.0)</a>
  </p>
  <p>
    <a href="https://github.com/ImNickFery/subs-editor-app/releases/latest"><img src="https://img.shields.io/badge/Version-v0.1.0-10b981?style=flat&labelColor=1e293b" alt="نسخه v0.1.0" /></a>
    <img src="https://img.shields.io/badge/Rust-1.100.1-f97316?style=flat&labelColor=1e293b&logo=rust&logoColor=white" alt="Rust 1.100.1" />
    <img src="https://img.shields.io/badge/UI-Slint%201.19-3b82f6?style=flat&labelColor=1e293b" alt="Slint 1.19" />
    <img src="https://img.shields.io/badge/FFmpeg-9.1-22c55e?style=flat&labelColor=1e293b&logo=ffmpeg&logoColor=white" alt="FFmpeg 9.1" />
    <img src="https://img.shields.io/badge/Signing-Hybrid%20PQC-8b5cf6?style=flat&labelColor=1e293b" alt="امضای Hybrid PQC" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPLv3-06b6d4?style=flat&labelColor=1e293b" alt="GPL-3.0-or-later" /></a>
  </p>
</div>

---

## ✨ Subs Editor چیست؟

**Subs Editor** یک استودیوی سریع، مدرن و بدون حواس‌پرتی برای **ترجمه، زمان‌بندی و ویرایش زیرنویس** (الهام‌گرفته از **Subtitle Edit** و بهینه‌شده برای اندروید) است که از صفر تا صد با **Pure Rust** ساخته شده است.

از پخش پیوسته ویدیو و صدا، ویوفورم سبز Subtitle Edit و جستجوی Regex گرفته تا سیستم هوشمند دوزبانه فارسی/انگلیسی، استخراج ترک‌های داخلی MKV و آپدیت خودکار داخل برنامه — همه‌چیز به‌صورت بومی و بدون یک خط کد کاتلین یا جاوا اجرا می‌شود.

---

## 🚀 امکانات برجسته

| بخش | قابلیت‌ها |
|---|---|
| 🏠 **صفحه نخست مدرن** | دو کارت دوقلو با گوشه‌های نرم (**زیرنویس رو باز کن** و **زیرنویس تازه**)، فهرست **فایل‌های اخیر**، نوار شناور پایینی (`تنظیمات · خانه · راهنمای سریع`) و سوییچ آنی زبان فارسی/انگلیسی. |
| 🌍 **نمای هم‌زمان دوزبانه (فارسی + انگلیسی)** | نمایش هم‌زمان متن اصلی انگلیسی و ترجمه فارسی در هر دو تب **مرور** و **ترجمه**. با انتخاب هر فایل یا ترک داخلی MKV به‌عنوان **مرجع (`Ref`)**، تمام خطوط با زمان‌بندی دقیق به‌صورت خودکار آماده ترجمه فارسی می‌شوند. |
| ✍️ **استودیوی متمرکز ترجمه** | مینی‌کارت ویدیوی زنده (`100×56`)، کارت کامل متن مرجع با دکمه تک‌کلیکی **کپی**، کارت ویرایشگر با **استپر عمودی خط قبلی/بعدی (`^ / v`)**، نوار زنده **CPS / CPL نتفلیکس**، کارت‌های بافت خط قبلی و بعدی و نوار ابزار کامل (`ZWNJ`، `- `، `I`، `B`، `♪`، `تراز`، `تقسیم`، `Auto/RTL/LTR`). |
| 📈 **ویوفورم حرفه‌ای (الهام از Subtitle Edit)** | موج صوتی سبز زمردی با نرمال‌سازی خودکار (`Peak + RMS`)، خط‌کش دقیق دقیقه و ثانیه (`MM:SS`)، بلوک‌های نیمه‌شفاف روی موج، **کشیدن مستقیم لبه‌های شروع/پایان خط فعال**، نوار تشخیص گفتار (**VAD**)، اسکرول‌بار افقی و عمودی و زوم مستقیم **`- 1.0x +`** (`0.5x` تا `8.0x`) در هر دو تب `مرور` و `زمان`. |
| ▶️ **پخش پیوسته ویدیو + صدا** | استریم هم‌زمان ویدیو از FFmpeg `9.1` و صدای بومی اندروید (`AudioTrack` از طریق JNI خالص در Rust) با دکمه‌های **`↺ 2s`**، **`▶ / ⏸`**، **`پخش خط`** (توقف خودکار در پایان خط)، تغییر سرعت (`0.75x` تا `1.5x`) و دنبال‌کردن خودکار زیرنویس زنده. |
| ⏱️ **تنظیم زمان، شیفت و تبدیل FPS** | تنظیم میلی‌ثانیه‌ای مستقیم `شروع` و `پایان` (`±100ms`, `±500ms`) + ثبت روی پلی‌هد (`In / Out`)، به‌همراه پنجره کامل **همگام‌سازی و شیفت** (کل فایل / از این خط به بعد / فقط خط فعلی، تبدیل کسری دقیق `23.976 ↔ 24 ↔ 25 ↔ 29.97`، رفع هم‌پوشانی‌ها، ادغام و حذف خط — همگی با پشتیبانی کامل `Undo`). |
| 🔍 **جستجو، جایگزینی و Regex** | پشتیبانی کامل از **Regex استاندارد Unicode** (با گروه‌های `$1, $2`)، گزینه‌های `Case`، کلمه کامل و `</> Safe` (محافظت از تگ‌ها)، **پیش‌نمایش زنده قبل ← بعد (Diff)**، پرش مستقیم به هر خط، جایگزینی همگانی اتمیک و ۴ پریست آماده (**حذف SDH**، **حذف تگ‌ها**، **نیم‌فاصله `می ← می‌`**، **فاصله اضافه**). |
| 🔤 **موتور مستقل BiDi و فونت‌های فارسی** | می‌توانید زبان منوها را انگلیسی بگذارید و هم‌زمان زیرنویس فارسی راست‌به‌چپ ترجمه کنید (یا برعکس). همراه با ۶ فونت فارسی امبدشده (**وزیرمتن** پیش‌فرض، **ایران‌سنس ایکس**، **یکان بخ**، **اس‌اف عربیک**، **راوی** و **خودکار**). |
| 📦 **FFmpeg 9.1 داخلی و خروجی همه‌جا** | بیلد فوق‌سبک FFmpeg `9.1` (~۴٫۶ مگابایت) داخل APK برای استخراج تک‌کلیکی ترک‌های داخلی MKV/MP4 و ذخیره خروجی در هر پوشه دلخواه (`SRT`, `ASS`, `VTT`, `UTF-8`, `UTF-8 BOM`, `Windows-1256`, `Clean / RLM / RLE+PDF`). |
| 🔄 **آپدیت خودکار و امضای پساکوانتومی v3.2** | بررسی خودکار نسخه جدید هنگام اجرا و نصب مستقیم داخل اپ با `PackageInstaller` اندروید. امضاشده با طرح ترکیبی **Android v3.2 Hybrid PQC (`RSA-4096` + `ML-DSA`)** برای آپدیت‌های درجا و امن. |

---

## 📱 دانلود و نصب (اندروید)

آخرین نسخه امضاشده را از صفحه [**GitHub Releases**](https://github.com/ImNickFery/subs-editor-app/releases/latest) دریافت کنید:

- **`subs-editor-aarch64-linux-android.apk`** — گوشی‌ها و تبلت‌های مدرن اندروید (`arm64-v8a`)
- **`subs-editor-x86_64-linux-android.apk`** — شبیه‌سازها (MuMuPlayer و...) و تبلت‌های `x86_64`

> 💡 **نکته:** نسخه‌های بعدی به‌صورت خودکار در برنامه اطلاع‌رسانی شده و مستقیماً از داخل خود اپ دانلود و نصب می‌شوند.

---

## 🧭 راهنمای سریع مترجم

1. **📂 باز کردن یا شروع پروژه جدید:** روی **«زیرنویس رو باز کن»** بزنید تا فایل `SRT/ASS/VTT` یا فیلم `MKV/MP4` را انتخاب کنید و هر ترک داخلی را به‌عنوان **اصلی (`Main`)** یا **مرجع (`Ref`)** استخراج نمایید؛ یا با **«زیرنویس تازه»** از صفر شروع کنید.
2. **🎧 ترجمه و زمان‌بندی:** در تب **مرور** تصویر + ویوفورم + لیست دوزبانه را هم‌زمان ببینید، در تب **ترجمه** خط‌به‌خط با مینی‌مدیا و دکمه‌های `^ / v` ترجمه کنید، و در تب **زمان** لبه‌های شروع و پایان را با دقت میلی‌ثانیه‌ای تنظیم کنید.
3. **🔍 ویرایش و سینک انبوه:** از آیکون **🔍 ذره‌بین** برای جستجو/جایگزینی Regex با پیش‌نمایش Diff و از آیکون **⏱️ ساعت** برای شیفت زمانی، تبدیل FPS و رفع هم‌پوشانی‌ها استفاده کنید.
4. **📤 خروجی نهایی:** روی آیکون **Export** بزنید، فرمت (`SRT/ASS/VTT`)، انکودینگ (`UTF-8` یا `Win-1256`) و پوشه مقصد را انتخاب و فایل نهایی را ذخیره کنید.

---

## 🏗️ ساختار مخزن

- [`crates/sub_media`](crates/sub_media/src/lib.rs): هرم موج صوتی ۵-سطحی (`Peak + RMS`)، تشخیص گفتار (VAD) و تغییر پلان (`#![forbid(unsafe_code)]`).
- [`crates/sub_app_core`](crates/sub_app_core/src/lib.rs): هسته UI-agnostic شامل چیدمان ۵-کلاسه، موتور جستجو و Regex، تله‌متری QC، شیفت/FPS، فونت‌ها، BiDi و آپدیتر (`#![forbid(unsafe_code)]`).
- [`crates/sub_app_ui`](crates/sub_app_ui/src/lib.rs): پوسته Slint `1.19` مشترک اندروید و دسکتاپ (`media_engine`، `playback_engine`، `file_io`، `updater_client`).
- [`ui/`](ui/main.slint): صفحات و کامپوننت‌های Slint، آیکون‌های برداری خالص `Path` و فونت‌های فارسی `ui/fonts/`.
- [`vendor/subs-editor-core`](vendor/subs-editor-core/Cargo.toml): کتابخانه‌های `subcore` و `subbitmap` با پشتیبانی از بیش از ۳۰ فرمت زیرنویس.

---

## 🛠️ ساخت از سورس

```bash
# اجرای Clippy سخت‌گیرانه و تست‌های واحد
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo test --manifest-path vendor/subs-editor-core/Cargo.toml --workspace --all-targets

# اجرا روی دسکتاپ
cargo run --release -p sub_app_ui --bin subs-editor

# بیلد APK اندروید (arm64-v8a)
rustup target add aarch64-linux-android
cargo install cargo-apk2 --locked
cd crates/sub_app_ui && cargo apk2 build --release --lib --target aarch64-linux-android
```

---

## 📄 مجوز

این پروژه تحت مجوز **GNU General Public License v3.0 or later ([`GPL-3.0-or-later`](LICENSE))** منتشر شده است.

</div>
