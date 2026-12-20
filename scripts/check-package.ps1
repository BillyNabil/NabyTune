# Compare the package with its staged files without running any executable.
[CmdletBinding()]
param([switch]$DebugBuild)

$ErrorActionPreference = 'Stop'
$folder = if ($DebugBuild) { 'package-debug' } else { 'package' }
$package = Join-Path (Split-Path -Parent $PSScriptRoot) "target\$folder"
$setup = Join-Path $package 'NabyTune-Setup.exe'
$expected = [IO.File]::ReadAllText("$setup.sha256").Trim()
if ($expected -notmatch '^[a-f0-9]{64}$' -or (Get-FileHash -Algorithm SHA256 -LiteralPath $setup).Hash -ne $expected) {
    throw 'The installer checksum does not match'
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead((Join-Path $package 'NabyTune-portable.zip'))
try {
    $files = @('NabyTune.exe', 'naby-login.exe', 'nabytune.ico')
    if ($zip.Entries.Count -ne $files.Count) { throw 'Unexpected number of portable files' }
    foreach ($file in $files) {
        $entry = $zip.GetEntry($file)
        if (-not $entry -or $entry.Length -eq 0) { throw "Missing or empty $file" }
        $stream = $entry.Open()
        try {
            $archived = (Get-FileHash -Algorithm SHA256 -InputStream $stream).Hash
        } finally {
            $stream.Dispose()
        }
        $staged = Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $package "payload\$file")
        if ($staged.Hash -ne $archived) { throw "Portable $file does not match the payload" }
    }
} finally {
    $zip.Dispose()
}
Write-Host "Verified $folder installer checksum and all portable files"
