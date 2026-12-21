# Build Pure Rust Android APK using Slint 1.19.0 + `cargo-apk2` (Zero Kotlin / Zero Java!)
# Prerequisites:
#   1. Android SDK + NDK installed (ANDROID_HOME & ANDROID_NDK_ROOT set)
#   2. rustup target add aarch64-linux-android armv7-linux-androideabi
#   3. cargo install cargo-apk2

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
Push-Location (Join-Path $Root "crates\sub_app_ui")
try {
    cargo apk2 build --release --lib --target aarch64-linux-android
    Write-Host "Pure Rust Android APK built successfully!" -ForegroundColor Green
}
finally {
    Pop-Location
}
