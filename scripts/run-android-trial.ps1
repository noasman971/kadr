<#
.SYNOPSIS
    Builds the Tauri Android trial app (apps/mobile), installs it on a phone or an
    emulator, copies test videos to it, runs the preview measurement and prints the
    report.

.DESCRIPTION
    Phase 9's trial (docs/android.md, "Tauri app (trial)"): is Tauri's web view
    smooth enough to show the engine's preview frames on a phone?

    1. Builds the APK with optimised Rust (`tauri android build`, release) for the
       chosen ABI, with the `web-inspector` feature so Chrome DevTools can reach
       the web view. The app recognises speech with whisper.cpp (automatic
       subtitles, decision record 0125): the build sets the NDK's CMake up
       (scripts/android-speech-build-environment.ps1) and puts the NDK's
       libc++_shared.so in the APK, next to the app's own library.
    2. Signs it with the Android debug key (~/.android/debug.keystore, created
       with keytool if missing). That is fine for a trial APK, never for one
       published: a real release needs its own key.
    3. Installs it, starts it once (which creates its folder), and copies the
       videos into the app's trial folder,
       /sdcard/Android/data/org.kadr.mobile/files/Movies. `adb push` reaches it on
       any phone, with release builds too.
    4. For each run, each video, each -FramesAhead and each -Proxies value,
       writes measure-request.json into that folder and starts the app cold
       (stopped first), which runs the measurement and saves measurements/<name>.json
       there (or, if it fails, <name>.failed saying why: the script warns, goes
       on and fails at the end); the script waits for it, copies it to
       -ReportFolder, reads the app's memory (dumpsys meminfo, total PSS of the
       app and of the web view's renderer) and the cold start time (from
       `am start` to the GPU having drawn the first frame, both on the device's
       clock), saves them next to the report as <name>.device.json and prints
       the report with its verdicts. At the end it prints one line per
       measurement and preview size, against the pass criteria (docs/android.md,
       "Pass criteria").

    Without -Video, the script makes two test videos with the FFmpeg command line
    (once, kept in -ReportFolder\videos): 20 s of 1080p at 30 fps (H.264 with
    B-frames, AAC sound, detailed moving pictures) and a vertical 1080x1920 one
    stored lying with a rotation, as phones record.

    Needs: a device in `adb devices` with its screen on and unlocked (the app only
    draws while it is shown), Node.js and the apps/mobile packages (`npm ci`, run
    here if missing), the Android SDK and NDK (ANDROID_HOME, NDK_HOME or
    ANDROID_NDK_HOME), JAVA_HOME, the Rust target of the ABI, and FFmpeg's
    command line when no -Video is given. See docs/android.md.

.PARAMETER Serial
    The device, as `adb devices` names it (for example `emulator-5560`). Needed
    when several devices are connected.

.PARAMETER Abi
    `x86_64` for the emulator on a PC (default), `arm64-v8a` for a phone.

.PARAMETER Video
    The videos to measure (paths on this computer). Default: the two test videos.

.PARAMETER PlaybackFrames
    Frames played at each preview size (default 150: 5 s at 30 fps).

.PARAMETER ScrubJumps
    Jumps to scattered times at each preview size (default 100: their p95 is the
    95th, not the second-worst of 30).

.PARAMETER FramesAhead
    How many frame requests wait at the back end during playback; each value is
    measured in turn (default 2, what the app uses since decision 0044; several
    are written "2,3,4"). Playback shows at most that many frames per round trip,
    so a round trip longer than that many slots (67 ms at 30 fps for 2) makes
    every frame late (docs/android.md, "Pass criteria").

.PARAMETER Runs
    How many times each video is measured at each depth, each from a cold start
    (default 3). Every other run goes through the videos and depths in the
    opposite order, so a phone heating up over the runs does not always slow
    down the same ones.

.PARAMETER CoolDownSeconds
    Pause before each measurement but the first, the app left on the screen
    and idle, so a phone heated by the previous measurement cools down (default
    30; 0 on the emulator, which does not heat up). The script also records the
    device's thermal status, temperatures and processor frequency caps before
    and after each measurement (<name>.device.json, and the summary's "Heat"
    column).

.PARAMETER Proxies
    Whether the preview reads each video's proxy (decision 0046: a 1280x720 copy
    whose every frame is a keyframe, which the app makes the first time it
    opens the video and keeps in the app's `Proxies` folder): `Use`,
    `Off` (the video itself), or `Both` (default), measured in turn in each run
    to compare them in one sitting. The app waits until the proxy is made before
    measuring, whichever is asked, so only a video's first measurement waits.

.PARAMETER Transport
    How frames travel from the engine to the web view: `protocol` (a plain
    fetch from the app's own URI scheme, apps/mobile/src-tauri/src/frame_protocol.rs,
    the default: faster on the emulator) or `invoke` (Tauri's command).

.PARAMETER Label
    Words saved in the report to say where it ran. Default: the device's model and
    Android version.

.PARAMETER ReportFolder
    Where reports (and the generated test videos) go on this computer. Default:
    kadr-android-trial in the temporary folder.

.PARAMETER SkipBuild
    Installs the APK built last time instead of building it again.

.PARAMETER SkipInstall
    Measures with the app already installed (implies -SkipBuild).

.PARAMETER BuildOnly
    Builds and signs the APK, then stops: no device needed.

.PARAMETER TimeoutSeconds
    How long to wait for each report (default 900).

.EXAMPLE
    ./scripts/run-android-trial.ps1 -Serial emulator-5560

.EXAMPLE
    ./scripts/run-android-trial.ps1 -Abi arm64-v8a

.EXAMPLE
    ./scripts/run-android-trial.ps1 -Serial emulator-5560 -SkipInstall -Video C:\videos\phone.mp4

.EXAMPLE
    ./scripts/run-android-trial.ps1 -Abi arm64-v8a -BuildOnly
#>

param(
    [string] $Serial = '',
    [ValidateSet('x86_64', 'arm64-v8a')]
    [string] $Abi = 'x86_64',
    [string[]] $Video = @(),
    [ValidateRange(1, 10000)]
    [int] $PlaybackFrames = 150,
    [ValidateRange(1, 1000)]
    [int] $ScrubJumps = 100,
    [string[]] $FramesAhead = @('2'),
    [ValidateRange(1, 20)]
    [int] $Runs = 3,
    [ValidateRange(0, 3600)]
    [int] $CoolDownSeconds = 30,
    [ValidateSet('Use', 'Off', 'Both')]
    [string] $Proxies = 'Both',
    [ValidateSet('invoke', 'protocol')]
    [string] $Transport = 'protocol',
    [string] $Label = '',
    [string] $ReportFolder = (Join-Path ([System.IO.Path]::GetTempPath()) 'kadr-android-trial'),
    [switch] $SkipBuild,
    [switch] $SkipInstall,
    [switch] $BuildOnly,
    [int] $TimeoutSeconds = 900
)

$ErrorActionPreference = 'Stop'

# Set-AndroidSpeechBuildEnvironment, Find-AndroidNdkRoot: whisper.cpp built for
# Android (decision record 0125).
. (Join-Path $PSScriptRoot 'android-speech-build-environment.ps1')

$packageName = 'org.kadr.mobile'
$activity = "$packageName/.MainActivity"
# The app's trial folder: what `getExternalFilesDir(DIRECTORY_MOVIES)` gives
# (apps/mobile/src-tauri/src/trial_folder.rs).
$deviceFolder = "/sdcard/Android/data/$packageName/files/Movies"
# The longest report name the app accepts (LONGEST_REPORT_NAME in trial_folder.rs).
$longestReportName = 100
$repositoryRoot = Split-Path -Parent $PSScriptRoot
$mobileApp = Join-Path $repositoryRoot 'apps/mobile'
$androidProject = Join-Path $mobileApp 'src-tauri/gen/android'
$tauriTargets = @{ 'x86_64' = 'x86_64'; 'arm64-v8a' = 'aarch64' }

# `powershell -File` passes an array as one string: accept "a,b" too.
$Video = @($Video | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
$FramesAhead = @($FramesAhead | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
$framesAheadValues = @(foreach ($value in $FramesAhead) {
        $number = 0
        if (-not [int]::TryParse($value, [ref]$number) -or $number -lt 1 -or $number -gt 8) {
            throw "-FramesAhead takes whole numbers from 1 to 8 (got '$value')."
        }
        $number
    })
if ($framesAheadValues.Count -eq 0) { throw '-FramesAhead needs at least one value.' }
# The request's values (measurementRun.ts, `ProxyUse`).
$proxyUses = if ($Proxies -eq 'Both') { @('use', 'off') } else { @($Proxies.ToLowerInvariant()) }
if ($SkipInstall) { $SkipBuild = $true }

function Find-SdkRoot {
    foreach ($candidate in @($env:ANDROID_HOME, $env:ANDROID_SDK_ROOT, (Join-Path $env:LOCALAPPDATA 'Android\Sdk'))) {
        if ($candidate -and (Test-Path $candidate)) { return $candidate }
    }
    throw 'The Android SDK was not found: set ANDROID_HOME (see docs/android.md).'
}

function Find-Adb([string] $sdkRoot) {
    $adb = Get-Command 'adb' -ErrorAction SilentlyContinue
    if ($adb) { return $adb.Source }
    foreach ($name in @('adb.exe', 'adb')) {
        $candidate = Join-Path $sdkRoot "platform-tools/$name"
        if (Test-Path $candidate) { return $candidate }
    }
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
    return $selected
}

# Windows PowerShell 5 turns a native program's error output, once redirected,
# into errors that 'Stop' would make fatal: the functions that read adb's error
# output lower the preference for themselves (adb writes progress there too).
function Invoke-Adb([string] $adb, [string[]] $arguments) {
    $ErrorActionPreference = 'Continue'
    $output = & $adb @arguments 2>&1
    if ($LASTEXITCODE -ne 0) { throw "adb $($arguments -join ' ') failed: $output" }
    return $output
}

function Get-DeviceDescription([string] $adb) {
    $model = (& $adb shell getprop ro.product.model | Out-String).Trim()
    $release = (& $adb shell getprop ro.build.version.release | Out-String).Trim()
    $apiLevel = (& $adb shell getprop ro.build.version.sdk | Out-String).Trim()
    return "$model, Android $release (API $apiLevel), $Abi"
}

function New-TestVideos([string] $folder) {
    $ffmpeg = Get-Command 'ffmpeg' -ErrorAction SilentlyContinue
    if (-not $ffmpeg) {
        throw 'FFmpeg''s command line was not found: install it (README.md) or give videos with -Video.'
    }
    New-Item -ItemType Directory -Force $folder | Out-Null
    $landscape = Join-Path $folder 'trial-1080p30.mp4'
    $vertical = Join-Path $folder 'trial-vertical-1080x1920.mp4'
    $encoding = @('-c:v', 'libx264', '-preset', 'veryfast', '-profile:v', 'high', '-bf', '3', '-g', '60',
        '-crf', '20', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-b:a', '128k')
    if (-not (Test-Path $landscape)) {
        Write-Host 'Making a 20 s 1080p 30 fps test video (Mandelbrot zoom, 440 Hz tone)...'
        & $ffmpeg.Source -hide_banner -loglevel error -y -f lavfi -i 'mandelbrot=size=1920x1080:rate=30' `
            -f lavfi -i 'sine=frequency=440:sample_rate=48000' -t 20 @encoding -movflags +faststart $landscape | Out-Host
        if ($LASTEXITCODE -ne 0) { throw 'FFmpeg could not make the 1080p test video.' }
    }
    if (-not (Test-Path $vertical)) {
        Write-Host 'Making a 20 s vertical test video, stored lying with a rotation like a phone''s...'
        $lying = Join-Path $folder 'lying.mp4'
        # Upright 1080x1920 pictures, stored turned a quarter clockwise (1920x1080)...
        & $ffmpeg.Source -hide_banner -loglevel error -y -f lavfi -i 'testsrc2=size=1080x1920:rate=30' `
            -f lavfi -i 'sine=frequency=660:sample_rate=48000' -t 20 -vf 'transpose=clock' @encoding $lying | Out-Host
        if ($LASTEXITCODE -ne 0) { throw 'FFmpeg could not make the vertical test video.' }
        # ...with a display matrix turning them back a quarter anticlockwise.
        & $ffmpeg.Source -hide_banner -loglevel error -y -display_rotation 90 -i $lying -c copy -movflags +faststart $vertical | Out-Host
        if ($LASTEXITCODE -ne 0) { throw 'FFmpeg could not write the rotation of the vertical test video.' }
        Remove-Item $lying
    }
    return @($landscape, $vertical)
}

function Test-CanCreateSymbolicLinks {
    $folder = Join-Path ([System.IO.Path]::GetTempPath()) "kadr-symbolic-link-test-$PID"
    New-Item -ItemType Directory -Force $folder | Out-Null
    try {
        $target = Join-Path $folder 'target.txt'
        Set-Content -Path $target -Value 'link test'
        New-Item -ItemType SymbolicLink -Path (Join-Path $folder 'link.txt') -Target $target -ErrorAction Stop | Out-Null
        return $true
    }
    catch {
        return $false
    }
    finally {
        Remove-Item -Recurse -Force $folder -ErrorAction SilentlyContinue
    }
}

# Tauri's CLI puts the Rust library into the Android project with a symbolic link,
# which Windows refuses without Developer Mode (or administrator rights): the CLI
# then stops after building the library, before Gradle. Here the script copies
# the library where the CLI wanted to link it, writes the configuration the CLI
# would have put in the app's assets, and runs the CLI's Gradle build itself,
# without the Gradle task that would build and link the library again.
function Build-ApkWithoutSymbolicLinks([string] $tauriBuild) {
    Write-Host 'This account cannot create symbolic links (Windows without Developer Mode): the script copies the Rust library into the Android project instead.'
    & cmd /c "$tauriBuild 2>&1" | Tee-Object -Variable lines | Out-Host
    $text = ($lines | Out-String)
    if ($LASTEXITCODE -eq 0) { return }
    $link = [regex]::Match($text, 'symbolic link from "(?<library>[^"]+)" to file "(?<copy>[^"]+)"')
    if (-not $link.Success) { throw 'tauri android build failed (see above).' }
    $library = $link.Groups['library'].Value -replace '\\\\', '\'
    $copy = $link.Groups['copy'].Value -replace '\\\\', '\'
    if (-not (Test-Path $library)) { throw "tauri android build did not leave the Rust library at $library." }
    Write-Host 'That symbolic link error was expected: copying the library and running Gradle instead.'
    New-Item -ItemType Directory -Force (Split-Path $copy) | Out-Null
    Copy-Item $library $copy -Force

    # What `inject_resources` of Tauri's CLI writes: the app's configuration, read by
    # Tauri's Android plugins.
    $configuration = Get-Content -Raw (Join-Path $mobileApp 'src-tauri/tauri.conf.json') | ConvertFrom-Json
    if (-not $configuration.PSObject.Properties['plugins']) {
        $configuration | Add-Member -NotePropertyName 'plugins' -NotePropertyValue ([pscustomobject]@{})
    }
    $assets = Join-Path $androidProject 'app/src/main/assets'
    New-Item -ItemType Directory -Force $assets | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $assets 'tauri.conf.json'), ($configuration | ConvertTo-Json -Depth 32 -Compress),
        (New-Object System.Text.UTF8Encoding $false))

    $gradleArchitectures = @{ 'x86_64' = 'x86_64'; 'arm64-v8a' = 'arm64' }
    # `.\` because cmd may be told not to look for programs in the current folder
    # (NoDefaultCurrentDirectoryInExePath).
    $gradle = ".\gradlew.bat assembleUniversalRelease -PtargetList=$($tauriTargets[$Abi]) -PabiList=$Abi " +
        "-ParchList=$($gradleArchitectures[$Abi]) -x rustBuildUniversalRelease --console=plain"
    # Tauri's build script writes it, but not again when the build folder is shared
    # with another checkout: without it, R8 removes what the app calls as it starts.
    $rules = Join-Path $mobileApp 'src-tauri/gen/android/app/proguard-tauri.pro'
    if (-not (Test-Path $rules)) {
        $triple = @{ 'x86_64' = 'x86_64-linux-android'; 'arm64-v8a' = 'aarch64-linux-android' }[$Abi]
        throw "Tauri did not write ${rules}: run 'cargo clean --release -p tauri --target $triple', then this script again."
    }
    Write-Host "Running Gradle: $gradle"
    & cmd /c "cd /d `"$androidProject`" && $gradle" | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Gradle failed to build the APK (see above).' }
}

# whisper.cpp is built against the NDK's shared C++ library (its CMake
# toolchain asks for `c++_shared`): the APK must carry libc++_shared.so next to
# the app's own library, or Android refuses to load the app. Gradle packages
# what `jniLibs/<abi>` holds; Git ignores the copy, made at every build.
function Copy-CppSharedLibrary {
    $ndk = Find-AndroidNdkRoot
    $triples = @{ 'x86_64' = 'x86_64-linux-android'; 'arm64-v8a' = 'aarch64-linux-android' }
    $library = Get-ChildItem (Join-Path $ndk 'toolchains/llvm/prebuilt') -Directory |
        ForEach-Object { Join-Path $_.FullName "sysroot/usr/lib/$($triples[$Abi])/libc++_shared.so" } |
        Where-Object { Test-Path $_ } |
        Select-Object -First 1
    if (-not $library) { throw "The NDK at $ndk has no libc++_shared.so for $Abi." }
    $folder = Join-Path $androidProject "app/src/main/jniLibs/$Abi"
    New-Item -ItemType Directory -Force $folder | Out-Null
    Copy-Item $library (Join-Path $folder 'libc++_shared.so') -Force
    Write-Host "Put the NDK's libc++_shared.so in the APK ($folder)."
}

function Build-SignedApk([string] $sdkRoot) {
    Push-Location $mobileApp
    $speechEnvironment = $null
    try {
        if (-not (Test-Path 'node_modules')) {
            Write-Host 'Installing the front end''s packages (npm ci)...'
            & npm ci --no-audit --no-fund | Out-Host
            if ($LASTEXITCODE -ne 0) { throw 'npm ci failed in apps/mobile.' }
        }
        if (-not $env:NDK_HOME -and $env:ANDROID_NDK_HOME) { $env:NDK_HOME = $env:ANDROID_NDK_HOME }
        if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = $sdkRoot }
        $speechEnvironment = Set-AndroidSpeechBuildEnvironment
        Copy-CppSharedLibrary
        Write-Host "Building the APK for $Abi with optimised Rust (tauri android build, release)..."
        # `web-inspector` lets Chrome DevTools reach the web view (docs/android.md).
        $tauriBuild = "npx tauri android build --apk --target $($tauriTargets[$Abi]) --features web-inspector --ci"
        if (Test-CanCreateSymbolicLinks) {
            & cmd /c $tauriBuild | Out-Host
            if ($LASTEXITCODE -ne 0) { throw 'tauri android build failed (see above).' }
        }
        else {
            Build-ApkWithoutSymbolicLinks $tauriBuild
        }
    }
    finally {
        if ($speechEnvironment) { Restore-AndroidSpeechBuildEnvironment $speechEnvironment }
        Pop-Location
    }
    return Get-SignedApk $sdkRoot
}

function Get-SignedApk([string] $sdkRoot) {
    $outputs = Join-Path $androidProject 'app/build/outputs/apk'
    $unsigned = Get-ChildItem -Recurse -Path $outputs -Filter '*-release-unsigned.apk' -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $unsigned) { throw "No release APK in ${outputs}: build it first (run without -SkipBuild)." }
    # Every ABI's build writes the same file: make sure the last one was for this ABI.
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [System.IO.Compression.ZipFile]::OpenRead($unsigned.FullName)
    try {
        $abis = @($archive.Entries | Where-Object { $_.FullName -like 'lib/*/*.so' } |
            ForEach-Object { ($_.FullName -split '/')[1] } | Select-Object -Unique)
    }
    finally {
        $archive.Dispose()
    }
    if ($abis -notcontains $Abi) {
        throw "The last APK built is for $($abis -join ', '), not ${Abi}: build it again (run without -SkipBuild)."
    }
    $buildTools = Get-ChildItem (Join-Path $sdkRoot 'build-tools') -Directory |
        Sort-Object { [version]($_.Name -replace '[^0-9.].*$', '') } -Descending | Select-Object -First 1
    if (-not $buildTools) { throw 'No Android build-tools found in the SDK.' }
    $zipalign = Join-Path $buildTools.FullName 'zipalign.exe'
    $apksigner = Join-Path $buildTools.FullName 'apksigner.bat'
    if (-not (Test-Path $zipalign)) { $zipalign = Join-Path $buildTools.FullName 'zipalign' }
    if (-not (Test-Path $apksigner)) { $apksigner = Join-Path $buildTools.FullName 'apksigner' }

    # The Android debug key, as Android Studio makes it: a trial APK only.
    $keystore = Join-Path $HOME '.android/debug.keystore'
    if (-not (Test-Path $keystore)) {
        Write-Host "Creating the Android debug key in $keystore..."
        $keytool = if ($env:JAVA_HOME) { Join-Path $env:JAVA_HOME 'bin/keytool' } else { 'keytool' }
        New-Item -ItemType Directory -Force (Split-Path $keystore) | Out-Null
        & $keytool -genkeypair -keystore $keystore -storepass android -alias androiddebugkey -keypass android `
            -keyalg RSA -keysize 2048 -validity 10000 -dname 'CN=Android Debug,O=Android,C=US' | Out-Host
        if ($LASTEXITCODE -ne 0) { throw 'keytool could not create the debug key: set JAVA_HOME.' }
    }
    $aligned = Join-Path $unsigned.DirectoryName 'kadr-trial-aligned.apk'
    $signed = Join-Path $unsigned.DirectoryName "kadr-trial-$Abi-debug-signed.apk"
    & $zipalign -f -p 4 $unsigned.FullName $aligned | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'zipalign failed.' }
    & $apksigner sign --ks $keystore --ks-pass pass:android --key-pass pass:android --ks-key-alias androiddebugkey `
        --out $signed $aligned | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'apksigner failed.' }
    Remove-Item $aligned
    return $signed
}

function Install-Apk([string] $adb, [string] $apk) {
    if (-not (Test-Path -PathType Leaf $apk)) { throw "No APK at $apk." }
    Write-Host "Installing $apk..."
    $ErrorActionPreference = 'Continue'
    $output = & $adb install -r $apk 2>&1 | Out-String
    if ($output -match 'INSTALL_FAILED_UPDATE_INCOMPATIBLE|signatures do not match') {
        # Never uninstalled here: Android erases an app's projects with it.
        throw ("A Kadr signed with another key is on this device, and Android only updates an app with the same key. " +
            "Sign the APK with that key. On an emulator, or once its projects no longer matter, remove it by hand: adb uninstall $packageName")
    }
    # A line that says only `Success` (not, say, Gradle's BUILD SUCCESSFUL).
    if ($output -notmatch '(?m)^Success\s*$') { throw "Installing the APK failed: $output" }
}

# Starts the app cold (stopped first) and answers when, on the device's clock,
# it was started (milliseconds since the Unix epoch) and how long Android says
# its activity took to draw its first picture (`am start -W`: the web view's,
# not yet a video frame).
function Start-App([string] $adb) {
    # The app draws (and measures) only while it is shown: wake the screen.
    $ErrorActionPreference = 'Continue'
    & $adb shell input keyevent KEYCODE_WAKEUP | Out-Null
    & $adb shell wm dismiss-keyguard 2>&1 | Out-Null
    & $adb shell am force-stop $packageName | Out-Null
    # The clock is read in the same device shell as `am start`: a separate adb
    # command would add tens of milliseconds. mksh's EPOCHREALTIME is in seconds.
    $output = Invoke-Adb $adb @('shell', "echo KADR_STARTED_AT=`$EPOCHREALTIME; am start -W -n $activity") | Out-String
    $started = [regex]::Match($output, 'KADR_STARTED_AT=(?<seconds>[0-9]+\.[0-9]+)')
    $displayed = [regex]::Match($output, 'TotalTime:\s*(?<milliseconds>[0-9]+)')
    return [pscustomobject]@{
        StartedAtEpochMilliseconds    = if ($started.Success) {
            [double]::Parse($started.Groups['seconds'].Value, [Globalization.CultureInfo]::InvariantCulture) * 1000
        } else { $null }
        ActivityDisplayedMilliseconds = if ($displayed.Success) { [int]$displayed.Groups['milliseconds'].Value } else { $null }
    }
}

# Total PSS in KB of the process `$process` (a package name or a process id).
function Get-TotalPss([string] $adb, [string] $process) {
    $memory = (& $adb shell dumpsys meminfo $process | Out-String)
    # Android 10 and later print 'TOTAL PSS:', Android 9 'TOTAL:'.
    $total = [regex]::Match($memory, 'TOTAL PSS:\s*(?<kilobytes>[0-9]+)')
    if (-not $total.Success) { $total = [regex]::Match($memory, 'TOTAL:\s*(?<kilobytes>[0-9]+)') }
    if ($total.Success) { return [int]$total.Groups['kilobytes'].Value }
    return $null
}

# What the app holds in memory now: its own process and the web view's renderer,
# a sandboxed process of the WebView package that the app binds.
function Get-AppMemory([string] $adb) {
    $services = (& $adb shell dumpsys activity services $packageName | Out-String)
    $renderer = [regex]::Match($services, 'app=ProcessRecord\{[0-9a-f]+ (?<pid>[0-9]+):[^ }]*sandboxed_process')
    return [pscustomobject]@{
        AppPssKilobytes      = Get-TotalPss $adb $packageName
        RendererPssKilobytes = if ($renderer.Success) { Get-TotalPss $adb $renderer.Groups['pid'].Value } else { $null }
    }
}

# Android's temperature kinds (android.os.Temperature.TYPE_*) the summary shows.
$cpuTemperatureType = 0
$skinTemperatureType = 3

# How hot the device is now: Android's thermal status (0 none, 1 light, 2
# moderate, 3 severe, then critical, emergency, shutdown), the temperatures its
# thermal HAL reports (degrees Celsius), and each processor cluster's highest
# frequency against the one the governor now allows (kHz). A phone caps its
# frequencies as it heats, before its status changes. Fields stay empty when
# the device does not tell (the emulator tells little).
function Get-ThermalState([string] $adb) {
    $ErrorActionPreference = 'Continue'
    $status = $null
    $temperatures = @()
    $inCurrentTemperatures = $false
    foreach ($line in @(& $adb shell dumpsys thermalservice 2>$null)) {
        if ($line -match '^\s*Thermal Status:\s*(?<status>[0-9]+)') { $status = [int]$Matches['status'] }
        # Top-level lines start a section; the HAL's current temperatures are
        # one, its thresholds and cached values others.
        if ($line -match '^\S') {
            $inCurrentTemperatures = $line -match '^Current temperatures from HAL'
            continue
        }
        if ($inCurrentTemperatures -and $line -match 'mValue=(?<value>[-+0-9.eE]+), mType=(?<type>[0-9]+), mName=(?<name>[^,}]+)') {
            $temperatures += [pscustomobject]@{
                name    = $Matches['name']
                type    = [int]$Matches['type']
                celsius = [double]::Parse($Matches['value'], [Globalization.CultureInfo]::InvariantCulture)
            }
        }
    }
    # No double quotes in the device command: Windows PowerShell 5 does not
    # escape them when it passes an argument to adb.
    $policies = @(& $adb shell 'for p in /sys/devices/system/cpu/cpufreq/policy*; do echo $p $(cat $p/cpuinfo_max_freq) $(cat $p/scaling_max_freq) $(cat $p/scaling_cur_freq); done 2>/dev/null' |
        ForEach-Object {
            if ($_ -match '(?<policy>policy[0-9]+) (?<highest>[0-9]+) (?<allowed>[0-9]+) (?<current>[0-9]+)') {
                [pscustomobject]@{
                    policy            = $Matches['policy']
                    highestKilohertz  = [long]$Matches['highest']
                    allowedKilohertz  = [long]$Matches['allowed']
                    currentKilohertz  = [long]$Matches['current']
                }
            }
        })
    return [pscustomobject]@{
        status       = $status
        temperatures = $temperatures
        cpuPolicies  = $policies
    }
}

# The hottest temperature of a kind, or $null.
function Get-HottestCelsius($thermalState, [int] $type) {
    $values = @($thermalState.temperatures | Where-Object { $_.type -eq $type } | ForEach-Object { $_.celsius })
    if ($values.Count -eq 0) { return $null }
    return ($values | Measure-Object -Maximum).Maximum
}

# "status before>after; CPU before>after C; skin ...; capped" for the summary.
function Format-Heat($before, $after) {
    $parts = @("status $(Format-Number $before.status 0)>$(Format-Number $after.status 0)")
    foreach ($kind in @(@('CPU', $cpuTemperatureType), @('skin', $skinTemperatureType))) {
        $hotBefore = Get-HottestCelsius $before $kind[1]
        $hotAfter = Get-HottestCelsius $after $kind[1]
        if ($null -ne $hotBefore -or $null -ne $hotAfter) {
            $parts += "$($kind[0]) $(Format-Number $hotBefore 0)>$(Format-Number $hotAfter 0) C"
        }
    }
    $capped = @($after.cpuPolicies | Where-Object { $_.allowedKilohertz -lt $_.highestKilohertz })
    if ($capped.Count -gt 0) { $parts += "capped: $(($capped | ForEach-Object { $_.policy }) -join ',')" }
    return $parts -join '; '
}

# Size in bytes of the APK installed on the device.
function Get-InstalledApkBytes([string] $adb) {
    $apkPath = ((& $adb shell pm path $packageName | Out-String) -split "`n" | Where-Object { $_ -match '^package:.*base\.apk' } |
        Select-Object -First 1) -replace '^package:', ''
    if (-not $apkPath) { return $null }
    $size = (& $adb shell stat -c %s $apkPath.Trim() | Out-String).Trim()
    if ($size -match '^[0-9]+$') { return [long]$size }
    return $null
}

function Wait-ForDeviceFile([string] $adb, [string] $path, [int] $seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        $answer = (& $adb shell "ls '$path' 2>/dev/null && echo KADR_FOUND" | Out-String)
        if ($answer -match 'KADR_FOUND') { return $true }
        Start-Sleep -Seconds 2
    }
    return $false
}

# Waits for the measurement `$reportName` to end: answers 'report' when its
# report is saved, 'failed' when the app saved why it failed instead
# (`<name>.failed`), or $null after `$seconds`.
function Wait-ForMeasurement([string] $adb, [string] $reportName, [int] $seconds) {
    $folder = "$deviceFolder/measurements"
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        $answer = (& $adb shell "if [ -e '$folder/$reportName.json' ]; then echo KADR_REPORT; elif [ -e '$folder/$reportName.failed' ]; then echo KADR_FAILED; fi" | Out-String)
        if ($answer -match 'KADR_REPORT') { return 'report' }
        if ($answer -match 'KADR_FAILED') { return 'failed' }
        Start-Sleep -Seconds 2
    }
    return $null
}

# A report name the app accepts (trial_folder.rs: at most 100 letters, digits,
# '-', '_' or '.'): the video's name is shortened to fit.
function Get-ReportName([string] $videoName, [string] $variant) {
    $prefix = "trial-$(Get-Date -Format 'yyyy-MM-ddTHH-mm-ss')-"
    $suffix = "-$variant"
    $baseName = [System.IO.Path]::GetFileNameWithoutExtension($videoName)
    $longestBaseName = $longestReportName - $prefix.Length - $suffix.Length
    if ($baseName.Length -gt $longestBaseName) { $baseName = $baseName.Substring(0, $longestBaseName) }
    return "$prefix$baseName$suffix"
}

function Copy-VideosToDevice([string] $adb, [string[]] $videos) {
    $names = @()
    foreach ($path in $videos) {
        if (-not (Test-Path $path)) { throw "No video at $path." }
        $item = Get-Item $path
        # Names travel through `adb shell`: keep them simple.
        $name = $item.Name -replace '[^A-Za-z0-9._-]', '-'
        $remote = "$deviceFolder/$name"
        $remoteSize = (& $adb shell "stat -c %s '$remote' 2>/dev/null" | Out-String).Trim()
        if ($remoteSize -ne "$($item.Length)") {
            Write-Host "Copying $($item.Name) ($([math]::Round($item.Length / 1MB, 1)) MB) to the device..."
            Invoke-Adb $adb @('push', $item.FullName, $remote) | Out-Null
        }
        $names += $name
    }
    return $names
}

function Format-Distribution($distribution) {
    if (-not $distribution) { return '-' }
    return "$($distribution.p50) / $($distribution.p95) / $($distribution.max)"
}

function Format-Verdict($passed) {
    if ($null -eq $passed) { return 'unknown' }
    if ($passed) { return 'passed' }
    return 'FAILED'
}

# What the preview read: the proxy's size, 'off' (the video itself, as
# asked), or why there was no proxy ('none' in reports older than format 4).
function Format-Proxy($report) {
    if ($report.request.proxies -eq 'off') { return 'off' }
    $proxy = $report.proxy
    if (-not $proxy) { return 'none' }
    switch ($proxy.state) {
        'ready' { return "$($proxy.widthInPixels)x$($proxy.heightInPixels)" }
        'notNeeded' { return 'not needed' }
        default { return 'none' }
    }
}

function Show-Report($report, $deviceFacts) {
    $video = $report.video
    Write-Host ''
    Write-Host ("$($video.name): $($video.widthInPixels)x$($video.heightInPixels) at $($video.framesPerSecond) fps, renderer " +
        "$($video.renderer), decoding with $($video.mediaBackend); $($report.request.framesAhead) frames asked ahead; " +
        "proxy: $(Format-Proxy $report)")
    Write-Host "Preview area: $([math]::Round($report.previewArea.cssWidth))x$([math]::Round($report.previewArea.cssHeight)) CSS px at $($report.previewArea.devicePixelRatio) device px per CSS px"
    Write-Host ("Cold start to the first frame: $($deviceFacts.coldStartToFirstFrameMilliseconds) ms (activity displayed: " +
        "$($deviceFacts.activityDisplayedMilliseconds) ms); memory after the measurement: app $($deviceFacts.appPssKilobytes) KB, " +
        "web view renderer $($deviceFacts.rendererPssKilobytes) KB (total PSS)")
    $rows = foreach ($run in $report.runs) {
        $summary = $run.summary
        $size = "$($run.requestedSize.width)x$($run.requestedSize.height)"
        if ($run.kind -eq 'playback') {
            [pscustomobject]@{
                Run                      = "play $size"
                'fps (got/target)'       = "$($summary.achievedFramesPerSecond)/$($summary.targetFramesPerSecond)"
                Dropped                  = "$($summary.droppedFrames)/$($summary.plannedFrames)"
                'Engine ms p50/p95/max'  = Format-Distribution $summary.engineRenderingMilliseconds
                'Round trip ms'          = Format-Distribution $summary.roundTripMilliseconds
                'Transfer ms'            = Format-Distribution $summary.transferMilliseconds
                'Upload+draw ms'         = Format-Distribution $summary.uploadAndDrawMilliseconds
                'Tauri cost ms'          = Format-Distribution $summary.tauriCostMilliseconds
                'Interval ms'            = Format-Distribution $summary.intervalMilliseconds
            }
        }
        else {
            [pscustomobject]@{
                Run                      = "scrub $size"
                'fps (got/target)'       = ''
                Dropped                  = "$($summary.failedJumps) failed"
                'Engine ms p50/p95/max'  = Format-Distribution $summary.engineRenderingMilliseconds
                'Round trip ms'          = Format-Distribution $summary.roundTripMilliseconds
                'Transfer ms'            = Format-Distribution $summary.transferMilliseconds
                'Upload+draw ms'         = Format-Distribution $summary.uploadAndDrawMilliseconds
                'Tauri cost ms'          = Format-Distribution $summary.tauriCostMilliseconds
                'Interval ms'            = "latency $(Format-Distribution $summary.latencyMilliseconds)"
            }
        }
    }
    $rows | Format-Table -AutoSize | Out-String -Width 260 | Write-Host
    foreach ($verdict in $report.verdicts) {
        Write-Host ("Verdict at $($verdict.sizeName) ($($verdict.size.width)x$($verdict.size.height)): $(Format-Verdict $verdict.passed); " +
            "playback and scrubbing alone: $(Format-Verdict $verdict.playbackAndScrubbingPassed)")
        foreach ($criterion in $verdict.criteria) {
            $sign = if ($criterion.comparison -eq 'atLeast') { '>=' } else { '<=' }
            Write-Host "  $(Format-Verdict $criterion.passed): $($criterion.criterion) = $($criterion.measured) (needs $sign $($criterion.limit))"
        }
    }
}

# A number as text, the same whatever the computer's language ('-' when unknown).
function Format-Number($value, [int] $decimals = 1) {
    if ($null -eq $value) { return '-' }
    return ([math]::Round([double]$value, $decimals)).ToString([Globalization.CultureInfo]::InvariantCulture)
}

# One line per report and preview size: the criteria's numbers and verdict.
function Get-SummaryRows($report, $deviceFacts, [int] $run) {
    $index = 0
    foreach ($verdict in $report.verdicts) {
        $playback = @($report.runs | Where-Object { $_.kind -eq 'playback' })[$index]
        $scrubbing = @($report.runs | Where-Object { $_.kind -eq 'scrubbing' })[$index]
        $index += 1
        $values = @{}
        $limits = @{}
        foreach ($criterion in $verdict.criteria) {
            $values[$criterion.criterion] = $criterion.measured
            $limits[$criterion.criterion] = $criterion.limit
        }
        $onTime = $values['playback: share of frames shown in their slot']
        # The margin of the scrubbing verdict: a jump's latency moves in screen
        # refreshes (16.7 ms at 60 Hz), so one jump can tip a p95 near the limit.
        $scrubbingCriterion = 'scrubbing: p95 request to displayed (ms)'
        $slowJumps = @($scrubbing.jumps | Where-Object {
                $null -ne $_.latencyMilliseconds -and $_.latencyMilliseconds -gt $limits[$scrubbingCriterion] }).Count
        $memory = if ($null -ne $deviceFacts.appPssKilobytes -and $null -ne $deviceFacts.rendererPssKilobytes) {
            ($deviceFacts.appPssKilobytes + $deviceFacts.rendererPssKilobytes) / 1024
        } else { $null }
        [pscustomobject]@{
            Video                   = $report.video.name
            Size                    = "$($verdict.size.width)x$($verdict.size.height)"
            Ahead                   = $report.request.framesAhead
            Proxy                   = Format-Proxy $report
            Run                     = $run
            'fps'                   = Format-Number $playback.summary.achievedFramesPerSecond
            'On time %'             = if ($null -eq $onTime) { '-' } else { Format-Number (100 * $onTime) }
            'Interval p95'          = Format-Number $values['playback: p95 interval between frames (ms)']
            'Scrub p95 (slower)'    = "$(Format-Number $values[$scrubbingCriterion] 0) ($slowJumps/$(@($scrubbing.jumps).Count))"
            'Tauri p95 play/scrub'  = "$(Format-Number $values['playback: p95 cost Tauri adds (ms)']) / $(Format-Number $values['scrubbing: p95 cost Tauri adds (ms)'])"
            'Cold start ms'         = Format-Number $deviceFacts.coldStartToFirstFrameMilliseconds 0
            'PSS MiB'               = Format-Number $memory 0
            'Heat'                  = Format-Heat $deviceFacts.thermalBefore $deviceFacts.thermalAfter
            'Smooth / all criteria' = "$(Format-Verdict $verdict.playbackAndScrubbingPassed) / $(Format-Verdict $verdict.passed)"
        }
    }
}

Push-Location $repositoryRoot
$previousSerial = $env:ANDROID_SERIAL
try {
    $sdkRoot = Find-SdkRoot
    if ($BuildOnly) {
        $apk = Build-SignedApk $sdkRoot
        Write-Host "APK for ${Abi}: $apk"
        return
    }
    $adb = Find-Adb $sdkRoot
    $device = Select-Device $adb
    $deviceDescription = Get-DeviceDescription $adb
    Write-Host "Device: $device ($deviceDescription)"
    if (-not $Label) { $Label = $deviceDescription }
    New-Item -ItemType Directory -Force $ReportFolder | Out-Null
    if ($Video.Count -eq 0) { $Video = New-TestVideos (Join-Path $ReportFolder 'videos') }

    if (-not $SkipInstall) {
        $apk = if ($SkipBuild) { Get-SignedApk $sdkRoot } else { Build-SignedApk $sdkRoot }
        Install-Apk $adb $apk
    }
    # The first start creates the trial folder, with the app as its owner.
    Start-App $adb | Out-Null
    if (-not (Wait-ForDeviceFile $adb $deviceFolder 60)) {
        throw "The app did not create $deviceFolder within a minute: is it installed and its screen shown?"
    }
    $names = Copy-VideosToDevice $adb $Video

    $apkBytes = Get-InstalledApkBytes $adb
    $temporaryFolder = Join-Path ([System.IO.Path]::GetTempPath()) "kadr-trial-request-$PID"
    New-Item -ItemType Directory -Force $temporaryFolder | Out-Null
    $reports = @()
    $summaryRows = @()
    $failures = @()
    # Every video at every depth, with and without its proxy, in each run.
    $measurements = @(foreach ($ahead in $framesAheadValues) {
            foreach ($name in $names) {
                foreach ($proxyUse in $proxyUses) {
                    [pscustomobject]@{ Video = $name; FramesAhead = $ahead; Proxies = $proxyUse }
                }
            }
        })
    $isFirstMeasurement = $true
    for ($run = 1; $run -le $Runs; $run++) {
        # Every other run the other way round: a phone heating up over the runs
        # does not always slow down the same videos and depths.
        $order = if ($run % 2 -eq 0) { @($measurements)[($measurements.Count - 1)..0] } else { $measurements }
        foreach ($measurement in $order) {
            $name = $measurement.Video
            $ahead = $measurement.FramesAhead
            $proxyUse = $measurement.Proxies
            $read = if ($proxyUse -eq 'use') { 'proxy' } else { 'original' }
            if (-not $isFirstMeasurement -and $CoolDownSeconds -gt 0) {
                Write-Host "Letting the device cool down for $CoolDownSeconds s..."
                Start-Sleep -Seconds $CoolDownSeconds
            }
            $isFirstMeasurement = $false
            $reportName = Get-ReportName $name "ahead$ahead-$read-run$run"
            $request = [ordered]@{
                video          = $name
                playbackFrames = $PlaybackFrames
                scrubJumps     = $ScrubJumps
                framesAhead    = $ahead
                transport      = $Transport
                proxies        = $proxyUse
                label          = $Label
                reportName     = $reportName
            }
            $requestFile = Join-Path $temporaryFolder 'measure-request.json'
            # UTF-8 without a byte order mark: Windows PowerShell 5's `Set-Content` would add one.
            [System.IO.File]::WriteAllText($requestFile, ($request | ConvertTo-Json), (New-Object System.Text.UTF8Encoding $false))
            # Stop the app first: one still starting (the first start above) would
            # take the request, then be stopped by Start-App, and the measurement
            # would never run.
            Invoke-Adb $adb @('shell', 'am', 'force-stop', $packageName) | Out-Null
            Invoke-Adb $adb @('push', $requestFile, "$deviceFolder/measure-request.json") | Out-Null
            Write-Host ("Run $run of ${Runs}: measuring $name ($PlaybackFrames frames of playback with $ahead asked ahead and " +
                "$ScrubJumps jumps at two sizes, frames through $Transport, read from the $read)...")
            $thermalBefore = Get-ThermalState $adb
            $start = Start-App $adb
            $remoteReport = "$deviceFolder/measurements/$reportName.json"
            $ending = Wait-ForMeasurement $adb $reportName $TimeoutSeconds
            $thermalAfter = Get-ThermalState $adb
            if ($ending -eq 'failed') {
                $reason = (& $adb shell "cat '$deviceFolder/measurements/$reportName.failed'" | Out-String).Trim()
                Write-Warning "Run $run, $name, $ahead ahead, from the ${read}: the measurement failed: $reason"
                $failures += "$name, $ahead ahead, from the $read, run ${run}: $reason"
                continue
            }
            if (-not $ending) {
                throw "No report after $TimeoutSeconds s ($remoteReport): was the screen unlocked? The app logs what it does: 'adb logcat -s Kadr'."
            }
            $memory = Get-AppMemory $adb
            $localReport = Join-Path $ReportFolder "$reportName.json"
            Invoke-Adb $adb @('pull', $remoteReport, $localReport) | Out-Null
            $report = Get-Content -Raw -Encoding UTF8 $localReport | ConvertFrom-Json
            $firstFrameAt = $report.startup.firstFrameDrawnAtEpochMilliseconds
            $deviceFacts = [ordered]@{
                device                            = $deviceDescription
                run                               = $run
                transport                         = $Transport
                framesAhead                       = $ahead
                proxies                           = $proxyUse
                startedAtEpochMilliseconds        = $start.StartedAtEpochMilliseconds
                activityDisplayedMilliseconds     = $start.ActivityDisplayedMilliseconds
                coldStartToFirstFrameMilliseconds = if ($null -ne $firstFrameAt -and $null -ne $start.StartedAtEpochMilliseconds) {
                    [math]::Round($firstFrameAt - $start.StartedAtEpochMilliseconds)
                } else { $null }
                appPssKilobytes                   = $memory.AppPssKilobytes
                rendererPssKilobytes              = $memory.RendererPssKilobytes
                installedApkBytes                 = $apkBytes
                coolDownSeconds                   = $CoolDownSeconds
                thermalBefore                     = $thermalBefore
                thermalAfter                      = $thermalAfter
            }
            [System.IO.File]::WriteAllText((Join-Path $ReportFolder "$reportName.device.json"), ($deviceFacts | ConvertTo-Json -Depth 6),
                (New-Object System.Text.UTF8Encoding $false))
            Show-Report $report ([pscustomobject]$deviceFacts)
            Write-Host "Report: $localReport"
            $reports += $localReport
            $summaryRows += @(Get-SummaryRows $report ([pscustomobject]$deviceFacts) $run)
        }
    }
    Remove-Item -Recurse -Force $temporaryFolder
    Write-Host ''
    # The APK in MB (10^6 bytes, as docs/android.md gives it), memory in MiB (dumpsys counts KiB).
    $apkSize = if ($null -eq $apkBytes) { '-' } else { Format-Number ($apkBytes / 1e6) }
    Write-Host "Summary: $deviceDescription, frames through $Transport, APK $apkSize MB installed, PSS = app + web view renderer."
    Write-Host ('Pass criteria: on time >= 95 %, interval p95 <= 1.2 slots (40 ms at 30 fps), scrub p95 <= 150 ms (in brackets: ' +
        'jumps slower than that), Tauri cost p95 <= 10 ms; the preview area''s own size decides. "Smooth": the first three ' +
        'alone. The Tauri cost is each frame''s delay, not throughput: see docs/android.md, "Pass criteria".')
    # Every column: without -Property, Format-Table shows the first ten only.
    $summaryRows | Sort-Object Video, Size, Ahead, Proxy, Run | Format-Table -Property * -AutoSize | Out-String -Width 300 | Write-Host
    Write-Host "Done: $($reports.Count) report(s) in $ReportFolder."
    if ($failures.Count -gt 0) {
        throw "$($failures.Count) measurement(s) failed:`n$($failures -join "`n")"
    }
}
finally {
    $env:ANDROID_SERIAL = $previousSerial
    Pop-Location
}
