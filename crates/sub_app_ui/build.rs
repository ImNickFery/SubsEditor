//! Build script that compiles the declarative Slint UI (`ui/main.slint`) and embeds
//! the multi-size Windows icon & PE metadata into `SubsEditor.exe`.

fn main() {
    slint_build::compile("../../ui/main.slint").expect("failed to compile ui/main.slint");

    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../../assets/icon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icon.ico");
        res.set("ProductName", "Subs Editor");
        res.set("FileDescription", "Subs Editor — Cross-Platform Subtitle Studio");
        res.set("OriginalFilename", "SubsEditor.exe");
        res.set("LegalCopyright", "GPL-3.0-or-later");
        res.compile().expect("failed to embed Windows icon resource");
    }
}
