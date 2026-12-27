<div dir="rtl" align="right">

<div align="center">
  <img src="assets/icon.png" alt="آیکون ویرایشگر زیرنویس" width="116" height="116" />
  <h1>🎬 Subs Editor — استودیوی حرفه‌ای زیرنویس</h1>
  <p>
    <strong>ویرایشگر و مترجم کراس‌پلتفرم زیرنویس با ۱۰۰٪ Pure Rust برای اندروید و دسکتاپ</strong><br />
    ساخته‌شده با Rust <code>1.101.0</code> (Edition 2024) · Slint <code>1.19.1</code> · FFmpeg <code>9.1</code> · <code>subcore</code>
  </p>
  <p>
    <a href="README.md">🌐 English</a> &nbsp;·&nbsp; <strong>فارسی</strong> &nbsp;·&nbsp; <a href="https://github.com/ImNickFery/SubsEditor/releases">⬇️ پیش‌انتشار (V0.1.0-p10)</a>
  </p>
  <p>
    <a href="https://github.com/ImNickFery/SubsEditor/releases"><img src="https://img.shields.io/badge/Pre--release-V0.1.0--p8-f59e0b?style=flat&labelColor=1e293b" alt="پیش‌انتشار V0.1.0-p10" /></a>
    <img src="https://img.shields.io/badge/Rust-1.101.0-f97316?style=flat&labelColor=1e293b&logo=rust&logoColor=white" alt="Rust 1.101.0" />
    <img src="https://img.shields.io/badge/UI-Slint%201.19.1-3b82f6?style=flat&labelColor=1e293b" alt="Slint 1.19.1" />
    <img src="https://img.shields.io/badge/FFmpeg-9.1-22c55e?style=flat&labelColor=1e293b&logo=ffmpeg&logoColor=white" alt="FFmpeg 9.1" />
    <img src="https://img.shields.io/badge/Android-All%20ABIs%20%2B%20Universal-3ddc84?style=flat&labelColor=1e293b&logo=android&logoColor=white" alt="همه پردازنده‌های اندروید + Universal" />
    <img src="https://img.shields.io/badge/Signing-Hybrid%20PQC-8b5cf6?style=flat&labelColor=1e293b" alt="امضای Hybrid PQC" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPLv3-06b6d4?style=flat&labelColor=1e293b" alt="GPL-3.0-or-later" /></a>
  </p>
</div>

---

## ✨ Subs Editor چیست؟

**Subs Editor** یک استودیوی سریع، مدرن و بدون حواس‌پرتی برای **ترجمه، استایل‌دهی، زمان‌بندی و ویرایش زیرنویس** (الهام‌گرفته از **Subtitle Edit** و بهینه‌شده برای اندروید) است که از صفر تا صد با **Pure Rust** ساخته شده است.

از پخش پیوسته ویدیو و صدا، ویوفورم HiDPI سبز Subtitle Edit، استایل‌دهی حرفه‌ای HTML و ASS و جستجوی Regex گرفته تا سیستم هوشمند دوزبانه فارسی/انگلیسی، ابزارهای ویدیو با FFmpeg 9.1 و آپدیت مستقیم از داخل برنامه روی اندروید ۱۵ — تمام لایه‌های برنامه به‌صورت بومی با **Rust `1.101.0`**، **Slint `1.19.1`** و **FFmpeg `9.1`** توسعه یافته است.

---

## 📱 دانلود و نصب (اندروید)

آخرین نسخه امضاشده را از صفحه [**GitHub Releases**](https://github.com/ImNickFery/SubsEditor/releases) دریافت کنید:

| نام فایل | معماری پردازنده | مناسب برای |
|---|---|---|
| **`SubsEditor-V0.1.0-p10-android-universal.apk`** | همه ۴ معماری (`arm64-v8a` + `armeabi-v7a` + `x86_64` + `x86`) | **مطمئن نیستید؟** روی همه گوشی‌ها، تبلت‌ها و شبیه‌سازها نصب می‌شود |
| **`SubsEditor-V0.1.0-p10-android-arm64-v8a.apk`** | ۶۴ بیتی ARM (`arm64-v8a`) | گوشی‌ها و تبلت‌های جدید اندروید *(کم‌حجم‌ترین نسخه)* |
| **`SubsEditor-V0.1.0-p10-android-armeabi-v7a.apk`** | ۳۲ بیتی ARM (`armeabi-v7a`) | گوشی‌های قدیمی‌تر ۳۲ بیتی اندروید |
| **`SubsEditor-V0.1.0-p10-android-x86_64.apk`** | ۶۴ بیتی x86 (`x86_64`) | شبیه‌سازهای اندروید (MuMuPlayer، WSA) و کروم‌بوک‌ها |
| **`SubsEditor-V0.1.0-p10-android-x86.apk`** | ۳۲ بیتی x86 (`x86`) | شبیه‌سازها و تبلت‌های ۳۲ بیتی اینتل |

> 💡 **نکته:** نسخه‌های بعدی (`V0.1.0-p10`، `V0.1.0` و…) به‌صورت خودکار در برنامه اطلاع‌رسانی شده و مستقیماً از داخل خود اپ دانلود و نصب می‌شوند (سازگار کامل با اندروید ۱۰ تا ۱۵).

---

## 🚀 امکانات برجسته

| بخش | قابلیت‌ها |
|---|---|
| 🏠 **صفحه نخست مدرن و راهنمای کامل** | دو کارت اصلی (**زیرنویس رو باز کن** و **زیرنویس تازه**)، کارت اختصاصی **ابزارهای ویدیو**، فهرست **فایل‌های اخیر** با باز شدن آنی، **راهنمای ۲-سطحی کامل** (۸ فصل و ۲۳ آموزش)، صفحه **درباره برنامه** در منو، پشتیبانی سلسله‌مراتبی از **دکمه و ژست بازگشت اندروید** (با Toast خروج دوتایی) و سوییچ آنی فارسی/انگلیسی. |
| 🎨 **استودیوی استایل HTML و ASS** | ویرایش تمیز بدون شلوغی تگ (حفظ کامل `<font color>`، `<i>`، `<b>`، `<u>`، `{\an1..9}`، `\pos` و افکت‌های پیشرفته ASS)، پیش‌نمایش زنده ۹-نقطه‌ای روی ویدیو با پشتیبانی از چند خط هم‌زمان، **ارث‌بری خودکار استایل خط مرجع**، پنجره **استایل‌های سند (`[V4+ Styles]`)** با مانیتور پیش‌نمایش ۱۶:۹ زنده، **اعمال دسته‌ای هوشمند** (شعرها `♪`، تابلوها `[...]`، تعمیر تگ‌های شکسته، کپی از مرجع) و خروجی تبدیل فرمت (`SRT ↔ ASS ↔ VTT` + گزینه پاک‌سازی استایل برای تلویزیون). |
| 📈 **ویوفورم HiDPI با پلی‌هد ثابت وسط** | رندر پویا و بدون کشیدگی با نسبت ۱:۱ روی همه نمایشگرها، **خط قرمز ثابت در مرکز با نشانگر دقیق ۳ رقم اعشار (`00:45.621`) و جابه‌جایی ۱:۱ موج صوتی با لمس**، موج سبز زمردی (`Peak + RMS`)، **تمام‌ارتفاع بودن زیرنویس‌های عادی و دوخطه شدن موضعی فقط در محل هم‌پوشانی واقعی**، جابه‌جایی کل خط زیرنویس (`MoveCue`) و کشیدن لبه‌های شروع/پایان با چسبندگی مغناطیسی، نوار **Speech VAD** و زوم **`- 1.0x +`**. |
| 🎞️ **ابزارهای ویدیو (ریماکس · چند زیرنویس · ترکیبی)** | استودیوی تک‌مرحله‌ای بدون افت کیفیت با FFmpeg 9.1: **ریماکس ظرف فرمت** (`MKV ↔ MP4 ↔ MOV ↔ TS` با `-c copy` و `+faststart`)، **چسباندن هم‌زمان چند زیرنویس سافت‌ساب** (از فایل یا زیرنویس زنده پروژه با تبدیل خودکار Win-1256 به UTF-8، زبان ISO 639-2، عنوان دلخواه و `★ پیش‌فرض`) و **حالت ترکیبی** در یک مرحله. |
| 🌍 **نمای هم‌زمان دوزبانه (فارسی + انگلیسی)** | نمایش هم‌زمان متن اصلی انگلیسی و ترجمه فارسی در هر دو تب **مرور** و **ترجمه**. با انتخاب هر فایل یا ترک داخلی MKV به‌عنوان **مرجع (`Ref`)**، تمام خطوط با زمان‌بندی دقیق آماده ترجمه می‌شوند. |
| ✍️ **استودیوی متمرکز ترجمه و پرش سریع** | مینی‌کارت ویدیوی زنده (`100×56`)، کارت کامل متن مرجع با دکمه **کپی در ترجمه** و **ارث‌بری استایل ✓**، **ویرایشگر چندخطی واقعی با دکمه Enter (`↵`) کیبورد** و استپر عمودی (`^ / v`)، پنجره **رفتن به خط یا تایم‌کد (`#` / `Ctrl+G`)** با کیبورد عددی و پرش تک‌لمسی به اولین خط ترجمه‌نشده + حباب شماره خط روی اسکرول‌بار، نوار زنده **CPS / CPL نتفلیکس**، بافت خط قبلی/بعدی و ابزارکامل فرمت (`نیم‌فاصله`، `- `، `I`، `B`، `U`، `♪`، `تراز ۲ سطر`، `تقسیم خط`، `Auto/RTL/LTR`، `</>` کد خام). |
| ▶️ **پخش محلی و چک آنلاین ویدیو (بدون دانلود)** | پخش سخت‌افزاری `AMediaCodec` + FFmpeg `9.1` هماهنگ با `AudioTrack` — به‌همراه **پخش مستقیم از لینک آنلاین** (`MP4`، `MKV`، `WebM`، `HLS .m3u8`، گوگل‌درایو، دراپ‌باکس، OneDrive، Pixeldrain، هدرهای دلخواه `Referer`/`Cookie`/`User-Agent` و کش ۳۲ مگابایتی و ویوفورم زنده ±20s + Speech VAD با پروکسی امن Rust + `rustls`). |
| ⏱️ **تنظیم زمان، شیفت و تبدیل FPS** | نوار خط فعال بالای ویوفورم در تب **زمان**، تنظیم میلی‌ثانیه‌ای مستقیم `شروع` و `پایان` (`±100ms`, `±500ms`) + ثبت روی پلی‌هد (`In / Out`)، به‌همراه پنجره کامل **شیفت و سینک** (تبدیل کسری دقیق `23.976 ↔ 24 ↔ 25 ↔ 29.97`، رفع هم‌پوشانی‌ها، ادغام و حذف خط — همگی با `Undo`). |
| 🔍 **جستجو، جایگزینی و Regex** | پشتیبانی کامل از **Regex استاندارد Unicode** (`$1, $2`)، محافظت از تگ‌ها (`</> Safe`)، **پیش‌نمایش زنده Diff**، پرش مستقیم به خط و ۴ پریست آماده (**حذف SDH**، **حذف تگ‌ها**، **نیم‌فاصله `می ← می‌`**، **فاصله اضافه**). |
| 🔤 **موتور مستقل BiDi و ۶ فونت فارسی** | زبان منو کاملاً مستقل از جهت زیرنویس؛ همراه با ۶ فونت فارسی امبدشده (**وزیرمتن** پیش‌فرض، **ایران‌سنس ایکس**، **یکان بخ**، **اس‌اف عربیک**، **راوی** و **خودکار**). |
| 🔄 **آپدیت خودکار Pure Rust و امضای پساکوانتومی v3.2** | بررسی خودکار نسخه جدید با `ureq 3.6` و `rustls`/`ring`، کش فایل دانلودشده، باز کردن مستقیم پنجره نصب سیستم اندروید ۱۵ با `jni 0.22` و امضای ترکیبی **Android v3.2 Hybrid PQC (`RSA-4096` + `ML-DSA`)**. |

---

## 🏗️ ساختار مخزن

- [`crates/sub_media`](crates/sub_media/src/lib.rs): هرم موج صوتی ۵-سطحی (`Peak + RMS`)، تشخیص گفتار (VAD) و تغییر پلان (`#![forbid(unsafe_code)]`).
- [`crates/sub_app_core`](crates/sub_app_core/src/lib.rs): هسته UI-agnostic شامل استایل‌دهی HTML/ASS، تله‌متری QC، موتور جستجو/Regex، شیفت/FPS، BiDi، فونت‌ها و آپدیتر (`#![forbid(unsafe_code)]`).
- [`crates/sub_app_ui`](crates/sub_app_ui/src/lib.rs): پوسته Slint `1.19.1` مشترک اندروید و دسکتاپ (`media_engine`، `playback_engine`، `video_tools`، `guide_data`، `file_io`، `updater_client`).
- [`ui/`](ui/main.slint): صفحات و کامپوننت‌های Slint، آیکون‌های برداری خالص و فونت‌های فارسی `ui/fonts/`.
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

# بیلد APK اندروید (arm64-v8a / armeabi-v7a / x86_64 / x86)
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android
cargo install cargo-apk2 --locked
cd crates/sub_app_ui && cargo apk2 build --release --lib --target aarch64-linux-android
```

---

## 📄 مجوز

این پروژه تحت مجوز **GNU General Public License v3.0 or later ([`GPL-3.0-or-later`](LICENSE))** منتشر شده است.

</div>
