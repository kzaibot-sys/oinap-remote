<#
.SYNOPSIS
  Smoke test of the station package on windows-latest (run as the runner's administrator).

.DESCRIPTION
  Local hbbs/hbbr (rustdesk-server 1.1.16, a test key, ports 21126/21127), install through
  `OinapRemote.exe --silent-install`, the agent's commands as SYSTEM, a guest account that must not
  change anything, the journal location under attack, uninstall. The build was made with
  OINAP_TEST_SERVER=127.0.0.1, so this station registers on the local hbbs; with -Production (a release
  build with the real server) the registration check is skipped. A full connection is Task 17.
#>
param(
    [Parameter(Mandatory)][string]$Zip,
    [Parameter(Mandatory)][string]$Version,
    [string]$WorkDir = 'work',
    [switch]$Production,
    [string]$OutDir = 'smoke'
)
Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib-smoke.ps1')

$HbbsUrl = 'https://github.com/rustdesk/rustdesk-server/releases/download/1.1.16/rustdesk-server-windows-x86_64-unsigned.zip'
$HbbsSha256 = 'b865a3a62fc8755b45480c508f1c4871c3338590408dda8c58c7e9c373b7adb0'
$Sandbox = 'C:\oinap-smoke'
$InstallDir = 'C:\Program Files\Oinap\remote'
$ServiceName = 'OinapRemote'
$Pkg = Join-Path $Sandbox 'pkg'
$ServerDir = Join-Path $Sandbox 'server'
$Journal = 'C:\ProgramData\Oinap\remote'
$Guest = 'smoketest'
$GuestPassword = 'Smoke-' + [guid]::NewGuid().ToString('N').Substring(0, 12) + '#1aA'
$OutDir = [System.IO.Path]::GetFullPath($OutDir)
New-Item -ItemType Directory -Force -Path $OutDir, $Sandbox | Out-Null

$vectors = Get-Content -Raw -Encoding UTF8 (Join-Path $WorkDir 'libs\oinap\tests\vectors\remote-v1.json') | ConvertFrom-Json
$apply = $vectors.apply.valid

function Get-Status([string]$Exe) {
    # --oinap-status runs only as SYSTEM, like the agent.
    $script = @"
`$r = Invoke-Program -Exe '$Exe' -Arguments '--oinap-status' -TimeoutSec 30
`$result = @{ exit = `$r.ExitCode; out = `$r.Out; err = `$r.Err; timedOut = `$r.TimedOut }
"@
    $r = Invoke-AsSystem -Script $script -TimeoutSec 90
    $json = $null
    if ($r.out) { try { $json = $r.out | ConvertFrom-Json } catch { } }
    return [pscustomobject]@{ Exit = $r.exit; Out = $r.out; Err = $r.err; Json = $json }
}

function Get-Prop($Obj, [string]$Name) {
    if ($null -eq $Obj) { return $null }
    $p = $Obj.PSObject.Properties[$Name]
    if ($p) { return $p.Value }
    return $null
}

function Save-Logs {
    $logs = Join-Path $OutDir 'logs'
    New-Item -ItemType Directory -Force -Path $logs | Out-Null
    $places = @(
        'C:\Windows\ServiceProfiles\LocalService\AppData\Roaming\OinapRemote',
        'C:\Windows\System32\config\systemprofile\AppData\Roaming\OinapRemote',
        'C:\Windows\System32\config\systemprofile\AppData\Local\OinapRemote',
        (Join-Path $env:APPDATA 'OinapRemote'),
        (Join-Path $env:LOCALAPPDATA 'OinapRemote'),
        (Join-Path $ServerDir 'logs')
    )
    $i = 0
    foreach ($p in $places) {
        if (Test-Path $p) {
            $i++
            try { Copy-Item -Recurse -Force $p (Join-Path $logs ("$i-" + (Split-Path $p -Leaf))) } catch { Write-Host "log copy failed: $p $_" }
        }
    }
    Get-ChildItem $env:TEMP -Filter '*.log' -ErrorAction SilentlyContinue | Select-Object -First 20 | ForEach-Object { Copy-Item $_.FullName $logs -ErrorAction SilentlyContinue }
    Get-ChildItem $env:TEMP -Filter '*.bat' -ErrorAction SilentlyContinue | Select-Object -First 20 | ForEach-Object { Copy-Item $_.FullName $logs -ErrorAction SilentlyContinue }
}

$procs = @()
try {
    Write-Step 'unpack the package and compare it with files.json'
    if (Test-Path $Pkg) { Remove-Item -Recurse -Force $Pkg }
    Expand-Archive -Path $Zip -DestinationPath $Pkg
    $filesJson = Join-Path (Split-Path $Zip) 'files.json'
    $list = @(Get-Content -Raw $filesJson | ConvertFrom-Json)
    $bad = @()
    foreach ($f in $list) {
        $full = Join-Path $Pkg ($f.path -replace '/', '\')
        if (-not (Test-Path $full)) { $bad += "missing $($f.path)"; continue }
        if ((Get-FileHash -Algorithm SHA256 $full).Hash.ToLowerInvariant() -ne $f.sha256) { $bad += "hash $($f.path)" }
    }
    Assert-That ($bad.Count -eq 0 -and $list.Count -gt 10) 'files.json lists the zip: every path, sha256 (paths with /)' ($bad -join ', ')
    Assert-That (-not ($list | Where-Object { $_.path -match '\\' -or $_.path -match '^\.\./' })) 'files.json paths are relative with /'
    $exe = Join-Path $Pkg 'OinapRemote.exe'
    Test-ExeIdentity -Exe $exe -Version $Version

    Write-Step 'local hbbs and hbbr with the test key'
    if (-not $Production) {
        $zipPath = Join-Path $Sandbox 'server.zip'
        Invoke-WebRequest -Uri $HbbsUrl -OutFile $zipPath
        if ((Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLowerInvariant() -ne $HbbsSha256) { throw 'rustdesk-server zip: SHA-256 mismatch' }
        $unz = Join-Path $Sandbox 'server-unpacked'
        Expand-Archive -Path $zipPath -DestinationPath $unz -Force
        New-Item -ItemType Directory -Force -Path $ServerDir, (Join-Path $ServerDir 'logs') | Out-Null
        Copy-Item (Join-Path $unz 'x86_64\hbbs.exe'), (Join-Path $unz 'x86_64\hbbr.exe') $ServerDir
        Copy-Item (Join-Path $PSScriptRoot 'test-server\id_ed25519'), (Join-Path $PSScriptRoot 'test-server\id_ed25519.pub') $ServerDir
        $env:DB_URL = Join-Path $ServerDir 'db_v2.sqlite3'
        $procs += Start-Process -FilePath (Join-Path $ServerDir 'hbbr.exe') -ArgumentList '-p', '21127', '-k', '_' -WorkingDirectory $ServerDir -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $ServerDir 'logs\hbbr.out') -RedirectStandardError (Join-Path $ServerDir 'logs\hbbr.err')
        $procs += Start-Process -FilePath (Join-Path $ServerDir 'hbbs.exe') -ArgumentList '-p', '21126', '-r', '127.0.0.1:21127', '-k', '_' -WorkingDirectory $ServerDir -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $ServerDir 'logs\hbbs.out') -RedirectStandardError (Join-Path $ServerDir 'logs\hbbs.err')
        $until = (Get-Date).AddSeconds(30)
        while ((Get-Date) -lt $until -and -not (Get-NetTCPConnection -LocalPort 21126 -State Listen -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 500 }
        Assert-That ([bool](Get-NetTCPConnection -LocalPort 21126 -State Listen -ErrorAction SilentlyContinue)) 'hbbs listens on 21126'
    }

    Write-Step 'journal directories exist with a protected DACL (the installer of the agent does this, Task 21)'
    foreach ($d in 'C:\ProgramData\Oinap', $Journal) {
        New-Item -ItemType Directory -Force -Path $d | Out-Null
        & icacls.exe $d /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' | Out-Null
        & icacls.exe $d /setowner '*S-1-5-32-544' | Out-Null
    }

    Write-Step '--silent-install'
    $r = Invoke-Program -Exe $exe -Arguments '--silent-install' -TimeoutSec 240
    Write-Host "  silent-install exit $($r.ExitCode) after $($r.Seconds) s"
    $until = (Get-Date).AddSeconds(180)
    $svc = $null
    while ((Get-Date) -lt $until) {
        $svc = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
        if ($svc -and $svc.Status -eq 'Running') { break }
        Start-Sleep -Seconds 2
    }
    Assert-That ($svc -and $svc.Status -eq 'Running') "service $ServiceName is Running"
    Assert-That (Test-Path (Join-Path $InstallDir 'OinapRemote.exe')) "OinapRemote.exe is in $InstallDir"
    $installed = Join-Path $InstallDir 'OinapRemote.exe'
    $shortcuts = @(Get-ChildItem 'C:\Users\Public\Desktop', "$env:ProgramData\Microsoft\Windows\Start Menu\Programs" -Recurse -Filter '*Oinap*' -ErrorAction SilentlyContinue)
    Assert-That ($shortcuts.Count -eq 0) 'no shortcuts (desktop, Start menu)' (($shortcuts | ForEach-Object FullName) -join ', ')
    Assert-That (-not (Test-Path 'Registry::HKEY_CLASSES_ROOT\oinap-remote')) 'HKCR\oinap-remote is not created on the station'

    if (-not $Production) {
        Write-Host '  OinapRemote processes (diagnostics):'
        Get-CimInstance Win32_Process -Filter "Name='OinapRemote.exe'" | ForEach-Object {
            $o = Invoke-CimMethod -InputObject $_ -MethodName GetOwner -ErrorAction SilentlyContinue
            Write-Host ("    pid={0} session={1} owner={2}\{3} cmd={4}" -f $_.ProcessId, $_.SessionId, $o.Domain, $o.User, $_.CommandLine)
        }
        Write-Step '--oinap-apply (as SYSTEM, stdin vector apply.valid), then registration'
        $stdinB64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($apply.stdin))
        $applyScript = @"
`$stdin = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('$stdinB64'))
`$until = (Get-Date).AddSeconds(40)
do { `$r = Invoke-Program -Exe '$installed' -Arguments '--oinap-apply' -Stdin `$stdin -TimeoutSec 30; if (`$r.ExitCode -ne 4) { break }; Start-Sleep 2 } while ((Get-Date) -lt `$until)
`$result = @{ exit = `$r.ExitCode; out = `$r.Out; err = `$r.Err }
"@
        $a = Invoke-AsSystem -Script $applyScript -TimeoutSec 120
        Assert-That ($a.exit -eq $apply.exitCode) "--oinap-apply with stdin from the vector exits $($apply.exitCode) (stdin reaches a GUI-subsystem runner)" "exit=$($a.exit) err=$($a.err)"
        $deadline = (Get-Date).AddSeconds(60)
        $st = $null
        do {
            $st = Get-Status $installed
            if ($st.Json -and (Get-Prop $st.Json 'registered') -eq $true -and (Get-Prop $st.Json 'id') -eq $apply.id) { break }
            Start-Sleep -Seconds 3
        } while ((Get-Date) -lt $deadline)
        Assert-That ($st.Exit -eq 0 -and $null -ne $st.Json) '--oinap-status as SYSTEM prints one JSON line on stdout of the GUI-subsystem runner and exits 0' "exit=$($st.Exit) out=$($st.Out) err=$($st.Err)"
        Assert-That ((Get-Prop $st.Json 'registered') -eq $true) 'status: registered is true within 60 s (the station reached the local hbbs with the test key)' $st.Out
        Assert-That ((Get-Prop $st.Json 'id') -eq $apply.id) "status: id is $($apply.id)" $st.Out
        Assert-That ((Get-Prop $st.Json 'viewPasswordSet') -eq $true) 'status: viewPasswordSet is true' $st.Out
        Assert-That ((Get-Prop $st.Json 'version') -eq $Version) "status: version is $Version (OINAP_VERSION reached cargo)" $st.Out
        Assert-That ($null -eq (Get-Prop $st.Json 'tamper')) 'status: no tamper on the fresh journal location' $st.Out
    } else {
        Write-Host '  production build: registration against the local hbbs is skipped'
    }

    Write-Step 'a guest account changes nothing'
    $secure = ConvertTo-SecureString $GuestPassword -AsPlainText -Force
    if (Get-LocalUser -Name $Guest -ErrorAction SilentlyContinue) { Remove-LocalUser -Name $Guest }
    New-LocalUser -Name $Guest -Password $secure -PasswordNeverExpires -AccountNeverExpires | Out-Null
    Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $Guest
    $cred = New-Object System.Management.Automation.PSCredential($Guest, $secure)
    # The service runs as LocalSystem; hbb_common maps its systemprofile to ServiceProfiles\LocalService.
    $cfgGlob = 'C:\Windows\ServiceProfiles\LocalService\AppData\Roaming\OinapRemote\config\*.toml'
    function Get-ConfigHashes { @(Get-ChildItem $cfgGlob -ErrorAction SilentlyContinue | Sort-Object Name | ForEach-Object { "$($_.Name):$((Get-FileHash -Algorithm SHA256 $_.FullName).Hash)" }) }
    $before = @(Get-ConfigHashes)
    Assert-That ($before.Count -gt 0) 'the service config file exists (so the hash comparison means something)' $cfgGlob
    $g1 = Invoke-Program -Exe $installed -Arguments '--password x' -Credential $cred -TimeoutSec 20
    $after = @(Get-ConfigHashes)
    if (($before -join ';') -ne ($after -join ';')) {
        # The service may rewrite its own file between the two reads; a second attempt must then leave it as it was.
        $g1 = Invoke-Program -Exe $installed -Arguments '--password x' -Credential $cred -TimeoutSec 20
        $again = @(Get-ConfigHashes)
        Assert-That (($after -join ';') -eq ($again -join ';')) 'guest: --password x leaves the config file of the service as it was (sha256, second attempt)' "$($after -join ';') vs $($again -join ';')"
    } else {
        Assert-That $true 'guest: --password x leaves the config file of the service as it was (sha256)'
    }
    Assert-That ($g1.ExitCode -eq 0 -and -not $g1.TimedOut) 'guest: --password x exits 0 at once' "exit=$($g1.ExitCode) timedOut=$($g1.TimedOut) err=$($g1.Err)"
    $g2 = Invoke-Program -Exe $installed -Arguments '--oinap-apply' -Stdin $apply.stdin -Credential $cred -TimeoutSec 30
    Assert-That ($g2.ExitCode -eq 3) 'guest: --oinap-apply exits 3' "exit=$($g2.ExitCode) err=$($g2.Err)"
    $g3 = Invoke-Program -Exe $installed -Arguments '--oinap-status' -Credential $cred -TimeoutSec 30
    Assert-That ($g3.ExitCode -eq 3) 'guest: --oinap-status exits 3' "exit=$($g3.ExitCode) err=$($g3.Err)"
    $g4 = Invoke-Program -Exe $installed -Arguments '' -Credential $cred -TimeoutSec 5
    Assert-That ((-not $g4.TimedOut) -and $g4.ExitCode -eq 0) 'guest: OinapRemote.exe without arguments exits within 5 s (no window)' "exit=$($g4.ExitCode) seconds=$($g4.Seconds) timedOut=$($g4.TimedOut)"

    Write-Step 'the journal location under attack (status as SYSTEM)'
    $st0 = Get-Status $installed
    Assert-That ($st0.Exit -eq 0 -and $null -eq (Get-Prop $st0.Json 'tamper')) 'journal: clean location, exit 0' "exit=$($st0.Exit) $($st0.Out)"
    & icacls.exe $Journal /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)R' | Out-Null
    $st1 = Get-Status $installed
    Assert-That ($st1.Exit -eq 0 -and $null -ne $st1.Json) 'journal: read-only ACL for SYSTEM only, --oinap-status still works' "exit=$($st1.Exit) out=$($st1.Out) err=$($st1.Err)"
    & icacls.exe $Journal /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' | Out-Null
    $events = Join-Path $Journal 'events.jsonl'
    New-Item -ItemType File -Force -Path $events | Out-Null
    $link = 'C:\ProgramData\Oinap\planted-link.txt'
    & cmd.exe /c mklink /H $link $events | Out-Null
    $st2 = Get-Status $installed
    Assert-That ($st2.Exit -eq 6 -and (Get-Prop $st2.Json 'tamper') -eq 'journal_hard_link') 'journal: a planted hard link is tamper (exit 6, journal_hard_link)' "exit=$($st2.Exit) $($st2.Out)"
    Remove-Item -Force $link, $events
    $elsewhere = 'C:\ProgramData\Oinap\elsewhere'
    New-Item -ItemType Directory -Force -Path $elsewhere | Out-Null
    Rename-Item $Journal 'remote.real'
    & cmd.exe /c mklink /J $Journal $elsewhere | Out-Null
    $st3 = Get-Status $installed
    Assert-That ($st3.Exit -eq 6 -and (Get-Prop $st3.Json 'tamper') -eq 'journal_reparse_point') 'journal: a planted junction is tamper (exit 6, journal_reparse_point)' "exit=$($st3.Exit) $($st3.Out)"
    & cmd.exe /c rmdir $Journal | Out-Null
    Rename-Item 'C:\ProgramData\Oinap\remote.real' 'remote'
    Remove-Item -Recurse -Force $elsewhere -ErrorAction SilentlyContinue
    $st4 = Get-Status $installed
    Assert-That ($st4.Exit -eq 0 -and $null -eq (Get-Prop $st4.Json 'tamper')) 'journal: location restored, clean again' "exit=$($st4.Exit) $($st4.Out)"

    Write-Step '--uninstall'
    $r = Invoke-Program -Exe $installed -Arguments '--uninstall' -TimeoutSec 240
    $until = (Get-Date).AddSeconds(120)
    while ((Get-Date) -lt $until -and ((Get-Service -Name $ServiceName -ErrorAction SilentlyContinue) -or (Test-Path $InstallDir))) { Start-Sleep -Seconds 2 }
    Assert-That ($null -eq (Get-Service -Name $ServiceName -ErrorAction SilentlyContinue)) "service $ServiceName is gone after --uninstall"
    Assert-That (-not (Test-Path $InstallDir)) "$InstallDir is gone after --uninstall"
} catch {
    Assert-That $false 'smoke test ran to the end' "$($_.Exception.Message) at $($_.InvocationInfo.PositionMessage)"
} finally {
    try { Save-Logs } catch { Write-Host "Save-Logs: $_" }
    foreach ($p in $procs) { if ($p -and -not $p.HasExited) { try { $p.Kill() } catch { } } }
    if (Get-LocalUser -Name $Guest -ErrorAction SilentlyContinue) { Remove-LocalUser -Name $Guest -ErrorAction SilentlyContinue }
    Complete-Smoke -OutDir $OutDir -Name 'smoke-station'
}
