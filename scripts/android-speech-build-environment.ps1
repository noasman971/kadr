<#
.SYNOPSIS
    Sets the environment cargo needs to build whisper.cpp (kadr-speech, the
    engine's `speech` feature) for Android, in the current PowerShell session.

.DESCRIPTION
    Decision record 0125. Dot-source this file, then call
    Set-AndroidSpeechBuildEnvironment before `cargo ndk` (or Tauri's Android build)
    and Restore-AndroidSpeechBuildEnvironment afterwards:

        . ./scripts/android-speech-build-environment.ps1
        $saved = Set-AndroidSpeechBuildEnvironment
        cargo ndk --target arm64-v8a --platform 28 build -p kadr-engine --no-default-features --features kadr-engine/mediacodec,kadr-engine/speech --lib
        Restore-AndroidSpeechBuildEnvironment $saved

    It sets, for the Android Rust targets only (the variables name them, so the
    computer's own CMake builds never see them):

    - CMAKE_TOOLCHAIN_FILE_<target>: crates/kadr-speech/android/whisper.toolchain.cmake,
      which gives the NDK's toolchain its ABI and chooses whisper.cpp's processor
      features;
    - CMAKE_GENERATOR_<target> = Ninja on Windows, where CMake would otherwise pick
      Visual Studio, which cannot build for Android; Ninja (and CMake, when neither
      CMAKE nor the PATH has one) come from the Android SDK's CMake package;
    - BINDGEN_EXTRA_CLANG_ARGS_<target>, the NDK's headers for bindgen, when cargo-ndk
      does not set them itself (Tauri's CLI).

    Needs ANDROID_NDK_HOME (or NDK_HOME) and, on Windows, the Android SDK's CMake
    package (`cmake;3.22.1`, installed with Android Studio's SDK tools) or Ninja on
    the PATH.
#>

# Read when the file is dot-sourced: inside the functions, $PSScriptRoot would be
# the caller's folder.
$AndroidSpeechRepositoryRoot = Split-Path -Parent $PSScriptRoot
$AndroidSpeechRustTargets = @{
    'aarch64-linux-android' = 'aarch64_linux_android'
    'x86_64-linux-android' = 'x86_64_linux_android'
}

function Find-AndroidSdkRoot {
    foreach ($candidate in @($env:ANDROID_HOME, $env:ANDROID_SDK_ROOT, (Join-Path $env:LOCALAPPDATA 'Android\Sdk'))) {
        if ($candidate -and (Test-Path $candidate)) { return $candidate }
    }
    return $null
}

function Find-AndroidNdkRoot {
    foreach ($candidate in @($env:ANDROID_NDK_HOME, $env:NDK_HOME, $env:ANDROID_NDK_ROOT)) {
        if ($candidate -and (Test-Path $candidate)) { return $candidate }
    }
    throw 'No Android NDK: set ANDROID_NDK_HOME (docs/android.md, "Setting up the toolchain").'
}

# The newest CMake package of the Android SDK that has Ninja, or $null.
function Find-SdkCmakeFolder {
    $sdkRoot = Find-AndroidSdkRoot
    if (-not $sdkRoot) { return $null }
    $packages = Get-ChildItem (Join-Path $sdkRoot 'cmake') -Directory -ErrorAction SilentlyContinue |
        Sort-Object { [version]($_.Name -replace '[^0-9.].*$', '') } -Descending
    foreach ($package in $packages) {
        $bin = Join-Path $package.FullName 'bin'
        if (Test-Path (Join-Path $bin 'ninja.exe')) { return $bin }
    }
    return $null
}

function Set-VariableAndRemember([hashtable] $saved, [string] $name, [string] $value) {
    if (-not $saved.ContainsKey($name)) {
        $saved[$name] = [Environment]::GetEnvironmentVariable($name)
    }
    [Environment]::SetEnvironmentVariable($name, $value)
}

<#
.SYNOPSIS
    Sets the variables; returns what they were, for Restore-AndroidSpeechBuildEnvironment.
#>
function Set-AndroidSpeechBuildEnvironment {
    $saved = @{}
    $toolchain = (Join-Path $AndroidSpeechRepositoryRoot 'crates/kadr-speech/android/whisper.toolchain.cmake') -replace '\\', '/'
    $ndkRoot = Find-AndroidNdkRoot
    $prebuilt = Get-ChildItem (Join-Path $ndkRoot 'toolchains/llvm/prebuilt') -Directory | Select-Object -First 1
    $sysroot = (Join-Path $prebuilt.FullName 'sysroot') -replace '\\', '/'
    $onWindows = [Environment]::OSVersion.Platform -eq [PlatformID]::Win32NT

    foreach ($target in $AndroidSpeechRustTargets.Keys) {
        $suffix = $AndroidSpeechRustTargets[$target]
        Set-VariableAndRemember $saved "CMAKE_TOOLCHAIN_FILE_$suffix" $toolchain
        if ($onWindows) { Set-VariableAndRemember $saved "CMAKE_GENERATOR_$suffix" 'Ninja' }
        $bindgenVariable = "BINDGEN_EXTRA_CLANG_ARGS_$suffix"
        if (-not [Environment]::GetEnvironmentVariable($bindgenVariable)) {
            Set-VariableAndRemember $saved $bindgenVariable "--sysroot=$sysroot -I$sysroot/usr/include/$target"
        }
    }

    if ($onWindows) {
        $hasNinja = [bool](Get-Command 'ninja' -ErrorAction SilentlyContinue)
        $hasCmake = $env:CMAKE -or (Get-Command 'cmake' -ErrorAction SilentlyContinue)
        if (-not $hasNinja -or -not $hasCmake) {
            $sdkCmake = Find-SdkCmakeFolder
            if (-not $sdkCmake) {
                throw "Building whisper.cpp for Android on Windows needs Ninja: install the Android SDK's CMake package (Android Studio, SDK Manager, SDK Tools, CMake), or put ninja on the PATH (docs/android.md, ""Speech recognition"")."
            }
            Set-VariableAndRemember $saved 'Path' "$sdkCmake;$env:Path"
        }
    }
    return $saved
}

<#
.SYNOPSIS
    Puts back the variables Set-AndroidSpeechBuildEnvironment changed.
#>
function Restore-AndroidSpeechBuildEnvironment([hashtable] $saved) {
    foreach ($name in $saved.Keys) {
        [Environment]::SetEnvironmentVariable($name, $saved[$name])
    }
}
