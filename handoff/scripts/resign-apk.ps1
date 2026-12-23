<#
.SYNOPSIS
    Signs an APK of Kadr again with this computer's Android debug key.

.DESCRIPTION
    Android installs an APK over the app it already has only when both carry the same
    signature, and each computer makes its own debug key. This script gives an APK
    built on another computer the signature of this one, without building anything.

    It never installs and never uninstalls anything. It makes no key either: without
    ~/.android/debug.keystore it stops, because a new key would not be the phone's.

.PARAMETER Apk
    The APK to sign again. It is not changed.

.PARAMETER Output
    Where to write the signed copy: beside the APK, with "-resigned" in its name, by
    default. A file already there is replaced.

.PARAMETER PhoneApk
    The APK pulled from the phone. The script then says whether the signed copy carries
    the same signature, and stops with an error when it does not.

.EXAMPLE
    ./resign-apk.ps1 -Apk ./kadr-2026-12-23-telephone.apk -PhoneApk ./phone-kadr.apk
#>
param(
    [Parameter(Mandatory)] [string] $Apk,
    [string] $Output,
    [string] $PhoneApk
)
$ErrorActionPreference = 'Stop'

$Apk = (Resolve-Path -LiteralPath $Apk).Path
if (-not $Output) { $Output = $Apk -replace '\.apk$', '-resigned.apk' }
$Output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
if ($Output -eq $Apk) { throw 'The signed copy needs another name than the APK.' }

$keystore = Join-Path $HOME '.android/debug.keystore'
if (-not (Test-Path -LiteralPath $keystore)) {
    throw "No Android debug key in $keystore. This must be the computer that signed the Kadr the phone has now."
}
$sdkRoot = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { Join-Path $env:LOCALAPPDATA 'Android/Sdk' }
$buildTools = Get-ChildItem (Join-Path $sdkRoot 'build-tools') -Directory |
    Sort-Object { [version]($_.Name -replace '[^0-9.].*$', '') } -Descending | Select-Object -First 1
if (-not $buildTools) { throw "No Android build-tools in $sdkRoot." }
$apksigner = Join-Path $buildTools.FullName 'apksigner.bat'
$androidStudioJava = 'C:\Program Files\Android\Android Studio\jbr'
if (-not $env:JAVA_HOME -and (Test-Path -LiteralPath $androidStudioJava)) { $env:JAVA_HOME = $androidStudioJava }

# The SHA-256 digest of the certificate an APK is signed with.
function Get-SignatureOf([string] $file) {
    $said = & $apksigner verify --print-certs $file | Out-String
    $digest = [regex]::Match($said, 'certificate SHA-256 digest:\s*(?<digest>[0-9a-f]{64})').Groups['digest'].Value
    if ($LASTEXITCODE -ne 0 -or -not $digest) { throw "No valid signature in ${file}: $said" }
    return $digest
}

& $apksigner sign --ks $keystore --ks-pass pass:android --key-pass pass:android --ks-key-alias androiddebugkey `
    --v4-signing-enabled false --out $Output $Apk | Out-Host
if ($LASTEXITCODE -ne 0) { throw 'apksigner could not sign the APK.' }
$signature = Get-SignatureOf $Output
Write-Host "Signed: $Output"
Write-Host "Its signature:     $signature"

if ($PhoneApk) {
    $phoneSignature = Get-SignatureOf (Resolve-Path -LiteralPath $PhoneApk).Path
    Write-Host "The phone's Kadr:  $phoneSignature"
    if ($phoneSignature -ne $signature) {
        throw 'Not the same signature: Android would refuse this APK. Never uninstall Kadr to get past it, its projects would be lost.'
    }
    Write-Host 'The same signature: this APK installs over the phone''s Kadr and keeps its projects.'
}
