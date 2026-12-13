<#
.SYNOPSIS
  Packs the station build: OinapRemote-station-<version>.zip (the Release tree) and files.json.

.DESCRIPTION
  files.json is `[{path, sha256, size}]`, one entry per file of the zip, paths relative to the zip root with
  `/`. The agent checks the unpacked tree against it. rustdesk.exe of the Flutter runner is named
  OinapRemote.exe, the name the install script and the agent use.
#>
param(
    [Parameter(Mandatory)][string]$BuildDir,
    [Parameter(Mandatory)][string]$Version,
    [string]$OutDir = 'dist'
)
Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+-oinap\.\d+$') { throw "bad version $Version" }
$BuildDir = (Resolve-Path $BuildDir).Path
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path

$stage = Join-Path ([System.IO.Path]::GetTempPath()) "oinap-station-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $stage | Out-Null
try {
    Copy-Item -Recurse -Force -Path (Join-Path $BuildDir '*') -Destination $stage
    $exe = Join-Path $stage 'rustdesk.exe'
    if (-not (Test-Path $exe)) { throw "no rustdesk.exe in $BuildDir" }
    Rename-Item $exe 'OinapRemote.exe'
    Get-ChildItem -Recurse -File $stage -Include *.pdb, *.ilk, *.exp | Remove-Item -Force
    foreach ($need in 'OinapRemote.exe', 'librustdesk.dll', 'flutter_windows.dll', 'data\app.so', 'data\icudtl.dat') {
        if (-not (Test-Path (Join-Path $stage $need))) { throw "the build lacks $need" }
    }

    $root = $stage.TrimEnd('\') + '\'
    $entries = Get-ChildItem -Recurse -File $stage | Sort-Object FullName | ForEach-Object {
        [ordered]@{
            path   = $_.FullName.Substring($root.Length).Replace('\', '/')
            sha256 = (Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLowerInvariant()
            size   = $_.Length
        }
    }
    # ConvertTo-Json turns a one-element array into an object; the list always has many files.
    ConvertTo-Json -InputObject @($entries) -Depth 3 | Set-Content -Encoding UTF8 (Join-Path $OutDir 'files.json')

    $zip = Join-Path $OutDir "OinapRemote-station-$Version.zip"
    if (Test-Path $zip) { Remove-Item $zip }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [System.IO.Compression.ZipFile]::CreateFromDirectory($stage, $zip, [System.IO.Compression.CompressionLevel]::Optimal, $false)
    Write-Host "wrote $zip and files.json ($(@($entries).Count) files)"
} finally {
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
}
