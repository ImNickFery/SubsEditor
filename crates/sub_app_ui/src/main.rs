#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Desktop entry point (Windows, macOS, Linux) running the Pure Rust Slint Studio UI.

fn main() -> Result<(), slint::PlatformError> {
    for arg_path in std::env::args_os().skip(1) {
        let path = std::path::PathBuf::from(arg_path);
        if path.is_file() {
            let _ = sub_app_ui::queue_external_subtitle_file(path);
            break;
        }
    }
    sub_app_ui::run_app()
}
