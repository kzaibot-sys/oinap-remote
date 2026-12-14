# Helpers of the Windows smoke tests (smoke-station.ps1, smoke-admin.ps1). Windows PowerShell 5.1 and
# PowerShell 7 both run it: the station smoke test starts the same functions as SYSTEM in a scheduled task.
Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'

$script:Failures = New-Object System.Collections.Generic.List[string]
$script:Proved = New-Object System.Collections.Generic.List[string]

function Write-Step([string]$Text) { Write-Host "`n=== $Text" }

# A check that failed is recorded and the test goes on, so one run shows every failure; Complete-Smoke
# fails the script at the end.
function Assert-That([bool]$Condition, [string]$Proves, [string]$Detail = '') {
    if ($Condition) {
        $script:Proved.Add($Proves)
        Write-Host "  ok    $Proves"
    } else {
        $script:Failures.Add("$Proves $Detail")
        Write-Host "  FAIL  $Proves $Detail"
        Write-Host "::error::$Proves $Detail"
    }
}

function Complete-Smoke([string]$OutDir, [string]$Name) {
    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
    $report = [ordered]@{ test = $Name; proved = @($script:Proved); failed = @($script:Failures) }
    $report | ConvertTo-Json -Depth 4 | Set-Content -Encoding UTF8 (Join-Path $OutDir "$Name-result.json")
    Write-Host "`n$($script:Proved.Count) checks passed, $($script:Failures.Count) failed"
    if ($script:Failures.Count -gt 0) {
        $script:Failures | ForEach-Object { Write-Host "  FAIL $_" }
        exit 1
    }
}

# Runs a program with redirected stdin/stdout/stderr (what the Oinap agent does) and a timeout.
# Optional credential: a local user. Returns ExitCode, Out, Err, TimedOut, Seconds.
function Invoke-Program {
    param(
        [Parameter(Mandatory)][string]$Exe,
        [string]$Arguments = '',
        [string]$Stdin = $null,
        [int]$TimeoutSec = 30,
        [System.Management.Automation.PSCredential]$Credential = $null
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.Arguments = $Arguments
    $psi.UseShellExecute = $false
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    $psi.WorkingDirectory = 'C:\Windows'
    if ($Credential) {
        $psi.UserName = $Credential.UserName
        $psi.Password = $Credential.Password
        $psi.Domain = $env:COMPUTERNAME
        $psi.LoadUserProfile = $true
    }
    $p = New-Object System.Diagnostics.Process
    $p.StartInfo = $psi
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    [void]$p.Start()
    $outTask = $p.StandardOutput.ReadToEndAsync()
    $errTask = $p.StandardError.ReadToEndAsync()
    try {
        if ($null -ne $Stdin) {
            $bytes = (New-Object System.Text.UTF8Encoding($false)).GetBytes($Stdin)
            $p.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length)
            $p.StandardInput.BaseStream.Flush()
        }
    } catch { }
    try { $p.StandardInput.Close() } catch { }
    $timedOut = -not $p.WaitForExit($TimeoutSec * 1000)
    if ($timedOut) { try { $p.Kill() } catch { } ; $p.WaitForExit(5000) | Out-Null }
    $out = ''; $err = ''
    if ($outTask.Wait(5000)) { $out = $outTask.Result }
    if ($errTask.Wait(5000)) { $err = $errTask.Result }
    return [pscustomobject]@{
        ExitCode = $(if ($timedOut) { -1 } else { $p.ExitCode })
        Out      = $out.Trim()
        Err      = $err.Trim()
        TimedOut = $timedOut
        Seconds  = [math]::Round($clock.Elapsed.TotalSeconds, 1)
    }
}

# Runs the PowerShell text `Script` as SYSTEM in a one-shot scheduled task (the Oinap agent is a SYSTEM
# service; `--oinap-status` and `--oinap-close-all` run only as SYSTEM). The text sets $result to a value
# that goes back as JSON. The helper library is loaded first.
function Invoke-AsSystem {
    param([Parameter(Mandatory)][string]$Script, [int]$TimeoutSec = 120)
    $dir = 'C:\oinap-smoke\sys'
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $id = [guid]::NewGuid().ToString('N')
    $ps1 = Join-Path $dir "$id.ps1"
    $res = Join-Path $dir "$id.json"
    $lib = Join-Path $PSScriptRoot 'lib-smoke.ps1'
    $body = @"
`$ErrorActionPreference = 'Stop'
. '$lib'
`$result = `$null
try {
$Script
} catch { `$result = @{ error = `$_.Exception.Message } }
(`$result | ConvertTo-Json -Depth 6 -Compress) | Set-Content -Encoding UTF8 '$res.tmp'
Move-Item -Force '$res.tmp' '$res'
"@
    Set-Content -Path $ps1 -Value $body -Encoding UTF8
    $name = "oinap-smoke-$id"
    $action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -ExecutionPolicy Bypass -File `"$ps1`""
    $principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
    Register-ScheduledTask -TaskName $name -Action $action -Principal $principal -Force | Out-Null
    try {
        Start-ScheduledTask -TaskName $name
        $until = (Get-Date).AddSeconds($TimeoutSec)
        while (-not (Test-Path $res) -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 500 }
        if (-not (Test-Path $res)) { throw "SYSTEM task $name gave no result in $TimeoutSec s" }
        return (Get-Content -Raw $res | ConvertFrom-Json)
    } finally {
        Unregister-ScheduledTask -TaskName $name -Confirm:$false -ErrorAction SilentlyContinue
    }
}

function Save-Screenshot([string]$Path) {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $bounds = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $bitmap = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
    $g = [System.Drawing.Graphics]::FromImage($bitmap)
    $g.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
    New-Item -ItemType Directory -Force -Path (Split-Path $Path) | Out-Null
    $bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bitmap.Dispose()
}

# What the exe says about itself (Task 6 carry): the version resource names Oinap Remote and the
# build's version, and its strings name RustDesk only in the attribution.
function Test-ExeIdentity {
    param([string]$Exe, [string]$Version)
    $info = (Get-Item $Exe).VersionInfo
    $m = [regex]::Match($Version, '^(\d+\.\d+\.\d+)-oinap\.(\d+)$')
    $fileVersion = "$($m.Groups[1].Value).$($m.Groups[2].Value)"
    Assert-That ($info.ProductName -eq 'Oinap Remote') 'exe version resource: ProductName is Oinap Remote' "got '$($info.ProductName)'"
    Assert-That ($info.FileDescription -eq 'Oinap Remote') 'exe version resource: FileDescription is Oinap Remote' "got '$($info.FileDescription)'"
    Assert-That ($info.OriginalFilename -eq 'OinapRemote.exe') 'exe version resource: OriginalFilename is OinapRemote.exe' "got '$($info.OriginalFilename)'"
    Assert-That ($info.InternalName -eq 'OinapRemote') 'exe version resource: InternalName is OinapRemote' "got '$($info.InternalName)'"
    # Flutter writes the pubspec version string "1.5.5+0" (build number after the plus).
    $plusVersion = "$($m.Groups[1].Value)+$($m.Groups[2].Value)"
    Assert-That ($info.FileVersion -in @($fileVersion, $plusVersion)) "exe version resource: FileVersion is $fileVersion or $plusVersion" "got '$($info.FileVersion)'"
    $bytes = [System.IO.File]::ReadAllBytes($Exe)
    $text = [System.Text.Encoding]::GetEncoding('iso-8859-1').GetString($bytes)
    $wide = [System.Text.Encoding]::Unicode.GetString($bytes)
    $allowed = '(?i)based on RustDesk|основано на RustDesk|RustDesk by Purslane'
    $bad = @()
    foreach ($blob in @($text, $wide)) {
        foreach ($mm in [regex]::Matches($blob, '[\x20-\x7e\u0400-\u04ff]{0,40}RustDesk[\x20-\x7e\u0400-\u04ff]{0,40}')) {
            if ($mm.Value -notmatch $allowed) { $bad += $mm.Value }
        }
    }
    Assert-That ($bad.Count -eq 0) 'strings of the exe: RustDesk only in the attribution' (($bad | Select-Object -First 5) -join ' | ')
}
