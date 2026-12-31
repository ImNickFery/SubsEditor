//! Desktop entry point (Windows, macOS, Linux) running the exact same Pure Rust Slint UI as Android.

fn main() -> Result<(), slint::PlatformError> {
    if let Some(arg_path) = std::env::args_os().nth(1) {
        let path = std::path::PathBuf::from(arg_path);
        if path.is_file() {
            let _ = sub_app_ui::queue_external_subtitle_file(path);
        }
    }
    sub_app_ui::run_app()
}
