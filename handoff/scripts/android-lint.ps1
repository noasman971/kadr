# Lints Kadr's Android code (Clippy) for the emulator's processor.
# -Checkout: the worktree; -Target: its Android build folder.
param([string] $Checkout, [string] $Target, [int] $Jobs = 4, [string] $Abi = 'x86_64')
$env:Path = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')
$env:CMAKE = [Environment]::GetEnvironmentVariable('CMAKE','User')
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
$env:ANDROID_NDK_HOME = "$env:ANDROID_HOME\ndk\27.1.12297006"
$env:CARGO_BUILD_JOBS = "$Jobs"
$env:CARGO_TARGET_DIR = $Target
Set-Location $Checkout
. .\scripts\android-speech-build-environment.ps1
Set-AndroidSpeechBuildEnvironment | Out-Null
cmd /c "cargo ndk --target $Abi --platform 28 clippy -p kadr-app-backend -p kadr-mobile --no-default-features --features kadr-engine/mediacodec,kadr-engine/speech --lib --keep-going -- -D warnings 2>&1" |
    Where-Object { $_ -notmatch '^\s*(Compiling|Checking|Fresh|Downloading|Downloaded)' } | Select-Object -Last 200
exit $LASTEXITCODE
