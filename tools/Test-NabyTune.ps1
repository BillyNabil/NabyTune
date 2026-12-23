#Requires -Version 5.1
# Run from a complete Windows checkout. Does not publish or install for the user.
[CmdletBinding()]
param([switch]$Package,[switch]$Launch,[switch]$InstallerOnly)
if ($InstallerOnly) { $Package = $true }
$ErrorActionPreference = 'Stop'
if ($Launch) { $Package = $true }
$root = Split-Path -Parent $PSScriptRoot
if (-not (Test-Path -LiteralPath (Join-Path $root 'Cargo.lock'))) {
    throw 'A complete checkout with Cargo.lock is required.'
}
function Invoke-NabyCargo([string[]]$CargoArguments) {
    & cargo @CargoArguments
    if ($LASTEXITCODE -ne 0) {throw "cargo $CargoArguments failed ($LASTEXITCODE)"}
}
function Test-NabyLaunch([string]$Directory) {
    # A desktop with DirectX support is required for this optional check.
    $file = Join-Path $Directory 'NabyTune.exe'
    $app = Start-Process -FilePath $file -WorkingDirectory $Directory -WindowStyle Hidden -PassThru
    try {
        $until = [DateTime]::UtcNow.AddSeconds(45)
        do {
            if ($app.WaitForExit(300)) {throw "Exited before startup ($($app.ExitCode))"}
            $app.Refresh()
            if ($app.MainWindowHandle -ne [IntPtr]::Zero -and $app.Responding) {break}
        } while ([DateTime]::UtcNow -lt $until)
        if ($app.MainWindowHandle -eq [IntPtr]::Zero -or !$app.Responding) {throw 'No responsive main window'}
        if ($app.WaitForExit(2000)) {throw 'Application exited unexpectedly'}
        if (!$app.CloseMainWindow() -or !$app.WaitForExit(15000)) {throw 'Window did not close normally'}
        if ($app.ExitCode -ne 0) {throw "Unexpected exit code $($app.ExitCode)"}
    } finally {
        if (!$app.HasExited) { Stop-Process -InputObject $app -ErrorAction SilentlyContinue }
        $app.Dispose()
    }
}
$qaRoot = Join-Path ([IO.Path]::GetTempPath()) ("NabyTune-ci-" + [guid]::NewGuid().ToString('N'))
$old = @{}
Push-Location -LiteralPath $root
try {
    foreach ($key in @('APPDATA','LOCALAPPDATA','TMP','TEMP','NABYTUNE_PROTO_MUTE','NABY_PAYLOAD_DIR','NABY_VERSION')) {
        $old[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
    }
    foreach ($key in @('APPDATA','LOCALAPPDATA','TEMP','TMP')) {
        $qa = Join-Path $qaRoot $key
        [void][IO.Directory]::CreateDirectory($qa)
        [Environment]::SetEnvironmentVariable($key,$qa,'Process')
    }
    $env:NABYTUNE_PROTO_MUTE = '1'
    # Preview builds run the full application tests in the parallel Windows checks workflow.
    if (!$InstallerOnly) {
        Invoke-NabyCargo @('check','--locked','--all-targets')
        Invoke-NabyCargo @('test','--locked','--lib','--bins','--tests','--','--test-threads=1')
    }
    if ($Package) {
        & (Join-Path $root 'package.ps1')
        if ($LASTEXITCODE -ne 0) {throw 'Packaging failed'}
        $packageDir = Join-Path $root 'target\package'
        $env:NABY_PAYLOAD_DIR = Join-Path $packageDir 'payload'
        Invoke-NabyCargo @('test','--locked','--manifest-path','installer/Cargo.toml','--','--test-threads=1')
        $setup = Join-Path $packageDir 'NabyTune-Setup.exe'
        $digest = [IO.File]::ReadAllText("$setup.sha256").Trim()
        if ((Get-FileHash -LiteralPath $setup -Algorithm SHA256).Hash -ne $digest) {
            throw 'Installer checksum mismatch'
        }
        $dir = Join-Path $qaRoot 'install'
        $proc = Start-Process -FilePath $setup -ArgumentList @('--silent','--no-register','--no-shortcuts','--prefix',('"' + $dir + '"')) -WindowStyle Hidden -PassThru
        if (!$proc.WaitForExit(120000)) {throw 'Test install timed out'}
        if ($proc.ExitCode -ne 0) {throw "Test install failed ($($proc.ExitCode))"}
        foreach ($name in @('NabyTune.exe','naby-login.exe','nabytune.ico')) {
            $expected = Get-FileHash -LiteralPath (Join-Path $env:NABY_PAYLOAD_DIR $name) -Algorithm SHA256
            $actual = Get-FileHash -LiteralPath (Join-Path $dir $name) -Algorithm SHA256
            if ($expected.Hash -ne $actual.Hash) {throw "Installed payload mismatch for $name"}
        }
        if (!(Test-Path -LiteralPath (Join-Path $dir 'uninstall.exe') -PathType Leaf)) {
            throw 'Expected uninstaller is missing'
        }
        if ($Launch) {
            Test-NabyLaunch $dir
            Test-NabyLaunch $dir
            Write-Output 'Startup and restart passed in the test profile'
        }
        Write-Output "Verified $setup"
    }
} finally {
    foreach ($key in $old.Keys) {
        [Environment]::SetEnvironmentVariable($key,$old[$key],'Process')
    }
    Pop-Location
}
