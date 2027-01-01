use slint::{ModelRc, SharedString, VecModel};

use crate::{GuideChapterData, GuideLessonData};

struct LessonSpec {
    title: &'static str,
    summary: &'static str,
    steps: &'static [&'static str],
    tip: &'static str,
}

struct ChapterSpec {
    number: &'static str,
    title: &'static str,
    subtitle: &'static str,
    lessons: &'static [LessonSpec],
}

const CHAPTERS_FA: &[ChapterSpec] = &[
    ChapterSpec {
        number: "01",
        title: "شروع کار و مدیریت پروژه‌ها",
        subtitle: "باز کردن زیرنویس، استخراج از فیلم، ساخت پروژه جدید و فایل‌های اخیر",
        lessons: &[
            LessonSpec {
                title: "باز کردن زیرنویس یا استخراج از فیلم (MKV / MP4)",
                summary: "می‌توانید فایل زیرنویس جداگانه باز کنید یا زیرنویس‌های داخل خود فیلم را مستقیماً استخراج کنید.",
                steps: &[
                    "در صفحه نخست، کارت «زیرنویس رو باز کن» را بزنید تا پنجره وارد کردن فایل باز شود.",
                    "برای اتصال فیلم، ردیف اول (فایل ویدیو) را بزنید و ویدیوی خود را از حافظه انتخاب کنید. اگر فایل MKV چند ترک زیرنویس داخلی داشته باشد، لیست همه ترک‌ها خودکار نمایش داده می‌شود.",
                    "کنار هر ترک داخلی می‌توانید دکمه Main (برای ویرایش اصلی) یا Ref (به‌عنوان متن مرجع زبان اصلی) را بزنید.",
                    "اگر فایل زیرنویس جداگانه دارید، ردیف دوم را برای زیرنویس مرجع (مثلاً انگلیسی) و ردیف سوم را برای زیرنویس ترجمه‌شده انتخاب کنید و در نهایت «باز کردن در ویرایشگر» را بزنید.",
                ],
                tip: "فرمت‌های SRT، ASS، SSA، VTT، TTML و SBV همراه با انکودینگ‌های UTF-8، UTF-16 و Windows-1256 به‌صورت خودکار تشخیص داده می‌شوند.",
            },
            LessonSpec {
                title: "ساخت زیرنویس جدید از صفر",
                summary: "وقتی می‌خواهید بدون فایل آماده، زیرنویس یک ویدیو را از ابتدا بسازید.",
                steps: &[
                    "در صفحه نخست روی کارت «زیرنویس تازه» بزنید تا یک پروژه خالی با اولین خط آماده ایجاد شود.",
                    "برای دیدن تصویر و موج صدا، منوی همبرگری (سه خط پایین) را باز کنید و از بخش «وارد کردن فیلم و زیرنویس» فقط فایل ویدیو را متصل کنید.",
                    "حالا می‌توانید در تب زمان‌بندی (Timing) خطوط جدید را با دکمه ثبت خط جدید روی صدای فیلم بچینید و ترجمه کنید.",
                ],
                tip: "حتی بدون اتصال ویدیو هم می‌توانید متن زیرنویس را بنویسید و بعداً فیلم را به همان پروژه اضافه کنید.",
            },
            LessonSpec {
                title: "باز کردن مستقیم از فایل‌منیجر، تلگرام و واتس‌اپ (Open With)",
                summary: "می‌توانید روی هر فایل زیرنویس در گوشی ضربه بزنید و مستقیم با Subs Editor باز کنید — بدون نیاز به جستجوی دستی فایل.",
                steps: &[
                    "در فایل‌منیجر گوشی (Files، My Files، ZArchiver)، تلگرام، واتس‌اپ یا بخش دانلودها، روی هر فایل SRT، ASS، SSA، VTT، SBV، SUB، TTML، SMI، LRC، SCC، STL یا PAC ضربه بزنید.",
                    "در پنجره «باز کردن با / Open With» گزینه Subs Editor را انتخاب کنید (یا در پیام‌رسان‌ها گزینه «اشتراک‌گذاری / Share ← Subs Editor» را بزنید).",
                    "فایل بلافاصله داخل ویرایشگر باز می‌شود؛ حتی اگر برنامه از قبل باز باشد، بدون ایجاد پنجره تکراری و پس از ذخیره خودکار کار قبلی، زیرنویس جدید بارگذاری می‌شود.",
                ],
                tip: "اگر فایل از حافظه گوشی باز شده باشد، «ذخیره روی فایل اصلی» به‌طور خودکار فعال است؛ اگر از حافظه موقت پیام‌رسان باشد، می‌توانید با «ذخیره با نام جدید» آن را هر کجا ذخیره کنید.",
            },
            LessonSpec {
                title: "فایل‌های اخیر و ذخیره خودکار",
                summary: "برنامه تغییرات شما را به‌صورت خودکار ذخیره می‌کند تا هنگام بستن برنامه یا جابه‌جایی بین قسمت‌ها چیزی از دست نرود.",
                steps: &[
                    "هر پروژه‌ای که باز می‌کنید همراه با نام ویدیو، تعداد خطوط و درصد پیشرفت ترجمه در بخش «فایل‌های اخیر» ذخیره می‌شود.",
                    "برای ادامه کار روی هر قسمت، کافی است روی ردیف آن در صفحه نخست ضربه بزنید تا دقیقاً از آخرین خطی که ویرایش می‌کردید باز شود.",
                    "برای حذف یک پروژه از فهرست اخیر (بدون پاک شدن فایل اصلی از حافظه گوشی)، ضربدر کنار ردیف آن را بزنید.",
                ],
                tip: "وقتی فایلی را از محیط ویرایشگر به صفحه نخست برمی‌گردانید، نوار «ادامه ویرایش» بالای لیست ظاهر می‌شود تا با یک ضربه به همان کار برگردید.",
            },
        ],
    },
    ChapterSpec {
        number: "02",
        title: "مرور خطوط و کنترل کیفیت",
        subtitle: "پیمایش سریع خطوط، فیلترها، بررسی خطاهای استاندارد و واگردانی",
        lessons: &[
            LessonSpec {
                title: "پیمایش لیست، نمایش دوخطی، قفل موج و پرش سریع (#)",
                summary: "تب مرور (Browse) نمای کلی کل زیرنویس است و با حفظ دقیق محل اسکرول و اتصال اختیاری به تایم‌لاین، مرور فایل‌های طولانی را بسیار سریع می‌کند.",
                steps: &[
                    "با ضربه روی هر خط، آن خط فعال می‌شود و ویدیو و ویوفورم دقیقاً به زمان شروع همان خط می‌روند؛ زیرنویس‌های دوخطی نیز دقیقاً در دو سطر واقعی خوانا نمایش داده می‌شوند.",
                    "برای رفتن مستقیم به ویرایش متن همان خط، روی آیکون مداد کنار کارت بزنید یا به تب «ترجمه» بروید. هنگام بازگشت به تب مرور (یا زدن دکمه Back گوشی)، لیست دقیقاً روی همان خط باقی می‌ماند و به اول برنمی‌گردد.",
                    "دکمه «قفل موج» روی نوار فیلتر (و داخل تنظیمات) تایم‌لاین را به لیست وصل می‌کند: وقتی روشن باشد با پخش یا کشیدن ویوفورم، لیست خودکار به خط زیر خط قرمز می‌رود؛ با خاموش کردن آن می‌توانید آزادانه موج صدا را ببینید بدون اینکه لیست تکان بخورد.",
                    "برای پرش فوری به یک خط خاص (مثلاً خط ۱۹۰۰) یا تایم‌کد، دکمه # در نوار بالا یا شمارنده خط بالای کادر ترجمه را بزنید؛ همچنین کشیدن نوار باریک سمت راست لیست، شماره خط را زنده کنار انگشت نشان می‌دهد.",
                ],
                tip: "از فیلترهای بالای لیست می‌توانید فقط خطوط «ترجمه‌نشده» یا «خطاها» را ببینید و با فلش بالای پلیر ویدیو را جمع کنید تا فضای بیشتری برای لیست باز شود.",
            },
            LessonSpec {
                title: "خطاهای کنترل کیفیت (QC) چه چیزهایی را نشان می‌دهند",
                summary: "برنامه به‌صورت زنده خطوط شما را بر اساس استانداردهای خوانایی (مشابه استاندارد نتفلیکس) بررسی می‌کند.",
                steps: &[
                    "آیکون پرچم در گوشه پایین (یا داخل منوی همبرگری) تعداد خطاهای واقعی مانند سرعت خواندن بالا (CPS)، سطر طولانی‌تر از حد مجاز (CPL)، هم‌پوشانی دو خط یا مدت نمایش خیلی کوتاه را نشان می‌دهد.",
                    "با زدن روی آیکون پرچم، فهرست کامل خطاها همراه با دلیل دقیق هر خطا باز می‌شود و با زدن روی هر مورد، مستقیم به همان خط می‌پرید.",
                    "نوار رنگی باریک کنار هر خط در لیست، وضعیت آن خط را نشان می‌دهد: سبز (استاندارد)، زرد (هشدار) و قرمز (نیاز به اصلاح).",
                ],
                tip: "تعداد خطوط ترجمه‌نشده جدا از خطاهای QC نمایش داده می‌شود تا خطاهای فنی لابه‌لای خطوط خالی گم نشوند.",
            },
            LessonSpec {
                title: "واگردانی و بازانجام (Undo / Redo)",
                summary: "تمام تغییرات شما در تاریخچه ثبت می‌شوند تا با خیال راحت ویرایش کنید.",
                steps: &[
                    "دکمه‌های برگشت و جلو در نوار بالای ویرایشگر، آخرین ویرایش‌ها (تغییر زمان، جابه‌جایی روی ویوفورم، شیفت دسته‌ای، استایل‌دهی یا حذف) را مرحله‌به‌مرحله برمی‌گردانند.",
                    "عملیات سنگین مثل جابه‌جایی کل یک خط روی ویوفورم یا تغییر زمان کل فایل، همگی در یک مرحله واحد ثبت می‌شوند و با یک بار زدن برگشت، کامل به حالت قبل برمی‌گردند.",
                ],
                tip: "اگر به‌اشتباه خطی را روی تایم‌لاین تکان دادید یا شیفت اشتباه زدید، بلافاصله دکمه Undo را بزنید.",
            },
        ],
    },
    ChapterSpec {
        number: "03",
        title: "ترجمه دوزبانه و ابزارهای متن",
        subtitle: "کار با متن مرجع، نیم‌فاصله فارسی، تراز ۲ سطر و مدیریت RTL/LTR",
        lessons: &[
            LessonSpec {
                title: "ترجمه پشت‌سرهم همراه با متن مرجع",
                summary: "تب ترجمه (Translate) برای تایپ سریع و پیوسته دیالوگ‌ها بدون بستن کیبورد طراحی شده است.",
                steps: &[
                    "اگر فایل مرجع (مثلاً انگلیسی) را متصل کرده باشید، متن اصلی هر خط دقیقاً بالای کادر ترجمه فارسی نمایش داده می‌شود تا چشم شما مدام جابه‌جا نشود.",
                    "در بالا و پایین کادر، پیش‌نمایش کوتاه خط قبلی و خط بعدی را می‌بینید تا پیوستگی گفتگو و لحن شخصیت‌ها را گم نکنید.",
                    "برای رفتن به خط بعدی یا قبلی از دکمه‌های قبلی/بعدی در نوار ابزار استفاده کنید؛ ویدیو هم هم‌زمان روی همان دیالوگ می‌رود.",
                    "اگر می‌خواهید متن مرجع را به‌عنوان پایه داخل کادر ترجمه بیاورید (مثلاً برای اسامی یا زمان‌بندی)، دکمه کپی از مرجع را بزنید.",
                ],
                tip: "در بالای کادر ترجمه می‌توانید نوار سبز/زرد/قرمز سرعت خواندن (CPS) و تعداد کاراکتر هر سطر را زنده ببینید.",
            },
            LessonSpec {
                title: "نیم‌فاصله (ZWNJ)، Enter مستقیم، تراز ۲ سطر و اصلاح املایی",
                summary: "نوار ابزار سریع زیر کادر ترجمه همراه با کنترل اصلاح املایی کیبورد، تایپ سریع و دقیق فارسی را بدون مزاحمت ممکن می‌کند.",
                steps: &[
                    "برای رفتن به سطر دوم در همان زیرنویس، کافی است مستقیماً دکمه Enter (↵) کیبورد را در هر نقطه‌ای از جمله بزنید؛ دکمه تراز ۲ سطر (Balance) هم به‌عنوان کمک خودکار در دسترس است.",
                    "اگر کیبورد گوشی هنگام تایپ اسامی شخصیت‌ها یا لحن محاوره‌ای کلمات را خودکار عوض می‌کند، در «تنظیمات» گزینه «اصلاح خودکار غلط املایی کیبورد» را خاموش (پیش‌فرض) یا در صورت تمایل روشن کنید.",
                    "دکمه ZWNJ یک نیم‌فاصله استاندارد فارسی درج می‌کند تا کلماتی مثل «می‌روم» یا «زیرنویس‌ها» بدون شکستگی زشت نمایش داده شوند.",
                    "دکمه تقسیم (Split) یک خط طولانی را از میانه به دو خط مجزا تبدیل می‌کند و دکمه افزودن (+) بلافاصله بعد از خط فعلی زیرنویس جدید می‌سازد.",
                ],
                tip: "در حالت کد خام (</>) اصلاح خودکار کیبورد همیشه غیرفعال می‌ماند تا تگ‌های HTML/ASS به‌هم نریزند؛ برای خوانایی بهتر هر زیرنویس را زیر ۲ سطر و ۴۲ کاراکتر نگه دارید.",
            },
            LessonSpec {
                title: "مدیریت جهت متن (RTL / LTR) مستقل از زبان برنامه",
                summary: "می‌توانید رابط کاربری برنامه را روی انگلیسی بگذارید ولی همچنان زیرنویس فارسی را با تراز راست‌به‌چپ استاندارد ترجمه کنید.",
                steps: &[
                    "زبان منوهای برنامه را از صفحه نخست (دکمه FA/EN) یا بخش تنظیمات تغییر دهید.",
                    "جهت نمایش متن زیرنویس به‌صورت خودکار از روی حروف فارسی یا انگلیسی هر خط تشخیص داده می‌شود.",
                    "در صورت نیاز می‌توانید از دکمه جهت متن (Auto / RTL / LTR) در تب ترجمه، جهت کادر ویرایش را دستی قفل کنید.",
                ],
                tip: "موقع گرفتن خروجی نهایی (Export) نیز می‌توانید حالت درج کاراکترهای RTL را برای سازگاری با پلیرهای قدیمی یا تلویزیون‌ها انتخاب کنید.",
            },
            LessonSpec {
                title: "شبیه‌سازی نمایش علائم نگارشی فارسی در پلیرها (- ، ؟ ، .)",
                summary: "در بیش از ۹۹٪ پلیرهای ویدیویی (مثل MX Player، VLC و تلویزیون‌ها) خطوط فارسی با جهت پایه چپ‌به‌راست رندر می‌شوند و علامت‌هایی مثل خط تیره (-) یا علامت سؤال (؟) به دو طرف مخالف خط می‌پرند.",
                steps: &[
                    "از منوی همبرگری (گزینه «نمایش علائم (پلیرها)») یا از تنظیمات ← تب فونت، این حالت را هر زمان خواستید روشن یا خاموش کنید.",
                    "وقتی روشن باشد، روی پیش‌نمایش زنده ویدیو، لیست مرور و نوار «نمای واقعی در پلیرها» زیر کادر ترجمه، دقیقاً همان شکل نهایی قرارگیری - و ؟ و . در پلیرهای رایج را می‌بینید.",
                    "این گزینه صرفاً نمایشی است و هیچ‌وقت متن ذخیره‌شده یا کادر تایپ شما را دستکاری نمی‌کند.",
                ],
                tip: "اگر به‌صورت عادتی خط تیره را انتهای خط می‌گذارید تا در پلیرها اول خط دیده شود، با روشن کردن این گزینه همان لحظه حین تایپ مطمئن می‌شوید خروجی نهایی در پلیرها کاملاً درست دیده می‌شود.",
            },
        ],
    },
    ChapterSpec {
        number: "04",
        title: "پلیر ویدیو و پیش‌نمایش زنده",
        subtitle: "پخش پیوسته ویدیو و صدا، تغییر سرعت و رندر لحظه‌ای استایل‌ها",
        lessons: &[
            LessonSpec {
                title: "پلیر سخت‌افزاری MediaCodec + FFmpeg و تنظیم کیفیت پخش",
                summary: "موتور هیبریدی برنامه روی اندروید ویدیو را با تراشه سخت‌افزاری گوشی (MediaCodec) دیکد می‌کند تا تصویر کاملاً شفاف و مصرف CPU و باتری بسیار پایین بماند.",
                steps: &[
                    "دکمه پخش (Play) ویدیو و صدا را با ساعت سخت‌افزاری صدا (AudioTimestamp) هماهنگ پخش می‌کند؛ در صورت نیاز برای کدک‌ها یا ویدیوهای خاص، برنامه خودکار روی FFmpeg 9.1 سوییچ می‌کند.",
                    "در «تنظیمات» می‌توانید کیفیت پخش ویدیو را بین اقتصادی (480p · 20fps)، HD پیشنهادی (720p · 24fps) و عالی (960p · 30fps) انتخاب کنید و نام موتور فعال (سخت‌افزاری یا نرم‌افزاری) را زنده ببینید.",
                    "دکمه 2s شما را دقیقاً ۲ ثانیه به عقب برمی‌گرداند، Play Cue فقط بازه خط فعال را پخش می‌کند و با زدن دکمه سرعت (1.0x) پنل انتخاب سرعت از 0.5x تا 5x (با پله‌های دقیق 0.25x و حفظ خودکار تُن اصلی صدا بدون تغییر زیر و بمی) باز می‌شود.",
                    "هنگام قفل شدن یا خاموش و روشن شدن صفحه گوشی، پخش به‌طور ایمن متوقف و کل رابط کاربری و تصویر پس از بازگشت صفحه بدون به‌هم‌ریختگی بازیابی می‌شوند.",
                ],
                tip: "در تب ترجمه که ویوفورم دیده نمی‌شود، رندر ویوفورم خودکار متوقف می‌ماند تا مصرف CPU و باتری گوشی به حداقل برسد.",
            },
            LessonSpec {
                title: "پیش‌نمایش لحظه‌ای متن، استایل و مرز دقیق خطوط چسبیده",
                summary: "هر تغییری که در متن، رنگ یا موقعیت زیرنویس می‌دهید همان لحظه روی فریم ویدیو دیده می‌شود.",
                steps: &[
                    "حین تایپ در تب ترجمه یا تغییر رنگ و موقعیت (\\an1 تا \\an9)، لایه زیرنویس روی ویدیو بی‌درنگ به‌روزرسانی می‌شود.",
                    "اگر دو زیرنویس دقیقاً به هم چسبیده باشند (مثلاً پایان اولی و شروع دومی هر دو 04:13,277 باشد)، طبق استاندارد بازه [start, end) در آن لحظه فقط خط دوم نمایش داده می‌شود و روی هم نمی‌افتند.",
                    "تنها زمانی که دو زیرنویس واقعاً هم‌پوشانی زمانی داشته باشند، هر دو هم‌زمان با موقعیت واقعی خود روی تصویر رندر می‌شوند.",
                ],
                tip: "فونت انتخابی شما در تنظیمات دقیقاً در همین پیش‌نمایش زنده روی ویدیو اعمال می‌شود.",
            },
            LessonSpec {
                title: "پخش آنلاین از لینک (چک آنلاین بدون دانلود کامل)",
                summary: "می‌توانید به‌جای فایل محلی، لینک مستقیم ویدیو یا استریم HLS را وارد کنید تا ویدیو لحظه‌ای پخش و بررسی شود.",
                steps: &[
                    "در پنجره «وارد کردن فیلم و زیرنویس»، روی گزینه «لینک آنلاین» در بخش ۱ بزنید و لینک ویدیو را پیست کنید.",
                    "لینک‌های مستقیم (MP4، MKV، WebM، MOV، AVI، TS)، استریم‌های HLS (.m3u8)، و لینک اشتراک Google Drive، Dropbox، OneDrive و Pixeldrain پشتیبانی می‌شوند.",
                    "برای سرورهای دارای محدودیت دسترسی، بخش «هدرها» را باز کنید و Referer، Cookie یا User-Agent دلخواه را وارد نمایید.",
                    "برای صرفه‌جویی در حجم اینترنت، در حالت پخش آنلاین به‌جای دانلود کل فیلم فقط موج صدای ۲۰ ثانیه قبل و بعد از خط قرمز (±20s) روی همان بلوک‌های کش‌شده ساخته می‌شود و با دکمه ±20s روی تایم‌لاین قابل خاموش/روشن کردن است.",
                ],
                tip: "پروکسی داخلی برنامه با Rust و rustls لینک‌های HTTPS، ریدایرکت‌ها و درخواست‌های Range (جلو و عقب بردن سریع) را امن و بدون دانلود کل فایل مدیریت می‌کند.",
            },
        ],
    },
    ChapterSpec {
        number: "05",
        title: "ویوفورم و زمان‌بندی دقیق",
        subtitle: "خط وسط ثابت، پیمایش ویوفورم، جابه‌جایی زیرنویس، چسبندگی و Mark In/Out",
        lessons: &[
            LessonSpec {
                title: "ویوفورم HD با خط قرمز وسط ثابت و پیمایش ۱:۱",
                summary: "ویوفورم استودیویی برنامه با دقت ۲۵۰ هرتز (۴ میلی‌ثانیه)، موج علامت‌دار واقعی و رزولوشن ۱:۱ صفحه گوشی (مشابه Subtitle Edit) زیر خط قرمز وسط حرکت می‌کند.",
                steps: &[
                    "انگشت خود را روی فضای خالی ویوفورم، نوار خط‌کش بالای آن یا روی هر زیرنویس غیرفعال بکشید تا کل ویوفورم روان به چپ و راست برود.",
                    "عدد قرمز روی خط وسط، زمان دقیق لحظه‌ای را تا ۳ رقم اعشار (میلی‌ثانیه) نشان می‌دهد و فریم ویدیو هم هم‌زمان آپدیت می‌شود.",
                    "اگر ویدیو در حال پخش باشد و ویوفورم را بکشید، پخش موقتاً مکث می‌کند و به‌محض رها کردن انگشت، از زمان جدید ادامه می‌یابد.",
                    "نرمال‌سازی سراسری کل فیلم باعث می‌شود بخش‌های ساکت واقعاً تخت بمانند و قله‌های دیالوگ با وضوح بالا و بدون پرش دیده شوند.",
                ],
                tip: "با روشن کردن «قفل موج» در تب مرور، هنگام کشیدن ویوفورم یا پخش فیلم لیست پایین صفحه هم خودکار همراه با خط قرمز جلو می‌رود؛ با خاموش کردنش انتخاب خط شما ثابت می‌ماند تا راحت با In و Out زمان آن را تنظیم کنید.",
            },
            LessonSpec {
                title: "انتخاب، جابه‌جایی کل خط و تغییر شروع/پایان",
                summary: "تمام کارهای زمان‌بندی مستقیماً با لمس روی خود بلوک‌های ویوفورم انجام می‌شود.",
                steps: &[
                    "برای فعال کردن هر زیرنویس دیگر روی ویوفورم، یک ضربه کوتاه روی بلوک آبی/بنفش آن بزنید تا همان‌جا بدون پرش صفحه طلایی شود.",
                    "برای عقب و جلو بردن کل جای زیرنویس (بدون تغییر مدت نمایش)، انگشت را روی وسط بلوک طلایی (محل نشانگر سه‌خطی |||) بگذارید و به چپ یا راست بکشید.",
                    "برای تغییر زمان شروع یا زمان پایان، دستگیره طلایی لبه چپ یا راست بلوک فعال را بکشید. هنگام جابه‌جایی یا تغییر اندازه، ویوفورم و خط قرمز وسط کاملاً ثابت می‌مانند.",
                    "در حالت عادی هر بلوک تمام ارتفاع ویوفورم را می‌گیرد و فقط زمانی که دو زیرنویس هم‌پوشانی داشته باشند، همان دو خط به‌صورت دوطبقه بالا و پایین هم دیده می‌شوند.",
                ],
                tip: "اگر خط فعلی خیلی پهن است و می‌خواهید ویوفورم را جابه‌جا کنید، کافی است انگشت را روی نوار خط‌کش بالای ویوفورم بکشید.",
            },
            LessonSpec {
                title: "چسبندگی آهنربایی (Cut Snap و Speech VAD)",
                summary: "گزینه‌های چسبندگی باعث می‌شوند لبه‌های زیرنویس دقیقاً سر نقطه‌های درست قفل شوند.",
                steps: &[
                    "هنگام کشیدن کل زیرنویس یا لبه‌های آن، ابتدا و انتهای بلوک به‌صورت خودکار به خط قرمز وسط می‌چسبد تا دقیقاً سر فریم دلخواهتان تراز شود.",
                    "با فعال بودن Speech VAD (نوار سبز پایین ویوفورم)، لبه‌ها به شروع و پایان صحبت گوینده چسبندگی پیدا می‌کنند.",
                    "با فعال بودن Cut Snap، لبه‌ها به نقاط تغییر پلان تصویر (خطوط عمودی زرد) و فاصله استاندارد با خط مجاور می‌چسبند.",
                ],
                tip: "هر زمان خواستید تنظیم کاملاً آزاد و بدون چسبندگی انجام دهید، کافی است دکمه‌های Cut Snap یا Speech VAD را موقتاً خاموش کنید.",
            },
            LessonSpec {
                title: "دکمه‌های میلی‌ثانیه‌ای، In/Out، Mark In و قفل زمان‌بندی",
                summary: "علاوه بر لمس ویوفورم، کنترل‌های عددی دقیق نیز زیر تایم‌لاین در دسترس هستند.",
                steps: &[
                    "دکمه‌های -500، -100، +100 و +500 زمان شروع (Start) یا پایان (End) خط فعال را با دقت میلی‌ثانیه‌ای جلو یا عقب می‌برند.",
                    "دکمه In زمان شروع و دکمه Out زمان پایان خط فعال را دقیقاً روی موقعیت فعلی خط قرمز وسط تنظیم می‌کند.",
                    "برای زمان‌بندی سریع از صفر حین پخش فیلم، سر شروع جمله دکمه «ثبت خط جدید» (Mark In) و سر پایان جمله دوباره همان دکمه (Mark Out) را بزنید.",
                    "اگر فقط مشغول ترجمه هستید و نمی‌خواهید زمان‌ها سهواً تغییر کنند، گزینه «قفل زمان‌بندی» را از منوی همبرگری روشن کنید.",
                ],
                tip: "در حالت قفل زمان‌بندی، کشیدن انگشت در هر جای ویوفورم فقط صفحه را پیمایش می‌کند و هیچ زیرنویسی تکان نمی‌خورد.",
            },
        ],
    },
    ChapterSpec {
        number: "06",
        title: "استایل‌دهی و استایل‌های ASS",
        subtitle: "سپر تگ (Tag Shield)، ویرایشگر استایل ASS و استایل‌دهی دسته‌ای هوشمند",
        lessons: &[
            LessonSpec {
                title: "استایل‌دهی بدون به‌هم‌ریختگی متن (Tag Shield)",
                summary: "برای جلوگیری از پرش مکان‌نما و شلوغ شدن متن فارسی با کدهای HTML و ASS، برنامه تگ‌ها را پشت صحنه مدیریت می‌کند.",
                steps: &[
                    "در تب ترجمه، نوار ابزار استایل به شما اجازه می‌دهد رنگ متن، ایتالیک، بُلد، زیرخط و موقعیت ۹گانه (\\an1 تا \\an9) را فقط با یک ضربه اعمال کنید.",
                    "در این حالت شما داخل کادر فقط متن تمیز فارسی را می‌بینید و کدهای تگ هنگام ذخیره به‌صورت دقیق روی خط اعمال می‌شوند.",
                    "اگر خطی چند رنگ متفاوت در یک سطر دارد یا خودتان می‌خواهید کدهای خام را ببینید، دکمه </> را بزنید تا حالت کد خام فعال شود.",
                    "در صورت وجود تگ باز یا خراب در فایل ورودی، دکمه تعمیر تگ به‌صورت خودکار آن را اصلاح می‌کند.",
                ],
                tip: "اگر گزینه وراثت خودکار استایل مرجع روشن باشد، رنگ و موقعیت خط انگلیسی هنگام ترجمه خودکار به خط فارسی منتقل می‌شود.",
            },
            LessonSpec {
                title: "مدیریت استایل‌های ASS و پیش‌نمایش ۱۶:۹",
                summary: "برای زیرنویس‌های حرفه‌ای ASS می‌توانید استایل‌های اختصاصی بسازید و روی خطوط مختلف اعمال کنید.",
                steps: &[
                    "منوی همبرگری را باز کنید و وارد «استایل‌های ASS و استایل‌دهی دسته‌ای» شوید.",
                    "از چیپ‌های بالای صفحه می‌توانید با یک ضربه استایل‌های آماده مثل Sign (تابلو در بالای تصویر)، Lyrics (متن آهنگ) یا Thought (فکر شخصیت) را بسازید یا استایل جدید تعریف کنید.",
                    "با زدن دکمه ویرایش هر استایل، می‌توانید فونت، سایز، رنگ اصلی، رنگ حاشیه، ضخامت کادر، سایه، کادر مات و موقعیت ۹گانه را همراه با پیش‌نمایش زنده ۱۶:۹ تنظیم کنید.",
                ],
                tip: "خروجی گرفتن با فرمت ASS تمامی این استایل‌ها، رنگ‌ها و موقعیت‌ها را با حفظ کامل جزئیات ذخیره می‌کند.",
            },
            LessonSpec {
                title: "استایل‌دهی دسته‌ای هوشمند (Bulk Styling)",
                summary: "به‌جای ویرایش تک‌تک خطوط، استایل را یکجا روی گروه‌های مشخص اعمال کنید.",
                steps: &[
                    "در پنجره استایل‌ها به تب «استایل‌دهی دسته‌ای هوشمند» بروید.",
                    "می‌توانید یکجا روی همه خطوط آهنگ (دارای علامت ♪)، خطوط تابلو، یادداشت‌های داخل پرانتز یا همه خطوط ایتالیک استایل مشخصی اعمال کنید.",
                    "گزینه «کپی هوشمند از مرجع» رنگ‌ها و موقعیت‌های فایل انگلیسی را روی خطوط ترجمه‌شده فارسی منتقل می‌کند، و گزینه «تعمیر کل تگ‌ها» کل فایل را یکجا پاک‌سازی می‌کند.",
                ],
                tip: "اگر از نتیجه کار راضی نبودید، کل استایل‌دهی دسته‌ای با یک ضربه Undo به‌طور کامل به حالت قبل برمی‌گردد.",
            },
        ],
    },
    ChapterSpec {
        number: "07",
        title: "شیفت، جستجو و ابزارهای ویدیو",
        subtitle: "هماهنگ‌سازی کل فایل، تبدیل FPS، جستجوی Regex، ریماکس و سافت‌ساب چندزبانه",
        lessons: &[
            LessonSpec {
                title: "شیفت زمانی، تبدیل FPS و رفع هم‌پوشانی",
                summary: "اگر زیرنویس با نسخه فیلم شما هماهنگ نیست، با ابزار شیفت و سینک در چند ثانیه تنظیمش کنید.",
                steps: &[
                    "از منوی همبرگری یا دکمه «شیفت و سینک» در تب زمان‌بندی وارد پنجره هماهنگ‌سازی شوید.",
                    "محدوده اعمال را انتخاب کنید: کل فایل، از خط فعلی تا انتها، یا فقط خط فعال.",
                    "با دکمه‌های آماده یا وارد کردن عدد میلی‌ثانیه دلخواه، زیرنویس را به جلو یا عقب ببرید.",
                    "برای اختلاف سرعت نسخه فیلم (مثلاً 23.976 به 25 فریم)، از بخش تبدیل FPS استفاده کنید. همچنین می‌توانید با یک ضربه هم‌پوشانی‌های کل فایل را رفع یا دو خط پیاپی را ادغام کنید.",
                ],
                tip: "اگر فقط از وسط فیلم به بعد زیرنویس عقب افتاده (مثلاً به‌خاطر حذف تیتراژ)، روی اولین خط ناهماهنگ بروید و محدوده را روی «از اینجا تا انتها» بگذارید.",
            },
            LessonSpec {
                title: "جستجو و جایگزینی پیشرفته (Find & Replace / Regex)",
                summary: "پیدا کردن سریع واژه‌ها، اصلاح یکدستی اسامی شخصیت‌ها و پاک‌سازی با الگوهای Regex.",
                steps: &[
                    "آیکون ذره‌بین در نوار بالا یا گزینه جستجو در منوی همبرگری را بزنید.",
                    "عبارت مورد نظر را در کادر جستجو بنویسید تا تمام خطوط منطبق همراه با شماره خط و زمان نمایش داده شوند.",
                    "با زدن روی هر نتیجه، مستقیم به همان خط می‌پرید؛ همچنین می‌توانید کلمه جایگزین وارد کنید و پیش‌نمایش قبل و بعد تغییرات را ببینید و یکجا اعمال کنید.",
                    "با روشن کردن گزینه Regex، الگوهای پیشرفته‌تر (مانند حذف متن داخل کروشه یا اصلاح فاصله‌ها) قابل اجراست.",
                ],
                tip: "برای یکدست کردن املای نام شخصیت‌ها در کل قسمت، پیش‌نمایش تغییرات را چک کنید و سپس جایگزینی را بزنید.",
            },
            LessonSpec {
                title: "حذف دسته‌ای و انتخابی خطوط",
                summary: "پاک کردن یکجای یک بازه از خطوط (مثلاً خط ۱۰۰ تا ۱۵۰) یا انتخاب خط‌به‌خط با تیک زدن در یک مرحله قابل بازگشت.",
                steps: &[
                    "منوی همبرگری را باز کنید و «حذف دسته‌ای خطوط» را بزنید.",
                    "در تب «حذف بازه‌ای»، شماره خط شروع و پایان را وارد کنید تا تعداد خطوط حذفی و پیش‌نمایش اولین و آخرین خط بازه پیش از حذف نمایش داده شود.",
                    "در تب «انتخاب خط‌به‌خط» می‌توانید خطوط دلخواه را تکی تیک بزنید، با فیلتر جستجو کنید، یک بازه به انتخاب‌ها اضافه کنید یا تیک‌های بازه را قبل از حذف بازبینی کنید.",
                    "با زدن دکمه حذف، تمام خطوط انتخاب‌شده در یک مرحله پاک می‌شوند و در صورت اشتباه با یک ضربه Undo همگی برمی‌گردند.",
                ],
                tip: "در فایل‌های طولانی (هزاران خط) صفحه‌بندی سریع و دکمه «انتخابی‌ها» کمک می‌کند پیش از حذف فقط خطوط تیک‌خورده را چک کنید.",
            },
            LessonSpec {
                title: "ابزارهای ویدیو: ریماکس، سافت‌ساب چندزبانه و حالت ترکیبی",
                summary: "با استفاده از موتور داخلی FFmpeg 9.1 بدون افت کیفیت و بسیار سریع روی فایل‌های ویدیویی کار کنید.",
                steps: &[
                    "از صفحه نخست یا منوی همبرگری وارد «ابزارهای ویدیو» شوید و فایل ویدیوی اصلی را انتخاب کنید.",
                    "در حالت «ریماکس»، ظرف ویدیو را بین MKV، MP4، MOV یا TS بدون کدگذاری مجدد (-c copy) و در چند ثانیه تغییر می‌دهید.",
                    "در حالت «چسباندن زیرنویس (سافت‌ساب)»، می‌توانید هم‌زمان یک یا چند فایل زیرنویس (یا پروژه فعلی ویرایشگر) را اضافه کنید، زبان و عنوان هر ترک را تعیین کنید و یکی را به‌عنوان پیش‌فرض بگذارید.",
                    "در حالت ترکیبی، تغییر فرمت ظرف ویدیو و اضافه کردن چند زیرنویس هر دو در یک مرحله سریع و بدون افت کیفیت انجام می‌شوند.",
                ],
                tip: "چون ویدیو و صدا مستقیم کپی می‌شوند، کیفیت اصلی تصویر ۱۰۰٪ دست‌نخورده می‌ماند و پردازش یک فیلم چندگیگابایتی معمولاً چند ثانیه طول می‌کشد.",
            },
        ],
    },
    ChapterSpec {
        number: "08",
        title: "خروجی، فونت‌ها و بروزرسانی",
        subtitle: "ذخیره استاندارد در حافظه، فونت جداگانه برای فارسی و انگلیسی و آپدیت داخل برنامه",
        lessons: &[
            LessonSpec {
                title: "ذخیره مستقیم روی فایل اصلی و خروجی فایل جدید (Save / Export)",
                summary: "می‌توانید تغییرات را مستقیم روی همان فایل زیرنویسی که باز کرده‌اید اعمال کنید یا با فرمت و نام جدید خروجی بگیرید.",
                steps: &[
                    "برای ذخیره فوری روی همان فایل بازشده (با حفظ فرمت و انکودینگ اصلی)، از منوی همبرگری گزینه «ذخیره تغییرات (فایل اصلی)» یا در بالای پنجره ذخیره و خروجی کارت «ذخیره مستقیم روی فایل اصلی» را بزنید (در دسکتاپ کلید Ctrl+S نیز همین کار را می‌کند).",
                    "برای ساخت یک کپی یا فایل جدید (SRT، ASS، VTT یا TXT قابل کپی)، گزینه «خروجی فایل جدید» را بزنید، فرمت، انکودینگ (UTF-8، UTF-8 BOM یا Windows-1256)، حالت علامت‌های RTL، نام فایل و پوشه مقصد را مشخص کنید.",
                    "اگر پروژه جدید ساخته‌اید یا فقط زیرنویس مرجع انگلیسی باز کرده‌اید، زدن «ذخیره» هرگز فایل مرجع را بازنویسی نمی‌کند و پنجره انتخاب مسیر جدید را باز می‌کند.",
                ],
                tip: "نقطه نارنجی کنار نام فایل در نوار بالا نشان می‌دهد تغییرات ذخیره‌نشده روی فایل اصلی دارید؛ پس از ذخیره مستقیم، این نشانگر محو می‌شود.",
            },
            LessonSpec {
                title: "تنظیمات فونت، پلیر، کیبورد و دکمه بازگشت اندروید",
                summary: "تمام ترجیحات شخصی شما برای فونت، کیفیت پلیر، اصلاح املایی کیبورد و قفل موج به‌صورت دائمی ذخیره می‌شوند.",
                steps: &[
                    "از نوار پایین صفحه نخست یا منوی همبرگری وارد «تنظیمات» شوید.",
                    "فونت فارسی (وزیرمتن و فونت‌های همراه برنامه) و فونت انگلیسی را جداگانه انتخاب کنید؛ تغییر زبان منوها روی فونت زیرنویس شما تاثیری ندارد.",
                    "گزینه‌های «سبک رابط کاربری» (سوییچ آنی و ایزوله بین ظاهر کلاسیک پیش‌فرض و ظاهر مدرن شناور با نوار کپسولی، پنجره‌های کشویی از پایین، تم ذغالی و ۴ رنگ تأکید زمردی/نیلی/آبی یخی/کهربایی)، تم تیره یا روشن ملایم، اندازه نوشته‌ها (1.0× / 1.12× / 1.24×)، جابه‌جایی بخش‌ها، «حرکت خودکار لیست همراه با تایم‌لاین»، «اصلاح خودکار غلط املایی کیبورد» و «کیفیت پخش ویدیو (480p / 720p / 960p)» همگی ذخیره می‌شوند.",
                    "دکمه بازگشت (Back) گوشی مرحله‌به‌مرحله عمل می‌کند: ابتدا پنجره‌ها و منوهای باز را می‌بندد، سپس از تب ترجمه/زمان به مرور برمی‌گردد (با حفظ دقیق محل اسکرول)، بعد به صفحه پروژه‌ها می‌رود و با دو بار زدن از برنامه خارج می‌شود.",
                ],
                tip: "برای گوشی‌های با حافظه یا پردازنده ضعیف‌تر، انتخاب حالت «اقتصادی 480p» در تنظیمات کمترین مصرف باتری را دارد و حالت «HD 720p» بهترین تعادل کیفیت و سرعت است.",
            },
            LessonSpec {
                title: "بروزرسانی خودکار داخل برنامه",
                summary: "هر زمان نسخه جدیدی در گیت‌هاب منتشر شود، بدون نیاز به مراجعه دستی به مرورگر می‌توانید آن را نصب کنید.",
                steps: &[
                    "به‌صورت پیش‌فرض هر بار هنگام اجرای برنامه، وجود نسخه جدید بررسی می‌شود و در صورت انتشار نسخه تازه، نوار اعلان در صفحه نخست ظاهر می‌شود.",
                    "همچنین در بخش تنظیمات یا پنجره «درباره برنامه» می‌توانید هر لحظه دکمه «بررسی بروزرسانی» را بزنید.",
                    "با زدن دکمه دانلود و نصب، بسته سازگار با پردازنده گوشی شما دریافت شده و پنجره نصب اندروید برای آپدیت مستقیم روی نسخه فعلی (بدون پاک شدن پروژه‌ها) باز می‌شود.",
                ],
                tip: "اگر هنگام دانلود به مشکل اتصال برخوردید، کافی است اینترنت یا فیلترشکن را چک کنید و دوباره بزنید؛ فایل دانلودشده کش می‌شود تا مجدد دانلود نشود.",
            },
        ],
    },
];

const CHAPTERS_EN: &[ChapterSpec] = &[
    ChapterSpec {
        number: "01",
        title: "Getting Started & Projects",
        subtitle: "Opening subtitles, MKV track extraction, new projects, and recent files",
        lessons: &[
            LessonSpec {
                title: "Open a Subtitle or Extract Tracks from MKV / MP4",
                summary: "Load standalone subtitle files or pull embedded subtitle tracks directly out of a video container.",
                steps: &[
                    "On the Home screen, tap Open Subtitle to open the Import sheet.",
                    "To attach a video, tap row 1 (Video file) and select your MKV or MP4. If the video contains embedded subtitle tracks, every track is listed automatically.",
                    "Tap Main next to any track to edit it, or Ref to load it as your bilingual reference track.",
                    "For external subtitle files, pick a reference subtitle in row 2 and your translation file in row 3, then tap Open in Editor.",
                ],
                tip: "SRT, ASS, SSA, VTT, TTML, and SBV files with UTF-8, UTF-16, or Windows-1256 encodings are detected automatically.",
            },
            LessonSpec {
                title: "Start a Fresh Subtitle from Scratch",
                summary: "Create a clean project when spotting and writing subtitles from zero.",
                steps: &[
                    "Tap New Subtitle on the Home screen to create an empty project with one starter cue.",
                    "Open the navigation drawer and choose Import Video & Subtitles to attach only your video file for frames and audio waveform.",
                    "Switch to the Timing tab to spot new cues live against the audio waveform.",
                ],
                tip: "You can start drafting text without a video attached and link the video file later at any time.",
            },
            LessonSpec {
                title: "Open Directly from Files, Telegram & WhatsApp (Open With)",
                summary: "Tap any subtitle file anywhere on Android to launch it directly in Subs Editor without browsing manually.",
                steps: &[
                    "In Files, My Files, ZArchiver, Telegram, WhatsApp, or Downloads, tap any SRT, ASS, SSA, VTT, SBV, SUB, TTML, SMI, LRC, SCC, STL, or PAC subtitle file.",
                    "Choose Subs Editor from Android's Open With chooser (or use Share -> Subs Editor from messaging apps).",
                    "The file opens straight into the Editor; if Subs Editor is already running, your previous edits are autosaved and the new file loads cleanly without duplicate windows.",
                ],
                tip: "Local storage files support direct in-place Save right away; messenger attachments can be exported anywhere via Save As.",
            },
            LessonSpec {
                title: "Recent Projects & Background Autosave",
                summary: "Edits are saved automatically in the background so switching episodes never loses work.",
                steps: &[
                    "Every opened project is tracked under Recent Files with its linked video, cue count, and translation progress.",
                    "Tap any recent entry to reopen right where you left off.",
                    "Tap the close icon on a recent row to remove it from the list without deleting your original file on disk.",
                ],
                tip: "Returning to the Home screen while a project is active displays a quick Resume strip at the top.",
            },
        ],
    },
    ChapterSpec {
        number: "02",
        title: "Browse & Quality Control (QC)",
        subtitle: "Navigating cues, filters, live Netflix QC diagnostics, and Undo/Redo",
        lessons: &[
            LessonSpec {
                title: "Cue List, 2-Line Rows, Timeline Follow & Go-to-Line (#)",
                summary: "The Browse tab displays your full subtitle list with true 2-line preview rows, preserved scroll position across tabs, and optional timeline auto-follow.",
                steps: &[
                    "Tap any cue row to select it and align the video and waveform to its start time; multi-line cues display cleanly on 2 real lines instead of flattened text.",
                    "Tap the edit pencil or switch to Translate to edit text. Returning to Browse (or pressing Android Back) always keeps your exact scroll position without resetting to line #1.",
                    "Tap the Follow pill on the filter bar (or toggle it in Settings) to link the timeline to the list: when ON, playing or panning the waveform automatically highlights and scrolls to the active cue; turn it OFF to browse independently.",
                    "Tap # in the top bar (or the cue pill in Translate) to jump straight to any line number (e.g. 1900) or MM:SS timecode, or drag the slim scrollbar to scrub with a live #line indicator.",
                ],
                tip: "Use the filter pills to focus on Untranslated lines or QC Issues, and tap the collapse chevron to fold the video stage for extra list space.",
            },
            LessonSpec {
                title: "Understanding Quality Control (QC) Issues",
                summary: "Every line is checked in real time against reading-speed and timing standards.",
                steps: &[
                    "The flag badge at the bottom corner (or in the drawer) shows real technical issues: high CPS reading speed, lines exceeding max CPL, overlapping cues, or too-short durations.",
                    "Tap the flag badge to inspect the full issue list and jump directly to any flagged cue.",
                    "The slim side bar on each row marks status at a glance: green (clean), amber (warning), and red (error).",
                ],
                tip: "Untranslated cues are counted separately from technical QC errors so timing defects stay clearly visible.",
            },
            LessonSpec {
                title: "Atomic Undo & Redo",
                summary: "Every edit, drag, bulk styling pass, and shift is tracked safely in history.",
                steps: &[
                    "Use the Undo and Redo buttons in the top bar to step backward or forward through edits.",
                    "Continuous gestures like dragging a cue on the waveform or running a bulk shift commit as a single atomic Undo step.",
                ],
                tip: "If a bulk replace or shift does not look right, one tap on Undo restores the entire file immediately.",
            },
        ],
    },
    ChapterSpec {
        number: "03",
        title: "Bilingual Translation & Text Tools",
        subtitle: "Reference view, ZWNJ, 2-line balance, Split, and independent RTL/LTR",
        lessons: &[
            LessonSpec {
                title: "Continuous Translation with Reference Context",
                summary: "The Translate tab is built for rapid line-by-line typing without closing your keyboard.",
                steps: &[
                    "When a reference subtitle is loaded, the original line sits directly above your translation box.",
                    "Compact previous and next line previews keep dialogue continuity and tone clear.",
                    "Use the Prev/Next controls in the toolbar to step through cues while the video follows automatically.",
                    "Tap the copy reference button whenever you want to pull the source text into the editor as a starting point.",
                ],
                tip: "Watch the live CPS VU meter and per-line character counts (L1 / L2) above the editor as you type.",
            },
            LessonSpec {
                title: "Enter Line Breaks, ZWNJ, Auto-Balance & Keyboard Auto-Correct",
                summary: "One-tap text helpers and configurable keyboard spell-check keep translation fast and accurate.",
                steps: &[
                    "Press the native Enter (↵) key on your keyboard anywhere inside a sentence to insert a manual line break; Balance also remains available for automatic 2-line splitting.",
                    "Open Settings to toggle Keyboard Auto-Correct ON or OFF (disabled by default so mobile keyboards never alter character names, foreign words, or colloquial phrasing).",
                    "ZWNJ inserts a Persian Zero-Width Non-Joiner for properly shaped compound words.",
                    "Split divides a long cue into two consecutive timed cues, and Add (+) inserts a fresh cue directly after the active line.",
                ],
                tip: "Raw markup mode (</>) always keeps keyboard auto-correct disabled so HTML/ASS tags stay intact.",
            },
            LessonSpec {
                title: "Independent UI Language & Subtitle Direction (RTL / LTR)",
                summary: "Keep the app interface in English while translating right-to-left Persian subtitles, or vice versa.",
                steps: &[
                    "Switch the interface language anytime using the FA/EN toggle on the Home screen or in Settings.",
                    "Subtitle direction is detected automatically per cue based on its script.",
                    "Use the direction cycle button (Auto / RTL / LTR) in the Translate toolbar whenever you want to lock direction manually.",
                ],
                tip: "Export also offers dedicated RTL marker options (RLM or RLE+PDF) for older media players and TVs.",
            },
            LessonSpec {
                title: "Media-Player RTL Punctuation Preview (-, ?, .)",
                summary: "Over 99% of media players (MX Player, VLC, PotPlayer, TVs) render Persian RTL lines with an LTR paragraph base, flipping leading dashes and trailing punctuation to opposite ends.",
                steps: &[
                    "Toggle Player Punctuation ON or OFF anytime from the navigation drawer or Settings → Fonts.",
                    "When enabled, the live video overlay, Browse list, and the dedicated Player Preview strip under the Translate box reproduce exact LTR-player punctuation placement.",
                    "This preview is strictly visual — your stored text, editor cursor, and saved files are never modified.",
                ],
                tip: "Ideal for Persian translators who intentionally position dashes or punctuation for standard player compatibility and want instant live verification.",
            },
        ],
    },
    ChapterSpec {
        number: "04",
        title: "Video Player & Live Preview",
        subtitle: "Continuous A/V playback, speed control, and real-time styled overlay",
        lessons: &[
            LessonSpec {
                title: "Hardware MediaCodec + FFmpeg Hybrid Player & Quality Presets",
                summary: "On Android, Subs Editor decodes video on the phone's hardware VPU via NDK AMediaCodec with automatic FFmpeg 9.1 fallback for maximum sharpness and low CPU/battery use.",
                steps: &[
                    "Tap Play for synchronized video and audio locked to Android's hardware AudioTimestamp clock; exotic or rotated streams fall back transparently to optimized FFmpeg 9.1.",
                    "Open Settings to pick Playback Quality: Eco (480p · 20fps), HD Balanced (720p · 24fps, recommended), or High (960p · 30fps), and check the live active decoder badge.",
                    "Tap 2s to rewind two seconds, Play Cue to play only the active subtitle range, or tap 1.0x to open the 0.5x–5x speed selector (fine 0.25x steps with natural voice pitch preserved via FFmpeg atempo).",
                    "Locking or turning off your phone screen cleanly pauses playback and automatically restores the video frame, waveform, and layout when you unlock.",
                ],
                tip: "While you work in the Translate tab where the waveform is hidden, waveform rendering pauses automatically to save CPU and battery.",
            },
            LessonSpec {
                title: "Live Styled Overlay & Exact Touching-Cue Boundaries",
                summary: "Every text edit, color choice, or position tag renders immediately on the video stage.",
                steps: &[
                    "As you type or change colors, bold/italic, or 9-grid alignment (\\an1 through \\an9), the video overlay refreshes live.",
                    "Back-to-back touching cues (where cue 1 ends and cue 2 starts at the exact same timestamp, e.g. 04:13.277) follow standard half-open [start, end) timing so only cue 2 appears on screen without stacking.",
                    "Only genuinely overlapping cues render simultaneously in their true screen positions.",
                ],
                tip: "Your selected per-language subtitle fonts apply directly to the live video preview.",
            },
            LessonSpec {
                title: "Online Video Streaming from URL (Zero Full Download)",
                summary: "Paste a direct video URL or HLS stream instead of downloading gigabytes locally before checking subtitles.",
                steps: &[
                    "In Import Video & Subtitles, switch Slot 1 to Online URL and paste your video link.",
                    "Supports direct HTTP/HTTPS files (MP4, MKV, WebM, MOV, AVI, TS), HLS (.m3u8) playlists, and share links from Google Drive, Dropbox, OneDrive, and Pixeldrain.",
                    "For protected hosts, expand Headers to attach optional Referer, Cookie, or custom User-Agent values.",
                    "To save bandwidth, online mode skips full-file waveform extraction and instead builds a live ±20s sliding-window waveform (plus Speech VAD) directly over the shared 32 MB chunk cache — toggleable anytime via the ±20s pill.",
                ],
                tip: "An in-process Rust + rustls loopback proxy handles HTTPS, redirects, HLS rewriting, and HTTP Range seeking securely without downloading the entire file.",
            },
        ],
    },
    ChapterSpec {
        number: "05",
        title: "Waveform Timeline & Precision Timing",
        subtitle: "Fixed center playhead, 1:1 waveform pan, whole-cue drag, snap, and Mark In/Out",
        lessons: &[
            LessonSpec {
                title: "HD 250Hz Waveform, Fixed Center Playhead & 1:1 Panning",
                summary: "The studio waveform samples audio at 250Hz (4ms bins) with signed +Peak/-Peak/RMS detail at 1:1 native screen DPI (inspired by Subtitle Edit) while gliding beneath the fixed center playhead.",
                steps: &[
                    "Drag left or right on empty canvas, on the top Time Ruler, or on any inactive cue to pan the waveform 1:1 under your finger.",
                    "The center pill displays exact millisecond timecode (3 decimals) while the video frame updates live.",
                    "If you pan while playing, playback pauses cleanly and resumes from your new position when you lift your finger.",
                    "Global track normalization keeps quiet silence truly flat while dialogue peaks stay crisp and consistent across the entire episode.",
                ],
                tip: "Turn Follow ON in Browse to let the cue list track the center playhead automatically, or turn it OFF so panning never changes your active selection while adjusting In/Out.",
            },
            LessonSpec {
                title: "Select, Move Whole Cue & Resize Edges",
                summary: "Reposition and trim cues directly on the waveform with zero guesswork.",
                steps: &[
                    "Short-tap any inactive cue block to select it in place (it turns amber without jumping the viewport).",
                    "Drag the center body of the active amber block (marked with the subtle ||| grip) to slide the entire cue backward or forward while preserving its exact duration.",
                    "Drag the left or right amber handle to trim Start or End independently. The waveform and center playhead stay completely stationary while you edit.",
                    "Normal cues span the full waveform height; only cues that actually overlap split locally into top and bottom lanes.",
                ],
                tip: "Dragging the top Time Ruler always pans the waveform, even when an active cue fills the screen.",
            },
            LessonSpec {
                title: "Magnetic Snapping (Center Line, Cut Snap & Speech VAD)",
                summary: "Smart magnetic snapping locks cue edges cleanly onto speech, scene cuts, and the center playhead.",
                steps: &[
                    "Both whole-cue drags and edge resizes magnetically snap to the fixed red center line for frame-exact alignment.",
                    "Enable Speech VAD (green bottom strip) to snap cue boundaries to detected voice activity.",
                    "Enable Cut Snap to align cleanly with detected shot changes (amber dashed verticals) and neighbor minimum gaps.",
                ],
                tip: "Toggle Cut Snap or Speech VAD off anytime you want completely freehand placement.",
            },
            LessonSpec {
                title: "Millisecond Nudge, In/Out, Mark In & Lock Timing",
                summary: "Fine precision buttons sit directly beneath the waveform in the Timing tab.",
                steps: &[
                    "Use -500, -100, +100, and +500 to nudge Start or End by exact milliseconds.",
                    "Tap In or Out to set the active cue's Start or End directly to the fixed red center playhead.",
                    "Tap Mark In while playing to start a brand-new cue, then tap Mark Out at the end of the line.",
                    "Enable Lock Timing in the drawer while translating so accidental touches only pan the waveform.",
                ],
                tip: "Lock Timing hides move handles and prevents any timing changes until you unlock it again.",
            },
        ],
    },
    ChapterSpec {
        number: "06",
        title: "Styling, Colors & ASS Styles",
        subtitle: "Tag Shield editing, [V4+ Styles] studio, and smart bulk recipes",
        lessons: &[
            LessonSpec {
                title: "Tag-Shielded Styling (Zero Broken Tags)",
                summary: "Apply colors, formatting, and screen positions without cluttering your text with raw markup.",
                steps: &[
                    "In the Translate tab, use the style strip to set color, italic, bold, underline, and 9-grid position (\\an1..\\an9) with one tap.",
                    "Markup tags stay cleanly shielded behind the scenes so RTL cursor movement never jumps.",
                    "Tap </> anytime to inspect or edit raw HTML/ASS tags directly.",
                    "If an imported file contains unclosed or broken tags, tap the repair button to fix the cue automatically.",
                ],
                tip: "Enable Auto-Inherit Reference Style to carry source colors and positions automatically into new translations.",
            },
            LessonSpec {
                title: "ASS Style Manager & Live 16:9 Preview",
                summary: "Create reusable [V4+ Styles] definitions with instant visual feedback.",
                steps: &[
                    "Open ASS Styles & Bulk Styling from the navigation drawer.",
                    "Add ready presets like Sign (top-aligned cyan), Lyrics, or Thought with one tap, or create a custom style.",
                    "Edit font, size, primary and outline colors, border, shadow, opaque box, and alignment while watching the live 16:9 stage preview.",
                ],
                tip: "Exporting as ASS preserves every custom style, color, box, and screen alignment cleanly.",
            },
            LessonSpec {
                title: "Smart Bulk Styling Recipes",
                summary: "Style entire categories of lines across a full episode in one pass.",
                steps: &[
                    "Switch to the Smart Bulk Styling tab inside the Styles sheet.",
                    "Apply styles in bulk to lyrics lines (♪), signs, parenthetical notes, italic lines, or copy styles from your reference track.",
                    "Use Repair All Tags to clean broken markup across the whole file in one step.",
                ],
                tip: "Every bulk styling run records a single Undo checkpoint so you can revert safely in one tap.",
            },
        ],
    },
    ChapterSpec {
        number: "07",
        title: "Sync, Search & Video Tools",
        subtitle: "Time shift, FPS conversion, Find/Replace Regex, Remux, and Multi-Softsub",
        lessons: &[
            LessonSpec {
                title: "Time Shift, FPS Conversion & Overlap Fix",
                summary: "Re-synchronize mismatched subtitles to your video cut in seconds.",
                steps: &[
                    "Open Sync, Shift & FPS from the drawer or the Shift & Sync button in Timing.",
                    "Choose the scope: Entire file, From active cue to end, or Active cue only.",
                    "Shift backward or forward using quick presets or a custom millisecond offset.",
                    "Convert frame rates (23.976, 24, 25, 29.97, 30), fix all overlaps automatically, or merge consecutive cues.",
                ],
                tip: "If drift starts mid-episode after an intro cut, select the first drifted cue and shift From active to end.",
            },
            LessonSpec {
                title: "Find, Replace & Regular Expressions (Regex)",
                summary: "Locate phrases quickly, enforce consistent character names, and run pattern cleanups.",
                steps: &[
                    "Tap the search icon in the top bar or open Find & Replace from the drawer.",
                    "Enter your search term to list every matching cue with number and timestamp.",
                    "Tap any match to jump straight to that cue, or enter replacement text to preview before/after diffs before applying.",
                    "Toggle Regex mode for advanced pattern matching and batch text cleanup.",
                ],
                tip: "Check the live before/after diff preview before clicking Replace All so every change is verified.",
            },
            LessonSpec {
                title: "Bulk & Selective Line Deletion",
                summary: "Remove an entire line range (e.g. #100–#150) or hand-pick individual cues in a single Undoable step.",
                steps: &[
                    "Open Bulk Delete Lines from the navigation drawer.",
                    "Use Delete Range to enter start and end line numbers with live verification showing count, remaining lines, and first/last cue previews.",
                    "Use Pick Lines to tick cues individually, search/filter by text or line number, add ranges to your selection, or inspect only selected cues before deleting.",
                    "All deletions commit as one atomic Undo checkpoint so one tap on Undo restores every removed cue.",
                ],
                tip: "On large files with thousands of cues, fast pagination and the Selected filter let you verify ticks cleanly before confirming.",
            },
            LessonSpec {
                title: "Video Tools: Lossless Remux & Multi-Softsub",
                summary: "Remux containers and attach multiple subtitle tracks using the bundled FFmpeg 9.1 engine.",
                steps: &[
                    "Open Video Tools from the Home screen or navigation drawer and pick your source video.",
                    "In Remux mode, switch between MKV, MP4, MOV, and TS with direct stream copy (-c copy) and zero quality loss.",
                    "In Softsub mode, queue one or more subtitle files (or your live active project), assign language codes and titles, and mark a default track.",
                    "In Combined mode, remux the container and mux multiple softsub tracks in a single fast pass.",
                ],
                tip: "Because video and audio streams are copied without re-encoding, full HD episodes typically finish in a few seconds.",
            },
        ],
    },
    ChapterSpec {
        number: "08",
        title: "Export, Fonts, Settings & Updates",
        subtitle: "Saving final subtitles, per-language typography, and direct in-app updates",
        lessons: &[
            LessonSpec {
                title: "Save to Original File & Export New File",
                summary: "Save edits directly back onto your opened subtitle file or export a separate copy in any format.",
                steps: &[
                    "Tap Save Changes in the drawer (or the top Save to Original File card in Save & Export, or Ctrl+S on desktop) to overwrite your opened file in-place while preserving its exact format and encoding.",
                    "Use Export as New File whenever you want a separate copy in SRT, ASS, VTT, or copyable TXT with custom encoding, RTL control marks, filename, and destination folder.",
                    "For brand-new or reference-only bilingual drafts, Save safely opens the destination picker instead of overwriting your reference file.",
                ],
                tip: "A subtle amber dot next to the filename marks unsaved changes; saving in-place clears it immediately.",
            },
            LessonSpec {
                title: "Fonts, Player Quality, Keyboard Auto-Correct & Back Navigation",
                summary: "Customize fonts, video decoding quality, keyboard spell-check, and timeline sync persistently in Settings.",
                steps: &[
                    "Open Settings from the Home bottom bar or navigation drawer.",
                    "Assign separate Persian and English subtitle fonts; changing the UI language never resets your subtitle typography.",
                    "Configure Interface Style (instant lossless switch between Classic Default and isolated Modern Floating UI with capsule dock, adaptive bottom sheets, Dim Charcoal theme & 4 Studio Accents), Theme (Dark / Dim / Soft Light), Text & Element Scale (1.0× / 1.12× / 1.24×), Layout Rearrangement, Auto-Follow Timeline, Keyboard Auto-Correct, and Video Playback Quality (Eco 480p / HD 720p / High 960p).",
                    "Android Back works step by step: closes open overlays/sheets first, returns from Translate or Timing back to Browse (preserving scroll), returns to Project Hub, and double-back exits cleanly.",
                ],
                tip: "HD 720p offers the sharpest everyday balance on phones, while Eco 480p maximizes battery life on long editing sessions.",
            },
            LessonSpec {
                title: "Direct In-App Updates",
                summary: "Stay current with new releases directly from GitHub without leaving the app.",
                steps: &[
                    "By default, Subs Editor checks for new releases on launch and shows a quiet update card on the Home screen when available.",
                    "You can also trigger a manual check anytime from Settings or the About sheet.",
                    "Tap Install to download the matching APK for your CPU architecture and launch Android's native update installer in place.",
                ],
                tip: "In-place updates keep all your recent projects and settings intact.",
            },
        ],
    },
];

/// Builds the localized 2-level Studio Guide model for Slint (`GuideContentView` / `GuideSheet`).
pub fn build_guide_model(is_persian: bool) -> ModelRc<GuideChapterData> {
    let specs = if is_persian { CHAPTERS_FA } else { CHAPTERS_EN };
    let chapters: Vec<GuideChapterData> = specs
        .iter()
        .map(|ch| {
            let lessons: Vec<GuideLessonData> = ch
                .lessons
                .iter()
                .map(|les| {
                    let steps: Vec<SharedString> =
                        les.steps.iter().map(|s| SharedString::from(*s)).collect();
                    GuideLessonData {
                        title: SharedString::from(les.title),
                        summary: SharedString::from(les.summary),
                        steps: ModelRc::new(VecModel::from(steps)),
                        tip: SharedString::from(les.tip),
                    }
                })
                .collect();
            let count_label = if is_persian {
                format!("{} بخش", lessons.len())
            } else {
                format!("{} topics", lessons.len())
            };
            GuideChapterData {
                number: SharedString::from(ch.number),
                title: SharedString::from(ch.title),
                subtitle: SharedString::from(ch.subtitle),
                lesson_count_label: SharedString::from(count_label),
                lessons: ModelRc::new(VecModel::from(lessons)),
            }
        })
        .collect();
    ModelRc::new(VecModel::from(chapters))
}
