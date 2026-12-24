<div dir="rtl" align="right">

<div align="center">
  <img src="assets/icon.png" alt="آیکون ویرایشگر زیرنویس" width="112" height="112" />
  <h1>Subs Editor — ویرایشگر حرفه‌ای زیرنویس</h1>
  <p>
    <strong>استودیوی کراس‌پلتفرم ویرایش و ترجمه زیرنویس با ۱۰۰٪ Pure Rust برای اندروید، ویندوز، مک و لینوکس.</strong><br />
    بدون Kotlin، بدون Java و بدون Gradle — ساخته‌شده با Rust <code>1.100.1</code>، Edition <code>2024</code>، Slint <code>1.19</code> و FFmpeg <code>9.1</code> فوق‌سبک داخلی.
  </p>
  <p>
    <a href="README.md">English</a> &nbsp;·&nbsp; <strong>فارسی</strong>
  </p>
</div>

---

## معرفی

**Subs Editor** یک محیط حرفه‌ای ترجمه و زمان‌بندی زیرنویس (الهام‌گرفته از Subtitle Edit، با اولویت اندروید و قابل اجرا روی دسکتاپ) است که به‌طور کامل با زبان **Rust** پیاده‌سازی شده است. از پارس فرمت‌ها، کنترل کیفیت (QC)، موج صوتی، تشخیص گفتار (VAD) و سیستم BiDi گرفته تا رابط کاربری Slint، آپدیت خودکار و فراخوانی `PackageInstaller` اندروید، همه‌چیز بدون یک خط کد کاتلین یا جاوا اجرا می‌شود.

### ویژگی‌های کلیدی

- **طراحی تک‌رنگ گرافیتی تیره (WCAG 2.2 AA+):** سطوح خنثی گرافیتی (`#0f0f10` تا `#2c2c2f`) که رنگ در آن منحصراً برای وضعیت‌های کنترل کیفیت (سبز، زرد، قرمز) استفاده می‌شود.
- **سیستم مستقل و حرفه‌ای RTL / LTR (BiDi):** مترجم می‌تواند زبان برنامه را **انگلیسی (LTR)** بگذارد و هم‌زمان زیرنویس **فارسی (RTL)** ترجمه کند؛ تشخیص خودکار جهت هر خط بر اساس استاندارد Unicode (با نادیده گرفتن تگ‌های `{\an8}` و `<i>`) به‌همراه دکمه سریع `Auto / RTL / LTR`.
- **انتخاب فونت جداگانه برای هر زبان:** امکان تعیین فونت مجزا برای منوهای فارسی، منوهای انگلیسی، زیرنویس فارسی و زیرنویس انگلیسی؛ همراه با ۶ فونت استاندارد فارسی امبدشده (**وزیرمتن** به‌عنوان پیش‌فرض، **ایران‌سنس ایکس**، **یکان بخ**، **اس‌اف عربیک**، **راوی** و **خودکار**).
- **FFmpeg 9.1 فوق‌سبک داخلی (~۴٫۶ مگابایت):** بیلد استاتیک حداقلی ویژه زیرنویس برای نمایش فریم دقیق ویدیو، استخراج موج صوتی واقعی و VAD، و استخراج تک‌کلیکی ترک‌های زیرنویس داخلی فایل‌های MKV/MP4.
- **چیدمان ریسپانسیو دوبعدی ۵-کلاسه (`WindowSizeClass`):** بهینه‌شده برای موبایل عمودی (۳ نمای متمرکز مرور / ترجمه / زمان‌بندی)، موبایل افقی، تبلت عمودی و استودیوی کامل تبلت افقی و دسکتاپ (`840–1199dp` پنل Overlay و `≥1200dp` پنل Push ستون چهارم).
- **آپدیت خودکار داخل برنامه:** بررسی خودکار نسخه جدید هنگام باز شدن برنامه، دانلود با نوار پیشرفت و اجرای مستقیم نصب‌کننده بومی اندروید (`PackageInstaller`) از داخل Rust.
- **امضای ترکیبی پساکوانتومی اندروید (APK Signature Scheme v3.2):** پشتیبانی کامل از کلیدهای **V3.0 Legacy K0 (RSA-4096)**، **V3.2 Hybrid Classical (RSA-4096)** و **V3.2 Hybrid PQC (`ML-DSA`)** همراه با دو فایل `Lineage` برای آپدیت درجا و سازگاری با تمام نسخه‌های اندروید.

---

## جریان کار مترجم

1. **ایمپورت آسان (`Open sub` / `From video`):**
   - انتخاب فایل فیلم (`MP4`, `MKV`, `AVI`, `MOV`, `WebM`, `TS`) و استخراج تک‌کلیکی ترک‌های زیرنویس داخلی MKV.
   - وارد کردن **زیرنویس اصلی / مرجع** (نمایش خودکار بالای کادر ترجمه بر اساس هم‌پوشانی زمانی).
   - وارد کردن **زیرنویس ترجمه‌شده** با تشخیص خودکار فرمت و انکودینگ (`UTF-8`, `UTF-8 BOM`, `UTF-16`, `Windows-1256`).
2. **ترجمه و زمان‌بندی:**
   - نمایش زنده تله‌متری نتفلیکس (`CPS`، طول سطر `CPL`، هم‌پوشانی و VU متر) + پرش سریع بین خطاهای QC.
   - ابزارهای سریع: نیم‌فاصله (`ZWNJ`)، تراز ۲ سطری (`Balance`)، تقسیم (`Split`)، قفل زمان‌بندی، `Undo/Redo` و زمان‌بندی `Mark In / Mark Out`.
3. **خروجی در هر مسیر دلخواه (`Export`):**
   - انتخاب فرمت (`SRT`, `ASS`, `VTT`)، انکودینگ (`UTF-8`, `UTF-8 BOM`, `Windows-1256`)، نشانگرهای RTL پلیرها (`Clean`, `RLM`, `RLE+PDF`)، نام فایل و هر پوشه‌ای روی حافظه.

---

## ساختار پروژه

- [`crates/sub_media`](crates/sub_media/src/lib.rs): هرم موج صوتی ۵-سطحی `SWFM` (`Peak + RMS`)، تشخیص گفتار تطبیقی (VAD) و تشخیص تغییر پلان ۶۴-بینی Chi-Squared (`#![forbid(unsafe_code)]`).
- [`crates/sub_app_core`](crates/sub_app_core/src/lib.rs): منطق چیدمان ۵-کلاسه، لاین‌های نامتقارن `48dp/20dp` هم‌پوشانی، تله‌متری QC، موتور مستقل BiDi و فونت‌ها، و پارس نسخه‌های آپدیت (`#![forbid(unsafe_code)]`).
- [`crates/sub_app_ui`](crates/sub_app_ui/src/lib.rs): پوسته Slint `1.19` مشترک دسکتاپ و اندروید (`media_engine`, `file_io`, `updater_client`).
- [`ui/`](ui/main.slint): صفحات و کامپوننت‌های Slint، آیکون‌های برداری خالص `Path` و پوشه فونت‌های فارسی `ui/fonts/`.
- [`vendor/subs-editor-core`](vendor/subs-editor-core/Cargo.toml): هسته `subcore` و `subbitmap` با پشتیبانی از بیش از ۳۰ فرمت زیرنویس.

---

## ساخت از سورس

### دسکتاپ (Windows / macOS / Linux)
```bash
cargo run --release -p sub_app_ui --bin subs-editor
```

### بررسی Clippy و تست‌های هسته
```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo test --manifest-path vendor/subs-editor-core/Cargo.toml --workspace --all-targets
```

### ساخت APK اندروید (بدون Kotlin/Java)
```bash
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-apk2 --locked
cd crates/sub_app_ui
cargo apk2 build --release --lib --target aarch64-linux-android
```

---

## مجوز

این پروژه تحت مجوز **GNU General Public License v3.0 or later ([`GPL-3.0-or-later`](LICENSE))** منتشر شده است (کاملاً سازگار با لایسنس متن‌باز Slint و بیلد حداقلی LGPL FFmpeg).

</div>
