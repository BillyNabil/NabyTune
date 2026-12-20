<#
.SYNOPSIS
  Builds NabyTune and packages an installer and a portable ZIP locally.

.DESCRIPTION
  1. cargo build --release for both bins: the app (nabytune-gpui-proto.exe) and naby-login.exe.
  2. Stages the payload in target\package\payload: NabyTune.exe, naby-login.exe, nabytune.ico.
  3. Builds the installer crate (installer\, its own Cargo.lock and target dir) with
     NABY_PAYLOAD_DIR pointing at that payload, and copies the result to
     target\package\NabyTune-Setup.exe.
  4. Writes target\package\NabyTune-Setup.exe.sha256 (the lowercase hex SHA-256, nothing else)
     beside it. Publish both on a GitHub release tagged v<version>: that is what the app's
     updater (src\updater.rs) looks for.

  The installer needs no external tools beyond the Rust toolchain; the Windows SDK's rc.exe, if
  present, gives it an icon, a comctl32 v6 manifest (task dialogs) and version info.

.PARAMETER SkipAppBuild
  Use existing binaries from the selected build profile.

.PARAMETER DebugBuild
  Use target\debug and write to target\package-debug for local verification.

.PARAMETER SigningThumbprint
  Optionally sign the staged binaries and installer with a trusted code signing certificate in CurrentUser\My.

.PARAMETER Version
  The version to show and register (default: Cargo.toml's).
#>
[CmdletBinding()]
param(
    [switch]$SkipAppBuild,
    [switch]$DebugBuild,
    [string]$SigningThumbprint,
    [string]$Version
)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$configuration = if ($DebugBuild) { 'debug' } else { 'release' }
$packageName = if ($DebugBuild) { 'package-debug' } else { 'package' }
$flags = @('build', '--locked')
if (-not $DebugBuild) { $flags += '--release' }
$binaries = Join-Path $root "target\$configuration"
$package = Join-Path $root "target\$packageName"
$payload = Join-Path $package 'payload'
$installer = Join-Path $root 'installer'

function Invoke-Cargo {
    param([string[]]$CargoArgs)
    Write-Host "> cargo $($CargoArgs -join ' ')" -ForegroundColor Cyan
    # Cargo reports progress on stderr; Windows PowerShell turns that into errors under 'Stop'
    # once output is redirected, so only its exit code decides.
    $ErrorActionPreference = 'Continue'
    & cargo @CargoArgs 2>&1 | ForEach-Object { "$_" }
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE -ne 0) { throw "cargo $($CargoArgs -join ' ') failed (exit $LASTEXITCODE)" }
}

function Set-NabyTuneSignature {
    param([string]$FilePath)
    if (-not $SigningThumbprint) { return }
    if ($SigningThumbprint -notmatch '^[0-9A-Fa-f]{40}$') { throw 'Invalid certificate thumbprint' }
    $certificate = Get-Item -LiteralPath "Cert:\CurrentUser\My\$SigningThumbprint"
    $signature = Set-AuthenticodeSignature -LiteralPath $FilePath -Certificate $certificate -HashAlgorithm SHA256
    if ($signature.Status -ne 'Valid') { throw "Signing $FilePath failed. $($signature.StatusMessage)" }
}

# 1. The app and its sign-in helper.
if (-not $SkipAppBuild) {
    Invoke-Cargo ($flags + @('--bins', '--manifest-path', (Join-Path $root 'Cargo.toml')))
}
$app = Join-Path $binaries 'nabytune-gpui-proto.exe'
$login = Join-Path $binaries 'naby-login.exe'
foreach ($f in $app, $login) {
    if (-not (Test-Path $f)) { throw "missing $f (build NabyTune first or drop -SkipAppBuild)" }
}

# 1b. The app must not carry this machine's project folder: anything it reads from there at run
#     time works here and nowhere else (0.1.0 read its seed songs from it, and wouldn't start).
foreach ($f in $app, $login) {
    if (-not $DebugBuild -and (Select-String -LiteralPath $f -Pattern $root -SimpleMatch -Quiet)) {
        throw "$f contains the build folder ($root): something reads a build-time path at run time"
    }
}

# 2. Only embed the intended three files. Leave unexpected files intact.
$files = [ordered]@{
    'NabyTune.exe' = $app
    'naby-login.exe' = $login
    'nabytune.ico' = (Join-Path $root 'assets\nabytune.ico')
}
New-Item -ItemType Directory -Force -Path $payload | Out-Null
foreach ($entry in Get-ChildItem -LiteralPath $payload -Force) {
    if ($entry.Name -notin $files.Keys -or $entry.PSIsContainer -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Unexpected payload entry $($entry.FullName)"
    }
}
foreach ($name in $files.Keys) {
    $dest = Join-Path $payload $name
    Copy-Item -LiteralPath $files[$name] -Destination $dest -Force
    if ($name -like '*.exe') { Set-NabyTuneSignature $dest }
}

# 3. The installer.
$env:NABY_PAYLOAD_DIR = $payload
if ($Version) { $env:NABY_VERSION = $Version } else { Remove-Item Env:NABY_VERSION -ErrorAction SilentlyContinue }
$targetDir = Join-Path $installer 'target'
Invoke-Cargo ($flags + @('--manifest-path', (Join-Path $installer 'Cargo.toml'), '--target-dir', $targetDir))

$setup = Join-Path $package 'NabyTune-Setup.exe'
Copy-Item -LiteralPath (Join-Path $targetDir "$configuration\NabyTune-Setup.exe") -Destination $setup -Force
Set-NabyTuneSignature $setup
$mb = '{0:N1}' -f ((Get-Item $setup).Length / 1MB)
Write-Host "Built $setup ($mb MB)" -ForegroundColor Green

# 4. Its checksum, for the app's updater (which also accepts GitHub's own asset digest).
$hash = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLowerInvariant()
$sumFile = "$setup.sha256"
[System.IO.File]::WriteAllText($sumFile, $hash)
Write-Host "SHA-256 $hash -> $sumFile" -ForegroundColor Green

# 5. Portable ZIP, built from the same payload as the installer.
$portable = Join-Path $package 'NabyTune-portable.zip'
Compress-Archive -Path (Join-Path $payload '*') -DestinationPath $portable -Force
$zipMb = '{0:N1}' -f ((Get-Item -LiteralPath $portable).Length / 1MB)
Write-Host "Built $portable ($zipMb MB)" -ForegroundColor Green
