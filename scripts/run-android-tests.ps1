<#
.SYNOPSIS
    Builds Kadr's tests for Android, copies them to a phone or emulator, runs them
    there and reports the result.

.DESCRIPTION
    Rust test programs are ordinary command-line programs: built for Android with
    cargo-ndk, they run in `adb shell` like on a desktop, with the phone's real
    codecs (MediaCodec) and GPU drivers (Vulkan or OpenGL ES).

    1. Builds the test programs of kadr-core, kadr-vision, kadr-render, kadr-media,
       kadr-speech and kadr-engine (MediaCodec backend and speech recognition,
       without FFmpeg) for the chosen ABI, with cargo-ndk. The engine's tests write
       their videos on the device with its own encoders, then export, track and
       check them there (decision record 0045). whisper.cpp is built with the
       environment of scripts/android-speech-build-environment.ps1 (decision
       record 0125).
    2. When kadr-media is tested, writes a video with the desktop backend (B-frames,
       AAC encoder delay) so the phone checks it reads such files exactly. This needs
       FFmpeg set up for the desktop build: without it the script stops, unless
       -WithoutDesktopMadeVideo is given.
    3. Copies everything to /data/local/tmp/kadr-tests on the device, runs each test
       program, then deletes the folder. With kadr-speech or kadr-engine, that
       includes a speech model (-SpeechModel), the spoken test clip and the NDK's
       C++ runtime (libc++_shared.so), which whisper.cpp needs.

    Needs: a device in `adb devices` (a phone with USB debugging, or a running
    emulator), ANDROID_NDK_HOME (or ANDROID_HOME with an NDK), cargo-ndk, the
    Rust target of the ABI, and on Windows the Android SDK's CMake package (for
    Ninja). See docs/android.md.

.PARAMETER Abi
    `x86_64` for the emulator on a PC (default), `arm64-v8a` for a phone.

.PARAMETER Serial
    The device to use, as `adb devices` names it (for example `emulator-5554`).
    Needed only when several devices are connected.

.PARAMETER Packages
    The crates whose tests run (default: kadr-core, kadr-vision, kadr-render,
    kadr-media and kadr-engine), for example `kadr-engine` alone, or
    "kadr-render kadr-vision".

.PARAMETER TestArguments
    More arguments for every test program, for example a test name to run only the
    tests whose name contains it, or `--ignored --nocapture` to run the measurements
    (the 1080p decoding speed).

.PARAMETER Release
    Builds the test programs optimised, as the app is: for measurements.

.PARAMETER WithoutDesktopMadeVideo
    Runs the tests without the desktop-made video, on a computer where FFmpeg is not
    set up: its test is then skipped. Without this switch, the script stops when it
    cannot write that video, and the test fails if the video does not reach it.

.PARAMETER SpeechModel
    The whisper.cpp model the speech tests use on the device: KADR_SPEECH_TEST_MODEL,
    or ggml-tiny-q5_1.bin in %LOCALAPPDATA%\Kadr\speech-models by default. The
    script never downloads one: without it the script stops, unless
    -WithoutSpeechModel is given.

.PARAMETER WithoutSpeechModel
    Runs the tests without a speech model: the speech tests are then skipped.

.PARAMETER KeepExportsIn
    A folder on the computer where the files some tests export on the device are
    brought back (a cut edit with music, a tracked blur, a phone video turned
    upright...), to check them with ffprobe or by eye. The tests keep them only
    when this is given (`KADR_KEEP_TEST_EXPORTS`, decision record 0045).

.EXAMPLE
    ./scripts/run-android-tests.ps1

.EXAMPLE
    ./scripts/run-android-tests.ps1 -Abi arm64-v8a

.EXAMPLE
    ./scripts/run-android-tests.ps1 -Serial emulator-5556

.EXAMPLE
    ./scripts/run-android-tests.ps1 -Packages kadr-media

.EXAMPLE
    ./scripts/run-android-tests.ps1 -Packages kadr-engine -TestArguments "tracked --nocapture"

.EXAMPLE
    ./scripts/run-android-tests.ps1 -Release -TestArguments "decoding_speed --ignored --nocapture"

.EXAMPLE
    ./scripts/run-android-tests.ps1 -Packages kadr-engine -KeepExportsIn exports-from-the-phone
#>

param(
    [ValidateSet('x86_64', 'arm64-v8a')]
    [string] $Abi = 'x86_64',
    [string] $Serial = '',
    [string[]] $Packages = @('kadr-core', 'kadr-vision', 'kadr-render', 'kadr-media', 'kadr-speech', 'kadr-engine'),
    [string[]] $TestArguments = @(),
    [switch] $Release,
    [switch] $WithoutDesktopMadeVideo,
    [string] $SpeechModel = '',
    [switch] $WithoutSpeechModel,
    [string] $KeepExportsIn = ''
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'android-speech-build-environment.ps1')

# `powershell -File` passes an array as one string: accept "a,b" and "a b" too.
$Packages = @($Packages | ForEach-Object { $_ -split '[,\s]+' } | Where-Object { $_ })
$TestArguments = @($TestArguments | ForEach-Object { $_ -split '\s+' } | Where-Object { $_ })

# Oldest supported Android: API 28, Android 9 (decision record 0041).
$minimumApiLevel = 28
$deviceDirectory = '/data/local/tmp/kadr-tests'
$repositoryRoot = Split-Path -Parent $PSScriptRoot

function Find-Adb {
    $adb = Get-Command 'adb' -ErrorAction SilentlyContinue
    if ($adb) { return $adb.Source }
    $sdkRoot = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
    $candidate = Join-Path $sdkRoot 'platform-tools/adb.exe'
    if (-not (Test-Path $candidate)) { $candidate = Join-Path $sdkRoot 'platform-tools/adb' }
    if (Test-Path $candidate) { return $candidate }
    throw 'adb was not found: install the Android SDK platform tools (see docs/android.md).'
}

function Select-Device([string] $adb) {
    $devices = @(& $adb devices | Select-Object -Skip 1 | Where-Object { $_ -match '\tdevice$' } |
        ForEach-Object { ($_ -split '\t')[0] })
    if ($Serial) {
        if ($devices -notcontains $Serial) {
            throw "The device $Serial is not connected (connected: $($devices -join ', '))."
        }
        $selected = $Serial
    }
    elseif ($devices.Count -eq 1) {
        $selected = $devices[0]
    }
    else {
        throw "Found $($devices.Count) Android devices: start the emulator or plug in a phone with USB debugging, or name one with -Serial ($($devices -join ', '))."
    }
    # adb talks to this device only, whatever else is connected.
    $env:ANDROID_SERIAL = $selected
    Write-Host "Device: $selected"
}

function Get-NdkEnvironment {
    $ndkArguments = @('--target', $Abi, '--platform', $minimumApiLevel)
    return (& cargo ndk-env @ndkArguments --json) -join "`n" | ConvertFrom-Json
}

function Build-TestPrograms($ndkEnvironment) {
    Write-Host "Building the test programs for $Abi (API $minimumApiLevel)..."
    $ndkArguments = @('--target', $Abi, '--platform', $minimumApiLevel)
    $testArguments = @('test', '--no-run')
    foreach ($package in $Packages) { $testArguments += @('-p', $package) }
    # The MediaCodec backend and speech recognition, without FFmpeg (decision
    # records 0040, 0042, 0043, 0125). The engine's tests take the backend from
    # the engine's feature (decision record 0045).
    $testArguments += @('--no-default-features')
    $features = @()
    if ($Packages -contains 'kadr-media') { $features += 'kadr-media/mediacodec' }
    if ($Packages -contains 'kadr-engine') { $features += @('kadr-engine/mediacodec', 'kadr-engine/speech') }
    if ($features.Count -gt 0) { $testArguments += @('--features', ($features -join ',')) }
    if ($Release) { $testArguments += '--release' }
    & cargo ndk @ndkArguments @testArguments
    if ($LASTEXITCODE -ne 0) { throw 'Building the test programs failed (see above).' }

    # cargo-ndk reads cargo's messages itself and prints no program paths. Ask cargo
    # again, in cargo-ndk's environment: everything is built, so it only answers.
    $savedEnvironment = @{}
    foreach ($variable in $ndkEnvironment.PSObject.Properties) {
        $savedEnvironment[$variable.Name] = [Environment]::GetEnvironmentVariable($variable.Name)
        [Environment]::SetEnvironmentVariable($variable.Name, $variable.Value)
    }
    try {
        $rustTarget = @{ 'x86_64' = 'x86_64-linux-android'; 'arm64-v8a' = 'aarch64-linux-android' }[$Abi]
        $messages = & cargo @testArguments --target $rustTarget --message-format=json
        if ($LASTEXITCODE -ne 0) { throw 'Listing the test programs failed (see above).' }
    }
    finally {
        foreach ($name in $savedEnvironment.Keys) {
            [Environment]::SetEnvironmentVariable($name, $savedEnvironment[$name])
        }
    }
    $programs = foreach ($line in $messages) {
        if (-not $line.StartsWith('{')) { continue }
        $message = $line | ConvertFrom-Json
        if ($message.reason -eq 'compiler-artifact' -and $message.profile.test -and $message.executable) {
            $message.executable
        }
    }
    return @($programs | Sort-Object -Unique)
}

# The speech model the tests use, or $null when -WithoutSpeechModel is given.
function Find-SpeechModel {
    if ($WithoutSpeechModel) { return $null }
    $candidates = @($SpeechModel, $env:KADR_SPEECH_TEST_MODEL,
        (Join-Path $env:LOCALAPPDATA 'Kadr\speech-models\ggml-tiny-q5_1.bin'))
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path $candidate)) { return (Resolve-Path $candidate).Path }
    }
    throw 'No speech model for the speech tests: name one with -SpeechModel (ggml-tiny-q5_1.bin, 31 MB, is enough), or pass -WithoutSpeechModel to skip them. The script never downloads one (docs/android.md, "Speech recognition").'
}

function New-DesktopMadeVideo([string] $path) {
    Write-Host 'Writing a video with the desktop FFmpeg backend...'
    & cargo run --quiet -p kadr-media --example write_test_video -- $path
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $path)) {
        throw 'Writing the desktop-made video failed (see above): FFmpeg must be set up for the desktop build (CLAUDE.md, docs/android.md). Pass -WithoutDesktopMadeVideo to run the tests without it.'
    }
}

Push-Location $repositoryRoot
$previousSerial = $env:ANDROID_SERIAL
$savedSpeechEnvironment = @{}
try {
    $adb = Find-Adb
    Select-Device $adb
    $testsSpeech = ($Packages -contains 'kadr-speech') -or ($Packages -contains 'kadr-engine')
    $speechModelPath = if ($testsSpeech) { Find-SpeechModel } else { $null }
    if ($testsSpeech) { $savedSpeechEnvironment = Set-AndroidSpeechBuildEnvironment }
    $ndkEnvironment = Get-NdkEnvironment
    $programs = Build-TestPrograms $ndkEnvironment
    if ($programs.Count -eq 0) { throw 'No test program was built.' }

    $temporaryDirectory = Join-Path ([System.IO.Path]::GetTempPath()) "kadr-android-tests-$PID"
    New-Item -ItemType Directory -Force $temporaryDirectory | Out-Null
    $desktopVideo = Join-Path $temporaryDirectory 'desktop_made.mp4'
    $usesDesktopVideo = ($Packages -contains 'kadr-media') -and -not $WithoutDesktopMadeVideo
    if ($usesDesktopVideo) { New-DesktopMadeVideo $desktopVideo }
    elseif ($WithoutDesktopMadeVideo) { Write-Warning 'The desktop-made video test is skipped (-WithoutDesktopMadeVideo).' }

    & $adb shell "rm -rf $deviceDirectory && mkdir -p $deviceDirectory" | Out-Null
    $environment = ''
    if ($usesDesktopVideo) {
        & $adb push $desktopVideo "$deviceDirectory/desktop_made.mp4" | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'Copying the desktop-made video to the device failed.' }
        # The test fails, rather than skipping, if the video does not reach it.
        $environment = "KADR_DESKTOP_MADE_VIDEO=$deviceDirectory/desktop_made.mp4 KADR_REQUIRE_DESKTOP_MADE_VIDEO=1 "
    }
    $deviceExportsDirectory = "$deviceDirectory/kept-exports"
    if ($KeepExportsIn) { $environment += "KADR_KEEP_TEST_EXPORTS=$deviceExportsDirectory " }
    if ($testsSpeech) {
        # whisper.cpp links the NDK's shared C++ runtime, which a test program run
        # from adb shell finds next to it (an app carries it in its APK).
        $cxxRuntime = Join-Path $ndkEnvironment.CARGO_NDK_SYSROOT_LIBS_PATH 'libc++_shared.so'
        & $adb push $cxxRuntime "$deviceDirectory/" | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "Copying $cxxRuntime to the device failed." }
        $environment += "LD_LIBRARY_PATH=$deviceDirectory "
        if ($speechModelPath) {
            Write-Host "Speech model: $speechModelPath"
            $deviceModel = "$deviceDirectory/$(Split-Path -Leaf $speechModelPath)"
            $deviceClip = "$deviceDirectory/jfk.ogg"
            & $adb push $speechModelPath $deviceModel | Out-Null
            if ($LASTEXITCODE -ne 0) { throw 'Copying the speech model to the device failed.' }
            & $adb push (Join-Path $repositoryRoot 'tests/fixtures/speech/jfk.ogg') $deviceClip | Out-Null
            if ($LASTEXITCODE -ne 0) { throw 'Copying the spoken test clip to the device failed.' }
            # The speech tests fail, rather than skipping, if the model does not reach them.
            $environment += "KADR_SPEECH_TEST_MODEL=$deviceModel KADR_SPEECH_TEST_CLIP=$deviceClip KADR_REQUIRE_SPEECH_MODEL=1 "
        }
        else {
            Write-Warning 'The speech tests are skipped (-WithoutSpeechModel).'
        }
    }

    $failedPrograms = @()
    foreach ($program in $programs) {
        $name = Split-Path -Leaf $program
        Write-Host "`n=== $name"
        # One program on the device at a time: a debug engine test program is
        # about 250 MB, and all of them no longer fit in an emulator's data
        # partition (5.8 GB, most of it taken by the system's own apps).
        & $adb push $program "$deviceDirectory/" | Out-Null
        if ($LASTEXITCODE -ne 0) {
            Write-Host "Copying $name to the device failed."
            $failedPrograms += $name
            continue
        }
        # Tests share the device: one at a time keeps codec and GPU use predictable.
        $extraArguments = $TestArguments -join ' '
        & $adb shell "cd $deviceDirectory && chmod +x ./$name && ${environment}TMPDIR=$deviceDirectory ./$name --test-threads=1 $extraArguments; echo KADR_EXIT_CODE=`$?" |
            Tee-Object -Variable output | Write-Host
        if (-not ($output -match 'KADR_EXIT_CODE=0')) { $failedPrograms += $name }
        & $adb shell "rm -f $deviceDirectory/$name" | Out-Null
    }
    if ($KeepExportsIn) {
        New-Item -ItemType Directory -Force $KeepExportsIn | Out-Null
        # `adb pull` of a folder puts the folder itself inside the destination.
        & $adb pull "$deviceExportsDirectory/." $KeepExportsIn | Out-Null
        if ($LASTEXITCODE -ne 0) { Write-Warning "No exported file was kept on the device (none of the tests run keeps one)." }
        else { Write-Host "`nExported files kept in $(Resolve-Path $KeepExportsIn)." }
    }
    & $adb shell "rm -rf $deviceDirectory" | Out-Null
    Remove-Item -Recurse -Force $temporaryDirectory

    if ($failedPrograms.Count -gt 0) {
        throw "Tests failed on the device in: $($failedPrograms -join ', ')"
    }
    Write-Host "`nAll $($programs.Count) test programs passed on the device."
}
finally {
    $env:ANDROID_SERIAL = $previousSerial
    Restore-AndroidSpeechBuildEnvironment $savedSpeechEnvironment
    Pop-Location
}
