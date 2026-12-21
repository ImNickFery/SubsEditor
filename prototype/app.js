/* ==========================================================================
   Subs Editor Studio — Interactive Prototype Engine (v2 · 98/100 Studio Craft)
   Synced with D:\Antigravity\Subs Editor (subcore QC profiles, LinearSync
   least-squares regression, RTL/Persian rules) & master-layout-architecture.md
   ========================================================================== */

(() => {
  "use strict";

  /* ---------------- Lucide SVG Icons (stroke 1.5, zero emojis) ---------------- */
  const ICONS = {
    menu: '<line x1="4" y1="6" x2="20" y2="6"/><line x1="4" y1="12" x2="20" y2="12"/><line x1="4" y1="18" x2="20" y2="18"/>',
    undo: '<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11"/>',
    redo: '<path d="m15 14 5-5-5-5"/><path d="M20 9H9.5A5.5 5.5 0 0 0 4 14.5A5.5 5.5 0 0 0 9.5 20H13"/>',
    play: '<polygon points="6 3 20 12 6 21 6 3"/>',
    pause: '<rect x="14" y="4" width="4" height="16" rx="1"/><rect x="6" y="4" width="4" height="16" rx="1"/>',
    back2: '<path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><path d="M3 3v5h5"/>',
    lock: '<rect width="18" height="11" x="3" y="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>',
    unlock: '<rect width="18" height="11" x="3" y="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 9.9-1"/>',
    flag: '<path d="M4 15s1-1 4-1 5 2 8 2 4-1 4-1V3s-1 1-4 1-5-2-8-2-4 1-4 1z"/><line x1="4" x2="4" y1="22" y2="15"/>',
    search: '<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>',
    wand: '<path d="m15 4-1 1 2 2 1-1a1.4 1.4 0 0 0-2-2Z"/><path d="M13 6 3.6 15.4a1.4 1.4 0 0 0 0 2l2 2a1.4 1.4 0 0 0 2 0L17 10"/>',
    book: '<path d="M4 19.5v-15A2.5 2.5 0 0 1 6.5 2H20v20H6.5a2.5 2.5 0 0 1 0-5H20"/>',
    layout: '<rect width="7" height="7" x="3" y="3" rx="1"/><rect width="7" height="7" x="14" y="3" rx="1"/><rect width="7" height="7" x="14" y="14" rx="1"/><rect width="7" height="7" x="3" y="14" rx="1"/>',
    settings: '<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>',
    close: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
    check: '<path d="M20 6 9 17l-5-5"/>',
    chevronDown: '<path d="m6 9 6 6 6-6"/>',
    chevronUp: '<path d="m18 15-6-6-6 6"/>',
    chevronLeft: '<path d="m15 18-6-6 6-6"/>',
    chevronRight: '<path d="m9 18 6-6-6-6"/>',
    scissors: '<circle cx="6" cy="6" r="3"/><path d="M8.12 8.12 12 12"/><path d="M20 4 8.12 15.88"/><circle cx="6" cy="18" r="3"/><path d="M14.8 14.8 20 20"/>',
    merge: '<path d="m8 6 4-4 4 4"/><path d="M12 2v10.3a4 4 0 0 1-1.17 2.83L4 22"/><path d="m20 22-5-5"/>',
    download: '<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" x2="12" y1="15" y2="3"/>',
    fileText: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/>',
    film: '<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M7 3v18"/><path d="M3 7.5h4"/><path d="M3 12h18"/><path d="M3 16.5h4"/><path d="M17 3v18"/><path d="M17 7.5h4"/><path d="M17 16.5h4"/>',
    layers: '<path d="m12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83Z"/><path d="m22 17.65-9.17 4.16a2 2 0 0 1-1.66 0L2 17.65"/><path d="m22 12.65-9.17 4.16a2 2 0 0 1-1.66 0L2 12.65"/>',
    moreVertical: '<circle cx="12" cy="12" r="1"/><circle cx="12" cy="5" r="1"/><circle cx="12" cy="19" r="1"/>',
    warn: '<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3Z"/><path d="M12 9v4"/><path d="M12 17h.01"/>',
    errCircle: '<circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/>',
    magnet: '<path d="m6 15-4-4 6.75-6.77a7.79 7.79 0 0 1 11 11L13 22l-4-4 6.39-6.36a2.14 2.14 0 0 0-3-3L6 15"/>',
    repeat: '<path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14"/><path d="m7 22-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/>',
    code: '<polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/>',
    copy: '<rect width="14" height="14" x="8" y="8" rx="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>',
    clock: '<circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/>',
    sliders: '<line x1="21" x2="14" y1="4" y2="4"/><line x1="10" x2="3" y1="4" y2="4"/><line x1="21" x2="12" y1="12" y2="12"/><line x1="8" x2="3" y1="12" y2="12"/><line x1="21" x2="16" y1="20" y2="20"/><line x1="12" x2="3" y1="20" y2="20"/>',
    trash: '<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/>',
    edit: '<path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/>',
    frame: '<rect x="3" y="5" width="18" height="14" rx="1" stroke-dasharray="3 2"/>',
    arrowDown: '<path d="M12 5v14"/><path d="m19 12-7 7-7-7"/>',
    arrowBack: '<path d="m12 19-7-7 7-7"/><path d="M19 12H5"/>',
    record: '<circle cx="12" cy="12" r="7"/>',
    align: '<line x1="21" x2="3" y1="6" y2="6"/><line x1="17" x2="7" y1="12" y2="12"/><line x1="19" x2="5" y1="18" y2="18"/>',
    history: '<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M12 7v5l4 2"/>',
    sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.93 4.93 1.41 1.41"/><path d="m17.66 17.66 1.41 1.41"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m6.34 17.66-1.41 1.41"/><path d="m19.07 4.93-1.41 1.41"/>',
    moon: '<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/>',
    crosshair: '<circle cx="12" cy="12" r="9"/><line x1="22" x2="18" y1="12" y2="12"/><line x1="6" x2="2" y1="12" y2="12"/><line x1="12" x2="12" y1="6" y2="2"/><line x1="12" x2="12" y1="22" y2="18"/>',
    plus: '<line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/>',
    grid: '<rect x="3" y="3" width="7" height="7"/><rect x="14" y="3" width="7" height="7"/><rect x="14" y="14" width="7" height="7"/><rect x="3" y="14" width="7" height="7"/>',
  };

  function icon(name, cls = "") {
    const body = ICONS[name] || ICONS.fileText;
    return `<svg class="icon ${cls}" viewBox="0 0 24 24" aria-hidden="true">${body}</svg>`;
  }

  /* ---------------- QC Profiles (Exact from crates/subcore/src/qc.rs) ---------------- */
  const QC_PROFILES = {
    "netflix-fa": { id: "netflix-fa", name: "Netflix FA (RTL)", maxCps: 17, maxCpl: 42, maxLines: 2, minDur: 833, maxDur: 7000, minGap: 83 },
    "netflix-en": { id: "netflix-en", name: "Netflix EN", maxCps: 20, maxCpl: 42, maxLines: 2, minDur: 833, maxDur: 7000, minGap: 83 },
    "bbc": { id: "bbc", name: "BBC", maxCps: 17, maxCpl: 37, maxLines: 2, minDur: 1200, maxDur: 6000, minGap: 40 },
    "ebu": { id: "ebu", name: "EBU", maxCps: 15, maxCpl: 40, maxLines: 2, minDur: 1000, maxDur: 6000, minGap: 40 },
  };

  /* ---------------- I18N ---------------- */
  const STR = {
    fa: {
      appTitle: "ویرایشگر زیرنویس",
      continueTitle: "ادامه آخرین پروژه",
      continueBtn: "ادامه ویرایش",
      openSub: "باز کردن زیرنویس",
      startVideo: "شروع از ویدیو",
      batchConvert: "تبدیل دسته‌ای",
      recentProjects: "پروژه‌های اخیر",
      snapshots: "اسنپ‌شات‌ها",
      saved: "ذخیره شد",
      dirty: "ذخیره‌نشده",
      browse: "مرور",
      translate: "ترجمه",
      timing: "زمان",
      menu: "منو",
      undo: "بازگشت",
      redo: "انجام مجدد",
      export: "خروجی",
      lockTiming: "قفل زمان‌بندی",
      unlockTiming: "آزاد کردن زمان‌بندی",
      prev: "قبلی",
      next: "بعدی",
      play: "پخش",
      pause: "توقف",
      back2s: "۲ ثانیه عقب",
      loopCue: "پخش خودکار خط",
      addVideo: "افزودن ویدیو",
      safeGuide: "کادر امن",
      shotNight: "شب",
      shotDay: "روز",
      editText: "ویرایش متن",
      split: "تقسیم",
      merge: "ادغام",
      balance: "تراز",
      rawTags: "تگ خام",
      copyRef: "کپی",
      wave: "موج",
      spec: "طیف",
      snapCut: "کات",
      snapVad: "گفتار",
      center: "مرکز",
      holdSpot: "نگه‌دار",
      spottingNow: "در حال ثبت…",
      markStart: "ثبت شروع",
      markEnd: "ثبت پایان",
      start: "شروع",
      end: "پایان",
      now: "الان",
      colNum: "#",
      colStart: "شروع",
      colEnd: "پایان",
      colCps: "CPS",
      colText: "متن",
      tabTable: "جدول خطوط",
      tabTimeline: "تایم‌لاین",
      followPlayhead: "بازگشت به پخش",
      apply: "اعمال تغییرات",
      cancel: "انصراف",
      close: "بستن",
      qcTitle: "بازرسی کیفیت (QC)",
      fixTitle: "اصلاح خطاهای رایج",
      searchTitle: "جست‌وجو و جایگزینی",
      glossaryTitle: "واژه‌نامه و یکدستی",
      shiftTitle: "جابه‌جایی زمانی (Shift)",
      batchTitle: "تبدیل دسته‌ای",
      exportTitle: "خروجی و ذخیره",
      trackTitle: "انتخاب ترک داخلی ویدیو",
      pointSyncTitle: "سینک نقطه‌ای (Linear Regression)",
      alignTitle: "ترازبندی ASS (\\an1..\\an9)",
      selectedCount: "خط انتخاب شده",
      selectToEnd: "تا انتهای فایل",
      delete: "حذف",
      deletedUndo: "خط حذف شد",
      presetLabel: "چیدمان",
      presetStudio: "استودیو",
      presetTranslate: "ترجمه متمرکز",
      presetTiming: "زمان‌بندی",
      noVideoAttached: "ویدیو متصل نیست — ارتفاع پلیر 0dp",
      parseBanner: "انکودینگ Windows-1256 با اطمینان ۹۴٪ تشخیص داده شد و به UTF-8 تبدیل شد.",
      dismiss: "بستن",
      noIssues: "بدون خطای QC",
      overlapPill: "خط هم‌زمان",
      gapShort: "گپ کوتاه",
      overlapErr: "هم‌پوشانی",
      linesUnit: "خط",
      charsLimit: "۴۲ کاراکتر",
      filterAll: "همه",
      filterErr: "خطا",
      filterWarn: "هشدار",
      filterEmpty: "ترجمه‌نشده",
      untranslated: "ترجمه‌نشده",
      findPlaceholder: "جست‌وجو در خطوط…",
      replacePlaceholder: "جایگزینی با…",
      replaceAll: "جایگزینی همه",
      saveSnapshot: "ثبت اسنپ‌شات جدید",
      restore: "بازیابی",
      runBatch: "شروع تبدیل",
      addRule: "افزودن قانون",
      unifyAll: "یکسان‌سازی همه",
      addAnchor: "افزودن لنگر",
      setNow: "ثبت الان",
      catProject: "پروژه و فایل",
      catSync: "همگام‌سازی و زمان‌بندی",
      catEdit: "ویراستاری و اصلاح انبوه",
      catPersian: "هوش زبان فارسی",
      catSystem: "تنظیمات و سیستم",
      drawerBackHub: "بازگشت به پروژه‌ها",
      catItems: {
        open: "باز کردن / وارد کردن فایل",
        bilingual: "اتصال / تعویض مرجع دوزبانه",
        video: "اتصال ویدیو و انتخاب ترک MKV",
        export: "خروجی و تبدیل فرمت",
        snapshots: "اسنپ‌شات‌ها و بازیابی کرش",
        batch: "تبدیل دسته‌ای (Batch Convert)",
        shift: "جابه‌جایی زمانی (Shift)",
        fps: "تبدیل کسری FPS",
        pointSync: "سینک نقطه‌ای (Linear Sync)",
        autoSync: "سینک خودکار با صدا (DP)",
        shotChanges: "تحلیل تغییر پلان",
        autoDur: "تنظیم خودکار مدت و گپ‌ها",
        fix: "اصلاح خطاهای رایج (۴۲ قانون)",
        search: "جست‌وجو و جایگزینی Regex",
        sdh: "پاک‌سازی تگ‌های ناشنوایان (SDH)",
        balanceAll: "تراز ۲ سطری کل فایل",
        assConvert: "مبدل تگ‌های ASS / SRT / Plain",
        faAudit: "اسکن کامل غلط‌یاب و مدل زبانی",
        faProfile: "پروفایل نگارش (محاوره‌ای / رسمی)",
        glossary: "واژه‌نامه و یکدستی اسامی",
        packs: "بسته‌های آفلاین .pfsd / .pflm",
        qcRules: "قوانین QC (نتفلیکس فارسی)",
        assStyles: "موقعیت و استایل ASS (\\an1..9)",
        rtlMode: "خروجی BiDi (RLM / RLE / Strip)",
        btOffset: "تاخیر هدفون بلوتوثی (0–500ms)",
        a11y: "دسترسی‌پذیری و حالت چپ‌دست",
      },
    },
    en: {
      appTitle: "Subs Editor",
      continueTitle: "Continue last project",
      continueBtn: "Continue editing",
      openSub: "Open subtitle",
      startVideo: "Start from video",
      batchConvert: "Batch convert",
      recentProjects: "Recent projects",
      snapshots: "Snapshots",
      saved: "Saved",
      dirty: "Unsaved",
      browse: "Browse",
      translate: "Translate",
      timing: "Timing",
      menu: "Menu",
      undo: "Undo",
      redo: "Redo",
      export: "Export",
      lockTiming: "Lock timing",
      unlockTiming: "Unlock timing",
      prev: "Prev",
      next: "Next",
      play: "Play",
      pause: "Pause",
      back2s: "Back 2s",
      loopCue: "Auto-play cue",
      addVideo: "Attach video",
      safeGuide: "Safe area",
      shotNight: "Night",
      shotDay: "Day",
      editText: "Edit text",
      split: "Split",
      merge: "Merge",
      balance: "Balance",
      rawTags: "Raw tags",
      copyRef: "Copy",
      wave: "Wave",
      spec: "Spec",
      snapCut: "Cuts",
      snapVad: "Speech",
      center: "Center",
      holdSpot: "Hold spot",
      spottingNow: "Recording…",
      markStart: "In",
      markEnd: "Out",
      start: "Start",
      end: "End",
      now: "Now",
      colNum: "#",
      colStart: "Start",
      colEnd: "End",
      colCps: "CPS",
      colText: "Text",
      tabTable: "Cue list",
      tabTimeline: "Timeline",
      followPlayhead: "Follow playhead",
      apply: "Apply changes",
      cancel: "Cancel",
      close: "Close",
      qcTitle: "Quality Control (QC)",
      fixTitle: "Fix common errors",
      searchTitle: "Search & replace",
      glossaryTitle: "Glossary & consistency",
      shiftTitle: "Time shift",
      batchTitle: "Batch convert",
      exportTitle: "Export & save",
      trackTitle: "MKV track picker",
      pointSyncTitle: "Point sync (Linear Regression)",
      alignTitle: "ASS alignment (\\an1..\\an9)",
      selectedCount: "cues selected",
      selectToEnd: "To end",
      delete: "Delete",
      deletedUndo: "Cue deleted",
      presetLabel: "Layout",
      presetStudio: "Studio",
      presetTranslate: "Focus translate",
      presetTiming: "Timing studio",
      noVideoAttached: "No video attached — preview collapsed to 0dp",
      parseBanner: "Detected Windows-1256 at 94% confidence, normalized to UTF-8.",
      dismiss: "Dismiss",
      noIssues: "No QC issues",
      overlapPill: "Simultaneous",
      gapShort: "Short gap",
      overlapErr: "Overlap",
      linesUnit: "cues",
      charsLimit: "42 chars",
      filterAll: "All",
      filterErr: "Errors",
      filterWarn: "Warnings",
      filterEmpty: "Empty",
      untranslated: "Untranslated",
      findPlaceholder: "Find in cues…",
      replacePlaceholder: "Replace with…",
      replaceAll: "Replace all",
      saveSnapshot: "Save snapshot",
      restore: "Restore",
      runBatch: "Run batch",
      addRule: "Add rule",
      unifyAll: "Unify all",
      addAnchor: "Add anchor",
      setNow: "Set now",
      catProject: "Project & file",
      catSync: "Sync & timing",
      catEdit: "Editing & bulk tools",
      catPersian: "Persian language AI",
      catSystem: "Settings & system",
      drawerBackHub: "Back to projects",
      catItems: {
        open: "Open / import subtitle",
        bilingual: "Attach bilingual reference",
        video: "Attach video & MKV tracks",
        export: "Export & convert format",
        snapshots: "Snapshots & crash recovery",
        batch: "Batch convert",
        shift: "Shift timing",
        fps: "Convert rational FPS",
        pointSync: "Point sync (Linear Sync)",
        autoSync: "Audio auto-sync (DP)",
        shotChanges: "Detect shot changes",
        autoDur: "Auto-duration & bridge gaps",
        fix: "Fix common errors (42 rules)",
        search: "Multiple replace / Regex",
        sdh: "Clean SDH / HI tags",
        balanceAll: "Auto-balance all cues",
        assConvert: "Convert ASS / SRT / Plain",
        faAudit: "Full Persian spell & LM audit",
        faProfile: "Writing register profile",
        glossary: "Glossary & name consistency",
        packs: "Offline .pfsd / .pflm packs",
        qcRules: "QC profile rules",
        assStyles: "ASS alignment & styles",
        rtlMode: "BiDi export (RLM / RLE / Strip)",
        btOffset: "Bluetooth latency offset",
        a11y: "Accessibility & left-handed",
      },
    },
  };

  /* ---------------- Realistic Dataset ---------------- */
  const INITIAL_CUES = [
    { id: 1, startMs: 718000, endMs: 720900, text: "در تاریکی شب‌های صحرا،", ref: "In the stillness of the desert night,", tags: [], align: 2 },
    { id: 2, startMs: 721000, endMs: 723800, text: "تنها نور ستاره‌ها باقی می‌ماند.", ref: "only the light of the stars remains.", tags: [], align: 2 },
    { id: 3, startMs: 723824, endMs: 726724, text: "مستند حیاط وحش در غالب یک فیلم خیلی طولانی که از سقف نتفلیکس عبور می‌کند", ref: "The wildlife documentary in the form of a modern film that stretches too far.", tags: ["\\an8"], align: 8 },
    { id: 4, startMs: 726584, endMs: 729300, text: "و اما هیچ‌كس متوجه آن نشد؛\nآیا شما صدای باد را شنیدید؟", ref: "And yet nobody noticed it;\ndid you hear the wind?", tags: ["italic"], align: 2 },
    { id: 5, startMs: 729500, endMs: 732600, text: "صدای گام‌های آهو روی شن‌های سرد.", ref: "The sound of footsteps on cold sand.", tags: [], align: 2 },
    { id: 6, startMs: 732750, endMs: 735200, text: "- کجا می‌روی؟\n- به سمت شمال.", ref: "- Where are you going?\n- Heading north.", tags: [], align: 2 },
    { id: 7, startMs: 735300, endMs: 738600, text: "فصل مهاجرت پرندگان آغاز شده است.", ref: "The season of bird migration has begun.", tags: [], align: 2 },
    { id: 8, startMs: 738700, endMs: 742100, text: "تصاویر ماهواره‌ای مسیر دقیق را نشان می‌دهند.", ref: "Satellite imagery reveals the exact route.", tags: [], align: 2 },
    { id: 9, startMs: 742200, endMs: 745000, text: "دمای هوا زیر صفر درجه است.", ref: "Air temperature has dropped below zero.", tags: [], align: 2 },
    { id: 10, startMs: 745120, endMs: 748400, text: "", ref: "The herd must cross the valley before dawn.", tags: [], align: 2 },
    { id: 11, startMs: 748500, endMs: 751400, text: "مقدمهٔ روایت به پایان رسید.", ref: "The opening narration comes to a close.", tags: [], align: 2 },
  ];

  const SHOT_CHANGES = [720950, 723800, 729400, 735250, 742150, 748450];

  const RECENT_PROJECTS = [
    { name: "PlanetEarth.S03E02.fa.srt", video: "PlanetEarth.S03E02.1080p.mkv", format: "SRT", enc: "Win-1256", cues: 1428, progress: 64, lastLine: 914, updated: "۵ دقیقه پیش", dirty: true },
    { name: "TehranArchive.Ep04.ass", video: "TehranArchive.Ep04.mp4", format: "ASS", enc: "UTF-8", cues: 892, progress: 92, lastLine: 820, updated: "۲ ساعت پیش", dirty: false },
    { name: "Cosmos.Bonus.en-fa.vtt", video: "Cosmos.Bonus.webm", format: "VTT", enc: "UTF-8", cues: 416, progress: 100, lastLine: 416, updated: "دیروز", dirty: false },
    { name: "ShortFilm.Festival.srt", video: "—", format: "SRT", enc: "UTF-8 BOM", cues: 215, progress: 38, lastLine: 82, updated: "۳ روز پیش", dirty: true },
  ];

  const FORM_FACTORS = [
    { id: "hub", label: "Hub", w: 412, h: 860, touch: true, kind: "hub" },
    { id: "m360", label: "360×740", w: 360, h: 740, touch: true, kind: "mobile" },
    { id: "m390", label: "390×844", w: 390, h: 844, touch: true, kind: "mobile" },
    { id: "m412", label: "412×915", w: 412, h: 915, touch: true, kind: "mobile" },
    { id: "land", label: "افقی 844×390", w: 844, h: 390, touch: true, kind: "landscape" },
    { id: "med", label: "تبلت 768×1024", w: 768, h: 1024, touch: true, kind: "medium" },
    { id: "exp960", label: "استودیو 960", w: 960, h: 720, touch: false, kind: "expanded" },
    { id: "full", label: "استودیو کامل", w: 0, h: 0, touch: false, kind: "expanded", full: true },
  ];

  /* ---------------- Reactive App State ---------------- */
  const state = {
    lang: "fa",
    deviceId: "full",
    mobileView: "browse",
    mediumTab: "table",
    studioPreset: "studio",
    inspectorTab: null,
    drawerOpen: false,
    modal: null,
    videoAttached: true,
    videoCollapsed: false,
    videoShot: "dark",     // dark | bright (real documentary frames!)
    bilingual: true,
    imeOpen: false,
    leftHanded: false,
    safeGuide: false,
    lockTiming: false,
    rawTags: false,
    autoPlayCue: true,
    snapCut: true,
    snapVad: true,
    waveMode: "wave",
    zoom: 1.0,
    qcProfile: "netflix-fa",
    cueFilter: "all",      // all | err | warn | empty
    searchDockOpen: false,
    searchQuery: "",
    replaceQuery: "",
    searchRegex: false,
    showParseBanner: true,
    bgProgress: 0,
    playing: false,
    playheadMs: 724400,
    hoverTimelineMs: null,
    selectedCueId: 3,
    multiSelectIds: new Set(),
    multiSelectMode: false,
    spottingStartMs: null,
    jogTarget: "start",
    userScrolledAway: false,
    timelineCenterMs: 725000,
    shiftMs: 500,
    shiftDir: 1,
    diffSelection: new Set([0, 1, 2, 3, 4]),
    cues: structuredClone(INITIAL_CUES),
    history: [],
    future: [],
    snackbar: null,
    lastMagLabel: null,
    focusMediaExpanded: false,
    // Real stateful tools
    glossary: [
      { wrong: "حیاط وحش", right: "حیات وحش" },
      { wrong: "غالب یک", right: "قالب یک" },
      { wrong: "طهران", right: "تهران" },
    ],
    syncAnchors: [
      { cueId: 1, newMs: 718500 },
      { cueId: 11, newMs: 749200 },
    ],
    snapshots: [
      { id: 1, label: "Auto · SQLite WAL", time: "20:32", cues: structuredClone(INITIAL_CUES) },
      { id: 2, label: "Before FixCommonErrors", time: "20:10", cues: structuredClone(INITIAL_CUES) },
    ],
    batchJobs: [
      { name: "PlanetEarth.S03E01.srt → .vtt", progress: 0, status: "idle" },
      { name: "PlanetEarth.S03E02.srt → .vtt", progress: 0, status: "idle" },
      { name: "TehranArchive.Ep04.ass → .srt", progress: 0, status: "idle" },
    ],
  };

  let playTimer = null;
  let snackTimer = null;
  let bgTimer = null;
  let batchTimer = null;

  /* ---------------- Helpers ---------------- */
  const t = (k) => {
    const parts = k.split(".");
    let cur = STR[state.lang];
    for (const part of parts) {
      if (cur && typeof cur === "object" && part in cur) cur = cur[part];
      else return k;
    }
    return cur;
  };
  const isRtl = () => state.lang === "fa";
  const currentDevice = () => FORM_FACTORS.find((f) => f.id === state.deviceId) || FORM_FACTORS[2];

  function fmtTc(ms, short = false) {
    const neg = ms < 0;
    const abs = Math.abs(Math.round(ms));
    const h = Math.floor(abs / 3600000);
    const m = Math.floor((abs % 3600000) / 60000);
    const s = Math.floor((abs % 60000) / 1000);
    const frac = abs % 1000;
    const pad = (n, l = 2) => String(n).padStart(l, "0");
    if (short) return `${neg ? "-" : ""}${pad(h)}:${pad(m)}:${pad(s)}.${Math.floor(frac / 100)}`;
    return `${neg ? "-" : ""}${pad(h)}:${pad(m)}:${pad(s)},${pad(frac, 3)}`;
  }

  function fmtDur(ms) { return `${(Math.max(0, ms) / 1000).toFixed(2)}s`; }
  function esc(s) { return String(s ?? "").replace(/[&<>"']/g, (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[ch])); }
  function visibleChars(text) { return text.replace(/<[^>]*>/g, "").replace(/\{[^}]*\}/g, "").replace(/\u200c/g, ""); }

  function highlightSearch(rawText) {
    const clean = visibleChars(rawText);
    if (!state.searchQuery) return esc(clean);
    try {
      const re = state.searchRegex ? new RegExp(state.searchQuery, "gi") : new RegExp(state.searchQuery.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
      let out = "";
      let last = 0;
      let m;
      while ((m = re.exec(clean)) !== null) {
        if (!m[0]) break;
        out += esc(clean.slice(last, m.index)) + `<mark class="hit">${esc(m[0])}</mark>`;
        last = m.index + m[0].length;
      }
      return out + esc(clean.slice(last));
    } catch {
      return esc(clean);
    }
  }

  function countSearchMatches() {
    if (!state.searchQuery) return 0;
    let total = 0;
    try {
      const re = state.searchRegex ? new RegExp(state.searchQuery, "gi") : new RegExp(state.searchQuery.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
      state.cues.forEach((c) => {
        const ms = visibleChars(c.text).match(re);
        if (ms) total += ms.length;
      });
    } catch { return 0; }
    return total;
  }

  function cueMetrics(cue) {
    const clean = visibleChars(cue.text);
    const lines = clean.split("\n");
    const maxCpl = Math.max(0, ...lines.map((l) => [...l].length));
    const totalChars = [...clean.replace(/\n/g, "")].length;
    const durMs = Math.max(1, cue.endMs - cue.startMs);
    const cps = totalChars / (durMs / 1000);
    return { cps, maxCpl, lineCount: lines.length, durMs, totalChars };
  }

  function computeQc() {
    const p = QC_PROFILES[state.qcProfile];
    const byId = new Map();
    const issues = [];
    const sorted = [...state.cues].sort((a, b) => a.startMs - b.startMs);

    sorted.forEach((cue, idx) => {
      const m = cueMetrics(cue);
      const list = [];
      if (!cue.text.trim()) list.push({ sev: "info", code: "empty", msg: t("untranslated") });
      if (m.cps > p.maxCps) list.push({ sev: m.cps > p.maxCps + 4 ? "err" : "warn", code: "cps_high", msg: `CPS ${m.cps.toFixed(1)} > ${p.maxCps}` });
      if (m.maxCpl > p.maxCpl) list.push({ sev: "warn", code: "cpl_high", msg: `CPL ${m.maxCpl} > ${p.maxCpl}` });
      if (m.lineCount > p.maxLines) list.push({ sev: "err", code: "lines", msg: `${m.lineCount} lines > ${p.maxLines}` });
      if (m.durMs < p.minDur) list.push({ sev: "warn", code: "dur_short", msg: `${(m.durMs / 1000).toFixed(2)}s < ${(p.minDur / 1000).toFixed(2)}s` });
      if (m.durMs > p.maxDur) list.push({ sev: "warn", code: "dur_long", msg: `${(m.durMs / 1000).toFixed(2)}s > ${(p.maxDur / 1000).toFixed(2)}s` });
      if (idx > 0) {
        const gap = cue.startMs - sorted[idx - 1].endMs;
        if (gap < 0) list.push({ sev: "err", code: "overlap", msg: `${t("overlapErr")} ${gap}ms` });
        else if (gap < p.minGap) list.push({ sev: "warn", code: "gap_short", msg: `${t("gapShort")} ${gap}ms < ${p.minGap}ms` });
      }
      if (/[يك]/.test(cue.text)) list.push({ sev: "info", code: "arabic_letters", msg: isRtl() ? "حرف عربی ي/ك" : "Arabic ي/ك" });

      let highest = "ok";
      if (list.some((i) => i.sev === "err")) highest = "err";
      else if (list.some((i) => i.sev === "warn")) highest = "warn";
      else if (list.length > 0) highest = "info";

      byId.set(cue.id, { highest, list, ...m });
      list.forEach((i) => issues.push({ cueId: cue.id, index: idx + 1, ...i }));
    });

    return {
      byId,
      issues,
      errCount: issues.filter((i) => i.sev === "err").length,
      warnCount: issues.filter((i) => i.sev === "warn").length,
      emptyCount: sorted.filter((c) => !c.text.trim()).length,
    };
  }

  function spellSuggestions(cue) {
    const out = [];
    state.glossary.forEach((g) => {
      if (g.wrong && cue.text.includes(g.wrong)) out.push({ from: g.wrong, to: g.right, score: "Glossary" });
    });
    if (cue.text.includes("كس")) out.push({ from: "كس", to: "کس", score: "ي/ك" });
    if (cue.text.includes("نمی شود")) out.push({ from: "نمی شود", to: "نمی‌شود", score: "ZWNJ" });
    return out;
  }

  function computeFixCandidates() {
    const out = [];
    state.cues.forEach((c, i) => {
      let next = c.text;
      const rules = [];
      state.glossary.forEach((g) => {
        if (g.wrong && next.includes(g.wrong)) { next = next.split(g.wrong).join(g.right); rules.push("Glossary/LM"); }
      });
      if (/[يك]/.test(next)) { next = next.replace(/ي/g, "ی").replace(/ك/g, "ک"); rules.push("FixPersianText"); }
      if (visibleChars(next).split("\n").some((l) => [...l].length > QC_PROFILES[state.qcProfile].maxCpl)) {
        next = autoBreakText(next, QC_PROFILES[state.qcProfile].maxCpl);
        rules.push("FixLongLines");
      }
      if (next !== c.text) out.push({ cueId: c.id, num: i + 1, before: c.text, after: next, rule: [...new Set(rules)].join(", ") });
    });
    return out;
  }

  function autoBreakText(text, maxLine = 42) {
    const flat = text.replace(/\n+/g, " ").replace(/\s+/g, " ").trim();
    if ([...flat].length <= maxLine) return flat;
    const words = flat.split(" ");
    let bestIdx = Math.floor(words.length / 2);
    let bestDiff = Infinity;
    for (let i = 1; i < words.length; i++) {
      const a = words.slice(0, i).join(" ");
      const b = words.slice(i).join(" ");
      const diff = Math.abs([...a].length - [...b].length);
      if (diff < bestDiff) { bestDiff = diff; bestIdx = i; }
    }
    return words.slice(0, bestIdx).join(" ") + "\n" + words.slice(bestIdx).join(" ");
  }

  /* Exact least-squares regression mirroring subcore::sync::LinearSync::fit_points */
  function fitLinearSync(anchors) {
    const pairs = anchors
      .map((a) => {
        const cue = state.cues.find((c) => c.id === a.cueId);
        return cue ? [cue.startMs, a.newMs] : null;
      })
      .filter(Boolean);
    if (pairs.length < 2) return null;
    const n = pairs.length;
    const mx = pairs.reduce((s, [x]) => s + x, 0) / n;
    const my = pairs.reduce((s, [, y]) => s + y, 0) / n;
    let sxx = 0, sxy = 0;
    pairs.forEach(([x, y]) => { sxx += (x - mx) ** 2; sxy += (x - mx) * (y - my); });
    if (Math.abs(sxx) < 1e-6) return null;
    const scale = sxy / sxx;
    if (!Number.isFinite(scale) || scale <= 0) return null;
    const offset = my - scale * mx;
    return { scale, offset, map: (ms) => Math.max(0, Math.round(ms * scale + offset)) };
  }

  function pushHistory() {
    state.history.push(structuredClone(state.cues));
    if (state.history.length > 60) state.history.shift();
    state.future = [];
  }

  function undo() {
    if (!state.history.length) return;
    state.future.push(structuredClone(state.cues));
    state.cues = state.history.pop();
    announce(isRtl() ? "بازگشت انجام شد" : "Undone");
    render();
  }

  function redo() {
    if (!state.future.length) return;
    state.history.push(structuredClone(state.cues));
    state.cues = state.future.pop();
    announce(isRtl() ? "انجام مجدد انجام شد" : "Redone");
    render();
  }

  function announce(msg) {
    const el = document.getElementById("live-region");
    if (el) el.textContent = msg;
  }

  function showSnackbar(msg, actionLabel, onAction) {
    clearTimeout(snackTimer);
    state.snackbar = { msg, actionLabel, onAction };
    render();
    snackTimer = setTimeout(() => { state.snackbar = null; render(); }, 5500);
  }

  function getSelectedCue() { return state.cues.find((c) => c.id === state.selectedCueId) || state.cues[0]; }
  function getActiveCuesAt(ms) { return state.cues.filter((c) => ms >= c.startMs && ms <= c.endMs); }

  function togglePlay() {
    state.playing = !state.playing;
    if (state.playing) {
      let last = performance.now();
      playTimer = setInterval(() => {
        const now = performance.now();
        const dt = now - last;
        last = now;
        state.playheadMs += dt;
        state.timelineCenterMs = state.playheadMs;
        if (state.playheadMs > 752000) state.playheadMs = 718000;
        if (state.autoPlayCue && state.mobileView === "translate") {
          const cur = getSelectedCue();
          if (cur && state.playheadMs > cur.endMs) state.playheadMs = cur.startMs;
        }
        updateLivePlaybackNodes();
      }, 40);
    } else {
      clearInterval(playTimer);
    }
    render();
  }

  function updateLivePlaybackNodes() {
    document.querySelectorAll("[data-live-tc]").forEach((el) => { el.textContent = fmtTc(state.playheadMs, true); });
    const pct = Math.max(0, Math.min(100, ((state.playheadMs - 718000) / (752000 - 718000)) * 100));
    document.querySelectorAll("[data-live-scrub-fill]").forEach((el) => { el.style.width = `${pct}%`; });
    document.querySelectorAll("[data-live-scrub-thumb]").forEach((el) => { el.style.left = `${pct}%`; });
    const active = getActiveCuesAt(state.playheadMs)[0];
    document.querySelectorAll("[data-live-sub]").forEach((el) => {
      el.textContent = active ? visibleChars(active.text) : "";
      el.style.opacity = active && active.text.trim() ? "1" : "0";
    });
    drawAllTimelines();
  }

  function jumpToQcIssue(dir = 1) {
    const qc = computeQc();
    if (!qc.issues.length) { announce(t("noIssues")); return; }
    const curIdx = qc.issues.findIndex((i) => i.cueId === state.selectedCueId);
    const nextIdx = (curIdx + dir + qc.issues.length) % qc.issues.length;
    const hit = qc.issues[nextIdx];
    state.selectedCueId = hit.cueId;
    const cue = getSelectedCue();
    state.playheadMs = cue.startMs;
    state.timelineCenterMs = cue.startMs;
    announce(`${hit.msg} — ${isRtl() ? "خط" : "Cue"} ${hit.index}`);
    render();
  }

  function startBgTask() {
    clearInterval(bgTimer);
    state.bgProgress = 10;
    render();
    bgTimer = setInterval(() => {
      state.bgProgress += 15;
      if (state.bgProgress >= 100) {
        state.bgProgress = 0;
        clearInterval(bgTimer);
        announce(isRtl() ? "پردازش پس‌زمینه تکمیل شد" : "Background task complete");
      }
      render();
    }, 220);
  }

  function renderCpsVu(cps, maxCps) {
    // 0 .. 130% scale so the 100% QC threshold tick sits cleanly at 76.9%
    const pct = Math.min(100, (cps / (maxCps * 1.3)) * 100);
    const cls = cps > maxCps + 4 ? "err" : cps > maxCps ? "warn" : "";
    return `
      <div class="cps-vu" title="Threshold: ${maxCps} CPS">
        <div class="cps-vu-track">
          <div class="cps-vu-zone"></div>
          <div class="cps-vu-fill ${cls}" data-live-vu style="width:${pct.toFixed(1)}%"></div>
        </div>
        <div class="cps-vu-tick"></div>
      </div>
    `;
  }

  /* ---------------- Harness Bar ---------------- */
  function renderHarness() {
    const bar = document.getElementById("harness-bar");
    const devChips = FORM_FACTORS.map((f) =>
      `<button class="harness-chip ${state.deviceId === f.id ? "active" : ""}" data-device="${f.id}">${f.label}</button>`
    ).join("");

    bar.innerHTML = `
      <div class="harness-group">
        <div class="harness-brand"><span class="dot"></span><span>Subs Editor</span></div>
        ${devChips}
      </div>
      <div class="harness-group">
        <button class="harness-chip ${state.lang === "fa" ? "active" : ""}" data-toggle="lang">${state.lang === "fa" ? "FA · RTL" : "EN · LTR"}</button>
        <button class="harness-chip ${state.imeOpen ? "active" : ""}" data-toggle="ime">IME</button>
        <button class="harness-chip ${state.videoAttached ? "active" : ""}" data-toggle="video">${isRtl() ? "ویدیو" : "Video"}</button>
        <button class="harness-chip ${state.bilingual ? "active" : ""}" data-toggle="bilingual">${isRtl() ? "دوزبانه" : "Dual"}</button>
        <button class="harness-chip ${state.leftHanded ? "active" : ""}" data-toggle="left">${isRtl() ? "چپ‌دست" : "Left-hand"}</button>
        <span class="harness-sep"></span>
        <select class="harness-chip" id="qc-profile-select" aria-label="QC Profile" style="background:var(--bg-card);border-color:var(--border-hairline);padding:0 8px;">
          ${Object.values(QC_PROFILES).map((p) => `<option value="${p.id}" ${state.qcProfile === p.id ? "selected" : ""}>${p.name}</option>`).join("")}
        </select>
      </div>
    `;

    bar.querySelectorAll("[data-device]").forEach((btn) => {
      btn.addEventListener("click", () => {
        state.deviceId = btn.dataset.device;
        state.drawerOpen = false;
        state.modal = null;
        if (!["m360", "m390", "m412"].includes(state.deviceId)) state.imeOpen = false;
        render();
      });
    });
    bar.querySelector("[data-toggle='lang']").addEventListener("click", () => {
      state.lang = state.lang === "fa" ? "en" : "fa";
      document.documentElement.lang = state.lang;
      document.documentElement.dir = isRtl() ? "rtl" : "ltr";
      render();
    });
    bar.querySelector("[data-toggle='ime']").addEventListener("click", () => {
      state.imeOpen = !state.imeOpen;
      if (state.imeOpen && currentDevice().kind === "mobile") state.mobileView = "translate";
      render();
    });
    bar.querySelector("[data-toggle='video']").addEventListener("click", () => { state.videoAttached = !state.videoAttached; render(); });
    bar.querySelector("[data-toggle='bilingual']").addEventListener("click", () => { state.bilingual = !state.bilingual; render(); });
    bar.querySelector("[data-toggle='left']").addEventListener("click", () => { state.leftHanded = !state.leftHanded; render(); });
    bar.querySelector("#qc-profile-select").addEventListener("change", (e) => { state.qcProfile = e.target.value; render(); });
  }

  /* ---------------- Video Preview Stage (Real Documentary Frames + \an1..\an9) ---------------- */
  function renderVideoStage(variant = "mobile") {
    if (!state.videoAttached) return "";
    const activeCues = getActiveCuesAt(state.playheadMs);
    const active = activeCues[0] || getSelectedCue();
    const an = active?.align || (active?.tags?.includes("\\an8") ? 8 : 2);
    const isItalic = active?.tags?.includes("italic");
    const pct = Math.max(0, Math.min(100, ((state.playheadMs - 718000) / (752000 - 718000)) * 100));
    const stageCls = variant === "desktop" ? "desktop-stage" : variant === "landscape" ? "landscape-stage" : "";
    const frameSrc = state.videoShot === "bright" ? "./assets/frame-bright.jpg" : "./assets/frame-dark.jpg";
    const subText = active ? visibleChars(active.text) : "";

    return `
      <div class="video-panel">
        <div class="video-stage ${stageCls}">
          <img class="video-frame-img" src="${frameSrc}" alt="" draggable="false" />
          <div class="video-frame-vignette"></div>
          ${state.safeGuide ? `<div class="video-safe-guide"></div>` : ""}
          <div class="video-top-pills">
            <div style="display:flex;gap:4px;">
              <button class="video-pill" data-act="toggle-safe" aria-label="${t("safeGuide")}">${icon("frame", "icon-sm")}<span>${t("safeGuide")}</span></button>
              <button class="video-pill" data-act="toggle-shot" aria-label="Switch shot brightness">${icon(state.videoShot === "bright" ? "moon" : "sun", "icon-sm")}<span>${state.videoShot === "bright" ? t("shotNight") : t("shotDay")}</span></button>
              <button class="video-pill" data-act="open-modal" data-modal="align" aria-label="${t("alignTitle")}">${icon("grid", "icon-sm")}<span class="mono">an${an}</span></button>
            </div>
            ${activeCues.length > 1 ? `<button class="video-pill overlap" data-act="cycle-overlap">${icon("layers", "icon-sm")}<span>${activeCues.length} ${t("overlapPill")}</span></button>` : ""}
          </div>
          ${active ? `
            <div class="video-subtitle-overlay an${an}">
              <div class="video-subtitle-box ${isItalic ? "italic" : ""} ${state.videoShot === "bright" ? "bright-mode" : ""}" data-live-sub style="opacity:${subText.trim() ? 1 : 0};">${esc(subText)}</div>
              ${state.bilingual && active.ref ? `<div class="video-subtitle-box secondary-track" dir="ltr">${esc(active.ref)}</div>` : ""}
            </div>
          ` : ""}
        </div>
        <div class="video-transport">
          <button class="btn-icon" data-act="back2" aria-label="${t("back2s")}">${icon("back2")}</button>
          <button class="btn-icon" data-act="play" aria-label="${state.playing ? t("pause") : t("play")}">${icon(state.playing ? "pause" : "play")}</button>
          ${variant === "desktop" ? `<button class="btn-icon" data-act="frame-prev" aria-label="-1f"><span class="mono" style="font-size:11px;">-1f</span></button>` : ""}
          <span class="tc" style="font-size:11px;color:var(--text-secondary);" data-live-tc>${fmtTc(state.playheadMs, true)}</span>
          <div class="video-scrub" data-act="scrub" role="slider" aria-label="Seek">
            <div class="video-scrub-track">
              <div class="video-scrub-fill" data-live-scrub-fill style="width:${pct}%"></div>
              <div class="video-scrub-thumb" data-live-scrub-thumb style="left:${pct}%"></div>
            </div>
          </div>
          ${variant === "desktop" ? `<button class="btn-icon" data-act="frame-next" aria-label="+1f"><span class="mono" style="font-size:11px;">+1f</span></button>` : ""}
          <button class="btn-icon ${state.autoPlayCue ? "active" : ""}" data-act="toggle-loop" aria-label="${t("loopCue")}">${icon("repeat", "icon-sm")}</button>
          ${variant === "mobile" ? `<button class="btn-icon" data-act="collapse-video" aria-label="Collapse video">${icon("chevronUp")}</button>` : ""}
        </div>
      </div>
    `;
  }

  function renderCollapsedVideoStrip() {
    if (!state.videoAttached) {
      return `
        <div class="video-collapsed-strip" style="padding:0 12px;justify-content:space-between;">
          <span style="font-size:12px;color:var(--text-muted);">${t("noVideoAttached")}</span>
          <button class="btn-ghost" data-act="attach-video">${icon("film", "icon-sm")}<span>${t("addVideo")}</span></button>
        </div>
      `;
    }
    const active = getActiveCuesAt(state.playheadMs)[0] || getSelectedCue();
    return `
      <div class="video-collapsed-strip">
        <button class="btn-icon" data-act="play" aria-label="${state.playing ? t("pause") : t("play")}">${icon(state.playing ? "pause" : "play")}</button>
        <button class="video-collapsed-text" data-act="expand-video">
          <span class="tc" style="font-size:11px;color:var(--text-muted);" data-live-tc>${fmtTc(state.playheadMs, true)}</span>
          <span class="video-collapsed-cue">${esc(active ? visibleChars(active.text).replace(/\n/g, " ") : "—")}</span>
          ${icon("chevronDown")}
        </button>
      </div>
    `;
  }

  /* ---------------- Inline Docked Search Bar (Non-Blocking) ---------------- */
  function renderSearchDock() {
    if (!state.searchDockOpen) return "";
    const hits = countSearchMatches();
    return `
      <div class="search-dock">
        <div class="search-dock-row">
          <input class="search-dock-input" id="dock-find-input" value="${esc(state.searchQuery)}" placeholder="${t("findPlaceholder")}" aria-label="${t("searchTitle")}" />
          <span class="mono" style="font-size:11px;color:var(--text-muted);min-width:28px;text-align:center;">${hits}</span>
          <button class="btn-icon ${state.searchRegex ? "active" : ""}" data-act="toggle-regex" style="min-width:34px;min-height:34px;" title="Regex"><span class="mono" style="font-size:11px;">.*</span></button>
          <button class="btn-icon" data-act="close-search-dock" style="min-width:34px;min-height:34px;" aria-label="${t("close")}">${icon("close", "icon-sm")}</button>
        </div>
        <div class="search-dock-row">
          <input class="search-dock-input" id="dock-rep-input" value="${esc(state.replaceQuery)}" placeholder="${t("replacePlaceholder")}" aria-label="${t("replacePlaceholder")}" />
          <button class="btn-secondary" data-act="run-dock-replace" style="min-height:34px;padding:0 12px;font-size:12px;">${t("replaceAll")}</button>
        </div>
      </div>
    `;
  }

  function renderFilterPills(qc) {
    const pill = (id, label, count) =>
      `<button class="filter-pill ${state.cueFilter === id ? "active" : ""}" data-filter="${id}"><span>${label}</span><span class="mono" style="color:var(--text-muted);">${count}</span></button>`;
    const warnOnly = [...qc.byId.values()].filter((v) => v.highest === "warn").length;
    const errOnly = [...qc.byId.values()].filter((v) => v.highest === "err").length;
    return `
      <div class="filter-pills-bar" role="tablist">
        ${pill("all", t("filterAll"), state.cues.length)}
        ${pill("err", t("filterErr"), errOnly)}
        ${pill("warn", t("filterWarn"), warnOnly)}
        ${pill("empty", t("filterEmpty"), qc.emptyCount)}
      </div>
    `;
  }

  function renderTopBar(qc, isDesktop = false) {
    if (state.multiSelectMode && !isDesktop) {
      return `
        <div class="top-bar">
          <button class="btn-icon" data-act="exit-multi" aria-label="${t("cancel")}">${icon("close")}</button>
          <div class="top-bar-file"><div class="top-bar-filename">${state.multiSelectIds.size} ${t("selectedCount")}</div></div>
          <button class="btn-ghost" data-act="select-to-end" style="font-size:12px;">${t("selectToEnd")}</button>
        </div>
      `;
    }

    const totalIssues = qc.errCount + qc.warnCount;
    const pillCls = qc.errCount > 0 ? "has-err" : qc.warnCount > 0 ? "has-warn" : "";

    return `
      <div class="top-bar ${isDesktop ? "desktop" : ""}">
        ${!isDesktop ? `<button class="btn-icon" data-act="go-hub" aria-label="${t("drawerBackHub")}">${icon("arrowBack", "dir-flip")}</button>` : ""}
        <div class="top-bar-file">
          <div class="top-bar-filename">
            <span>PlanetEarth.S03E02.fa.srt</span>
            <span class="hub-dirty-dot" title="${t("dirty")}"></span>
          </div>
          <div class="top-bar-meta">
            <span class="mono">SRT · UTF-8</span>
            <span>·</span>
            <span>${t("saved")}</span>
          </div>
        </div>
        ${isDesktop ? `
          <button class="btn-icon ${state.searchDockOpen ? "active" : ""}" data-act="toggle-search-dock" title="Ctrl+F" aria-label="${t("searchTitle")}">${icon("search")}</button>
          <button class="btn-icon ${state.lockTiming ? "active" : ""}" data-act="toggle-lock" title="${state.lockTiming ? t("unlockTiming") : t("lockTiming")}" aria-label="${t("lockTiming")}">${icon(state.lockTiming ? "lock" : "unlock")}</button>
          <button class="btn-icon" data-act="undo" ${state.history.length ? "" : "disabled"} aria-label="${t("undo")}">${icon("undo", "dir-flip")}</button>
          <button class="btn-icon" data-act="redo" ${state.future.length ? "" : "disabled"} aria-label="${t("redo")}">${icon("redo", "dir-flip")}</button>
          <button class="qc-nav-pill ${pillCls}" data-act="next-qc" data-live-qc-pill aria-label="${t("qcTitle")}">
            ${icon(qc.errCount ? "errCircle" : qc.warnCount ? "warn" : "check", "icon-sm")}
            <span class="mono" data-live-qc-count>${totalIssues}</span>
          </button>
          <button class="btn-secondary" data-act="open-modal" data-modal="export" style="min-height:32px;padding:0 12px;font-size:12px;">${icon("download", "icon-sm")}<span>${t("export")}</span></button>
        ` : `
          <button class="btn-icon ${state.searchDockOpen ? "active" : ""}" data-act="toggle-search-dock" aria-label="${t("searchTitle")}">${icon("search")}</button>
          <button class="btn-icon ${state.lockTiming ? "active" : ""}" data-act="toggle-lock" aria-label="${t("lockTiming")}">${icon(state.lockTiming ? "lock" : "unlock")}</button>
          ${state.mobileView === "translate" ? `<button class="btn-icon" data-act="close-translate" aria-label="${t("close")}">${icon("close")}</button>` : ""}
        `}
      </div>
      ${state.bgProgress > 0 ? `<div class="bg-progress"><div class="bg-progress-fill" style="width:${state.bgProgress}%"></div></div>` : ""}
      ${renderSearchDock()}
      ${state.showParseBanner && state.mobileView !== "translate" && !state.searchDockOpen ? `
        <div class="parse-banner">
          <span>${t("parseBanner")}</span>
          <button class="btn-ghost" data-act="dismiss-banner" style="min-height:28px;font-size:11px;">${t("dismiss")}</button>
        </div>
      ` : ""}
    `;
  }

  function renderBottomBar(qc) {
    if (state.multiSelectMode) {
      return `
        <div class="bottom-bar">
          <button class="btn-ghost" data-act="open-modal" data-modal="shift" style="flex:1;">${icon("clock", "icon-sm")}<span>${t("shiftTitle").split(" ")[0]}</span></button>
          <button class="btn-ghost" data-act="merge-selected" style="flex:1;">${icon("merge", "icon-sm")}<span>${t("merge")}</span></button>
          <button class="btn-ghost" data-act="open-modal" data-modal="fix" style="flex:1;">${icon("wand", "icon-sm")}<span>${t("fixTitle").split(" ")[0]}</span></button>
          <button class="btn-ghost status-err-text" data-act="delete-selected" style="flex:1;">${icon("trash", "icon-sm")}<span>${t("delete")}</span></button>
        </div>
      `;
    }

    const total = qc.errCount + qc.warnCount;
    const qcCls = qc.errCount ? "has-errors" : qc.warnCount ? "has-issues" : "";

    return `
      <div class="bottom-bar ${state.leftHanded ? "left-handed" : ""}">
        <button class="btn-icon" data-act="open-drawer" aria-label="${t("menu")}">${icon("menu")}</button>
        <div style="display:flex;align-items:center;">
          <button class="btn-icon" data-act="undo" ${state.history.length ? "" : "disabled"} aria-label="${t("undo")}">${icon("undo", "dir-flip")}</button>
          ${currentDevice().w >= 380 ? `<button class="btn-icon" data-act="redo" ${state.future.length ? "" : "disabled"} aria-label="${t("redo")}">${icon("redo", "dir-flip")}</button>` : ""}
        </div>
        <div class="segmented-3" role="tablist">
          <button role="tab" aria-selected="${state.mobileView === "browse"}" class="${state.mobileView === "browse" ? "active" : ""}" data-view="browse">${t("browse")}</button>
          <button role="tab" aria-selected="${state.mobileView === "translate"}" class="${state.mobileView === "translate" ? "active" : ""}" data-view="translate">${t("translate")}</button>
          <button role="tab" aria-selected="${state.mobileView === "timing"}" class="${state.mobileView === "timing" ? "active" : ""}" data-view="timing">${t("timing")}</button>
        </div>
        <button class="qc-jump-btn ${qcCls}" data-act="next-qc" aria-label="${t("qcTitle")} (${total})">
          ${icon("flag", "icon-sm")}
          <span class="mono" data-live-qc-count>${total}</span>
        </button>
      </div>
    `;
  }

  function filteredSortedCues(qc) {
    const sorted = [...state.cues].sort((a, b) => a.startMs - b.startMs);
    if (state.cueFilter === "err") return sorted.filter((c) => qc.byId.get(c.id)?.highest === "err");
    if (state.cueFilter === "warn") return sorted.filter((c) => qc.byId.get(c.id)?.highest === "warn");
    if (state.cueFilter === "empty") return sorted.filter((c) => !c.text.trim());
    return sorted;
  }

  function renderCueList(qc, tableMode = false) {
    const list = filteredSortedCues(qc);
    const numMinW = state.cues.length >= 10000 ? 48 : state.cues.length >= 1000 ? 40 : 32;
    const p = QC_PROFILES[state.qcProfile];

    if (tableMode) {
      return `
        ${renderFilterPills(qc)}
        <div class="desk-table-header">
          <span>${t("colNum")}</span>
          <span>${t("colStart")}</span>
          <span>${t("colEnd")}</span>
          <span>${t("colCps")}</span>
          <span>${t("colText")}</span>
        </div>
        <div class="cue-list-scroll" id="cue-list-scroll">
          ${list.map((c, idx) => {
            const m = qc.byId.get(c.id);
            const isSel = c.id === state.selectedCueId;
            const cpsCls = m.cps > p.maxCps + 4 ? "status-err-text" : m.cps > p.maxCps ? "status-warn-text" : "status-muted-text";
            const gapHtml = idx > 0 ? renderGapDivider(c.startMs - list[idx - 1].endMs, p.minGap) : "";
            const isEmpty = !c.text.trim();
            return `
              ${gapHtml}
              <div class="desk-table-row ${isSel ? "selected" : ""}" data-cue-row="${c.id}" tabindex="0">
                <div class="cue-stripe ${m.highest}" style="height:100%;"></div>
                <span class="mono" style="font-size:12px;color:var(--text-muted);">${idx + 1}</span>
                <span class="tc" style="font-size:11px;color:var(--text-secondary);">${fmtTc(c.startMs)}</span>
                <span class="tc" style="font-size:11px;color:var(--text-muted);">${fmtTc(c.endMs)}</span>
                <span class="mono ${cpsCls}" style="font-size:11px;">${m.cps.toFixed(1)}</span>
                <div class="cell-text">
                  <div class="cell-main">${isEmpty ? `<span class="untrans-tag">${t("untranslated")}</span>` : highlightSearch(c.text).replace(/\n/g, " ↵ ")}</div>
                  ${state.bilingual && c.ref ? `<div class="cell-ref">${esc(c.ref.replace(/\n/g, " "))}</div>` : ""}
                </div>
              </div>
            `;
          }).join("") || `<div style="padding:24px;text-align:center;color:var(--text-muted);font-size:13px;">${t("noIssues")}</div>`}
        </div>
      `;
    }

    return `
      ${renderFilterPills(qc)}
      <div class="cue-list-scroll" id="cue-list-scroll">
        ${list.map((c, idx) => {
          const m = qc.byId.get(c.id);
          const isSel = c.id === state.selectedCueId || state.multiSelectIds.has(c.id);
          const cpsCls = m.cps > p.maxCps + 4 ? "status-err-text" : m.cps > p.maxCps ? "status-warn-text" : "";
          const gapHtml = idx > 0 ? renderGapDivider(c.startMs - list[idx - 1].endMs, p.minGap) : "";
          const isEmpty = !c.text.trim();
          return `
            ${gapHtml}
            <div class="cue-row ${isSel ? "selected" : ""}" data-cue-row="${c.id}">
              <div class="cue-stripe ${m.highest}"></div>
              <div class="cue-row-body">
                <div class="cue-row-meta">
                  <span class="cue-num-col" style="min-width:${numMinW}px;">${idx + 1}</span>
                  <button class="cue-tc-btn tc" data-seek-cue="${c.id}" aria-label="Seek to ${fmtTc(c.startMs)}">
                    ${fmtTc(c.startMs)} → ${fmtTc(c.endMs)}
                  </button>
                  <span class="cue-cps-tag ${cpsCls}">
                    ${m.highest === "err" ? icon("errCircle", "icon-sm") : m.highest === "warn" ? icon("warn", "icon-sm") : ""}
                    <span>${m.cps.toFixed(1)}</span>
                  </span>
                </div>
                <button class="cue-text-btn" data-edit-cue="${c.id}">${isEmpty ? `<span class="untrans-tag">${t("untranslated")}</span>` : highlightSearch(c.text)}</button>
                ${state.bilingual && c.ref ? `<div class="cue-ref-line">${esc(c.ref)}</div>` : ""}
              </div>
            </div>
          `;
        }).join("") || `<div style="padding:24px;text-align:center;color:var(--text-muted);font-size:13px;">${t("noIssues")}</div>`}
        ${state.userScrolledAway ? `<button class="cue-follow-pill" data-act="follow-playhead">${icon("arrowDown", "icon-sm")}<span>${t("followPlayhead")}</span></button>` : ""}
      </div>
    `;
  }

  function renderGapDivider(gapMs, minGap) {
    if (gapMs >= minGap) return "";
    if (gapMs < 0) return `<div class="cue-gap-divider err">${icon("errCircle", "icon-sm")}<span>${t("overlapErr")}</span><span class="tc">${gapMs}ms</span></div>`;
    return `<div class="cue-gap-divider warn">${icon("warn", "icon-sm")}<span>${t("gapShort")}</span><span class="tc">${gapMs}ms</span></div>`;
  }

  /* ---------------- Focus Translate View ---------------- */
  function renderFocusTranslate(qc) {
    const dev = currentDevice();
    const usableH = dev.h - 44;
    const imeH = state.imeOpen ? 268 : 0;
    const avail = usableH - imeH;
    const tier = avail >= 490 ? "full" : avail >= 400 ? "mid" : "tight";
    const sorted = [...state.cues].sort((a, b) => a.startMs - b.startMs);
    const idx = Math.max(0, sorted.findIndex((c) => c.id === state.selectedCueId));
    const cue = sorted[idx];
    const prev = sorted[idx - 1];
    const next = sorted[idx + 1];
    const m = qc.byId.get(cue.id);
    const p = QC_PROFILES[state.qcProfile];
    const sugg = spellSuggestions(cue);
    const cpsCls = m.cps > p.maxCps + 4 ? "status-err-text" : m.cps > p.maxCps ? "status-warn-text" : "status-ok-text";
    const frameSrc = state.videoShot === "bright" ? "./assets/frame-bright.jpg" : "./assets/frame-dark.jpg";
    const rawText = state.rawTags && cue.tags.length
      ? `${cue.tags.includes("\\an8") ? "{\\an8}" : ""}${cue.tags.includes("italic") ? "<i>" : ""}${cue.text}${cue.tags.includes("italic") ? "</i>" : ""}`
      : cue.text;

    return `
      <div class="focus-view">
        ${state.videoAttached ? (
          tier === "tight" && !state.focusMediaExpanded ? `
            <div class="focus-media-row compact">
              <button class="btn-icon" data-act="back2" aria-label="${t("back2s")}">${icon("back2", "icon-sm")}</button>
              <button class="btn-icon" data-act="play" aria-label="${t("play")}">${icon(state.playing ? "pause" : "play", "icon-sm")}</button>
              <span class="tc" style="font-size:11px;color:var(--text-secondary);" data-live-tc>${fmtTc(state.playheadMs, true)}</span>
              <span class="tc" style="font-size:11px;color:var(--text-muted);">· ${fmtDur(m.durMs)}</span>
              <button class="btn-ghost" data-act="toggle-focus-media" style="margin-inline-start:auto;font-size:11px;">${icon("film", "icon-sm")}</button>
            </div>
          ` : `
            <div class="focus-media-row">
              <div class="focus-mini-video" data-act="toggle-focus-media" role="button" aria-label="Mini preview">
                <img class="video-frame-img" src="${frameSrc}" alt="" />
                <div style="position:absolute;bottom:4px;inset-inline:4px;text-align:center;font-size:9px;background:rgba(0,0,0,0.78);padding:1px 3px;border-radius:2px;" data-live-sub>${esc(visibleChars(cue.text).split("\n")[0].slice(0, 26))}</div>
              </div>
              <div class="focus-media-controls">
                <div style="display:flex;align-items:center;justify-content:space-between;font-size:11px;">
                  <span class="tc" style="color:var(--text-primary);" data-live-tc>${fmtTc(state.playheadMs, true)}</span>
                  <span class="tc" style="color:var(--text-muted);">${fmtDur(m.durMs)}</span>
                </div>
                <div style="display:flex;align-items:center;gap:4px;">
                  <button class="btn-secondary" data-act="back2" style="min-height:36px;padding:0 10px;">${icon("back2", "icon-sm")}</button>
                  <button class="btn-secondary" data-act="play" style="min-height:36px;flex:1;">${icon(state.playing ? "pause" : "play", "icon-sm")}</button>
                  <button class="btn-secondary ${state.autoPlayCue ? "active" : ""}" data-act="toggle-loop" style="min-height:36px;padding:0 10px;">${icon("repeat", "icon-sm")}</button>
                </div>
              </div>
            </div>
          `
        ) : ""}

        ${tier === "full" && prev ? `<div class="focus-context-row"><span class="mono">↑ ${idx}</span><span style="overflow:hidden;text-overflow:ellipsis;">${esc(visibleChars(prev.text).replace(/\n/g, " "))}</span></div>` : ""}

        ${state.bilingual && cue.ref ? `
          <div class="focus-ref-box">
            <span style="flex:1;">${esc(cue.ref)}</span>
            <button class="btn-icon" data-act="copy-ref" style="min-width:30px;min-height:30px;" aria-label="${t("copyRef")}">${icon("copy", "icon-sm")}</button>
          </div>
        ` : ""}

        <div class="focus-telemetry">
          <div style="display:flex;align-items:center;gap:8px;font-size:11px;">
            <span class="mono" style="color:var(--text-muted);">#${idx + 1}</span>
            <span class="mono ${cpsCls}" data-live-cps>CPS ${m.cps.toFixed(1)}/${p.maxCps}</span>
            <span class="mono" style="color:var(--text-muted);" data-live-cpl>${m.maxCpl}/${p.maxCpl}</span>
          </div>
          <div class="jog-wheel ${state.lockTiming ? "locked" : ""}" id="jog-wheel" role="slider" aria-label="Jog wheel" tabindex="0">
            <span>${state.jogTarget === "start" ? t("start") : t("end")}</span>
            <span class="jog-ticks"></span>
            <span class="mono" style="font-size:10px;color:var(--text-muted);">±20ms</span>
          </div>
        </div>
        ${renderCpsVu(m.cps, p.maxCps)}

        ${tier !== "tight" ? `
          <div class="nudge-row">
            <div class="nudge-group">
              <button class="nudge-btn" data-nudge="start:-50" ${state.lockTiming ? "disabled" : ""}>-50</button>
              <button class="nudge-btn" data-nudge="start:now" ${state.lockTiming ? "disabled" : ""}>${t("start")}</button>
              <button class="nudge-btn" data-nudge="start:50" ${state.lockTiming ? "disabled" : ""}>+50</button>
            </div>
            <div class="nudge-group">
              <button class="nudge-btn" data-nudge="end:-50" ${state.lockTiming ? "disabled" : ""}>-50</button>
              <button class="nudge-btn" data-nudge="end:now" ${state.lockTiming ? "disabled" : ""}>${t("end")}</button>
              <button class="nudge-btn" data-nudge="end:50" ${state.lockTiming ? "disabled" : ""}>+50</button>
            </div>
          </div>
        ` : ""}

        ${cue.tags.length > 0 && !state.rawTags ? `
          <div class="tag-chips-row">
            ${cue.tags.map((tg) => `<button class="tag-chip" data-remove-tag="${tg}"><span>${tg === "\\an8" ? "موقعیت: an8" : "ایتالیک"}</span>${icon("close", "icon-sm")}</button>`).join("")}
            <button class="btn-ghost" data-act="toggle-raw" style="margin-inline-start:auto;min-height:24px;font-size:11px;">${icon("code", "icon-sm")}</button>
          </div>
        ` : ""}

        <div class="focus-editor-wrap">
          <div class="sub-textarea-shell">
            <textarea class="sub-textarea" id="active-cue-input" dir="${state.rawTags ? "ltr" : "auto"}" aria-label="${t("editText")}">${esc(rawText)}</textarea>
          </div>
        </div>

        ${sugg.length > 0 ? `
          <div class="suggestions-row">
            ${sugg.map((s) => `<button class="suggestion-chip" data-apply-sugg="${esc(s.from)}|${esc(s.to)}"><span>${esc(s.to)}</span><span class="mono" style="font-size:10px;color:var(--text-muted);">${s.score}</span></button>`).join("")}
          </div>
        ` : ""}

        ${tier === "full" && next ? `<div class="focus-context-row next-row"><span class="mono">↓ ${idx + 2}</span><span style="overflow:hidden;text-overflow:ellipsis;">${esc(visibleChars(next.text).replace(/\n/g, " "))}</span></div>` : ""}

        <div class="ime-toolbar">
          <button class="ime-tool-btn" data-act="insert-zwnj"><span class="mono">ZWNJ</span></button>
          <button class="ime-tool-btn" data-act="insert-dash"><span class="mono">- </span></button>
          <button class="ime-tool-btn" data-act="toggle-italic"><span class="mono">&lt;i&gt;</span></button>
          <button class="ime-tool-btn" data-act="auto-break">${icon("align", "icon-sm")}<span>${t("balance")}</span></button>
          <button class="ime-tool-btn" data-act="split-cue">${icon("scissors", "icon-sm")}</button>
          <button class="ime-tool-btn" data-act="toggle-raw">${icon("code", "icon-sm")}</button>
          <div style="display:flex;align-items:center;">
            <button class="ime-tool-btn" data-act="prev-cue">${icon("chevronRight", "dir-flip")}</button>
            <button class="ime-tool-btn" data-act="next-cue">${icon("chevronLeft", "dir-flip")}</button>
          </div>
        </div>
        ${state.imeOpen ? renderAndroidIme() : ""}
      </div>
    `;
  }

  function renderAndroidIme() {
    const rows = isRtl()
      ? [
          ["ض", "ص", "ث", "ق", "ف", "غ", "ع", "ه", "خ", "ح", "ج"],
          ["ش", "س", "ی", "ب", "ل", "ا", "ت", "ن", "م", "ک", "گ"],
          ["⇧", "ظ", "ط", "ز", "ر", "ذ", "د", "پ", "و", "⌫"],
        ]
      : [
          ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"],
          ["A", "S", "D", "F", "G", "H", "J", "K", "L"],
          ["⇧", "Z", "X", "C", "V", "B", "N", "M", "⌫"],
        ];
    return `
      <div class="android-ime" aria-label="Android Virtual Keyboard">
        ${rows.map((r) => `<div class="ime-row">${r.map((k) => `<div class="ime-key ${k === "⇧" || k === "⌫" ? "wide" : ""}">${k}</div>`).join("")}</div>`).join("")}
        <div class="ime-row">
          <div class="ime-key wide">123</div>
          <div class="ime-key">،</div>
          <div class="ime-key space">${isRtl() ? "فارسی" : "English"}</div>
          <div class="ime-key">.</div>
          <div class="ime-key wide">↵</div>
        </div>
      </div>
    `;
  }

  /* ---------------- Broadcast Dual-Envelope Waveform Timeline ---------------- */
  function renderTimeline(heightPx = 164) {
    return `
      <div class="timeline-wrap">
        <div class="timeline-toolbar">
          <div style="display:flex;align-items:center;gap:4px;">
            <button class="btn-ghost" data-act="wave-mode" data-mode="wave" style="min-height:28px;font-size:11px;${state.waveMode === "wave" ? "background:var(--bg-raised);color:var(--text-primary);" : ""}">${t("wave")}</button>
            <button class="btn-ghost" data-act="wave-mode" data-mode="spec" style="min-height:28px;font-size:11px;${state.waveMode === "spec" ? "background:var(--bg-raised);color:var(--text-primary);" : ""}">${t("spec")}</button>
            <span class="harness-sep" style="height:14px;"></span>
            <button class="btn-ghost" data-act="toggle-snap-cut" style="min-height:28px;font-size:11px;color:${state.snapCut ? "var(--text-primary)" : "var(--text-muted)"};">${icon("magnet", "icon-sm")}<span>${t("snapCut")}</span></button>
            <button class="btn-ghost" data-act="toggle-snap-vad" style="min-height:28px;font-size:11px;color:${state.snapVad ? "var(--text-primary)" : "var(--text-muted)"};">${t("snapVad")}</button>
          </div>
          <div style="display:flex;align-items:center;gap:4px;">
            <button class="btn-ghost" data-act="center-playhead" style="min-height:28px;padding:0 6px;font-size:11px;" title="${t("center")}">${icon("crosshair", "icon-sm")}</button>
            <button class="btn-ghost mono" data-act="zoom-out" style="min-height:28px;min-width:28px;padding:0 4px;">−</button>
            <span class="mono" style="font-size:11px;color:var(--text-muted);">${state.zoom.toFixed(1)}x</span>
            <button class="btn-ghost mono" data-act="zoom-in" style="min-height:28px;min-width:28px;padding:0 4px;">+</button>
          </div>
        </div>
        <div class="timeline-canvas-box" style="height:${heightPx}px;" data-timeline-box>
          <canvas class="timeline-canvas" data-h="${heightPx}"></canvas>
          ${state.lastMagLabel ? `<div class="timeline-magnifier">${state.lastMagLabel}</div>` : ""}
          ${state.hoverTimelineMs != null ? `<div class="timeline-hover-badge">${fmtTc(state.hoverTimelineMs)}</div>` : ""}
        </div>
      </div>
    `;
  }

  function drawAllTimelines() {
    document.querySelectorAll(".timeline-canvas").forEach(drawTimelineCanvas);
  }

  function drawTimelineCanvas(canvas) {
    const box = canvas.parentElement;
    if (!box) return;
    const rect = box.getBoundingClientRect();
    const w = Math.max(100, Math.floor(rect.width));
    const h = Math.max(80, Math.floor(rect.height));
    const dpr = window.devicePixelRatio || 1;
    if (canvas.width !== w * dpr || canvas.height !== h * dpr) {
      canvas.width = w * dpr;
      canvas.height = h * dpr;
    }
    const ctx = canvas.getContext("2d");
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    ctx.fillStyle = "#0f0f10";
    ctx.fillRect(0, 0, w, h);

    const spanMs = 14000 / state.zoom;
    const startMs = state.timelineCenterMs - spanMs * 0.45;
    const endMs = startMs + spanMs;
    const msToX = (ms) => ((ms - startMs) / spanMs) * w;

    // 1. Time Ruler with major + minor ticks
    ctx.fillStyle = "#141415";
    ctx.fillRect(0, 0, w, 22);
    ctx.strokeStyle = "rgba(237,237,237,0.09)";
    ctx.beginPath(); ctx.moveTo(0, 22.5); ctx.lineTo(w, 22.5); ctx.stroke();

    const majorStep = spanMs > 18000 ? 5000 : spanMs > 7000 ? 2000 : 1000;
    const minorStep = majorStep / 4;
    const firstMinor = Math.ceil(startMs / minorStep) * minorStep;
    ctx.font = '10px "IBM Plex Mono", monospace';
    for (let ms = firstMinor; ms <= endMs; ms += minorStep) {
      const x = msToX(ms);
      const isMajor = Math.abs(ms % majorStep) < 1;
      ctx.strokeStyle = isMajor ? "rgba(237,237,237,0.28)" : "rgba(237,237,237,0.1)";
      ctx.beginPath(); ctx.moveTo(x, isMajor ? 11 : 17); ctx.lineTo(x, 22); ctx.stroke();
      if (isMajor) {
        ctx.fillStyle = "#8a8a91";
        ctx.fillText(fmtTc(ms, true).slice(3), x + 4, 12);
      }
    }

    // 2. Dual-Envelope RMS + Peak Waveform (or Spectrogram)
    const waveTop = 24;
    const waveH = Math.max(32, Math.floor(h - 88));
    const midY = waveTop + waveH / 2;

    // Center zero line
    ctx.strokeStyle = "rgba(237,237,237,0.06)";
    ctx.beginPath(); ctx.moveTo(0, midY); ctx.lineTo(w, midY); ctx.stroke();

    if (state.waveMode === "wave") {
      // Peak outer envelope + dense RMS core
      for (let x = 0; x < w; x += 2) {
        const ms = startMs + (x / w) * spanMs;
        const speech = state.cues.some((c) => ms >= c.startMs + 60 && ms <= c.endMs - 80);
        const burst = Math.abs(Math.sin(ms * 0.013) * Math.cos(ms * 0.0041));
        const syl = 0.55 + 0.45 * Math.sin(ms * 0.0029);
        const peakNorm = speech ? Math.min(0.95, 0.24 + burst * 0.7 * syl) : 0.04 + burst * 0.07;
        const rmsNorm = peakNorm * (speech ? 0.56 : 0.42);
        const pH = peakNorm * (waveH * 0.46);
        const rH = rmsNorm * (waveH * 0.46);

        ctx.fillStyle = "rgba(237, 237, 237, 0.14)";
        ctx.fillRect(x, midY - pH, 1.5, pH * 2);
        ctx.fillStyle = speech ? "rgba(237, 237, 237, 0.36)" : "rgba(237, 237, 237, 0.16)";
        ctx.fillRect(x, midY - rH, 1.5, rH * 2);
      }
    } else {
      const bands = 10;
      const bh = waveH / bands;
      for (let x = 0; x < w; x += 3) {
        const ms = startMs + (x / w) * spanMs;
        const speech = state.cues.some((c) => ms >= c.startMs && ms <= c.endMs);
        for (let b = 0; b < bands; b++) {
          const weight = 1 - Math.abs(b - 5.5) / 6;
          const v = speech ? (0.14 + 0.65 * weight * Math.abs(Math.sin(ms * 0.008 + b * 0.75))) : 0.03 + 0.04 * weight;
          ctx.fillStyle = `rgba(237, 237, 237, ${v.toFixed(2)})`;
          ctx.fillRect(x, waveTop + b * bh, 2.5, bh - 0.8);
        }
      }
    }

    // 3. Shot changes
    SHOT_CHANGES.forEach((sc) => {
      if (sc < startMs || sc > endMs) return;
      const x = msToX(sc);
      ctx.strokeStyle = "rgba(237,237,237,0.34)";
      ctx.setLineDash([3, 3]);
      ctx.beginPath(); ctx.moveTo(x, 22); ctx.lineTo(x, h); ctx.stroke();
      ctx.setLineDash([]);
      ctx.fillStyle = "#d4d4d8";
      ctx.beginPath(); ctx.moveTo(x - 4, 22); ctx.lineTo(x + 4, 22); ctx.lineTo(x, 28); ctx.closePath(); ctx.fill();
    });

    // 4. VAD speech bar
    const vadY = waveTop + waveH + 2;
    ctx.fillStyle = "rgba(237,237,237,0.04)";
    ctx.fillRect(0, vadY, w, 10);
    state.cues.forEach((c) => {
      const x1 = msToX(c.startMs + 80);
      const x2 = msToX(c.endMs - 100);
      if (x2 < 0 || x1 > w) return;
      ctx.fillStyle = "rgba(76, 195, 138, 0.44)";
      ctx.fillRect(Math.max(0, x1), vadY + 2, Math.max(2, x2 - x1), 6);
    });

    // 5. Subtitle blocks (auto 2-lane)
    const laneTop = vadY + 14;
    const laneH = Math.max(22, Math.floor((h - laneTop - 4) / 2) - 2);
    const qc = computeQc();
    const sorted = [...state.cues].sort((a, b) => a.startMs - b.startMs);
    const laneEnd = [-Infinity, -Infinity];

    sorted.forEach((c, idx) => {
      const x1 = msToX(c.startMs);
      const x2 = msToX(c.endMs);
      if (x2 < -10 || x1 > w + 10) return;

      let lane = 0;
      if (c.startMs < laneEnd[0]) lane = 1;
      laneEnd[lane] = c.endMs;

      const y = laneTop + lane * (laneH + 3);
      const bw = Math.max(12, x2 - x1);
      const isSel = c.id === state.selectedCueId;
      const info = qc.byId.get(c.id);

      ctx.fillStyle = isSel ? "#2c2c2f" : "#19191b";
      ctx.strokeStyle = isSel ? "#ededed" : info.highest === "err" ? "#e5484d" : info.highest === "warn" ? "#d9a441" : "rgba(237,237,237,0.22)";
      ctx.lineWidth = isSel ? 1.5 : 1;
      roundRect(ctx, x1, y, bw, laneH, 5);
      ctx.fill();
      ctx.stroke();

      // Subtle crisp top highlight on selected cue
      if (isSel) {
        ctx.fillStyle = "rgba(255,255,255,0.22)";
        ctx.fillRect(x1 + 5, y + 1, Math.max(0, bw - 10), 1);
      }

      // Overlap diagonal hatch
      if (idx > 0 && c.startMs < sorted[idx - 1].endMs) {
        const ox1 = Math.max(x1, msToX(c.startMs));
        const ox2 = Math.min(x2, msToX(sorted[idx - 1].endMs));
        if (ox2 > ox1) {
          ctx.save();
          ctx.beginPath(); ctx.rect(ox1, y, ox2 - ox1, laneH); ctx.clip();
          ctx.strokeStyle = "rgba(229, 72, 77, 0.72)"; ctx.lineWidth = 1.5;
          for (let hx = ox1 - laneH; hx < ox2 + laneH; hx += 6) {
            ctx.beginPath(); ctx.moveTo(hx, y + laneH); ctx.lineTo(hx + laneH, y); ctx.stroke();
          }
          ctx.restore();
        }
      }

      // Trim handles ONLY on selected cue
      if (isSel) {
        ctx.fillStyle = "#ededed";
        ctx.fillRect(x1, y + 4, 4, laneH - 8);
        ctx.fillRect(x2 - 4, y + 4, 4, laneH - 8);
      }

      if (bw > 28) {
        ctx.fillStyle = isSel ? "#ededed" : "#a1a1a6";
        ctx.font = '10px "IBM Plex Mono", monospace';
        const snippet = visibleChars(c.text).split("\n")[0];
        ctx.fillText(bw > 95 ? `#${idx + 1} ${snippet.slice(0, 12)}` : `#${idx + 1}`, x1 + 8, y + laneH / 2 + 3.5);
      }
    });

    // 6. Hover cursor hairline
    if (state.hoverTimelineMs != null) {
      const hx = msToX(state.hoverTimelineMs);
      if (hx >= 0 && hx <= w) {
        ctx.strokeStyle = "rgba(237,237,237,0.28)";
        ctx.lineWidth = 1;
        ctx.beginPath(); ctx.moveTo(hx, 22); ctx.lineTo(hx, h); ctx.stroke();
      }
    }

    // 7. Playhead with numeric ruler cap badge
    const px = msToX(state.playheadMs);
    if (px >= 0 && px <= w) {
      ctx.strokeStyle = "#ededed";
      ctx.lineWidth = 1.5;
      ctx.beginPath(); ctx.moveTo(px, 16); ctx.lineTo(px, h); ctx.stroke();
      const capText = fmtTc(state.playheadMs, true).slice(3);
      const cw = 48;
      const cx = Math.max(2, Math.min(w - cw - 2, px - cw / 2));
      ctx.fillStyle = "#ededed";
      roundRect(ctx, cx, 2, cw, 15, 3);
      ctx.fill();
      ctx.fillStyle = "#111112";
      ctx.font = '500 9px "IBM Plex Mono", monospace';
      ctx.fillText(capText, cx + 4, 12.5);
    }
  }

  function roundRect(ctx, x, y, w, h, r) {
    ctx.beginPath();
    ctx.moveTo(x + r, y);
    ctx.arcTo(x + w, y, x + w, y + h, r);
    ctx.arcTo(x + w, y + h, x, y + h, r);
    ctx.arcTo(x, y + h, x, y, r);
    ctx.arcTo(x, y, x + w, y, r);
    ctx.closePath();
  }

  /* ---------------- Screen Renderers ---------------- */
  function renderHub() {
    const dev = currentDevice();
    const isTwoCol = dev.w >= 600 || dev.full;
    const lp = RECENT_PROJECTS[0];

    const continueCard = `
      <div class="hub-continue-card">
        <div class="hub-continue-eyebrow"><span>${t("continueTitle")}</span><span class="mono">${lp.progress}%</span></div>
        <div class="hub-continue-name">${lp.name}</div>
        <div class="hub-continue-sub">${icon("film", "icon-sm")}<span>${lp.video}</span></div>
        <div class="progress-track-2"><span style="width:${lp.progress}%"></span></div>
        <div class="hub-meta-line"><span class="mono">${lp.format} · ${lp.enc}</span><span>·</span><span>${t("linesUnit")} ${lp.lastLine}/${lp.cues}</span><span>·</span><span>${lp.updated}</span></div>
        <button class="btn-primary" style="width:100%;" data-act="open-editor">${t("continueBtn")}</button>
      </div>
    `;

    const quickBtns = `
      <div class="hub-quick-grid ${isTwoCol ? "vertical" : ""}">
        <button class="hub-quick-btn" data-act="open-editor">${icon("fileText")}<span>${t("openSub")}</span></button>
        <button class="hub-quick-btn" data-act="open-modal" data-modal="track">${icon("film")}<span>${t("startVideo")}</span></button>
        <button class="hub-quick-btn" data-act="open-modal" data-modal="batch">${icon("layers")}<span>${t("batchConvert")}</span></button>
      </div>
    `;

    const recentList = `
      <div class="section-label"><span>${t("recentProjects")}</span><span class="mono">${RECENT_PROJECTS.length}</span></div>
      <div class="hub-recent-list">
        ${RECENT_PROJECTS.map((p) => `
          <div class="hub-recent-row">
            <button style="flex:1;min-width:0;display:flex;align-items:center;gap:12px;" data-act="open-editor">
              <div class="hub-recent-info">
                <div class="hub-recent-title"><span>${p.name}</span>${p.dirty ? `<span class="hub-dirty-dot"></span>` : ""}</div>
                <div class="hub-recent-meta"><span class="mono">${p.format}</span><span>·</span><span>${p.cues} ${t("linesUnit")}</span><span>·</span><span class="mono">${p.progress}%</span><span>·</span><span>${p.updated}</span></div>
              </div>
            </button>
            <button class="btn-icon" data-act="open-modal" data-modal="snapshots" aria-label="${t("snapshots")}">${icon("moreVertical")}</button>
          </div>
        `).join("")}
      </div>
    `;

    return `
      <div class="hub">
        <div class="hub-topbar">
          <div class="hub-title">${icon("fileText")}<span>${t("appTitle")}</span></div>
          <div style="display:flex;gap:4px;">
            <button class="btn-icon" data-act="open-editor" aria-label="${t("searchTitle")}">${icon("search")}</button>
            <button class="btn-icon" data-act="open-modal" data-modal="export" aria-label="${t("exportTitle")}">${icon("settings")}</button>
          </div>
        </div>
        <div class="hub-body ${isTwoCol ? "two-col" : ""}">
          ${isTwoCol ? `<div class="hub-col-start">${continueCard}${quickBtns}</div><div class="hub-col-end">${recentList}</div>` : `${continueCard}${quickBtns}${recentList}`}
        </div>
      </div>
    `;
  }

  function renderMobile(qc) {
    let body = "";
    if (state.mobileView === "browse") {
      const videoBlock = state.videoAttached && !state.videoCollapsed ? renderVideoStage("mobile") : renderCollapsedVideoStrip();
      body = `${videoBlock}${renderCueList(qc, false)}`;
    } else if (state.mobileView === "translate") {
      body = renderFocusTranslate(qc);
    } else {
      const dev = currentDevice();
      const cue = getSelectedCue();
      const m = qc.byId.get(cue.id);
      const canvasH = dev.h <= 740 ? 148 : 176;
      body = `
        ${state.videoAttached ? renderVideoStage("mobile") : renderCollapsedVideoStrip()}
        <div class="spotting-active-card">
          <div style="display:flex;align-items:center;justify-content:space-between;font-size:11px;color:var(--text-muted);">
            <span class="tc">${fmtTc(cue.startMs)} → ${fmtTc(cue.endMs)} · ${fmtDur(m.durMs)}</span>
            <span class="mono">CPS ${m.cps.toFixed(1)}</span>
          </div>
          <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;">
            <span style="font-size:14px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${esc(visibleChars(cue.text).replace(/\n/g, " "))}</span>
            <button class="btn-secondary" data-view="translate" style="min-height:32px;padding:0 10px;font-size:12px;flex-shrink:0;">${icon("edit", "icon-sm")}<span>${t("editText")}</span></button>
          </div>
        </div>
        ${renderTimeline(canvasH)}
        <div class="spotting-controls">
          <button class="btn-icon" data-act="play" aria-label="${t("play")}">${icon(state.playing ? "pause" : "play")}</button>
          <button class="spot-a11y-btn ${state.spottingStartMs != null ? "armed" : ""}" data-act="spot-tap-toggle" aria-label="${state.spottingStartMs == null ? t("markStart") : t("markEnd")}">${state.spottingStartMs == null ? t("markStart") : t("markEnd")}</button>
          <button class="btn-icon" data-act="split-cue" aria-label="${t("split")}">${icon("scissors")}</button>
          <button class="hold-spot-btn ${state.spottingStartMs != null ? "spotting" : ""}" id="hold-spot-btn">
            ${icon("record", "icon-sm")}
            <span>${state.spottingStartMs != null ? t("spottingNow") : t("holdSpot")}</span>
          </button>
        </div>
      `;
    }
    return `${renderTopBar(qc, false)}<div style="flex:1;min-height:0;display:flex;flex-direction:column;overflow:hidden;">${body}</div>${state.mobileView === "translate" && state.imeOpen ? "" : renderBottomBar(qc)}`;
  }

  function renderLandscape(qc) {
    const cue = getSelectedCue();
    const m = qc.byId.get(cue.id);
    const p = QC_PROFILES[state.qcProfile];
    const sugg = spellSuggestions(cue);
    return `
      <div class="landscape-grid">
        <div class="landscape-col-media">
          <div class="top-bar" style="min-height:40px;">
            <button class="btn-icon" data-act="open-drawer" style="min-width:40px;min-height:40px;">${icon("menu")}</button>
            <span style="font-size:12px;font-weight:500;flex:1;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">PlanetEarth.S03E02.fa.srt</span>
            <button class="btn-icon" data-act="undo" style="min-width:36px;min-height:36px;" ${state.history.length ? "" : "disabled"}>${icon("undo", "dir-flip")}</button>
            <button class="btn-icon" data-act="redo" style="min-width:36px;min-height:36px;" ${state.future.length ? "" : "disabled"}>${icon("redo", "dir-flip")}</button>
          </div>
          ${state.videoAttached ? renderVideoStage("landscape") : renderCollapsedVideoStrip()}
          ${renderTimeline(94)}
        </div>
        <div class="landscape-col-edit">
          <div class="focus-telemetry" style="min-height:40px;">
            <span class="tc" style="font-size:11px;">#${state.cues.findIndex((c) => c.id === cue.id) + 1} · ${fmtTc(cue.startMs, true)} → ${fmtTc(cue.endMs, true)}</span>
            <span class="mono" data-live-cps style="font-size:11px;color:${m.cps > p.maxCps ? "var(--qc-warn)" : "var(--qc-ok)"};">CPS ${m.cps.toFixed(1)}</span>
          </div>
          ${renderCpsVu(m.cps, p.maxCps)}
          ${state.bilingual && cue.ref ? `<div class="focus-ref-box">${esc(cue.ref)}</div>` : ""}
          <div class="focus-editor-wrap"><div class="sub-textarea-shell"><textarea class="sub-textarea" id="active-cue-input" dir="auto">${esc(cue.text)}</textarea></div></div>
          ${sugg.length ? `<div class="suggestions-row">${sugg.map((s) => `<button class="suggestion-chip" data-apply-sugg="${esc(s.from)}|${esc(s.to)}">${esc(s.to)}</button>`).join("")}</div>` : ""}
          <div class="ime-toolbar" style="min-height:44px;">
            <button class="ime-tool-btn" data-act="insert-zwnj"><span class="mono">ZWNJ</span></button>
            <button class="ime-tool-btn" data-act="insert-dash"><span class="mono">- </span></button>
            <button class="ime-tool-btn" data-act="auto-break">${icon("align", "icon-sm")}<span>${t("balance")}</span></button>
            <button class="ime-tool-btn" data-act="split-cue">${icon("scissors", "icon-sm")}</button>
            <button class="ime-tool-btn" data-act="prev-cue">${icon("chevronRight", "dir-flip")}</button>
            <button class="ime-tool-btn" data-act="next-cue">${icon("chevronLeft", "dir-flip")}</button>
          </div>
        </div>
      </div>
    `;
  }

  function renderMedium(qc) {
    const cue = getSelectedCue();
    const m = qc.byId.get(cue.id);
    const p = QC_PROFILES[state.qcProfile];
    const sugg = spellSuggestions(cue);
    return `
      <div class="top-bar desktop" style="min-height:44px;">
        <button class="btn-icon" data-act="open-drawer">${icon("menu")}</button>
        <div class="top-bar-file"><div class="top-bar-filename">PlanetEarth.S03E02.fa.srt <span class="hub-dirty-dot"></span></div></div>
        <button class="btn-icon ${state.searchDockOpen ? "active" : ""}" data-act="toggle-search-dock">${icon("search")}</button>
        <button class="btn-icon ${state.lockTiming ? "active" : ""}" data-act="toggle-lock">${icon(state.lockTiming ? "lock" : "unlock")}</button>
        <button class="btn-icon" data-act="undo" ${state.history.length ? "" : "disabled"}>${icon("undo", "dir-flip")}</button>
        <button class="btn-icon" data-act="redo" ${state.future.length ? "" : "disabled"}>${icon("redo", "dir-flip")}</button>
        <button class="qc-nav-pill ${qc.errCount ? "has-err" : "has-warn"}" data-act="next-qc">${icon("flag", "icon-sm")}<span class="mono" data-live-qc-count>${qc.errCount + qc.warnCount}</span></button>
        <button class="btn-secondary" data-act="open-modal" data-modal="export" style="min-height:34px;">${icon("download", "icon-sm")}<span>${t("export")}</span></button>
      </div>
      ${renderSearchDock()}
      <div class="medium-top">
        <div class="medium-top-media">${state.videoAttached ? renderVideoStage("desktop") : renderCollapsedVideoStrip()}</div>
        <div class="medium-top-edit">
          ${state.bilingual && cue.ref ? `<div class="focus-ref-box">${esc(cue.ref)}</div>` : ""}
          <div class="focus-telemetry">
            <span class="tc" style="font-size:11px;">${fmtTc(cue.startMs, true)} → ${fmtTc(cue.endMs, true)}</span>
            <span class="mono" data-live-cps style="font-size:11px;color:${m.cps > p.maxCps ? "var(--qc-warn)" : "var(--qc-ok)"};">CPS ${m.cps.toFixed(1)}</span>
          </div>
          ${renderCpsVu(m.cps, p.maxCps)}
          <div class="focus-editor-wrap"><div class="sub-textarea-shell"><textarea class="sub-textarea" id="active-cue-input" dir="auto">${esc(cue.text)}</textarea></div></div>
          ${sugg.length ? `<div class="suggestions-row">${sugg.map((s) => `<button class="suggestion-chip" data-apply-sugg="${esc(s.from)}|${esc(s.to)}">${esc(s.to)}</button>`).join("")}</div>` : ""}
          <div class="ime-toolbar">
            <button class="ime-tool-btn" data-act="insert-zwnj"><span class="mono">ZWNJ</span></button>
            <button class="ime-tool-btn" data-act="auto-break">${icon("align", "icon-sm")}<span>${t("balance")}</span></button>
            <button class="ime-tool-btn" data-act="split-cue">${icon("scissors", "icon-sm")}</button>
            <button class="ime-tool-btn" data-act="prev-cue">${icon("chevronRight", "dir-flip")}</button>
            <button class="ime-tool-btn" data-act="next-cue">${icon("chevronLeft", "dir-flip")}</button>
          </div>
        </div>
      </div>
      <div class="medium-bottom">
        <div class="tab-bar">
          <button class="${state.mediumTab === "table" ? "active" : ""}" data-med-tab="table">${t("tabTable")}</button>
          <button class="${state.mediumTab === "timeline" ? "active" : ""}" data-med-tab="timeline">${t("tabTimeline")}</button>
        </div>
        ${state.mediumTab === "table" ? renderCueList(qc, true) : `<div style="flex:1;padding:12px 0;background:var(--bg-deep);display:flex;flex-direction:column;justify-content:center;">${renderTimeline(220)}</div>`}
      </div>
    `;
  }

  function renderExpandedStudio(qc) {
    const dev = currentDevice();
    const effectiveW = dev.full ? window.innerWidth : dev.w;
    const isOverlayInspector = effectiveW < 1160;
    const cue = getSelectedCue();
    const m = qc.byId.get(cue.id);
    const p = QC_PROFILES[state.qcProfile];
    const sugg = spellSuggestions(cue);
    const showTable = state.studioPreset !== "timing";
    const showTimeline = state.studioPreset !== "translate" && !state.imeOpen;
    const tlHeight = state.studioPreset === "timing" ? 248 : 158;

    return `
      ${renderTopBar(qc, true)}
      <div class="studio-shell">
        <aside class="tool-rail" aria-label="Tool rail">
          <button class="btn-icon" data-act="open-drawer" aria-label="${t("menu")}">${icon("menu")}</button>
          <button class="btn-icon ${state.inspectorTab === "qc" ? "active" : ""}" data-inspector="qc" title="${t("qcTitle")}">${icon("flag")}</button>
          <button class="btn-icon ${state.inspectorTab === "spell" ? "active" : ""}" data-inspector="spell" title="${t("catItems.faAudit")}">${icon("edit")}</button>
          <button class="btn-icon ${state.inspectorTab === "search" ? "active" : ""}" data-inspector="search" title="${t("searchTitle")}">${icon("search")}</button>
          <button class="btn-icon ${state.inspectorTab === "glossary" ? "active" : ""}" data-inspector="glossary" title="${t("glossaryTitle")}">${icon("book")}</button>
          <div class="tool-rail-spacer"></div>
          <button class="btn-icon" data-act="cycle-preset" title="${t("presetLabel")}">${icon("layout")}</button>
          <button class="btn-icon" data-act="open-modal" data-modal="export" title="${t("exportTitle")}">${icon("settings")}</button>
        </aside>

        ${state.inspectorTab ? renderInspector(qc, isOverlayInspector) : ""}

        <div class="studio-main">
          <div class="studio-upper">
            ${showTable ? `<div class="studio-table-pane">${renderCueList(qc, true)}</div>` : ""}
            <div class="studio-editor-pane">
              ${state.videoAttached ? renderVideoStage("desktop") : renderCollapsedVideoStrip()}
              <div class="studio-editor-form">
                ${state.bilingual && cue.ref ? `<div class="focus-ref-box" style="border:1px solid var(--border-hairline);border-radius:var(--r-md);"><span>${esc(cue.ref)}</span><button class="btn-icon" data-act="copy-ref" style="min-width:28px;min-height:28px;">${icon("copy", "icon-sm")}</button></div>` : ""}
                <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;font-size:12px;">
                  <span class="tc">${fmtTc(cue.startMs)} → ${fmtTc(cue.endMs)}</span>
                  <span class="mono" data-live-cps style="color:${m.cps > p.maxCps ? "var(--qc-warn)" : "var(--qc-ok)"};">CPS ${m.cps.toFixed(1)}/${p.maxCps}</span>
                  <span class="mono" data-live-cpl style="color:var(--text-muted);">${m.maxCpl}/${p.maxCpl}</span>
                </div>
                ${renderCpsVu(m.cps, p.maxCps)}
                <div class="sub-textarea-shell" style="min-height:88px;">
                  <textarea class="sub-textarea" id="active-cue-input" dir="auto">${esc(cue.text)}</textarea>
                  <div class="cpl-ruler-42" title="${t("charsLimit")}"></div>
                </div>
                ${sugg.length ? `<div class="suggestions-row" style="border:1px solid var(--border-hairline);border-radius:var(--r-md);">${sugg.map((s) => `<button class="suggestion-chip" data-apply-sugg="${esc(s.from)}|${esc(s.to)}">${esc(s.to)} <span class="mono" style="font-size:10px;color:var(--text-muted);">${s.score}</span></button>`).join("")}</div>` : ""}
                <div style="display:flex;align-items:center;gap:4px;flex-wrap:wrap;">
                  <button class="btn-secondary" data-act="insert-zwnj" style="min-height:32px;padding:0 10px;font-size:11px;"><span class="mono">ZWNJ</span></button>
                  <button class="btn-secondary" data-act="insert-dash" style="min-height:32px;padding:0 10px;font-size:11px;"><span class="mono">- </span></button>
                  <button class="btn-secondary" data-act="toggle-italic" style="min-height:32px;padding:0 10px;font-size:11px;"><span class="mono">&lt;i&gt;</span></button>
                  <button class="btn-secondary" data-act="auto-break" style="min-height:32px;padding:0 10px;font-size:11px;">${icon("align", "icon-sm")}<span>${t("balance")}</span></button>
                  <button class="btn-secondary" data-act="split-cue" style="min-height:32px;padding:0 10px;font-size:11px;">${icon("scissors", "icon-sm")}<span>${t("split")}</span></button>
                  <button class="btn-secondary" data-act="open-modal" data-modal="align" style="min-height:32px;padding:0 8px;font-size:11px;"><span class="mono">an${cue.align || 2}</span></button>
                  <button class="btn-ghost" data-act="prev-cue" style="margin-inline-start:auto;min-height:32px;">${icon("chevronRight", "dir-flip")}</button>
                  <button class="btn-ghost" data-act="next-cue" style="min-height:32px;">${icon("chevronLeft", "dir-flip")}</button>
                </div>
              </div>
            </div>
          </div>
          ${showTimeline ? renderTimeline(tlHeight) : ""}
        </div>
      </div>
      <div class="status-bar">
        <div style="display:flex;align-items:center;gap:12px;">
          <span class="mono">SRT (98%)</span>
          <span class="mono">Win-1256 → UTF-8</span>
          <span class="mono">23.976 fps</span>
          <span>${state.cues.length} ${t("linesUnit")}</span>
        </div>
        <div style="display:flex;align-items:center;gap:10px;">
          <span>${t("presetLabel")}: ${t(state.studioPreset === "studio" ? "presetStudio" : state.studioPreset === "translate" ? "presetTranslate" : "presetTiming")}</span>
          <span>·</span>
          <span>${p.name}</span>
          ${isOverlayInspector && state.inspectorTab ? `<span class="status-warn-text">Overlay</span>` : ""}
        </div>
      </div>
      ${state.imeOpen ? renderAndroidIme() : ""}
    `;
  }

  function renderInspector(qc, isOverlay) {
    let title = "";
    let body = "";
    if (state.inspectorTab === "qc") {
      title = `${t("qcTitle")} (${qc.issues.length})`;
      body = qc.issues.map((i) => `
        <button class="qc-issue-card" data-jump-cue="${i.cueId}">
          <div style="display:flex;align-items:center;justify-content:space-between;font-size:11px;">
            <span class="mono">#${i.index}</span>
            <span class="${i.sev === "err" ? "status-err-text" : i.sev === "warn" ? "status-warn-text" : "status-muted-text"}">${i.sev.toUpperCase()}</span>
          </div>
          <div style="font-size:13px;">${esc(i.msg)}</div>
        </button>
      `).join("") || `<div style="color:var(--text-muted);font-size:13px;">${t("noIssues")}</div>`;
    } else if (state.inspectorTab === "spell") {
      title = t("catItems.faAudit");
      const allS = state.cues.flatMap((c, i) => spellSuggestions(c).map((s) => ({ ...s, cueId: c.id, num: i + 1 })));
      body = allS.map((s) => `
        <div class="qc-issue-card">
          <div style="display:flex;justify-content:space-between;font-size:11px;color:var(--text-muted);"><span class="mono">#${s.num}</span><span class="mono">${s.score}</span></div>
          <div style="font-size:13px;"><span class="status-err-text">${esc(s.from)}</span> → <span class="status-ok-text">${esc(s.to)}</span></div>
          <button class="btn-secondary" data-fix-inline="${s.cueId}|${esc(s.from)}|${esc(s.to)}" style="min-height:30px;font-size:11px;margin-top:4px;">${t("apply")}</button>
        </div>
      `).join("") || `<div style="color:var(--text-muted);font-size:13px;">${t("noIssues")}</div>`;
    } else if (state.inspectorTab === "search") {
      title = t("searchTitle");
      body = `
        <div class="form-field"><label class="form-label">${t("findPlaceholder")}</label><input class="form-input" id="insp-find" value="${esc(state.searchQuery)}" /></div>
        <div class="form-field"><label class="form-label">${t("replacePlaceholder")}</label><input class="form-input" id="insp-rep" value="${esc(state.replaceQuery)}" /></div>
        <button class="btn-primary" data-act="run-replace" style="width:100%;">${t("replaceAll")}</button>
      `;
    } else {
      title = t("glossaryTitle");
      body = state.glossary.map((g, i) => {
        const hits = state.cues.filter((c) => c.text.includes(g.wrong)).length;
        return `<div class="rule-row" style="justify-content:space-between;"><span><span class="status-err-text">${esc(g.wrong)}</span> → <span class="status-ok-text">${esc(g.right)}</span></span><span class="mono" style="font-size:11px;color:var(--text-muted);">${hits}</span></div>`;
      }).join("") + `<button class="btn-secondary" data-act="open-modal" data-modal="glossary" style="width:100%;min-height:36px;">${t("glossaryTitle")}</button>`;
    }

    return `
      <div class="inspector-pane ${isOverlay ? "overlay" : ""}">
        <div class="inspector-header"><span>${title}</span><button class="btn-icon" data-act="close-inspector" style="min-width:32px;min-height:32px;">${icon("close", "icon-sm")}</button></div>
        <div class="inspector-body">${body}</div>
      </div>
    `;
  }

  /* ---------------- Drawer ---------------- */
  function renderDrawer() {
    if (!state.drawerOpen) return "";
    const c = STR[state.lang].catItems;
    const item = (ic, label, modal, meta = "") =>
      `<button class="drawer-item" ${modal ? `data-open-modal="${modal}"` : `data-act="drawer-noop"`}>${icon(ic, "icon-sm")}<span>${label}</span>${meta ? `<span class="meta mono">${meta}</span>` : ""}</button>`;

    return `
      <div class="backdrop" data-act="close-drawer">
        <nav class="drawer" onclick="event.stopPropagation()" aria-label="${t("menu")}">
          <div class="drawer-header">
            <div style="display:flex;align-items:center;justify-content:space-between;">
              <strong style="font-size:14px;font-weight:500;">PlanetEarth.S03E02.fa.srt</strong>
              <button class="btn-icon" data-act="close-drawer" style="min-width:36px;min-height:36px;">${icon("close")}</button>
            </div>
            <div style="font-size:12px;color:var(--text-muted);display:flex;justify-content:space-between;">
              <span>${state.cues.length} ${t("linesUnit")} · ${t("saved")}</span>
              <button data-act="go-hub" style="color:var(--text-primary);text-decoration:underline;">${t("drawerBackHub")}</button>
            </div>
          </div>
          <div class="drawer-scroll">
            <div class="drawer-cat">${t("catProject")}</div>
            ${item("fileText", c.open, "track", "28")}
            ${item("layers", c.bilingual, null)}
            ${item("film", c.video, "track", "MKV")}
            ${item("download", c.export, "export")}
            ${item("history", c.snapshots, "snapshots")}
            ${item("sliders", c.batch, "batch")}
            <div class="drawer-cat">${t("catSync")}</div>
            ${item("clock", c.shift, "shift")}
            ${item("sliders", c.fps, "shift", "23.976")}
            ${item("crosshair", c.pointSync, "pointSync")}
            ${item("magnet", c.autoSync, null, "DP")}
            ${item("film", c.shotChanges, null)}
            ${item("repeat", c.autoDur, null)}
            <div class="drawer-cat">${t("catEdit")}</div>
            ${item("wand", c.fix, "fix", "42")}
            ${item("search", c.search, "search")}
            ${item("close", c.sdh, null)}
            ${item("align", c.balanceAll, null)}
            ${item("code", c.assConvert, null)}
            <div class="drawer-cat">${t("catPersian")}</div>
            ${item("edit", c.faAudit, "fix")}
            ${item("sliders", c.faProfile, null)}
            ${item("book", c.glossary, "glossary")}
            ${item("layers", c.packs, null, ".pfsd")}
            <div class="drawer-cat">${t("catSystem")}</div>
            ${item("flag", c.qcRules, null, "FA")}
            ${item("grid", c.assStyles, "align")}
            ${item("align", c.rtlMode, null)}
            ${item("clock", c.btOffset, null, "0ms")}
            ${item("settings", c.a11y, null)}
          </div>
        </nav>
      </div>
    `;
  }

  /* ---------------- Modals (All Interactive!) ---------------- */
  function renderModal() {
    if (!state.modal) return "";
    const isMob = currentDevice().kind === "mobile" || currentDevice().kind === "hub";
    let title = "";
    let body = "";
    let footer = `<button class="btn-secondary" data-act="close-modal">${t("close")}</button>`;

    if (state.modal === "fix") {
      const cands = computeFixCandidates();
      title = `${t("fixTitle")} (${cands.length})`;
      body = cands.map((c, idx) => `
        <label class="diff-row">
          <input type="checkbox" ${state.diffSelection.has(idx) ? "checked" : ""} data-diff-idx="${idx}" style="margin-top:4px;accent-color:#ededed;width:16px;height:16px;" />
          <div class="diff-lines">
            <div style="display:flex;justify-content:space-between;font-size:11px;color:var(--text-muted);"><span class="mono">#${c.num}</span><span class="mono">${c.rule}</span></div>
            <div class="diff-before">${esc(c.before)}</div>
            <div class="diff-after">${esc(c.after)}</div>
          </div>
        </label>
      `).join("") || `<div style="color:var(--text-muted);">${t("noIssues")}</div>`;
      footer = `<button class="btn-secondary" data-act="close-modal">${t("cancel")}</button><button class="btn-primary" data-act="apply-fix-diff" ${cands.length ? "" : "disabled"}>${t("apply")}</button>`;
    } else if (state.modal === "shift") {
      const first = state.cues[0];
      const delta = state.shiftMs * state.shiftDir;
      title = t("shiftTitle");
      body = `
        <div class="form-field"><label class="form-label">Offset (ms)</label><input class="form-input mono" id="shift-ms-input" type="number" value="${state.shiftMs}" /></div>
        <div style="display:flex;gap:6px;">${[100, 500, 1000].map((v) => `<button class="btn-secondary mono" data-shift-preset="${v}" style="min-height:36px;">±${v}ms</button>`).join("")}</div>
        <div style="display:flex;gap:8px;">
          <button class="btn-secondary" data-shift-dir="1" style="flex:1;${state.shiftDir === 1 ? "background:var(--bg-active);border-color:var(--border-focus);" : ""}">${isRtl() ? "جلوتر (+)" : "Later (+)"}</button>
          <button class="btn-secondary" data-shift-dir="-1" style="flex:1;${state.shiftDir === -1 ? "background:var(--bg-active);border-color:var(--border-focus);" : ""}">${isRtl() ? "عقب‌تر (-)" : "Earlier (-)"}</button>
        </div>
        <div class="qc-issue-card"><div style="font-size:11px;color:var(--text-muted);">#1 Preview</div><div class="tc" style="font-size:12px;">${fmtTc(first.startMs)} → ${fmtTc(Math.max(0, first.startMs + delta))}</div></div>
      `;
      footer = `<button class="btn-secondary" data-act="close-modal">${t("cancel")}</button><button class="btn-primary" data-act="apply-shift">${t("apply")}</button>`;
    } else if (state.modal === "pointSync") {
      const fit = fitLinearSync(state.syncAnchors);
      const first = state.cues[0];
      const last = state.cues[state.cues.length - 1];
      title = t("pointSyncTitle");
      body = `
        ${state.syncAnchors.map((a, idx) => {
          const cue = state.cues.find((c) => c.id === a.cueId) || state.cues[0];
          const num = state.cues.findIndex((c) => c.id === cue.id) + 1;
          return `
            <div class="rule-row" style="justify-content:space-between;flex-wrap:wrap;">
              <span class="mono">#${num}</span>
              <span class="tc" style="font-size:11px;flex:1;">${fmtTc(cue.startMs)} → ${fmtTc(a.newMs)}</span>
              <button class="btn-secondary" data-anchor-now="${idx}" style="min-height:30px;font-size:11px;">${t("setNow")}</button>
              ${state.syncAnchors.length > 2 ? `<button class="btn-icon" data-anchor-del="${idx}" style="min-width:28px;min-height:28px;">${icon("close", "icon-sm")}</button>` : ""}
            </div>
          `;
        }).join("")}
        <button class="btn-ghost" data-act="add-anchor" style="align-self:flex-start;">${icon("plus", "icon-sm")}<span>${t("addAnchor")} (#${state.cues.findIndex((c) => c.id === state.selectedCueId) + 1})</span></button>
        ${fit ? `
          <div class="qc-issue-card">
            <div class="mono" style="font-size:11px;color:var(--text-primary);">t' = ${fit.scale.toFixed(6)} · t ${fit.offset >= 0 ? "+" : ""}${(fit.offset / 1000).toFixed(3)}s</div>
            <div class="tc" style="font-size:11px;color:var(--text-muted);">#1: ${fmtTc(first.startMs)} → ${fmtTc(fit.map(first.startMs))}</div>
            <div class="tc" style="font-size:11px;color:var(--text-muted);">#${state.cues.length}: ${fmtTc(last.startMs)} → ${fmtTc(fit.map(last.startMs))}</div>
          </div>
        ` : ""}
      `;
      footer = `<button class="btn-secondary" data-act="close-modal">${t("cancel")}</button><button class="btn-primary" data-act="apply-linear-sync" ${fit ? "" : "disabled"}>${t("apply")}</button>`;
    } else if (state.modal === "glossary") {
      title = t("glossaryTitle");
      body = `
        <div style="display:flex;gap:6px;">
          <input class="form-input" id="glos-wrong" style="flex:1;" placeholder="${isRtl() ? "شکل غلط" : "Wrong"}" />
          <input class="form-input" id="glos-right" style="flex:1;" placeholder="${isRtl() ? "شکل معیار" : "Canonical"}" />
          <button class="btn-secondary" data-act="add-glossary">${t("addRule")}</button>
        </div>
        ${state.glossary.map((g, i) => {
          const hits = state.cues.filter((c) => c.text.includes(g.wrong)).length;
          return `<div class="rule-row" style="justify-content:space-between;"><span><span class="status-err-text">${esc(g.wrong)}</span> → <span class="status-ok-text">${esc(g.right)}</span></span><span style="display:flex;align-items:center;gap:6px;"><span class="mono" style="font-size:11px;color:var(--text-muted);">${hits}</span><button class="btn-icon" data-del-glossary="${i}" style="min-width:28px;min-height:28px;">${icon("close", "icon-sm")}</button></span></div>`;
        }).join("")}
      `;
      footer = `<button class="btn-secondary" data-act="close-modal">${t("close")}</button><button class="btn-primary" data-act="unify-glossary">${t("unifyAll")}</button>`;
    } else if (state.modal === "snapshots") {
      title = t("snapshots");
      body = `
        <button class="btn-secondary" data-act="save-snapshot" style="width:100%;">${icon("plus", "icon-sm")}<span>${t("saveSnapshot")}</span></button>
        ${state.snapshots.map((s) => `
          <div class="rule-row" style="justify-content:space-between;">
            <div><div style="font-size:13px;">${esc(s.label)}</div><div class="mono" style="font-size:11px;color:var(--text-muted);">${s.time} · ${s.cues.length} ${t("linesUnit")}</div></div>
            <button class="btn-secondary" data-restore-snap="${s.id}" style="min-height:32px;font-size:11px;">${t("restore")}</button>
          </div>
        `).join("")}
      `;
    } else if (state.modal === "batch") {
      title = t("batchTitle");
      body = state.batchJobs.map((j) => `
        <div class="batch-row">
          <div class="batch-row-top"><span>${esc(j.name)}</span><span class="mono" style="font-size:11px;color:${j.status === "done" ? "var(--qc-ok)" : "var(--text-muted)"};">${j.status === "done" ? "OK" : `${j.progress}%`}</span></div>
          <div class="progress-track-2"><span style="width:${j.progress}%;"></span></div>
        </div>
      `).join("");
      footer = `<button class="btn-secondary" data-act="close-modal">${t("close")}</button><button class="btn-primary" data-act="run-batch">${t("runBatch")}</button>`;
    } else if (state.modal === "align") {
      const cue = getSelectedCue();
      const curAn = cue.align || 2;
      title = t("alignTitle");
      body = `
        <div style="display:flex;align-items:center;gap:16px;justify-content:center;padding:8px 0;">
          <div class="an-grid">
            ${[7, 8, 9, 4, 5, 6, 1, 2, 3].map((n) => `<button class="${curAn === n ? "active" : ""}" data-set-align="${n}">\\an${n}</button>`).join("")}
          </div>
          <div style="font-size:12px;color:var(--text-secondary);max-width:200px;">${isRtl() ? "موقعیت زیرنویس خط فعلی روی ویدیو به‌صورت زنده تغییر می‌کند." : "Updates live subtitle placement on the preview frame."}</div>
        </div>
      `;
    } else if (state.modal === "export") {
      title = t("exportTitle");
      body = `
        <div class="form-field"><label class="form-label">${isRtl() ? "فرمت خروجی (۲۸ کدک)" : "Target format (28 codecs)"}</label>
          <select class="form-select"><option>SubRip (.srt)</option><option>WebVTT (.vtt)</option><option>ASS (.ass)</option><option>EBU-TT-D (.ebuttd)</option><option>TTML / DFXP (.ttml)</option><option>EBU STL (.stl)</option><option>SCC CEA-608 (.scc)</option><option>SubCore JSON (.subjson)</option></select>
        </div>
        <div class="form-field"><label class="form-label">${isRtl() ? "انکودینگ" : "Encoding"}</label>
          <select class="form-select"><option>UTF-8</option><option>UTF-8 BOM</option><option>Windows-1256 (فارسی)</option><option>UTF-16 LE</option></select>
        </div>
        <div class="form-field"><label class="form-label">${isRtl() ? "حالت خروجی BiDi فارسی" : "Persian BiDi mode"}</label>
          <select class="form-select"><option>RLM Prefix</option><option>RLE + PDF (Legacy)</option><option>Unicode Isolate</option><option>Strip Control Chars</option></select>
        </div>
      `;
      footer = `<button class="btn-secondary" data-act="close-modal">${t("cancel")}</button><button class="btn-primary" data-act="close-modal">${icon("download", "icon-sm")}<span>${t("export")}</span></button>`;
    } else if (state.modal === "track") {
      title = t("trackTitle");
      body = `
        <div style="font-size:12px;color:var(--text-muted);">PlanetEarth.S03E02.1080p.mkv — ${isRtl() ? "استخراج بومی بدون FFmpeg" : "Native demux, zero FFmpeg"}</div>
        <label class="rule-row"><input type="radio" name="trk" checked style="accent-color:#ededed;" /><div><div style="font-size:13px;">Track #2 · Persian (fa) · S_TEXT/UTF8</div><div style="font-size:11px;color:var(--text-muted);">Main subtitle</div></div></label>
        <label class="rule-row"><input type="radio" name="trk" style="accent-color:#ededed;" /><div><div style="font-size:13px;">Track #3 · English (en) · S_TEXT/ASS</div><div style="font-size:11px;color:var(--text-muted);">Bilingual reference</div></div></label>
        <label class="rule-row"><input type="radio" name="trk" style="accent-color:#ededed;" /><div><div style="font-size:13px;">Track #4 · Blu-ray PGS (bitmap)</div><div style="font-size:11px;color:var(--text-muted);">subbitmap</div></div></label>
      `;
      footer = `<button class="btn-secondary" data-act="close-modal">${t("cancel")}</button><button class="btn-primary" data-act="open-editor">${t("apply")}</button>`;
    } else if (state.modal === "search") {
      state.modal = null;
      state.searchDockOpen = true;
      return "";
    }

    return `
      <div class="sheet-backdrop ${isMob ? "mobile-sheet" : ""}" data-act="close-modal">
        <div class="sheet" onclick="event.stopPropagation()" role="dialog" aria-modal="true" aria-label="${title}">
          <div class="sheet-header"><div class="sheet-title">${title}</div><button class="btn-icon" data-act="close-modal" aria-label="${t("close")}">${icon("close")}</button></div>
          <div class="sheet-body">${body}</div>
          <div class="sheet-footer">${footer}</div>
        </div>
      </div>
    `;
  }

  /* ---------------- Main Render ---------------- */
  function render() {
    renderHarness();
    const dev = currentDevice();
    const stage = document.getElementById("harness-stage");
    const frame = document.getElementById("device-frame");
    const meta = document.getElementById("device-meta");

    stage.classList.toggle("is-full", !!dev.full);
    frame.classList.toggle("is-full", !!dev.full);
    frame.classList.toggle("is-touch", !!dev.touch);

    if (!dev.full) {
      frame.style.width = `${dev.w}px`;
      frame.style.height = `${dev.h}px`;
    } else {
      frame.style.width = "100%";
      frame.style.height = "100%";
    }

    const qc = computeQc();
    let appHtml = "";
    if (dev.kind === "hub") appHtml = renderHub();
    else if (dev.kind === "mobile") appHtml = renderMobile(qc);
    else if (dev.kind === "landscape") appHtml = renderLandscape(qc);
    else if (dev.kind === "medium") appHtml = renderMedium(qc);
    else appHtml = renderExpandedStudio(qc);

    const sysBars = !dev.full;
    frame.innerHTML = `
      ${sysBars ? `<div class="device-sys-top"><span class="tc">20:51</span><span class="mono">${dev.w}×${dev.h}dp</span></div>` : ""}
      <div class="app-root" dir="${isRtl() ? "rtl" : "ltr"}">
        ${appHtml}
        ${renderDrawer()}
        ${renderModal()}
        ${state.snackbar ? `<div class="snackbar"><span>${esc(state.snackbar.msg)}</span>${state.snackbar.actionLabel ? `<button data-act="snack-action">${esc(state.snackbar.actionLabel)}</button>` : ""}</div>` : ""}
      </div>
      ${sysBars ? `<div class="device-sys-bottom"><div class="gesture-pill"></div></div>` : ""}
    `;

    meta.innerHTML = `<span>${dev.label}</span><span>·</span><span class="mono">${state.qcProfile}</span><span>·</span><span>Ctrl+Space پخش · Ctrl+F جست‌وجو · F8 خطا · ↑/↓ جابه‌جایی</span>`;
    bindEvents(frame);
    drawAllTimelines();
  }

  /* ---------------- Event Binding ---------------- */
  function bindEvents(root) {
    root.querySelectorAll("[data-view]").forEach((b) => {
      b.addEventListener("click", () => {
        state.mobileView = b.dataset.view;
        if (state.mobileView !== "translate") state.imeOpen = false;
        render();
      });
    });

    root.querySelectorAll("[data-med-tab]").forEach((b) => b.addEventListener("click", () => { state.mediumTab = b.dataset.medTab; render(); }));
    root.querySelectorAll("[data-filter]").forEach((b) => b.addEventListener("click", () => { state.cueFilter = b.dataset.filter; render(); }));
    root.querySelectorAll("[data-inspector]").forEach((b) => {
      b.addEventListener("click", () => { state.inspectorTab = state.inspectorTab === b.dataset.inspector ? null : b.dataset.inspector; render(); });
    });

    // Inline Search Dock live input
    const dockFind = root.querySelector("#dock-find-input");
    if (dockFind) {
      dockFind.addEventListener("input", () => {
        state.searchQuery = dockFind.value;
        const pos = dockFind.selectionStart;
        render();
        const ref = document.getElementById("dock-find-input");
        if (ref) { ref.focus(); ref.setSelectionRange(pos, pos); }
      });
    }
    const dockRep = root.querySelector("#dock-rep-input");
    if (dockRep) dockRep.addEventListener("input", () => { state.replaceQuery = dockRep.value; });

    // Cue list interactions
    root.querySelectorAll("[data-seek-cue]").forEach((b) => {
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        const c = state.cues.find((x) => x.id === Number(b.dataset.seekCue));
        if (!c) return;
        state.selectedCueId = c.id;
        state.playheadMs = c.startMs;
        state.timelineCenterMs = c.startMs;
        render();
      });
    });

    root.querySelectorAll("[data-edit-cue]").forEach((b) => {
      b.addEventListener("click", () => {
        const id = Number(b.dataset.editCue);
        if (state.multiSelectMode) {
          if (state.multiSelectIds.has(id)) state.multiSelectIds.delete(id);
          else state.multiSelectIds.add(id);
          render(); return;
        }
        state.selectedCueId = id;
        state.playheadMs = getSelectedCue().startMs;
        if (currentDevice().kind === "mobile") { state.mobileView = "translate"; state.imeOpen = true; }
        render();
      });
    });

    root.querySelectorAll(".desk-table-row").forEach((r) => {
      r.addEventListener("click", () => {
        state.selectedCueId = Number(r.dataset.cueRow);
        const c = getSelectedCue();
        state.playheadMs = c.startMs;
        state.timelineCenterMs = c.startMs;
        render();
      });
      r.addEventListener("keydown", (e) => {
        if (e.key === "ArrowDown") { e.preventDefault(); moveCue(1); }
        else if (e.key === "ArrowUp") { e.preventDefault(); moveCue(-1); }
      });
    });

    // Long press on mobile rows
    root.querySelectorAll(".cue-row").forEach((r) => {
      let timer = null;
      r.addEventListener("pointerdown", () => {
        timer = setTimeout(() => { state.multiSelectMode = true; state.multiSelectIds.add(Number(r.dataset.cueRow)); render(); }, 480);
      });
      ["pointerup", "pointerleave", "pointermove"].forEach((ev) => r.addEventListener(ev, () => clearTimeout(timer)));
    });

    // Live textarea editing: updates overlay + VU meter + CPS + CPL + top QC pill!
    const ta = root.querySelector("#active-cue-input");
    if (ta) {
      ta.addEventListener("input", () => {
        const cue = getSelectedCue();
        cue.text = ta.value;
        const m = cueMetrics(cue);
        const p = QC_PROFILES[state.qcProfile];
        const qc = computeQc();
        root.querySelectorAll("[data-live-sub]").forEach((box) => {
          const clean = visibleChars(cue.text);
          box.textContent = clean;
          box.style.opacity = clean.trim() ? "1" : "0";
        });
        root.querySelectorAll("[data-live-vu]").forEach((f) => {
          f.style.width = `${Math.min(100, (m.cps / (p.maxCps * 1.3)) * 100).toFixed(1)}%`;
          f.classList.remove("warn", "err");
          if (m.cps > p.maxCps + 4) f.classList.add("err");
          else if (m.cps > p.maxCps) f.classList.add("warn");
        });
        root.querySelectorAll("[data-live-cps]").forEach((s) => {
          s.textContent = `CPS ${m.cps.toFixed(1)}/${p.maxCps}`;
          s.className = `mono ${m.cps > p.maxCps + 4 ? "status-err-text" : m.cps > p.maxCps ? "status-warn-text" : "status-ok-text"}`;
        });
        root.querySelectorAll("[data-live-cpl]").forEach((s) => { s.textContent = `${m.maxCpl}/${p.maxCpl}`; });
        root.querySelectorAll("[data-live-qc-count]").forEach((s) => { s.textContent = String(qc.errCount + qc.warnCount); });
        root.querySelectorAll("[data-live-qc-pill]").forEach((pill) => {
          pill.classList.remove("has-err", "has-warn");
          if (qc.errCount > 0) pill.classList.add("has-err");
          else if (qc.warnCount > 0) pill.classList.add("has-warn");
        });
      });
    }

    // Inline ±50ms / Set-Now nudges
    root.querySelectorAll("[data-nudge]").forEach((btn) => {
      btn.addEventListener("click", () => {
        if (state.lockTiming) return;
        const [edge, amt] = btn.dataset.nudge.split(":");
        const cue = getSelectedCue();
        pushHistory();
        if (amt === "now") {
          if (edge === "start") cue.startMs = Math.min(cue.endMs - 300, Math.round(state.playheadMs));
          else cue.endMs = Math.max(cue.startMs + 300, Math.round(state.playheadMs));
        } else {
          const d = Number(amt);
          if (edge === "start") cue.startMs = Math.max(0, Math.min(cue.endMs - 300, cue.startMs + d));
          else cue.endMs = Math.max(cue.startMs + 300, cue.endMs + d);
        }
        render();
      });
    });

    // Tags, suggestions, inspector jump
    root.querySelectorAll("[data-remove-tag]").forEach((b) => b.addEventListener("click", () => { pushHistory(); const c = getSelectedCue(); c.tags = c.tags.filter((x) => x !== b.dataset.removeTag); render(); }));
    root.querySelectorAll("[data-apply-sugg]").forEach((b) => b.addEventListener("click", () => { const [f, to] = b.dataset.applySugg.split("|"); pushHistory(); getSelectedCue().text = getSelectedCue().text.replace(f, to); render(); }));
    root.querySelectorAll("[data-fix-inline]").forEach((b) => b.addEventListener("click", () => { const [cid, f, to] = b.dataset.fixInline.split("|"); const c = state.cues.find((x) => x.id === Number(cid)); if (!c) return; pushHistory(); c.text = c.text.replace(f, to); render(); }));
    root.querySelectorAll("[data-jump-cue]").forEach((b) => b.addEventListener("click", () => { state.selectedCueId = Number(b.dataset.jumpCue); state.playheadMs = getSelectedCue().startMs; state.timelineCenterMs = state.playheadMs; render(); }));
    root.querySelectorAll("[data-open-modal]").forEach((b) => b.addEventListener("click", () => { state.drawerOpen = false; state.modal = b.dataset.openModal; render(); }));
    root.querySelectorAll("[data-diff-idx]").forEach((cb) => cb.addEventListener("change", () => { const i = Number(cb.dataset.diffIdx); if (cb.checked) state.diffSelection.add(i); else state.diffSelection.delete(i); }));
    root.querySelectorAll("[data-shift-preset]").forEach((b) => b.addEventListener("click", () => { state.shiftMs = Number(b.dataset.shiftPreset); render(); }));
    root.querySelectorAll("[data-shift-dir]").forEach((b) => b.addEventListener("click", () => { state.shiftDir = Number(b.dataset.shiftDir); render(); }));
    root.querySelectorAll("[data-set-align]").forEach((b) => b.addEventListener("click", () => { pushHistory(); getSelectedCue().align = Number(b.dataset.setAlign); render(); }));
    root.querySelectorAll("[data-anchor-now]").forEach((b) => b.addEventListener("click", () => { state.syncAnchors[Number(b.dataset.anchorNow)].newMs = Math.round(state.playheadMs); render(); }));
    root.querySelectorAll("[data-anchor-del]").forEach((b) => b.addEventListener("click", () => { state.syncAnchors.splice(Number(b.dataset.anchorDel), 1); render(); }));
    root.querySelectorAll("[data-del-glossary]").forEach((b) => b.addEventListener("click", () => { state.glossary.splice(Number(b.dataset.delGlossary), 1); render(); }));
    root.querySelectorAll("[data-restore-snap]").forEach((b) => b.addEventListener("click", () => {
      const snap = state.snapshots.find((s) => s.id === Number(b.dataset.restoreSnap));
      if (!snap) return;
      pushHistory();
      state.cues = structuredClone(snap.cues);
      state.modal = null;
      showSnackbar(`${t("restore")}: ${snap.label}`, t("undo"), undo);
      render();
    }));

    const shiftInput = root.querySelector("#shift-ms-input");
    if (shiftInput) shiftInput.addEventListener("change", () => { state.shiftMs = Math.abs(Number(shiftInput.value) || 0); render(); });

    // Hold-to-Spot
    const holdBtn = root.querySelector("#hold-spot-btn");
    if (holdBtn) {
      const startSpot = () => { if (state.lockTiming) return; state.spottingStartMs = Math.round(state.playheadMs); holdBtn.classList.add("spotting"); holdBtn.querySelector("span").textContent = t("spottingNow"); };
      const endSpot = () => {
        if (state.spottingStartMs == null) return;
        commitSpottedCue(state.spottingStartMs, Math.max(state.spottingStartMs + 900, Math.round(state.playheadMs)));
      };
      holdBtn.addEventListener("pointerdown", startSpot);
      ["pointerup", "pointercancel", "pointerleave"].forEach((ev) => holdBtn.addEventListener(ev, endSpot));
    }

    // Thumb Jog-Wheel
    const jog = root.querySelector("#jog-wheel");
    if (jog && !state.lockTiming) {
      let dragging = false, startX = 0, moved = false;
      jog.addEventListener("pointerdown", (e) => { dragging = true; startX = e.clientX; moved = false; jog.setPointerCapture(e.pointerId); });
      jog.addEventListener("pointermove", (e) => {
        if (!dragging) return;
        const dx = e.clientX - startX;
        if (Math.abs(dx) > 4) {
          moved = true;
          const cue = getSelectedCue();
          const step = Math.round(dx / 2) * 20;
          if (state.jogTarget === "start") cue.startMs = Math.max(0, Math.min(cue.endMs - 300, cue.startMs + step));
          else cue.endMs = Math.max(cue.startMs + 300, cue.endMs + step);
          startX = e.clientX;
          updateLivePlaybackNodes();
        }
      });
      jog.addEventListener("pointerup", () => { dragging = false; if (!moved) state.jogTarget = state.jogTarget === "start" ? "end" : "start"; render(); });
    }

    // Interactive Timeline (Ruler Scrub + Pan + Trim + Wheel Zoom + Hover Readout!)
    root.querySelectorAll("[data-timeline-box]").forEach((box) => {
      let mode = null, startX = 0, origStart = 0, origEnd = 0, origCenter = 0;

      box.addEventListener("wheel", (e) => {
        e.preventDefault();
        state.zoom = Math.max(0.5, Math.min(8, state.zoom + (e.deltaY < 0 ? 0.25 : -0.25)));
        render();
      }, { passive: false });

      box.addEventListener("pointerdown", (e) => {
        const rect = box.getBoundingClientRect();
        const x = e.clientX - rect.left;
        const y = e.clientY - rect.top;
        const spanMs = 14000 / state.zoom;
        const viewStart = state.timelineCenterMs - spanMs * 0.45;
        const cue = getSelectedCue();
        const cx1 = ((cue.startMs - viewStart) / spanMs) * rect.width;
        const cx2 = ((cue.endMs - viewStart) / spanMs) * rect.width;
        startX = e.clientX; origStart = cue.startMs; origEnd = cue.endMs; origCenter = state.timelineCenterMs;

        if (y <= 22) {
          mode = "scrub";
          state.playheadMs = Math.max(718000, Math.min(752000, viewStart + (x / rect.width) * spanMs));
          updateLivePlaybackNodes();
        } else if (!state.lockTiming && Math.abs(x - cx1) < 16) mode = "trim-start";
        else if (!state.lockTiming && Math.abs(x - cx2) < 16) mode = "trim-end";
        else mode = "pan";
        if (mode.startsWith("trim")) pushHistory();
        box.setPointerCapture(e.pointerId);
      });

      box.addEventListener("pointermove", (e) => {
        const rect = box.getBoundingClientRect();
        const x = e.clientX - rect.left;
        const spanMs = 14000 / state.zoom;
        const viewStart = state.timelineCenterMs - spanMs * 0.45;
        state.hoverTimelineMs = Math.max(0, viewStart + (x / rect.width) * spanMs);

        if (!mode) {
          drawAllTimelines();
          let hb = box.querySelector(".timeline-hover-badge");
          if (!hb) { hb = document.createElement("div"); hb.className = "timeline-hover-badge"; box.appendChild(hb); }
          hb.textContent = fmtTc(state.hoverTimelineMs);
          return;
        }
        const dx = e.clientX - startX;
        const dMs = (dx / rect.width) * spanMs;
        const cue = getSelectedCue();
        if (mode === "scrub") {
          state.playheadMs = Math.max(718000, Math.min(752000, viewStart + (x / rect.width) * spanMs));
          state.lastMagLabel = fmtTc(state.playheadMs);
          updateLivePlaybackNodes();
        } else if (mode === "pan") {
          state.timelineCenterMs = Math.max(718000, Math.min(752000, origCenter - dMs));
          state.playheadMs = state.timelineCenterMs;
          state.lastMagLabel = fmtTc(state.playheadMs, true);
          drawAllTimelines();
        } else if (mode === "trim-start") {
          let ns = Math.max(0, Math.min(cue.endMs - 300, origStart + dMs));
          if (state.snapCut) { const cut = SHOT_CHANGES.find((sc) => Math.abs(sc - ns) < 180); if (cut) ns = cut; }
          cue.startMs = Math.round(ns);
          state.lastMagLabel = `IN ${fmtTc(cue.startMs)} · ${fmtDur(cue.endMs - cue.startMs)}`;
          drawAllTimelines();
        } else if (mode === "trim-end") {
          let ne = Math.max(cue.startMs + 300, origEnd + dMs);
          if (state.snapCut) { const cut = SHOT_CHANGES.find((sc) => Math.abs(sc - ne) < 180); if (cut) ne = cut; }
          cue.endMs = Math.round(ne);
          state.lastMagLabel = `OUT ${fmtTc(cue.endMs)} · CPS ${cueMetrics(cue).cps.toFixed(1)}`;
          drawAllTimelines();
        }
        let mag = box.querySelector(".timeline-magnifier");
        if (!mag && state.lastMagLabel) { mag = document.createElement("div"); mag.className = "timeline-magnifier"; box.appendChild(mag); }
        if (mag) mag.textContent = state.lastMagLabel;
      });

      box.addEventListener("pointerleave", () => {
        if (!mode) {
          state.hoverTimelineMs = null;
          box.querySelector(".timeline-hover-badge")?.remove();
          drawAllTimelines();
        }
      });

      box.addEventListener("pointerup", () => {
        if (!mode) return;
        mode = null; state.lastMagLabel = null; render();
      });
    });

    // Action router
    root.querySelectorAll("[data-act]").forEach((el) => {
      const act = el.dataset.act;
      if (["scrub", "toggle-focus-media"].includes(act) && el.tagName === "DIV") {
        el.addEventListener("click", (e) => {
          if (act === "scrub") {
            const r = el.getBoundingClientRect();
            const frac = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
            state.playheadMs = 718000 + frac * (752000 - 718000);
            state.timelineCenterMs = state.playheadMs;
            updateLivePlaybackNodes();
          } else { state.focusMediaExpanded = !state.focusMediaExpanded; render(); }
        });
        return;
      }

      el.addEventListener("click", () => {
        switch (act) {
          case "go-hub": state.deviceId = "hub"; state.drawerOpen = false; render(); break;
          case "open-editor": state.deviceId = "m390"; state.modal = null; render(); break;
          case "open-drawer": state.drawerOpen = true; render(); break;
          case "close-drawer": state.drawerOpen = false; render(); break;
          case "close-modal": state.modal = null; render(); break;
          case "open-modal": state.modal = el.dataset.modal; state.drawerOpen = false; render(); break;
          case "close-inspector": state.inspectorTab = null; render(); break;
          case "drawer-noop": state.drawerOpen = false; startBgTask(); break;
          case "play": togglePlay(); break;
          case "back2": state.playheadMs = Math.max(718000, state.playheadMs - 2000); state.timelineCenterMs = state.playheadMs; updateLivePlaybackNodes(); break;
          case "frame-prev": state.playheadMs = Math.max(718000, state.playheadMs - 42); updateLivePlaybackNodes(); break;
          case "frame-next": state.playheadMs = Math.min(752000, state.playheadMs + 42); updateLivePlaybackNodes(); break;
          case "toggle-safe": state.safeGuide = !state.safeGuide; render(); break;
          case "toggle-shot": state.videoShot = state.videoShot === "dark" ? "bright" : "dark"; render(); break;
          case "toggle-loop": state.autoPlayCue = !state.autoPlayCue; render(); break;
          case "toggle-lock": state.lockTiming = !state.lockTiming; render(); break;
          case "collapse-video": state.videoCollapsed = true; render(); break;
          case "expand-video": state.videoCollapsed = false; render(); break;
          case "attach-video": state.videoAttached = true; render(); break;
          case "dismiss-banner": state.showParseBanner = false; render(); break;
          case "close-translate": state.mobileView = "browse"; state.imeOpen = false; render(); break;
          case "undo": undo(); break;
          case "redo": redo(); break;
          case "next-qc": jumpToQcIssue(1); break;
          case "follow-playhead": state.userScrolledAway = false; render(); break;
          case "toggle-raw": state.rawTags = !state.rawTags; render(); break;
          case "toggle-search-dock": state.searchDockOpen = !state.searchDockOpen; render(); if (state.searchDockOpen) setTimeout(() => document.getElementById("dock-find-input")?.focus(), 20); break;
          case "close-search-dock": state.searchDockOpen = false; state.searchQuery = ""; render(); break;
          case "toggle-regex": state.searchRegex = !state.searchRegex; render(); break;
          case "run-dock-replace": runBulkReplace(); break;
          case "run-replace": {
            const fEl = root.querySelector("#insp-find");
            const rEl = root.querySelector("#insp-rep");
            if (fEl) state.searchQuery = fEl.value;
            if (rEl) state.replaceQuery = rEl.value;
            runBulkReplace(); break;
          }
          case "wave-mode": state.waveMode = el.dataset.mode; render(); break;
          case "toggle-snap-cut": state.snapCut = !state.snapCut; render(); break;
          case "toggle-snap-vad": state.snapVad = !state.snapVad; render(); break;
          case "center-playhead": state.timelineCenterMs = state.playheadMs; render(); break;
          case "zoom-in": state.zoom = Math.min(8, state.zoom + 0.5); render(); break;
          case "zoom-out": state.zoom = Math.max(0.5, state.zoom - 0.5); render(); break;
          case "cycle-preset":
            state.studioPreset = state.studioPreset === "studio" ? "translate" : state.studioPreset === "translate" ? "timing" : "studio";
            render(); break;
          case "cycle-overlap": jumpToQcIssue(1); break;
          case "copy-ref": navigator.clipboard?.writeText(getSelectedCue().ref || ""); showSnackbar(isRtl() ? "متن مرجع کپی شد" : "Reference copied"); break;
          case "insert-zwnj": insertAtCue("\u200c"); break;
          case "insert-dash": insertAtCue("- "); break;
          case "toggle-italic": {
            pushHistory();
            const c = getSelectedCue();
            c.tags = c.tags.includes("italic") ? c.tags.filter((x) => x !== "italic") : [...c.tags, "italic"];
            render(); break;
          }
          case "auto-break": {
            pushHistory();
            getSelectedCue().text = autoBreakText(getSelectedCue().text, QC_PROFILES[state.qcProfile].maxCpl);
            render(); break;
          }
          case "split-cue": {
            const idx = state.cues.findIndex((c) => c.id === state.selectedCueId);
            if (idx < 0) break;
            const c = state.cues[idx];
            const words = c.text.replace(/\n/g, " ").split(" ");
            if (words.length < 2) break;
            pushHistory();
            const mid = Math.floor(words.length / 2);
            const tMid = Math.round((c.startMs + c.endMs) / 2);
            const nextId = Math.max(...state.cues.map((x) => x.id)) + 1;
            const second = { ...structuredClone(c), id: nextId, startMs: tMid, text: words.slice(mid).join(" ") };
            c.endMs = tMid - 40; c.text = words.slice(0, mid).join(" ");
            state.cues.splice(idx + 1, 0, second);
            showSnackbar(isRtl() ? "خط تقسیم شد" : "Cue split", t("undo"), undo);
            render(); break;
          }
          case "spot-tap-toggle": {
            if (state.lockTiming) break;
            if (state.spottingStartMs == null) { state.spottingStartMs = Math.round(state.playheadMs); render(); }
            else { commitSpottedCue(state.spottingStartMs, Math.max(state.spottingStartMs + 900, Math.round(state.playheadMs))); }
            break;
          }
          case "prev-cue": moveCue(-1); break;
          case "next-cue": moveCue(1); break;
          case "apply-fix-diff": {
            const cands = computeFixCandidates();
            pushHistory();
            cands.forEach((cand, i) => {
              if (state.diffSelection.has(i)) {
                const c = state.cues.find((x) => x.id === cand.cueId);
                if (c) c.text = cand.after;
              }
            });
            state.modal = null;
            showSnackbar(isRtl() ? "اصلاحات با موفقیت اعمال شد" : "Fixes applied", t("undo"), undo);
            render(); break;
          }
          case "apply-shift": {
            pushHistory();
            const delta = state.shiftMs * state.shiftDir;
            state.cues.forEach((c) => { c.startMs = Math.max(0, c.startMs + delta); c.endMs = Math.max(c.startMs + 200, c.endMs + delta); });
            state.modal = null;
            showSnackbar(`${delta > 0 ? "+" : ""}${delta}ms`, t("undo"), undo);
            render(); break;
          }
          case "add-anchor":
            state.syncAnchors.push({ cueId: state.selectedCueId, newMs: Math.round(state.playheadMs) });
            render(); break;
          case "apply-linear-sync": {
            const fit = fitLinearSync(state.syncAnchors);
            if (!fit) break;
            pushHistory();
            state.cues.forEach((c) => { c.startMs = fit.map(c.startMs); c.endMs = Math.max(c.startMs + 300, fit.map(c.endMs)); });
            state.modal = null;
            showSnackbar(isRtl() ? "همگام‌سازی خطی اعمال شد" : "Linear sync applied", t("undo"), undo);
            render(); break;
          }
          case "add-glossary": {
            const w = root.querySelector("#glos-wrong")?.value?.trim();
            const r = root.querySelector("#glos-right")?.value?.trim();
            if (w && r) { state.glossary.push({ wrong: w, right: r }); render(); }
            break;
          }
          case "unify-glossary": {
            pushHistory();
            let count = 0;
            state.cues.forEach((c) => {
              state.glossary.forEach((g) => {
                if (g.wrong && c.text.includes(g.wrong)) { c.text = c.text.split(g.wrong).join(g.right); count++; }
              });
            });
            state.modal = null;
            showSnackbar(`${count} ${isRtl() ? "اصلاح یکدست‌سازی" : "unified"}`, t("undo"), undo);
            render(); break;
          }
          case "save-snapshot": {
            const id = Math.max(0, ...state.snapshots.map((s) => s.id)) + 1;
            const d = new Date();
            state.snapshots.unshift({ id, label: `Manual #${id}`, time: `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`, cues: structuredClone(state.cues) });
            render(); break;
          }
          case "run-batch": {
            clearInterval(batchTimer);
            state.batchJobs.forEach((j) => { j.progress = 0; j.status = "running"; });
            render();
            batchTimer = setInterval(() => {
              let done = true;
              state.batchJobs.forEach((j, idx) => {
                if (j.progress < 100) {
                  j.progress = Math.min(100, j.progress + (idx === 0 ? 25 : idx === 1 ? 18 : 14));
                  if (j.progress === 100) j.status = "done";
                  else done = false;
                }
              });
              render();
              if (done) clearInterval(batchTimer);
            }, 220);
            break;
          }
          case "exit-multi": state.multiSelectMode = false; state.multiSelectIds.clear(); render(); break;
          case "select-to-end": {
            const sorted = [...state.cues].sort((a, b) => a.startMs - b.startMs);
            const firstId = [...state.multiSelectIds][0] || state.selectedCueId;
            const i = Math.max(0, sorted.findIndex((c) => c.id === firstId));
            sorted.slice(i).forEach((c) => state.multiSelectIds.add(c.id));
            render(); break;
          }
          case "delete-selected": {
            pushHistory();
            state.cues = state.cues.filter((c) => !state.multiSelectIds.has(c.id));
            state.multiSelectIds.clear(); state.multiSelectMode = false;
            showSnackbar(t("deletedUndo"), t("undo"), undo); render(); break;
          }
          case "merge-selected":
            state.multiSelectMode = false; state.multiSelectIds.clear();
            showSnackbar(isRtl() ? "خطوط منتخب ادغام شدند" : "Merged selected"); render(); break;
          case "snack-action": if (state.snackbar?.onAction) state.snackbar.onAction(); state.snackbar = null; render(); break;
        }
      });
    });
  }

  function runBulkReplace() {
    if (!state.searchQuery) return;
    pushHistory();
    let count = 0;
    try {
      const re = state.searchRegex ? new RegExp(state.searchQuery, "gi") : new RegExp(state.searchQuery.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
      state.cues.forEach((c) => {
        const next = c.text.replace(re, () => { count++; return state.replaceQuery; });
        c.text = next;
      });
    } catch { return; }
    showSnackbar(`${count} ${isRtl() ? "جایگزینی" : "replaced"}`, t("undo"), undo);
    render();
  }

  function commitSpottedCue(s, e) {
    state.spottingStartMs = null;
    pushHistory();
    const nextId = Math.max(...state.cues.map((c) => c.id)) + 1;
    state.cues.push({ id: nextId, startMs: s, endMs: e, text: isRtl() ? "خط جدید زمان‌بندی‌شده" : "New spotted cue", ref: "", tags: [], align: 2 });
    state.selectedCueId = nextId;
    showSnackbar(isRtl() ? "خط جدید ثبت شد" : "New cue spotted", t("undo"), undo);
    render();
  }

  function insertAtCue(str) { pushHistory(); getSelectedCue().text += str; render(); }

  function moveCue(dir) {
    const sorted = [...state.cues].sort((a, b) => a.startMs - b.startMs);
    const i = sorted.findIndex((c) => c.id === state.selectedCueId);
    const next = sorted[(i + dir + sorted.length) % sorted.length];
    state.selectedCueId = next.id;
    state.playheadMs = next.startMs;
    state.timelineCenterMs = next.startMs;
    render();
  }

  /* ---------------- Global Keyboard Shortcuts ---------------- */
  window.addEventListener("keydown", (e) => {
    if (e.code === "Space" && e.ctrlKey) { e.preventDefault(); togglePlay(); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
      e.preventDefault();
      state.searchDockOpen = true;
      render();
      setTimeout(() => document.getElementById("dock-find-input")?.focus(), 20);
    } else if (e.key === "F8") { e.preventDefault(); jumpToQcIssue(e.shiftKey ? -1 : 1); }
    else if (e.key === "Escape") { state.drawerOpen = false; state.modal = null; state.searchDockOpen = false; render(); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
      if (document.activeElement?.tagName === "TEXTAREA" || document.activeElement?.tagName === "INPUT") return;
      e.preventDefault(); if (e.shiftKey) redo(); else undo();
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y") {
      if (document.activeElement?.tagName === "TEXTAREA" || document.activeElement?.tagName === "INPUT") return;
      e.preventDefault(); redo();
    } else if ((e.ctrlKey || e.metaKey) && e.key === "Enter") { e.preventDefault(); moveCue(1); }
    else if (e.key === "F9" && !state.lockTiming) { e.preventDefault(); pushHistory(); getSelectedCue().startMs = Math.round(state.playheadMs); render(); }
    else if (e.key === "F10" && !state.lockTiming) { e.preventDefault(); pushHistory(); getSelectedCue().endMs = Math.round(Math.max(getSelectedCue().startMs + 300, state.playheadMs)); render(); }
  });

  window.addEventListener("resize", () => { if (currentDevice().full) render(); else drawAllTimelines(); });

  render();
})();
