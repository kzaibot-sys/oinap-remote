<#
.SYNOPSIS
  Builds OinapRemote-<version>.msi (WiX v5, per-user) from the admin Release tree.

.DESCRIPTION
  Needs the .NET SDK and the WiX tool (`dotnet tool install --global wix --version 5.0.2`; the SDK package
  WixToolset.Sdk 5.0.2 comes from NuGet). ProductVersion is <major>.<minor>.<patch>.<n> of the Oinap
  version; MSI compares only three fields, so the package allows same-version upgrades.
#>
param(
    [Parameter(Mandatory)][string]$BuildDir,
    [Parameter(Mandatory)][string]$Version,
    [string]$OutDir = 'dist'
)
Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'
$m = [regex]::Match($Version, '^(\d+\.\d+\.\d+)-oinap\.(\d+)$')
if (-not $m.Success) { throw "bad version $Version" }
$productVersion = "$($m.Groups[1].Value).$($m.Groups[2].Value)"
$BuildDir = (Resolve-Path $BuildDir).Path
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
$project = Join-Path $PSScriptRoot '..\installer\admin\OinapRemote.Admin.wixproj'
$project = (Resolve-Path $project).Path

$stage = Join-Path ([System.IO.Path]::GetTempPath()) "oinap-admin-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $stage | Out-Null
try {
    Copy-Item -Recurse -Force -Path (Join-Path $BuildDir '*') -Destination $stage
    Rename-Item (Join-Path $stage 'rustdesk.exe') 'OinapRemote.exe'
    Get-ChildItem -Recurse -File $stage -Include *.pdb, *.ilk, *.exp | Remove-Item -Force
    foreach ($need in 'OinapRemote.exe', 'librustdesk.dll', 'flutter_windows.dll', 'data\app.so') {
        if (-not (Test-Path (Join-Path $stage $need))) { throw "the build lacks $need" }
    }

    # Files.g.wxs: one component per file, keyed by an HKCU value (per-user packages need a registry key
    # path), one RemoveFolder per directory.
    # Component GUIDs are explicit (registry key paths forbid Guid="*"): a name-based GUID per path, so
    # an upgrade sees the same component for the same file.
    function New-NameGuid([string]$Name) {
        $md5 = [System.Security.Cryptography.MD5]::Create()
        try { $b = $md5.ComputeHash([System.Text.Encoding]::UTF8.GetBytes("oinap-remote-admin:$Name")) } finally { $md5.Dispose() }
        ([guid]::new($b)).ToString().ToUpperInvariant()
    }
    $root = $stage.TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
    $dirs = @{ '' = 'INSTALLFOLDER' }
    $dirXml = New-Object System.Text.StringBuilder
    $n = 0
    function Add-DirTree([string]$Abs, [string]$Rel, [string]$Id, [int]$Depth) {
        foreach ($d in Get-ChildItem -Directory $Abs | Sort-Object Name) {
            $script:n++
            $childId = "d$($script:n)"
            $childRel = if ($Rel) { "$Rel\$($d.Name)" } else { $d.Name }
            $dirs[$childRel] = $childId
            [void]$dirXml.Append("<Directory Id=`"$childId`" Name=`"$([System.Security.SecurityElement]::Escape($d.Name))`">")
            Add-DirTree $d.FullName $childRel $childId ($Depth + 1)
            [void]$dirXml.Append('</Directory>')
        }
    }
    Add-DirTree $stage '' 'INSTALLFOLDER' 0
    $comp = New-Object System.Text.StringBuilder
    $i = 0
    foreach ($f in Get-ChildItem -Recurse -File $stage | Sort-Object FullName) {
        $i++
        $rel = $f.FullName.Substring($root.Length).Replace('/', '\')
        $k = $rel.LastIndexOf('\')
        $relDir = if ($k -ge 0) { $rel.Substring(0, $k) } else { '' }
        $dirId = $dirs[$relDir]
        $src = '$(SourceDir)\' + $rel
        $esc = [System.Security.SecurityElement]::Escape($src)
        [void]$comp.Append("<Component Id=`"c$i`" Directory=`"$dirId`" Guid=`"$(New-NameGuid "file:$rel")`"><File Id=`"f$i`" Source=`"$esc`" /><RegistryValue Root=`"HKCU`" Key=`"Software\Oinap\Remote\Files`" Name=`"c$i`" Type=`"integer`" Value=`"1`" KeyPath=`"yes`" /></Component>")
    }
    $removes = New-Object System.Text.StringBuilder
    $j = 0
    foreach ($kv in $dirs.GetEnumerator()) {
        $j++
        [void]$removes.Append("<Component Id=`"r$j`" Directory=`"$($kv.Value)`" Guid=`"$(New-NameGuid "dir:$($kv.Key)")`"><RemoveFolder Id=`"rf$j`" On=`"uninstall`" /><RegistryValue Root=`"HKCU`" Key=`"Software\Oinap\Remote\Folders`" Name=`"r$j`" Type=`"integer`" Value=`"1`" KeyPath=`"yes`" /></Component>")
    }
    $ids = (1..$i | ForEach-Object { "<ComponentRef Id=`"c$_`" />" }) + (1..$j | ForEach-Object { "<ComponentRef Id=`"r$_`" />" })
    $wxs = @"
<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
  <Fragment><DirectoryRef Id="INSTALLFOLDER">$($dirXml.ToString())</DirectoryRef></Fragment>
  <Fragment>$($comp.ToString())$($removes.ToString())</Fragment>
  <Fragment><ComponentGroup Id="AppFiles">$($ids -join '')</ComponentGroup></Fragment>
</Wix>
"@
    $filesWxs = [System.IO.Path]::GetFullPath((Join-Path ([System.IO.Path]::GetTempPath()) "oinap-admin-files-$([guid]::NewGuid().ToString('N')).wxs"))
    Set-Content -Path $filesWxs -Value $wxs -Encoding UTF8

    $build = Join-Path ([System.IO.Path]::GetTempPath()) "oinap-admin-build-$([guid]::NewGuid().ToString('N'))"
    & dotnet build $project -c Release -o $build "-p:ProductVersion=$productVersion" "-p:SourceDir=$stage" "-p:FilesWxs=$filesWxs"
    if ($LASTEXITCODE -ne 0) { throw "dotnet build failed with $LASTEXITCODE" }
    $msi = Get-ChildItem $build -Recurse -Filter '*.msi' | Select-Object -First 1
    if (-not $msi) { throw 'no .msi was built' }
    Copy-Item $msi.FullName (Join-Path $OutDir "OinapRemote-$Version.msi") -Force
    Write-Host "wrote $(Join-Path $OutDir "OinapRemote-$Version.msi") ($i files, ProductVersion $productVersion)"
} finally {
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
}
