# Runs one cargo command on the computer with Kadr's build environment.
# powershell -File host-cargo.ps1 -Checkout <worktree> -Target <build folder> -Command "test -p kadr-core"
param([string] $Checkout, [string] $Target, [string] $Command, [int] $Jobs = 4)
$env:Path = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')
foreach ($name in 'FFMPEG_DIR','CMAKE') { Set-Item "env:$name" ([Environment]::GetEnvironmentVariable($name,'User')) }
$env:CARGO_BUILD_JOBS = "$Jobs"
$env:CARGO_TARGET_DIR = $Target
Set-Location $Checkout
cmd /c "cargo $Command 2>&1" |
    Where-Object { $_ -notmatch '^\s*(Compiling|Checking|Fresh|Downloading|Downloaded)|^test .* ok$|^\s*$' } | Select-Object -Last 250
exit $LASTEXITCODE
