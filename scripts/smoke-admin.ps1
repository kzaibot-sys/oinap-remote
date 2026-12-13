<#
.SYNOPSIS
  Smoke test of the admin MSI on windows-latest.

.DESCRIPTION
  1. A standard user installs the per-user MSI with `msiexec /i ... /qn` (no elevation): the exe is in the
     user's %LOCALAPPDATA%\Programs\Oinap Remote and HKCU\Software\Classes\oinap-remote exists.
  2. The runner's user installs it too, runs the program in the desktop session: main window screenshot,
     a connect link (the process stays alive 10 s), a connection tab screenshot, the About window by UI
     Automation (best effort).
  3. The exe's version resource and strings, the build's version in the Dart snapshot (the About link).
  4. Uninstall removes the exe and the key.
#>
param(
    [Parameter(Mandatory)][string]$Msi,
    [Parameter(Mandatory)][string]$Version,
    [string]$Upstream = '1.5.5',
    [string]$OutDir = 'smoke'
)
Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib-smoke.ps1')

$Sandbox = 'C:\oinap-smoke'
$Guest = 'smokeuser'
$GuestPassword = 'Smoke-' + [guid]::NewGuid().ToString('N').Substring(0, 12) + '#1aA'
$OutDir = [System.IO.Path]::GetFullPath($OutDir)
New-Item -ItemType Directory -Force -Path $OutDir, $Sandbox | Out-Null
$Link = 'oinap-remote://connect?id=oq37kpgczt&pw=x'
$msiCopy = Join-Path $Sandbox 'OinapRemote.msi'
Copy-Item $Msi $msiCopy -Force

function Install-Msi([string]$Log, $Credential = $null) {
    Invoke-Program -Exe 'msiexec.exe' -Arguments "/i `"$msiCopy`" /qn /l*v `"$Log`"" -Credential $Credential -TimeoutSec 300
}

function Dump-Uia([int]$ProcessId, [string]$Path) {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)
    $found = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)
    $lines = New-Object System.Collections.Generic.List[string]
    foreach ($w in $found) {
        $all = $w.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        $lines.Add("window '$($w.Current.Name)' with $($all.Count) elements")
        foreach ($e in $all) { $lines.Add("  $($e.Current.ControlType.ProgrammaticName) '$($e.Current.Name)'") }
    }
    $lines | Set-Content -Encoding UTF8 $Path
    return $found
}

function Invoke-UiaByName([int]$ProcessId, [string]$Pattern) {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)
    foreach ($w in [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $cond)) {
        foreach ($e in $w.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
            if ($e.Current.Name -match $Pattern) {
                try {
                    $p = $e.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
                    $p.Invoke()
                    return $true
                } catch { }
            }
        }
    }
    return $false
}

$exeUser = Join-Path $env:LOCALAPPDATA 'Programs\Oinap Remote\OinapRemote.exe'
$app = $null
try {
    Write-Step 'install as a standard user (no elevation)'
    $secure = ConvertTo-SecureString $GuestPassword -AsPlainText -Force
    if (Get-LocalUser -Name $Guest -ErrorAction SilentlyContinue) { Remove-LocalUser -Name $Guest }
    New-LocalUser -Name $Guest -Password $secure -PasswordNeverExpires -AccountNeverExpires | Out-Null
    Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $Guest
    $cred = New-Object System.Management.Automation.PSCredential($Guest, $secure)
    & icacls.exe $Sandbox /grant '*S-1-5-32-545:(OI)(CI)RX' | Out-Null
    $guestLog = Join-Path $OutDir 'msi-install-standard-user.log'
    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
    & icacls.exe $OutDir /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
    $r = Install-Msi $guestLog $cred
    Write-Host "  msiexec as $Guest exit $($r.ExitCode) in $($r.Seconds) s"
    $guestExe = "C:\Users\$Guest\AppData\Local\Programs\Oinap Remote\OinapRemote.exe"
    Assert-That ($r.ExitCode -eq 0) 'msiexec /i OinapRemote.msi /qn by a standard user exits 0' "exit=$($r.ExitCode) $($r.Err)"
    Assert-That (Test-Path $guestExe) 'standard user: OinapRemote.exe is in %LOCALAPPDATA%\Programs\Oinap Remote'
    $sid = (Get-LocalUser -Name $Guest).SID.Value
    $hive = "Registry::HKEY_USERS\$sid"
    $loaded = Test-Path $hive
    if (-not $loaded) { & reg.exe load "HKU\oinapguest" "C:\Users\$Guest\NTUSER.DAT" | Out-Null; $hive = 'Registry::HKEY_USERS\oinapguest' }
    $cmdKey = "$hive\Software\Classes\oinap-remote\shell\open\command"
    $keyOk = Test-Path "$hive\Software\Classes\oinap-remote"
    $command = $null
    if (Test-Path $cmdKey) { $command = (Get-Item $cmdKey).GetValue('') }
    $urlProtocol = $null
    if ($keyOk) { $urlProtocol = (Get-Item "$hive\Software\Classes\oinap-remote").GetValue('URL Protocol', $null) }
    if (-not $loaded) { [GC]::Collect(); & reg.exe unload "HKU\oinapguest" | Out-Null }
    Assert-That $keyOk 'standard user: HKCU\Software\Classes\oinap-remote exists'
    Assert-That ($null -ne $urlProtocol) 'standard user: the key has URL Protocol'
    Assert-That ($command -like "*OinapRemote.exe`" `"%1`"") 'standard user: shell\open\command is "<exe>" "%1"' "got $command"
    $r = Invoke-Program -Exe 'msiexec.exe' -Arguments "/x `"$msiCopy`" /qn" -Credential $cred -TimeoutSec 300
    Assert-That (-not (Test-Path $guestExe)) 'standard user: uninstall removes the exe' "exit=$($r.ExitCode)"

    Write-Step 'install for the runner user, run in the desktop session'
    $r = Install-Msi (Join-Path $OutDir 'msi-install-runner.log')
    Assert-That ($r.ExitCode -eq 0) 'msiexec /i OinapRemote.msi /qn exits 0 for the runner user' "exit=$($r.ExitCode) $($r.Err)"
    Assert-That (Test-Path $exeUser) 'OinapRemote.exe is in %LOCALAPPDATA%\Programs\Oinap Remote'
    $key = 'Registry::HKEY_CURRENT_USER\Software\Classes\oinap-remote'
    Assert-That (Test-Path $key) 'HKCU\Software\Classes\oinap-remote exists'
    $startMenu = @(Get-ChildItem (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs') -Recurse -Filter 'Oinap Remote*.lnk' -ErrorAction SilentlyContinue)
    Assert-That ($startMenu.Count -ge 1) 'a Start menu shortcut "Oinap Remote" exists'
    Test-ExeIdentity -Exe $exeUser -Version $Version

    $snapshot = Join-Path (Split-Path $exeUser) 'data\app.so'
    $bytes = [System.IO.File]::ReadAllBytes($snapshot)
    $text = [System.Text.Encoding]::GetEncoding('iso-8859-1').GetString($bytes)
    Assert-That ($text.Contains($Version)) "About link: the Dart snapshot carries OINAP_VERSION $Version (the link is tree/applied/$Version)"
    Assert-That ($text.Contains('github.com/kzaibot-sys/oinap-remote')) 'About link: the snapshot carries the repository address'
    Assert-That (-not $text.Contains('rustdesk.com')) 'the Dart snapshot has no rustdesk.com'

    Write-Step 'run: main window, connect link, About'
    $app = Start-Process -FilePath $exeUser -PassThru
    Start-Sleep -Seconds 10
    Assert-That (-not $app.HasExited) 'the admin program stays running without arguments' "exit=$($app.ExitCode)"
    Save-Screenshot (Join-Path $OutDir 'main-window.png')
    $dump = Dump-Uia $app.Id (Join-Path $OutDir 'uia-main-window.txt')
    $second = Start-Process -FilePath $exeUser -ArgumentList "`"$Link`"" -PassThru
    Start-Sleep -Seconds 10
    Assert-That (-not $app.HasExited) 'a oinap-remote://connect link: the program is alive after 10 s' "exit=$($app.ExitCode)"
    Save-Screenshot (Join-Path $OutDir 'connection-tab.png')
    $null = Dump-Uia $app.Id (Join-Path $OutDir 'uia-after-link.txt')
    # About: through UI Automation when Flutter exposes its semantics; evidence for the design review, not a gate.
    $opened = $false
    foreach ($pattern in 'About|О программе|Бағдарлама туралы', 'More|Ещё|Қосымша|Settings|Настройки|Баптаулар') {
        if (Invoke-UiaByName $app.Id $pattern) {
            Start-Sleep -Seconds 2
            if ($pattern -like 'About*') { $opened = $true; break }
            if (Invoke-UiaByName $app.Id 'About|О программе|Бағдарлама туралы') { $opened = $true; break }
        }
    }
    Start-Sleep -Seconds 2
    Save-Screenshot (Join-Path $OutDir 'about.png')
    Write-Host "  About window opened by UI Automation: $opened"
    Set-Content -Encoding UTF8 (Join-Path $OutDir 'about-opened.txt') "$opened"

    Write-Step 'uninstall'
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id -Force }
    Get-Process -Name OinapRemote -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Seconds 2
    $r = Invoke-Program -Exe 'msiexec.exe' -Arguments "/x `"$msiCopy`" /qn" -TimeoutSec 300
    Assert-That (-not (Test-Path $exeUser)) 'msiexec /x removes the exe' "exit=$($r.ExitCode)"
    Assert-That (-not (Test-Path $key)) 'msiexec /x removes HKCU\Software\Classes\oinap-remote'
} catch {
    Assert-That $false 'smoke test ran to the end' "$($_.Exception.Message) at $($_.InvocationInfo.PositionMessage)"
} finally {
    Get-Process -Name OinapRemote -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    if (Get-LocalUser -Name $Guest -ErrorAction SilentlyContinue) { Remove-LocalUser -Name $Guest -ErrorAction SilentlyContinue }
    $roaming = Join-Path $env:APPDATA 'OinapRemote'
    if (Test-Path $roaming) { Copy-Item -Recurse -Force $roaming (Join-Path $OutDir 'logs-OinapRemote') -ErrorAction SilentlyContinue }
    Complete-Smoke -OutDir $OutDir -Name 'smoke-admin'
}
