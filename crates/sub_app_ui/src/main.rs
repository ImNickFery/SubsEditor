//! Desktop entry point (Windows, macOS, Linux) running the exact same Pure Rust Slint UI as Android.

fn main() -> Result<(), slint::PlatformError> {
    sub_app_ui::run_app()
}
