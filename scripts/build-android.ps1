# Build Pure Rust Android APK using Slint 1.19 + `cargo-apk2` (Zero Kotlin / Zero Java / Zero Gradle)
# Prerequisites:
#   1. Android SDK + NDK installed (ANDROID_HOME & ANDROID_NDK_ROOT & ANDROID_NDK set)
#   2. rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android
#   3. cargo install cargo-apk2 --locked

param(
    [ValidateSet("arm64-v8a", "armeabi-v7a", "x86_64", "x86")]
    [string]$Abi = "arm64-v8a"
)

$ErrorActionPreference = "Stop"

$TargetMap = @{
    "arm64-v8a"   = "aarch64-linux-android"
    "armeabi-v7a" = "armv7-linux-androideabi"
    "x86_64"      = "x86_64-linux-android"
    "x86"         = "i686-linux-android"
}
$Target = $TargetMap[$Abi]

$Root = Split-Path -Parent $PSScriptRoot
Push-Location (Join-Path $Root "crates\sub_app_ui")
try {
    cargo apk2 build --release --lib --target $Target
    Write-Host "Pure Rust Android APK ($Abi) built successfully!" -ForegroundColor Green
}
finally {
    Pop-Location
}
