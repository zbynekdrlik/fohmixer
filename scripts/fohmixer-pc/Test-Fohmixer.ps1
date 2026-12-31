#Requires -Version 5.1
# Self-test of the S5 PC install (scripts/fohmixer-pc) on Windows PowerShell 5.1
# (CI job windows, an ephemeral administrator runner), against real backends:
# - a bundle built from this checkout (New-FohBundle) with a real hub (-HubExe,
#   the job's debug build);
# - installs with -NoTask, each as its own powershell.exe as on the PC, into a
#   temp data folder and fake users' User Library folders: files, current.txt,
#   the toml, the layout, both FohMixer copies with their Config.py; a second
#   run writes nothing, a port change rewrites one Config.py, a new version
#   replaces the copies (Live's logs stay), bad input changes nothing;
# - the real hub started by the task's launcher (Start-FohmixerHub.ps1) on the
#   installed toml and stopped by the stop task's script (Stop-FohmixerHub.ps1,
#   Ctrl-Break), both run exactly as their tasks run them (conhost --headless):
#   a graceful stop within 10 s, exit code 0, and the stop script itself exits
#   0 (not ended by its own Ctrl-Break); a failed stop prints its diagnostics
#   (the script's exit code, hub-stop.log, the result, the hubs, the hub logs);
# - the two tasks registered for this user in a test task folder and read back;
# - the firewall rule as a disabled test rule, and the data folder's DACL on a
#   test folder;
# - an account named like the computer, as on the PC (#9): a temporary local
#   user (never logged on, removed at the end) through the account check, the
#   DACL, and the tasks' principal and logon trigger with their read-back;
# - Live's own setting of each user's User Library (#9): fake Library.cfg
#   files; an install into a User Library that Live does not use is refused
#   before anything changes;
# - remote access (#17, FohmixerRemote.ps1): the public name's and the toml
#   values' checks, the toml tables, the hosts block (temp files, their
#   encodings kept), the desktop shortcut (temp folder), the port check, the
#   cloudflared check (fake cloudflared.cmd), the tunnel command line and the
#   token file with its protected DACL, the tunnel service under a test name
#   (never started, removed after), a -NoTask install with the token on stdin,
#   and an install without -PublicName that keeps it; AbleSet's name (#90):
#   [ableset] in the toml and the installed remote tables, the hosts block
#   with both names, its refusals, the hub refusing a cross-site name, the
#   LAN-only install, an update keeping it and an install taking it out;
#   iemmixer's page (#166): [iem] last in the toml, its title only when not the
#   hub's default, the hub refusing a plain-http address, an update keeping it
#   and an install taking it out;
# - Presenter's stage tab (#90): [presenter] after [companion], before the
#   remote tables, read back from an installed toml, checked by the hub (a
#   public address refused), written by -PresenterUrl and kept by an update;
# - the Pro-Q 4 screen's [eq] table (#71): read back from an installed toml
#   (as the install writes it and as written by hand: no blank line, LF,
#   trailing blanks, a UTF-8 byte order mark; never after [tls]), checked by
#   the hub, none from a first install, kept by an update;
# - the tray (#39, FohmixerTray.ps1, -TrayExe the job's debug build): in the
#   bundle, its two tasks registered and read back, the installed tray started
#   exactly as its task starts it (it reads the installed toml and polls the
#   hub, its log says so and that the icon is there), a public name written
#   into the toml and taken out again while it runs, a second start that
#   leaves it alone, a stop without the stop task refused with the tray left
#   running, and --exit (the stop task's command) ending it gracefully; --exit
#   with no tray running exits at once; the exe's name, version, icon and
#   manifest (#323);
# - the Max for Live devices (#151): all built by build_amxd.py (python on
#   PATH, as in the CI jobs) into the bundle's live-device\, refused when
#   missing or not a device, installed into each user's User Library at
#   Presets\Audio Effects\Max Audio Effect equal to the bundle's (the Claps
#   MIDI effect at Presets\MIDI Effects\Max MIDI Effect, #220; the Pilot
#   audio effect beside the audio ones, #289), a second
#   run writing nothing, a changed one written again;
# - the MBC PC's install and the FOH install's link (#184 PR D): see
#   Test-FohmixerMbc.ps1, dot-sourced here.
# - an install whose checking hub's image stays held (#250): the install's
#   own error always reported, the unpacked folder removed once the image is
#   free; see Test-FohmixerHeld.ps1, dot-sourced here.
# Only its own test objects are removed; nothing is ended by force (spec I7).
param([Parameter(Mandatory)][string]$HubExe, [Parameter(Mandatory)][string]$TrayExe)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$repo = [IO.Path]::GetFullPath((Join-Path $here '..\..'))
# -Include is ignored next to -LiteralPath in Windows PowerShell 5.1: filter by extension.
foreach ($f in @(Get-ChildItem -LiteralPath $here -File | Where-Object { @('.ps1', '.psm1') -contains $_.Extension })) {
    $tokens = $null
    $errors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile($f.FullName, [ref]$tokens, [ref]$errors)
    if (@($errors).Count -gt 0) { throw "parse errors in $($f.Name): $($errors[0].Message) (line $($errors[0].Extent.StartLineNumber))" }
    Write-Host "ok  parses: $($f.Name)"
}
Import-Module (Join-Path $here 'FohmixerPc.psm1') -Force
Add-Type -AssemblyName System.IO.Compression.FileSystem

function Assert($cond, $what) { if (-not $cond) { throw "FAILED: $what" }; Write-Host "ok  $what" }
function ErrorOf([scriptblock]$b) { try { & $b; return '' } catch { return "$_" } }

function Invoke-Ps([string]$File, [string[]]$ArgList) {
    # A script in its own Windows PowerShell 5.1, as on the PC: exit code and output.
    $ErrorActionPreference = 'Continue'
    $said = (& powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $File @ArgList 2>&1 | ForEach-Object { "$_" }) -join "`n"
    $code = $LASTEXITCODE
    Write-Host ("    [{0} exit {1}]`n    {2}" -f (Split-Path -Leaf $File), $code, ($said -replace "`n", "`n    "))
    return [pscustomobject]@{ code = $code; out = $said }
}

function Invoke-PsInput([string]$File, [string[]]$ArgList, [string]$Text) {
    # As Invoke-Ps, with $Text on the script's stdin (the tunnel token, #17).
    $ErrorActionPreference = 'Continue'
    $said = ($Text | & powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $File @ArgList 2>&1 | ForEach-Object { "$_" }) -join "`n"
    $code = $LASTEXITCODE
    Write-Host ("    [{0} exit {1}, stdin given]`n    {2}" -f (Split-Path -Leaf $File), $code, ($said -replace "`n", "`n    "))
    return [pscustomobject]@{ code = $code; out = $said }
}

function Get-InstallArgs([hashtable]$Over = @{}) {
    # The self-test's install arguments, with overrides; always -NoTask.
    $a = [ordered]@{
        BundleZip = $b1.zip; BandUser = 'band-user'; MasterUser = 'master-user'; DataDir = $data
        HttpPort = 18481; BandPort = 39181; MasterPort = 39182; Layout = $layout
        BandUserLibrary = $bandLib; MasterUserLibrary = $masterLib
        BandAbletonPrefs = $bandPrefs; MasterAbletonPrefs = $masterPrefs
    }
    foreach ($k in $Over.Keys) { $a[$k] = $Over[$k] }
    $list = @()
    foreach ($k in $a.Keys) { $list += ('-' + $k); $list += [string]$a[$k] }
    return , ($list + '-NoTask')
}

function Get-StampedFiles([string[]]$Paths) {
    $out = @()
    foreach ($p in $Paths) {
        $items = @(Get-Item -LiteralPath $p)
        if ($items[0].PSIsContainer) { $items = @(Get-ChildItem -LiteralPath $p -Recurse -File -Force) }
        $out += $items
    }
    return $out
}

function Set-Stamps([hashtable]$Watched) {
    # Every file under each path gets that path's time. The app folder gets
    # another time than the copies made from it: Copy-Item keeps a file's time,
    # so a needless re-copy would otherwise go unseen.
    foreach ($p in $Watched.Keys) { foreach ($i in @(Get-StampedFiles @($p))) { $i.LastWriteTimeUtc = $Watched[$p] } }
}

function Get-ChangedFiles([hashtable]$Watched) {
    # The files under each path whose time is no longer that path's (written since Set-Stamps).
    $out = @()
    foreach ($p in $Watched.Keys) {
        foreach ($i in @(Get-StampedFiles @($p))) { if ($i.LastWriteTimeUtc -ne $Watched[$p]) { $out += $i.FullName } }
    }
    return $out
}

function Start-AsTask([string]$Script) {
    # One of the bundle's scripts started exactly as its task starts it
    # (conhost --headless, the task command); the process to wait for.
    $cmd = Get-FohTaskCommand -Script $Script -DataDir $data
    $p = Start-Process -FilePath $cmd.execute -ArgumentList $cmd.arguments -WorkingDirectory $data -PassThru
    $null = $p.Handle
    return $p
}

function Get-ScriptProcess([string]$Script) {
    # The powershell.exe that runs $Script (the task's conhost starts it), with
    # its handle held, so its exit code stays readable after it exits: conhost
    # does not pass it on.
    $deadline = (Get-Date).AddSeconds(10)
    while ($true) {
        foreach ($c in @(Get-CimInstance -ClassName Win32_Process -Filter "Name = 'powershell.exe'")) {
            if (([string]$c.CommandLine).Contains($Script)) {
                $p = Get-Process -Id ([int]$c.ProcessId)
                $null = $p.Handle
                return $p
            }
        }
        if ((Get-Date) -ge $deadline) { throw "no powershell.exe runs $Script within 10 s" }
        Start-Sleep -Milliseconds 100
    }
}

function Get-TrayLogText {
    # This user's tray logs (%LOCALAPPDATA%\fohmixer\logs\fohmixer-tray.log.<date>),
    # oldest first, read while a running tray still holds them open for writing.
    $dir = Join-Path $env:LOCALAPPDATA 'fohmixer\logs'
    if (-not (Test-Path -LiteralPath $dir -PathType Container)) { return '' }
    $text = ''
    foreach ($f in @(Get-ChildItem -LiteralPath $dir -File | Where-Object { $_.Name -like 'fohmixer-tray.log*' } | Sort-Object -Property Name)) {
        $fs = New-Object IO.FileStream($f.FullName, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]'ReadWrite, Delete')
        try { $text += (New-Object IO.StreamReader($fs)).ReadToEnd() } finally { $fs.Dispose() }
    }
    return $text
}

function Wait-TrayLog([string]$Text, [int]$Since, [int]$TimeoutSeconds = 20) {
    # Whether $Text shows up in the tray logs after their first $Since
    # characters within $TimeoutSeconds (the tray writes its log on a thread).
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ($true) {
        $log = Get-TrayLogText
        if ($log.Length -gt $Since -and $log.Substring($Since).Contains($Text)) { return $true }
        if ((Get-Date) -ge $deadline) {
            Write-Host ("---- no [{0}] in the tray log (this run) ----`n{1}" -f $Text, $log.Substring([Math]::Min($Since, $log.Length)))
            return $false
        }
        Start-Sleep -Milliseconds 250
    }
}

function Show-StopDiagnostics([string]$DataDir, $StopPs) {
    # What a failed stop left behind: the stop script's exit, its log and
    # result, the hubs still running, the hub's and the launcher's logs.
    Write-Host '---- stop diagnostics ----'
    if ($null -eq $StopPs) {
        Write-Host 'stop script: its process was not found'
    } elseif ($StopPs.HasExited) {
        Write-Host ('stop script: pid {0} exited with {1} (0x{1:X8}; 0xC000013A = ended by a Ctrl event)' -f $StopPs.Id, $StopPs.ExitCode)
    } else {
        Write-Host "stop script: pid $($StopPs.Id) still runs"
    }
    foreach ($n in @('hub-stop.log', 'hub-stop.result.json')) {
        $p = Join-Path $DataDir "logs\$n"
        if (Test-Path -LiteralPath $p -PathType Leaf) {
            Write-Host ('--- {0}' -f $n)
            Write-Host ([IO.File]::ReadAllText($p))
        } else {
            Write-Host ('--- {0}: none' -f $n)
        }
    }
    Write-Host ('hubs still running: [{0}]' -f ((@(Get-FohHubProcess -DataDir $DataDir) | ForEach-Object { $_.pid }) -join ', '))
    Write-Host (Get-FohLogTail -DataDir $DataDir -Lines 20)
    Write-Host '---- end of stop diagnostics ----'
}

function Assert-Copy([string]$Copy, [string]$Bundle, [string]$Instance, [int]$Port, [string]$What) {
    # A user's FohMixer copy: the bundle's files, Config.py with this user's INSTANCE, PORT and FIRST_START.
    $cfg = [IO.File]::ReadAllText((Join-Path $Copy 'Config.py'))
    Assert ($cfg -cmatch ('(?m)^INSTANCE = "' + $Instance + '"\r?$') -and $cfg -cmatch ('(?m)^PORT = ' + $Port + '\r?$')) "$What-config-py-instance-$Instance-port-$Port"
    Assert ($cfg -cmatch ('(?m)^FIRST_START = ' + ($Instance -ceq 'band') + '\r?$')) "$What-config-py-first-start-only-for-band"
    $other = @()
    foreach ($f in @(Get-FohRelativeFiles -Root $Bundle)) {
        if ($f.rel -ceq 'Config.py') { continue }
        $c = Join-Path $Copy $f.rel.Replace('/', '\')
        if (-not (Test-Path -LiteralPath $c -PathType Leaf) -or (Get-FohSha256 $c) -cne (Get-FohSha256 $f.full)) { $other += $f.rel }
    }
    Assert ($other.Count -eq 0) "$What-copy-holds-the-bundle-files ($($other -join ', '))"
}

function New-FakeLiveCfg([string]$Prefs, [string]$Version, [string]$UserLibrary) {
    # Live's Library.cfg of one Live version, shaped like the real file: the
    # User Library is ProjectPath (forward slashes) + ProjectName; an empty
    # $UserLibrary writes <UserLibrary /> (no User Library set, #9).
    $dir = Join-Path $Prefs "Live $Version\Preferences"
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $lib = "`t`t<UserLibrary />"
    if ($UserLibrary) {
        $parent = (Split-Path -Parent $UserLibrary).Replace('\', '/')
        $name = Split-Path -Leaf $UserLibrary
        $lib = "`t`t<UserLibrary>`r`n`t`t`t<LibraryProject Id=`"0`">`r`n`t`t`t`t<ProjectLocation />`r`n" +
            "`t`t`t`t<ProjectName Value=`"$name`" />`r`n`t`t`t`t<ProjectPath Value=`"$parent`" />`r`n" +
            "`t`t`t</LibraryProject>`r`n`t`t</UserLibrary>"
    }
    $xml = "<?xml version=`"1.0`" encoding=`"UTF-8`"?>`r`n" +
        "<Ableton MajorVersion=`"5`" MinorVersion=`"12.0_12203`" SchemaChangeCount=`"3`" Creator=`"Ableton Live $Version`" Revision=`"0`">`r`n" +
        "`t<ContentLibrary>`r`n$lib`r`n`t`t<SliceInfoList />`r`n`t</ContentLibrary>`r`n</Ableton>`r`n"
    [IO.File]::WriteAllText((Join-Path $dir 'Library.cfg'), $xml)
}

$HubExe = (Resolve-Path -LiteralPath $HubExe).ProviderPath
$TrayExe = (Resolve-Path -LiteralPath $TrayExe).ProviderPath
$id = [guid]::NewGuid().ToString('N').Substring(0, 8)
$tempRoot = [IO.Path]::GetTempPath()
if ($env:RUNNER_TEMP) { $tempRoot = $env:RUNNER_TEMP }
$base = Join-Path $tempRoot ('fohmixer-pc-test-' + $id)
$taskFolder = '\fohmixer-selftest-' + $id + '\'
$sha = '0123456789abcdef0123456789abcdef01234567'
$install = Join-Path $here 'Install-Fohmixer.ps1'
$layout = Join-Path $repo 'crates\fohmixer-hub\tests\fixtures\layout-ok.json'
$bandLib = Join-Path $base 'Users\band-user\Documents\Ableton\User Library'
$masterLib = Join-Path $base 'Users\master-user\Documents\Ableton\User Library'
$bandPrefs = Join-Path $base 'Users\band-user\AppData\Roaming\Ableton'
$masterPrefs = Join-Path $base 'Users\master-user\AppData\Roaming\Ableton'
$data = Join-Path $base 'data'
$old = New-Object DateTime 2001, 1, 1, 0, 0, 0, ([DateTimeKind]::Utc)
$oldApp = $old.AddDays(1)
$fwName = 'fohmixer-selftest-' + $id
$tunnelSvc = 'fohmixer-selftest-tunnel-' + $id
$me = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$clashFolder = '\fohmixer-selftest-' + $id + '-clash\'
$clashSid = $null
New-Item -ItemType Directory -Force -Path $bandLib, $masterLib | Out-Null
# Live uses the Library.cfg of its newest version; an older one says nothing.
New-FakeLiveCfg -Prefs $bandPrefs -Version '11.3.35' -UserLibrary ''
New-FakeLiveCfg -Prefs $bandPrefs -Version '12.2' -UserLibrary $bandLib
New-FakeLiveCfg -Prefs $masterPrefs -Version '12.2' -UserLibrary $masterLib

try {
    # ---- pure helpers ----
    foreach ($v in @('0.1.0', '0.1.0-dev.4', '10.20.30-rc-1.2')) { Assert (Test-FohVersion $v) "version-accepts-$v" }
    foreach ($v in @('', '0.1', '01.0.0', '0.1.0-', '0.1.0-dev.', '0.1.0-a..b', "0.1.0`n", '..\0.1.0', '0.1.0 x')) {
        Assert (-not (Test-FohVersion $v)) ('version-refuses-[' + $v.Replace("`n", '\n') + ']')
    }
    Assert ((Format-FohArg 'C:\a b\') -ceq '"C:\a b"') 'arg-quoted-without-a-trailing-backslash'
    Assert ((ErrorOf { Format-FohArg 'a"b' }) -like '*double quote*') 'arg-refuses-a-quote'
    foreach ($u in @('', ' band', 'band.', 'PC\band', 'a/b', 'a:b')) { Assert ((ErrorOf { Test-FohUserName $u }) -like '*user name refused*') "user-name-refuses-[$u]" }
    $meSid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    Assert ((Get-FohSid $me) -ceq $meSid -and (Get-FohSid (Get-FohLeafName $me)) -ceq $meSid) 'sid-of-an-account-with-or-without-its-computer'
    Assert ((Get-FohSid 'S-1-5-18') -ceq 'S-1-5-18' -and (Get-FohSid ('no-such-account-' + $id)) -ceq '') 'sid-taken-as-it-is-or-empty-for-an-unknown-account'

    # ---- the hub logs' rotation (#43): the last 20 starts, by UTC stamp ----
    $utc = [DateTimeKind]::Utc
    Assert ((Get-FohLogStamp -Time (New-Object DateTime 2026, 10, 3, 12, 0, 0, 123, $utc)) -ceq '20261003-120000-123') 'log-stamp-is-the-utc-time-to-the-millisecond'
    $rot = Join-Path $base 'log-rotation'
    New-Item -ItemType Directory -Force -Path $rot | Out-Null
    foreach ($d in 1..21) {
        [IO.File]::WriteAllText((Join-Path $rot ('hub.out.202601{0:D2}-000000-000.log' -f $d)), "run $d`n")
    }
    $current = Join-Path $rot 'hub.out.log'
    [IO.File]::WriteAllText($current, "the last run`n")
    [IO.File]::SetLastWriteTimeUtc($current, (New-Object DateTime 2026, 10, 3, 12, 0, 0, 123, $utc))
    $prev = Join-Path $rot 'hub.out.log.prev'
    [IO.File]::WriteAllText($prev, "an older launcher's previous run`n")
    [IO.File]::SetLastWriteTimeUtc($prev, (New-Object DateTime 2026, 10, 2, 8, 0, 0, 0, $utc))
    [IO.File]::WriteAllText((Join-Path $rot 'hub.err.log'), "errors`n")
    [IO.File]::WriteAllText((Join-Path $rot 'hub-launch.log'), "launch`n")
    $kept = @(Move-FohHubLog -Logs $rot -Name 'hub.out' -Keep 20)
    Assert ($kept.Count -eq 20) "rotation-keeps-20-starts ($($kept.Count))"
    Assert ($kept[19] -ceq 'hub.out.20261003-120000-123.log' -and $kept[18] -ceq 'hub.out.20261002-080000-000.log') "rotation-names-the-run-by-its-last-write ($($kept[18]), $($kept[19]))"
    Assert ([IO.File]::ReadAllText((Join-Path $rot 'hub.out.20261003-120000-123.log')) -ceq "the last run`n") 'rotation-moves-the-last-run-whole'
    Assert (-not (Test-Path -LiteralPath $current) -and -not (Test-Path -LiteralPath $prev)) 'rotation-leaves-no-current-and-no-prev'
    foreach ($d in 1..3) {
        Assert (-not (Test-Path -LiteralPath (Join-Path $rot ('hub.out.202601{0:D2}-000000-000.log' -f $d)))) "rotation-deletes-the-oldest-$d"
    }
    Assert (Test-Path -LiteralPath (Join-Path $rot 'hub.out.20260104-000000-000.log')) 'rotation-keeps-the-oldest-of-the-20'
    Assert ((Test-Path -LiteralPath (Join-Path $rot 'hub.err.log')) -and (Test-Path -LiteralPath (Join-Path $rot 'hub-launch.log'))) 'rotation-of-hub-out-leaves-the-other-logs'
    # A run ending in the same millisecond as a kept one gets a suffix.
    [IO.File]::WriteAllText($current, "a twin`n")
    [IO.File]::SetLastWriteTimeUtc($current, (New-Object DateTime 2026, 10, 3, 12, 0, 0, 123, $utc))
    $kept = @(Move-FohHubLog -Logs $rot -Name 'hub.out' -Keep 20)
    Assert ([IO.File]::ReadAllText((Join-Path $rot 'hub.out.20261003-120000-123-1.log')) -ceq "a twin`n") 'rotation-suffixes-a-twin-stamp'
    Assert ($kept.Count -eq 20 -and -not (Test-Path -LiteralPath (Join-Path $rot 'hub.out.20260104-000000-000.log'))) 'rotation-still-keeps-20'
    $errKept = @(Move-FohHubLog -Logs $rot -Name 'hub.err' -Keep 20)
    Assert ($errKept.Count -eq 1 -and $errKept[0] -like 'hub.err.*.log' -and -not (Test-Path -LiteralPath (Join-Path $rot 'hub.err.log'))) "rotation-of-hub-err ($($errKept -join ', '))"
    $none = @(Move-FohHubLog -Logs $rot -Name 'hub.none' -Keep 20)
    Assert ($none.Count -eq 0) 'rotation-with-nothing-to-rotate-keeps-nothing'

    # ---- Live's Library.cfg (#9) ----
    # Live uses the Library.cfg of its newest version (by number: 12.10 is
    # newer than 12.2); the User Library is ProjectPath + ProjectName, none
    # for <UserLibrary />.
    $prefsPick = Join-Path $base 'prefs-pick'
    New-FakeLiveCfg -Prefs $prefsPick -Version '12.2' -UserLibrary $bandLib
    New-FakeLiveCfg -Prefs $prefsPick -Version '12.10' -UserLibrary $masterLib
    New-FakeLiveCfg -Prefs $prefsPick -Version '9.7.7' -UserLibrary ''
    New-Item -ItemType Directory -Force -Path (Join-Path $prefsPick 'Live 13 Beta\Preferences'), (Join-Path $prefsPick 'Live 14') | Out-Null
    Assert ((Get-FohLivePrefsFile -Prefs $prefsPick) -eq (Join-Path $prefsPick 'Live 12.10\Preferences\Library.cfg')) 'live-prefs-of-the-newest-version-by-number'
    Assert ((Get-FohLivePrefsFile -Prefs (Join-Path $base 'no-such-prefs')) -ceq '') 'live-prefs-none-without-the-folder'
    # The owner can name the one in use: a "Live <version>" folder or the file.
    $cfg122 = Join-Path $prefsPick 'Live 12.2\Preferences\Library.cfg'
    Assert ((Get-FohLivePrefsFile -Prefs (Join-Path $prefsPick 'Live 12.2')) -eq $cfg122) 'live-prefs-of-a-named-version-folder'
    Assert ((Get-FohLivePrefsFile -Prefs $cfg122) -eq $cfg122) 'live-prefs-given-as-the-file'
    Assert ((Get-FohLiveUserLibrary -Cfg (Join-Path $prefsPick 'Live 12.2\Preferences\Library.cfg')) -eq $bandLib) 'live-user-library-is-projectpath-and-projectname'
    Assert ((Get-FohLiveUserLibrary -Cfg (Join-Path $prefsPick 'Live 9.7.7\Preferences\Library.cfg')) -ceq '') 'live-user-library-none-for-an-empty-userlibrary'
    Assert ((ErrorOf { Test-FohLiveUserLibrary -User 'u' -Prefs $prefsPick -UserLibrary $bandLib -Switch 'Band' }) -like '*uses the User Library*-BandUserLibrary*') 'live-user-library-elsewhere-names-the-switch'
    Assert ((ErrorOf { Test-FohLiveUserLibrary -User 'u' -Prefs $prefsPick -UserLibrary $masterLib -Switch 'Master' }) -ceq '') 'live-user-library-in-use-passes'

    # ---- an account named like the computer (#9) ----
    # On the PC an account's name equals the computer's. Windows looks a bare
    # name up as a domain name first, so there the bare name is the PC's
    # account domain and does not translate to the account's SID, while
    # <computer>\<name> does. The install must look its accounts up that way
    # wherever it resolves or names one: the account check, the DACL, the
    # tasks' principal and logon trigger, and the tasks' read-back. A local
    # user of that name, created here with a random password and never logged
    # on, reproduces it; it is removed at the end.
    $clash = $env:COMPUTERNAME
    $clashPassword = ConvertTo-SecureString ('Aa1!' + [guid]::NewGuid().ToString()) -AsPlainText -Force
    $clashSid = (New-LocalUser -Name $clash -Password $clashPassword -AccountNeverExpires -Description 'fohmixer self-test, removed at its end').SID.Value
    Write-Host "    [a local user named like the computer: $clashSid]"
    Assert ((Get-FohSid $clash) -ceq $clashSid) 'sid-of-an-account-named-like-the-computer-by-its-bare-name'
    Assert ((Get-FohSid ($env:COMPUTERNAME + '\' + $clash)) -ceq $clashSid) 'sid-of-an-account-named-like-the-computer-with-its-computer'
    Assert ((Get-FohLocalAccountName $clash) -ceq ($env:COMPUTERNAME + '\' + $clash) -and
        (Get-FohLocalAccountName 'PC\band') -ceq 'PC\band') 'local-account-name-qualifies-a-bare-name-only'
    Assert ((Get-FohAccountSid $clash).Value -ceq $clashSid) 'install-account-check-finds-an-account-named-like-the-computer'
    Assert ((ErrorOf { Get-FohAccountSid ('no-such-account-' + $id) }) -like "*no account no-such-account-$id on this PC*") 'install-account-check-refuses-an-unknown-account'
    $clashAcl = Join-Path $base 'acl-clash'
    New-Item -ItemType Directory -Force -Path $clashAcl | Out-Null
    Set-FohDataDirAcl -Path $clashAcl -User $clash
    Assert (@(Test-FohDataDirAcl -Path $clashAcl -User $clash).Count -eq 0) 'dacl-for-an-account-named-like-the-computer-reads-back'
    $clashRules = @([IO.Directory]::GetAccessControl($clashAcl).GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]) |
            ForEach-Object { $_.IdentityReference.Value })
    Assert ($clashRules -ccontains $clashSid) 'dacl-names-the-account-named-like-the-computer'
    Register-FohHubTasks -AppDir $here -DataDir (Join-Path $base 'data-clash') -User $clash -TaskPath $clashFolder
    $ct = Get-ScheduledTask -TaskPath $clashFolder -TaskName 'fohmixer-hub'
    Assert ((Get-FohSid ([string]$ct.Principal.UserId)) -ceq $clashSid -and (Get-FohSid ([string]$ct.Triggers[0].UserId)) -ceq $clashSid) `
        "tasks-run-as-and-start-at-the-logon-of-the-account-named-like-the-computer (read back: $($ct.Principal.UserId) / $($ct.Triggers[0].UserId))"
    $cs = Get-ScheduledTask -TaskPath $clashFolder -TaskName 'fohmixer-hub-stop'
    Assert ((Get-FohSid ([string]$cs.Principal.UserId)) -ceq $clashSid) 'stop-task-runs-as-the-account-named-like-the-computer'
    Register-FohTrayTasks -AppDir $here -DataDir (Join-Path $base 'data-clash') -User $clash -TaskPath $clashFolder
    $ctt = Get-ScheduledTask -TaskPath $clashFolder -TaskName 'fohmixer-tray'
    Assert ((Get-FohSid ([string]$ctt.Principal.UserId)) -ceq $clashSid -and (Get-FohSid ([string]$ctt.Triggers[0].UserId)) -ceq $clashSid) `
        'tray-task-runs-as-and-starts-at-the-logon-of-the-account-named-like-the-computer'

    $cargo = Join-Path $base 'Cargo.toml'
    [IO.File]::WriteAllText($cargo, "[package]`nversion = `"9.9.9`"`n[workspace.package]`nversion = `"1.2.3-dev.4`"`nedition = `"2024`"`n")
    Assert ((Get-FohWorkspaceVersion -CargoToml $cargo) -ceq '1.2.3-dev.4') 'workspace-version-from-its-own-table'

    $realConfig = [IO.File]::ReadAllText((Join-Path $repo 'live-script\FohMixer\Config.py'))
    $c = Set-FohConfigText -Text $realConfig -Instance 'master' -Port 39102
    Assert ($c -cmatch '(?m)^INSTANCE = "master"\r?$' -and $c -cmatch '(?m)^PORT = 39102\r?$' -and $c -cmatch '(?m)^FIRST_START = False\r?$') 'config-sets-instance-and-port-in-the-real-config-py'
    Assert ((Set-FohConfigText -Text $realConfig -Instance 'band' -Port 39101) -cmatch '(?m)^FIRST_START = True\r?$') 'config-switches-the-first-start-on-for-band'
    $rest = { param($t) (($t -split "`n") | Where-Object { $_ -notmatch '^(INSTANCE|PORT|FIRST_START)[ \t]*=' }) -join "`n" }
    Assert ((& $rest $c) -ceq (& $rest $realConfig)) 'config-keeps-every-other-line'
    $crlf = Set-FohConfigText -Text "A = 1`r`nINSTANCE = 'x'`r`nPORT = 1`r`nPORT_B = 2`r`nFIRST_START = 0`r`n" -Instance 'band' -Port 39101
    Assert ($crlf -ceq "A = 1`r`nINSTANCE = `"band`"`r`nPORT = 39101`r`nPORT_B = 2`r`nFIRST_START = True`r`n") 'config-keeps-crlf-and-similar-names'
    Assert ((ErrorOf { Set-FohConfigText -Text "INSTANCE = 'x'`n" -Instance 'band' -Port 1 }) -like '*0 assignments of PORT*') 'config-refuses-a-missing-port'
    Assert ((ErrorOf { Set-FohConfigText -Text "INSTANCE = 1`nINSTANCE = 2`nPORT = 1`n" -Instance 'band' -Port 1 }) -like '*2 assignments of INSTANCE*') 'config-refuses-two-instances'
    Assert ((ErrorOf { Set-FohConfigText -Text "INSTANCE = 1`nPORT = 1`n" -Instance 'Band"' -Port 1 }) -like '*instance name refused*') 'config-refuses-a-bad-instance-name'

    $wantToml = "# fohmixer-hub configuration, written by Install-Fohmixer.ps1: run the install again to change it.`r`n" +
        "http_port = 18481`r`nlayout = `"layout.json`"`r`n`r`n[[instances]]`r`nname = `"band`"`r`nport = 39181`r`n`r`n" +
        "[[instances]]`r`nname = `"master`"`r`nport = 39182`r`n"
    Assert ((New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182) -ceq $wantToml) 'toml-is-the-hub-config'

    # ---- remote access (#17): FohmixerRemote.ps1 ----
    foreach ($n in @('foh.example.org', 'a-b.example.org', 'x.co', 'team.cloudflareaccess.com')) {
        Assert ((ErrorOf { Test-FohPublicName $n }) -ceq '') "public-name-accepts-$n"
    }
    foreach ($n in @('', 'foh', 'foh.', '.foh.org', '-foh.org', 'foh-.org', 'f_h.org', '10.0.0.5', 'foh.example.org:443', 'foh.123')) {
        Assert ((ErrorOf { Test-FohPublicName $n }) -like '*public name refused*') "public-name-refuses-[$n]"
    }
    Assert ((Get-FohPublicUrl -Name 'foh.example.org' -HttpsPort 443) -ceq 'https://foh.example.org/') 'public-url-without-the-default-port'
    Assert ((Get-FohPublicUrl -Name 'foh.example.org' -HttpsPort 8443) -ceq 'https://foh.example.org:8443/') 'public-url-with-another-port'
    $wantRemote = "`r`n[tls]`r`nname = `"foh.example.org`"`r`nport = 443`r`n" +
        "`r`n[access]`r`nteam_domain = `"team.cloudflareaccess.com`"`r`naud = [`"aud-1`", `"aud-2`"]`r`n" +
        "`r`n[tunnel]`r`nready_url = `"http://127.0.0.1:20241/ready`"`r`n"
    $gotRemote = Get-FohRemoteToml -Name 'foh.example.org' -HttpsPort 443 `
        -AccessTeam 'team.cloudflareaccess.com' -AccessAud @('aud-1', 'aud-2') -Tunnel -TunnelMetricsPort 20241
    Assert ($gotRemote -ceq $wantRemote) 'remote-toml-has-tls-access-and-tunnel'
    Assert ((Get-FohRemoteToml -Name '') -ceq '') 'remote-toml-empty-without-a-name'
    $escaped = Get-FohRemoteToml -Name 'foh.example.org' -IemUrl 'https://iem.example.org/' -IemTitle 'a\b"c'
    Assert ($escaped.Contains('title = "a\\b\"c"')) 'remote-toml-escapes-backslash-and-quote'
    Assert ((Get-FohRemoteToml -Name 'foh.example.org' -HttpsPort 8443) -ceq
        "`r`n[tls]`r`nname = `"foh.example.org`"`r`nport = 8443`r`n") 'remote-toml-without-access-or-tunnel'
    # AbleSet's name (#90): [ableset] last; access_aud only when given; the title only when not the hub's default.
    $wantAbleSet = "`r`n[ableset]`r`nname = `"ableset.example.org`"`r`naccess_aud = [`"aud-a`"]`r`n"
    $ablesetRemote = Get-FohRemoteToml -Name 'foh.example.org' -HttpsPort 443 `
        -AccessTeam 'team.cloudflareaccess.com' -AccessAud @('aud-1', 'aud-2') -Tunnel -TunnelMetricsPort 20241 `
        -AbleSetName 'ableset.example.org' -AbleSetAccessAud @('aud-a') -AbleSetTitle 'AbleSet'
    Assert ($ablesetRemote -ceq ($wantRemote + $wantAbleSet)) 'remote-toml-has-ableset-last-without-the-default-title'
    $lanOnly = Get-FohRemoteToml -Name 'foh.example.org' -AbleSetName 'ableset.example.org' -AbleSetTitle 'Set "1"'
    Assert ($lanOnly.EndsWith("`r`nport = 443`r`n`r`n[ableset]`r`nname = `"ableset.example.org`"`r`ntitle = `"Set \`"1\`"`"`r`n")) 'remote-toml-ableset-lan-only-with-its-own-title'
    # iemmixer's page (#166): [iem] last, after [ableset]; the title only when not the hub's default.
    $wantIem = "`r`n[iem]`r`nurl = `"https://iem.example.org/`"`r`n"
    $iemRemote = Get-FohRemoteToml -Name 'foh.example.org' -HttpsPort 443 `
        -AccessTeam 'team.cloudflareaccess.com' -AccessAud @('aud-1', 'aud-2') -Tunnel -TunnelMetricsPort 20241 `
        -AbleSetName 'ableset.example.org' -AbleSetAccessAud @('aud-a') -AbleSetTitle 'AbleSet' `
        -IemUrl 'https://iem.example.org/' -IemTitle 'IEM MIXER'
    Assert ($iemRemote -ceq ($wantRemote + $wantAbleSet + $wantIem)) 'remote-toml-has-iem-last-without-the-default-title'
    $iemOwnTitle = Get-FohRemoteToml -Name 'foh.example.org' -IemUrl 'https://iem.example.org/' -IemTitle 'Monitors'
    Assert ($iemOwnTitle.EndsWith("`r`nport = 443`r`n`r`n[iem]`r`nurl = `"https://iem.example.org/`"`r`ntitle = `"Monitors`"`r`n")) 'remote-toml-iem-with-its-own-title'
    $hostsBlock = "# BEGIN fohmixer (Install-Fohmixer.ps1, #17: the public name on this PC)`r`n127.0.0.1 foh.example.org`r`n# END fohmixer`r`n"
    Assert ((Get-FohHostsText -Text '' -Name 'foh.example.org') -ceq $hostsBlock) 'hosts-block-into-an-empty-file'
    $hostsOrig = "# Copyright (c) Microsoft`r`n127.0.0.1 localhost"
    Assert ((Get-FohHostsText -Text $hostsOrig -Name 'foh.example.org') -ceq ($hostsOrig + "`r`n" + $hostsBlock)) 'hosts-block-added-after-the-last-line'
    $hostsOld = $hostsOrig + "`r`n" + $hostsBlock.Replace('foh.example.org', 'old.example.org') + "10.0.0.1 other`r`n"
    Assert ((Get-FohHostsText -Text $hostsOld -Name 'foh.example.org') -ceq ($hostsOrig + "`r`n" + $hostsBlock + "10.0.0.1 other`r`n")) 'hosts-block-replaced-in-place'
    $hostsBlock2 = $hostsBlock.Replace("127.0.0.1 foh.example.org`r`n", "127.0.0.1 foh.example.org`r`n127.0.0.1 ableset.example.org`r`n")
    $hostsBoth = $hostsOrig + "`r`n" + $hostsBlock2 + "10.0.0.1 other`r`n"
    Assert ((Get-FohHostsText -Text $hostsOld -Name @('foh.example.org', 'ableset.example.org')) -ceq $hostsBoth) 'hosts-block-with-both-names-replaced-in-place'
    Assert ((Get-FohHostsText -Text $hostsBoth -Name 'foh.example.org') -ceq ($hostsOrig + "`r`n" + $hostsBlock + "10.0.0.1 other`r`n")) 'hosts-block-back-to-one-name-in-place'
    $hostsTest = Join-Path $base 'hosts-test'
    [IO.File]::WriteAllText($hostsTest, $hostsOrig + "`n")
    Assert (Set-FohHostsEntry -Path $hostsTest -Name 'foh.example.org') 'hosts-entry-written'
    Assert (-not (Set-FohHostsEntry -Path $hostsTest -Name 'foh.example.org')) 'hosts-entry-second-run-writes-nothing'
    Assert ([IO.File]::ReadAllText($hostsTest) -ceq ($hostsOrig + "`n" + $hostsBlock)) 'hosts-file-keeps-its-own-lines'
    $deskTest = Join-Path $base 'desktop-test'
    New-Item -ItemType Directory -Force -Path $deskTest | Out-Null
    Assert (Set-FohDesktopShortcut -Desktop $deskTest -Url 'https://foh.example.org/') 'shortcut-written'
    Assert (-not (Set-FohDesktopShortcut -Desktop $deskTest -Url 'https://foh.example.org/')) 'shortcut-second-run-writes-nothing'
    Assert ([IO.File]::ReadAllText((Join-Path $deskTest 'fohmixer.url')) -ceq "[InternetShortcut]`r`nURL=https://foh.example.org/`r`n") 'shortcut-opens-the-public-url'
    Assert ((ErrorOf { Set-FohDesktopShortcut -Desktop (Join-Path $base 'no-desktop') -Url 'x' }) -like '*desktop not found*') 'shortcut-refuses-a-missing-desktop'
    Assert ((Get-FohTunnelCommand -Exe 'C:\cf\cloudflared.exe' -TokenFile 'C:\t\tunnel-token' -MetricsPort 20241) -ceq
        '"C:\cf\cloudflared.exe" tunnel --no-autoupdate --protocol http2 --metrics 127.0.0.1:20241 run --token-file "C:\t\tunnel-token"') 'tunnel-command-http2-metrics-token-file'
    # Low-entropy stand-ins: a realistic token would read as a leak to the secret scan.
    $fakeToken = 'e' * 120
    Assert (Test-FohTunnelToken -Token $fakeToken) 'tunnel-token-accepts-a-token-shaped-line'
    foreach ($bad in @(('e' * 99), (('e' * 60) + ' ' + ('e' * 60)), '')) {
        Assert (-not (Test-FohTunnelToken -Token $bad)) "tunnel-token-refuses-[$($bad.Length) characters]"
    }
    $tunnelTest = Join-Path $base 'tunnel-test'
    Assert (Set-FohTunnelToken -TunnelDir $tunnelTest -Token $fakeToken) 'tunnel-token-written'
    Assert (-not (Set-FohTunnelToken -TunnelDir $tunnelTest -Token $fakeToken)) 'tunnel-token-second-run-writes-nothing'
    Assert ([IO.File]::ReadAllText((Join-Path $tunnelTest 'tunnel-token')) -ceq $fakeToken) 'tunnel-token-stored-as-given'
    Assert (@(Test-FohTunnelDirAcl -Path $tunnelTest).Count -eq 0) 'tunnel-folder-for-system-and-administrators-only'
    Assert ((ErrorOf { Set-FohTunnelToken -TunnelDir $tunnelTest -Token 'short' }) -like '*tunnel token refused*') 'tunnel-token-refuses-a-bad-token'
    # A config is checked by the hub it is for (fohmixer-hub config check).
    $checkDir = Join-Path $base 'toml-check'
    New-Item -ItemType Directory -Force -Path $checkDir | Out-Null
    $goodToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Remote $gotRemote
    Assert ((Test-FohHubToml -Exe $HubExe -Text $goodToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-install-toml'
    $badToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Remote (Get-FohRemoteToml -Name 'foh.example.org' -HttpsPort 18481)
    Assert ((ErrorOf { Test-FohHubToml -Exe $HubExe -Text $badToml -Dir $checkDir }) -like '*refused by the hub (exit 2)*port 18481 is the HTTP port*') 'hub-toml-check-refuses-with-the-hubs-reason'
    $ablesetToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Remote $ablesetRemote
    Assert ((Test-FohHubToml -Exe $HubExe -Text $ablesetToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-ableset-table'
    $crossSite = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Remote (Get-FohRemoteToml -Name 'foh.example.org' -AbleSetName 'ableset.example.net')
    Assert ((ErrorOf { Test-FohHubToml -Exe $HubExe -Text $crossSite -Dir $checkDir }) -like '*refused by the hub (exit 2)*(the same site)*') 'hub-toml-check-refuses-a-cross-site-ableset-name'
    $iemToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Remote $iemRemote
    Assert ((Test-FohHubToml -Exe $HubExe -Text $iemToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-iem-table'
    $plainIem = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Remote (Get-FohRemoteToml -Name 'foh.example.org' -IemUrl 'http://iem.example.org/')
    Assert ((ErrorOf { Test-FohHubToml -Exe $HubExe -Text $plainIem -Dir $checkDir }) -like '*refused by the hub (exit 2)*no credentials*') 'hub-toml-check-refuses-a-plain-http-iem-address'
    Assert (@(Get-ChildItem -LiteralPath $checkDir -Force).Count -eq 0) 'hub-toml-check-leaves-no-file'
    # A layout is checked by the hub it is for, against the new config (#21).
    $okLayout = Join-Path $repo 'crates\fohmixer-hub\tests\fixtures\layout-ok.json'
    $badLayout = Join-Path $repo 'crates\fohmixer-hub\tests\fixtures\layout-bad.json'
    Assert ((Test-FohHubLayout -Exe $HubExe -Layout $okLayout -Text $goodToml -Dir $checkDir) -like '*: OK*') 'hub-layout-check-accepts-the-fixture'
    Assert ((ErrorOf { Test-FohHubLayout -Exe $HubExe -Layout $badLayout -Text $goodToml -Dir $checkDir }) -like '*refused by the new hub (exit 2)*sections*color*') 'hub-layout-check-refuses-with-the-hubs-reason'
    # A layout that still holds STAGE AUT's own toggle (#104, D18: refused from
    # 1.3.0) is refused by the new hub before the install stops anything.
    $toggleLayout = Join-Path $base 'hub-toggle-layout.json'
    $okText = [IO.File]::ReadAllText($okLayout)
    $toggleText = $okText -replace '"rail": \[', '"rail": [{"kind": "hub_toggle", "key": "stage_aut", "label": "STAGE AUT"}, '
    Assert ($toggleText -ne $okText) 'hub-toggle-layout-made'
    [IO.File]::WriteAllText($toggleLayout, $toggleText)
    Assert ((ErrorOf { Test-FohHubLayout -Exe $HubExe -Layout $toggleLayout -Text $goodToml -Dir $checkDir }) -like '*refused by the new hub (exit 2)*does not parse*unknown variant*hub_toggle*') 'hub-layout-check-refuses-a-hub-toggle'
    Remove-Item -LiteralPath $toggleLayout
    Assert (@(Get-ChildItem -LiteralPath $checkDir -Force).Count -eq 0) 'hub-layout-check-leaves-no-file'
    # The installed toml's remote tables, as they were written.
    Assert ((Get-FohInstalledRemoteToml -Text ((New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3) + $gotRemote)) -ceq $gotRemote) 'installed-remote-tables-read-back-as-written'
    Assert ((Get-FohInstalledRemoteToml -Text (New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3)) -ceq '') 'installed-remote-tables-none-without-tls'
    Assert ((Get-FohInstalledRemoteToml -Text ((New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3) + $ablesetRemote)) -ceq $ablesetRemote) 'installed-remote-tables-carry-ableset'
    Assert ((Get-FohInstalledRemoteToml -Text ((New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3) + $iemRemote)) -ceq $iemRemote) 'installed-remote-tables-carry-iem'
    # ---- the Stream Deck tab (#52): the [companion] table ----
    $wantCompanion = "`r`n[companion]`r`nhost = `"companion.example.org`"`r`nport = 16622`r`n"
    Assert ((Get-FohCompanionToml -Endpoint 'companion.example.org') -ceq $wantCompanion) 'companion-toml-default-port'
    Assert ((Get-FohCompanionToml -Endpoint '10.0.0.7:16700') -ceq "`r`n[companion]`r`nhost = `"10.0.0.7`"`r`nport = 16700`r`n") 'companion-toml-with-a-port'
    Assert ((Get-FohCompanionToml -Endpoint '') -ceq '') 'companion-toml-empty-without-an-endpoint'
    foreach ($bad in @('a b', 'host:', 'host:0', 'host:70000', 'h"st', ':16622', 'host:16622:1', 'a\b')) {
        Assert ((ErrorOf { Get-FohCompanionToml -Endpoint $bad }) -like '*Companion endpoint refused*') "companion-toml-refuses-[$bad]"
    }
    $withBoth = New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3 -Companion $wantCompanion -Remote $gotRemote
    Assert (($withBoth.IndexOf('[companion]') -ge 0) -and ($withBoth.IndexOf('[companion]') -lt $withBoth.IndexOf('[tls]'))) 'companion-table-before-the-remote-tables'
    Assert ((Get-FohInstalledCompanionToml -Text $withBoth) -ceq $wantCompanion) 'installed-companion-table-read-back-before-tls'
    Assert ((Get-FohInstalledRemoteToml -Text $withBoth) -ceq $gotRemote) 'installed-remote-tables-unchanged-by-companion'
    Assert ((Get-FohInstalledCompanionToml -Text ((New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3) + $wantCompanion)) -ceq $wantCompanion) 'installed-companion-table-read-back-at-the-end'
    Assert ((Get-FohInstalledCompanionToml -Text (New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3)) -ceq '') 'installed-companion-none-without-the-table'
    $deckToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Companion $wantCompanion -Remote $gotRemote
    Assert ((Test-FohHubToml -Exe $HubExe -Text $deckToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-companion-table'
    $badDeck = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Companion ($wantCompanion + "columns = 17`r`n")
    Assert ((ErrorOf { Test-FohHubToml -Exe $HubExe -Text $badDeck -Dir $checkDir }) -like '*refused by the hub (exit 2)*columns 17*') 'hub-toml-check-refuses-a-bad-companion-table'
    Assert (@(Get-ChildItem -LiteralPath $checkDir -Force).Count -eq 0) 'hub-toml-check-of-the-companion-table-leaves-no-file'
    # ---- Presenter's stage tab (#90): the [presenter] table ----
    $wantP = "`r`n[presenter]`r`nurl = `"http://10.0.0.9:8080`"`r`n"
    Assert ((Get-FohPresenterToml -Url 'http://10.0.0.9:8080') -ceq $wantP) 'presenter-toml'
    Assert ((Get-FohPresenterToml -Url '') -ceq '') 'presenter-toml-empty-without-an-address'
    foreach ($bad in @('10.0.0.9:8080', 'https://10.0.0.9', 'http://10.0.0.9/"x', 'http://a b')) {
        Assert ((ErrorOf { Get-FohPresenterToml -Url $bad }) -like '*Presenter address refused*') "presenter-toml-refuses-[$bad]"
    }
    $withP = New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3 -Companion $wantCompanion -Presenter $wantP -Remote $gotRemote
    Assert (($withP.IndexOf('[companion]') -lt $withP.IndexOf('[presenter]')) -and ($withP.IndexOf('[presenter]') -lt $withP.IndexOf('[tls]'))) 'presenter-table-after-companion-before-the-remote-tables'
    Assert ((Get-FohInstalledPresenterToml -Text $withP) -ceq $wantP) 'installed-presenter-table-read-back-before-tls'
    Assert ((Get-FohInstalledCompanionToml -Text $withP) -ceq $wantCompanion -and (Get-FohInstalledRemoteToml -Text $withP) -ceq $gotRemote) 'installed-companion-and-remote-tables-unchanged-by-presenter'
    Assert ((Get-FohInstalledPresenterToml -Text ((New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3) + $wantP)) -ceq $wantP) 'installed-presenter-table-read-back-at-the-end'
    Assert ((Get-FohInstalledPresenterToml -Text $withBoth) -ceq '') 'installed-presenter-none-without-the-table'
    $stageToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Presenter $wantP -Remote $gotRemote
    Assert ((Test-FohHubToml -Exe $HubExe -Text $stageToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-presenter-table'
    $namedP = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Presenter (Get-FohPresenterToml -Url 'http://presenter.example.org')
    Assert ((Test-FohHubToml -Exe $HubExe -Text $namedP -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-presenters-name'
    $publicP = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Presenter (Get-FohPresenterToml -Url 'http://8.8.8.8:8080')
    $publicError = ErrorOf { Test-FohHubToml -Exe $HubExe -Text $publicP -Dir $checkDir }
    # .Contains, not -like: [ ] are a wildcard's class.
    Assert (($publicError -like '*refused by the hub (exit 2)*') -and $publicError.Contains('[presenter] url')) 'hub-toml-check-refuses-a-public-presenter-address'
    Assert (@(Get-ChildItem -LiteralPath $checkDir -Force).Count -eq 0) 'hub-toml-check-of-the-presenter-table-leaves-no-file'
    # ---- the Pro-Q 4 screen (#71): an installed [eq] table is kept ----
    $baseToml = New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3
    $wantEq = "`r`n[eq]`r`nbackend = `"windows`"`r`n"
    $withEq = New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3 -Eq $wantEq -Companion $wantCompanion -Remote $gotRemote
    Assert ($withEq -ceq ($baseToml + $wantEq + $wantCompanion + $gotRemote)) 'eq-table-after-the-instances-before-companion-and-tls'
    Assert ((Get-FohInstalledEqToml -Text $withEq) -ceq $wantEq) 'installed-eq-table-read-back-before-companion-and-tls'
    Assert ((Get-FohInstalledCompanionToml -Text $withEq) -ceq $wantCompanion -and (Get-FohInstalledRemoteToml -Text $withEq) -ceq $gotRemote) 'installed-companion-and-remote-tables-unchanged-by-eq'
    # As the deploy rule's steps write it by hand: no blank line before it.
    $byHand = $baseToml + "[eq]`r`nbackend = `"windows`"`r`n" + $wantCompanion + $gotRemote
    Assert ((Get-FohInstalledEqToml -Text $byHand) -ceq $wantEq) 'installed-eq-table-written-by-hand-comes-back-as-written-by-the-install'
    Assert ((Get-FohInstalledEqToml -Text ($byHand.Replace("`r`n", "`n"))) -ceq $wantEq) 'installed-eq-table-with-lf-line-ends'
    Assert ((Get-FohInstalledEqToml -Text ($baseToml + "`r`n[eq]  `r`nbackend = `"windows`"  ")) -ceq $wantEq) 'installed-eq-table-with-trailing-blanks-at-the-end-of-the-file'
    $offEq = "`r`n[eq]`r`n# off until the next probe`r`nbackend = `"off`"`r`n"
    Assert ((Get-FohInstalledEqToml -Text ($baseToml + $offEq + $wantCompanion)) -ceq $offEq) 'installed-eq-table-keeps-its-lines-and-backend-as-they-are'
    # #215: the capture written by hand under it is kept as written.
    $displayEq = "`r`n[eq]`r`nbackend = `"windows`"`r`ncapture = `"wgc-display`"`r`n"
    Assert ((Get-FohInstalledEqToml -Text ($baseToml + $displayEq + $wantCompanion)) -ceq $displayEq) 'installed-eq-table-keeps-its-capture-line'
    $commented = "`r`n[eq] # on since the probe`r`nbackend = `"windows`"`r`n"
    Assert ((Get-FohInstalledEqToml -Text ($baseToml + $commented + $wantCompanion)) -ceq $commented) 'installed-eq-header-with-a-comment-is-kept'
    Assert ((Get-FohInstalledEqToml -Text ($baseToml + "`r`n[eq]")) -ceq "`r`n[eq]`r`n") 'installed-eq-header-ending-the-file-is-kept'
    Assert ((Get-FohInstalledEqToml -Text ($baseToml + $wantCompanion + $gotRemote)) -ceq '') 'installed-eq-none-without-the-table'
    Assert ((Get-FohInstalledEqToml -Text ($baseToml + $gotRemote + $wantEq)) -ceq '') 'installed-eq-after-tls-is-left-to-the-remote-tables'
    Assert ((Get-FohInstalledEqToml -Text ($baseToml + "`r`n[equalizer]`r`nbackend = `"windows`"`r`n")) -ceq '') 'installed-eq-another-table-name-is-not-eq'
    $eqToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Eq $wantEq -Companion $wantCompanion -Remote $gotRemote
    Assert ((Test-FohHubToml -Exe $HubExe -Text $eqToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-eq-table-on-windows'
    $badEq = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Eq "`r`n[eq]`r`nbackend = `"nope`"`r`n"
    Assert ((ErrorOf { Test-FohHubToml -Exe $HubExe -Text $badEq -Dir $checkDir }) -like '*refused by the hub (exit 2)*unknown variant*') 'hub-toml-check-refuses-a-bad-eq-backend'
    # ---- claps from the surface (#220): an installed [claps] table is kept ----
    $wantClaps = "`r`n[claps]`r`nnotes = [52, 57]`r`n"
    $withClaps = New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3 -Eq $wantEq -Companion $wantCompanion -Presenter $wantP -Claps $wantClaps -Remote $gotRemote
    Assert ($withClaps -ceq ($baseToml + $wantEq + $wantCompanion + $wantP + $wantClaps + $gotRemote)) 'claps-table-after-companion-and-presenter-before-tls'
    Assert ((Get-FohInstalledHandTable -Text $withClaps -Name 'claps') -ceq $wantClaps) 'installed-claps-table-read-back-before-tls'
    Assert ((Get-FohInstalledEqToml -Text $withClaps) -ceq $wantEq -and (Get-FohInstalledPresenterToml -Text $withClaps) -ceq $wantP -and (Get-FohInstalledRemoteToml -Text $withClaps) -ceq $gotRemote) 'installed-eq-presenter-and-remote-tables-unchanged-by-claps'
    $clapsByHand = $baseToml + "[claps]`nnotes = [52, 57]  `n" + $gotRemote
    Assert ((Get-FohInstalledHandTable -Text $clapsByHand -Name 'claps') -ceq $wantClaps) 'installed-claps-table-written-by-hand-comes-back-as-written-by-the-install'
    $clapsToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Claps $wantClaps
    Assert ((Test-FohHubToml -Exe $HubExe -Text $clapsToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-claps-table'
    $badClaps = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Claps "`r`n[claps]`r`nnotes = []`r`n"
    $badError = ErrorOf { Test-FohHubToml -Exe $HubExe -Text $badClaps -Dir $checkDir }
    Assert (($badError -like '*refused by the hub (exit 2)*') -and $badError.Contains('[claps] notes')) 'hub-toml-check-refuses-claps-without-a-pitch'
    # ---- the vocal takes (#299): an installed [takes] table, its list over several lines, is kept ----
    $wantTakes = "`r`n[takes]`r`ninstance = `"band`"`r`nswitch = `"TAKES #`"`r`npairs = [`r`n  { vocal = `"Vox 1`", helper = `"Vox 1 REC take`" },`r`n  { vocal = `"Vox 2`", helper = `"Vox 2 REC take`" },`r`n]`r`n"
    $withTakes = New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3 -Eq $wantEq -Claps $wantClaps -Takes $wantTakes -Remote $gotRemote
    Assert ($withTakes -ceq ($baseToml + $wantEq + $wantClaps + $wantTakes + $gotRemote)) 'takes-table-after-claps-before-tls'
    Assert ((Get-FohInstalledHandTable -Text $withTakes -Name 'takes') -ceq $wantTakes) 'installed-takes-table-read-back-before-tls'
    Assert ((Get-FohInstalledHandTable -Text $withTakes -Name 'claps') -ceq $wantClaps -and (Get-FohInstalledRemoteToml -Text $withTakes) -ceq $gotRemote) 'installed-claps-and-remote-tables-unchanged-by-takes'
    $takesToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Takes $wantTakes
    Assert ((Test-FohHubToml -Exe $HubExe -Text $takesToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-takes-table'
    $badTakes = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Takes "`r`n[takes]`r`ninstance = `"band`"`r`nswitch = `"TAKES #`"`r`npairs = []`r`n"
    $badError = ErrorOf { Test-FohHubToml -Exe $HubExe -Text $badTakes -Dir $checkDir }
    Assert (($badError -like '*refused by the hub (exit 2)*') -and $badError.Contains('[takes] pairs')) 'hub-toml-check-refuses-takes-without-a-pair'
    # ---- the recording of the band's mix (#320): an installed [review] table is kept after [takes] ----
    $wantReview = "`r`n[review]`r`ninstance = `"master`"`r`ntrack = `"Band In`"`r`npath = [`r`n  { instance = `"band`", track = `"To Hall`" },`r`n  { instance = `"master`", track = `"Band In`" },`r`n]`r`nsongs = `"band`"`r`nfolder = 'C:\FohmixerReview'`r`n"
    $withReview = New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3 -Claps $wantClaps -Takes $wantTakes -Review $wantReview -Remote $gotRemote
    Assert ($withReview -ceq ($baseToml + $wantClaps + $wantTakes + $wantReview + $gotRemote)) 'review-table-after-takes-before-tls'
    Assert ((Get-FohInstalledHandTable -Text $withReview -Name 'review') -ceq $wantReview) 'installed-review-table-read-back-before-tls'
    Assert ((Get-FohInstalledHandTable -Text $withReview -Name 'takes') -ceq $wantTakes) 'installed-takes-table-unchanged-by-review'
    $reviewToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Review $wantReview
    Assert ((Test-FohHubToml -Exe $HubExe -Text $reviewToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-review-table'
    $badReview = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Review $wantReview.Replace('C:\FohmixerReview', 'review')
    $badError = ErrorOf { Test-FohHubToml -Exe $HubExe -Text $badReview -Dir $checkDir }
    Assert (($badError -like '*refused by the hub (exit 2)*') -and $badError.Contains('[review] folder')) 'hub-toml-check-refuses-a-review-folder-that-is-no-whole-path'
    # ---- what goes on in the hall (#334): an installed [happening] table is kept after [review] ----
    $wantHappening = "`r`n[happening]`r`nspeech = [{ instance = `"master`", label = `"Hand1`" }]`r`nmusic = [`r`n  { instance = `"band`", label = `"PA BAND`" },`r`n]`r`nsongs = `"band`"`r`n"
    $withHappening = New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3 -Takes $wantTakes -Review $wantReview -Happening $wantHappening -Remote $gotRemote
    Assert ($withHappening -ceq ($baseToml + $wantTakes + $wantReview + $wantHappening + $gotRemote)) 'happening-table-after-review-before-tls'
    Assert ((Get-FohInstalledHandTable -Text $withHappening -Name 'happening') -ceq $wantHappening) 'installed-happening-table-read-back-before-tls'
    Assert ((Get-FohInstalledHandTable -Text $withHappening -Name 'review') -ceq $wantReview) 'installed-review-table-unchanged-by-happening'
    $happeningToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Happening $wantHappening
    Assert ((Test-FohHubToml -Exe $HubExe -Text $happeningToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-happening-table'
    $badHappening = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Happening $wantHappening.Replace('songs = "band"', 'songs = "nobody"')
    $badError = ErrorOf { Test-FohHubToml -Exe $HubExe -Text $badHappening -Dir $checkDir }
    Assert (($badError -like '*refused by the hub (exit 2)*') -and $badError.Contains('[happening]')) 'hub-toml-check-refuses-happening-of-an-unknown-live-set'
    # ---- who works in the Ableton sets (#346): an installed [lock] table is kept after [happening] ----
    $wantLock = "`r`n[lock]`r`nurl = `"https://locks.example.org/api/locks`"`r`nwho = `"band/mixer`"`r`nsets = [`r`n  { instance = `"band`", id = `"band-live`" },`r`n  { instance = `"master`", id = `"master-live`" },`r`n]`r`n"
    $withLock = New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3 -Review $wantReview -Happening $wantHappening -Lock $wantLock -Remote $gotRemote
    Assert ($withLock -ceq ($baseToml + $wantReview + $wantHappening + $wantLock + $gotRemote)) 'lock-table-after-happening-before-tls'
    Assert ((Get-FohInstalledHandTable -Text $withLock -Name 'lock') -ceq $wantLock) 'installed-lock-table-read-back-before-tls'
    Assert ((Get-FohInstalledHandTable -Text $withLock -Name 'happening') -ceq $wantHappening) 'installed-happening-table-unchanged-by-lock'
    $lockToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Lock $wantLock
    Assert ((Test-FohHubToml -Exe $HubExe -Text $lockToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-lock-table'
    $badLock = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Lock $wantLock.Replace('instance = "master"', 'instance = "nobody"')
    $badError = ErrorOf { Test-FohHubToml -Exe $HubExe -Text $badLock -Dir $checkDir }
    Assert (($badError -like '*refused by the hub (exit 2)*') -and $badError.Contains('[lock]')) 'hub-toml-check-refuses-the-lock-of-an-unknown-live-set'
    # ---- the preacher's voice in a silent hall (#360): an installed [voice] table is kept after [lock] ----
    $wantVoice = "`r`n[voice]`r`ninstance = `"master`"`r`nmics = [`r`n  { instance = `"master`", track = `"VOICE IN`" },`r`n  { instance = `"band`", track = `"Vox 1 REC take`" },`r`n]`r`nfolder = 'D:\voice'`r`nevents = `"https://rig.example.org/api/events`"`r`nsilence = [`r`n  { anchor = { kind = `"return`", name = `"PA`" } },`r`n  { anchor = { kind = `"track`", name = `"Ceiling`" }, path = `"devices[name=Utility] parameters[name=Mute]`" },`r`n]`r`n"
    $withVoice = New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3 -Happening $wantHappening -Lock $wantLock -Voice $wantVoice -Remote $gotRemote
    Assert ($withVoice -ceq ($baseToml + $wantHappening + $wantLock + $wantVoice + $gotRemote)) 'voice-table-after-lock-before-tls'
    Assert ((Get-FohInstalledHandTable -Text $withVoice -Name 'voice') -ceq $wantVoice) 'installed-voice-table-read-back-before-tls'
    Assert ((Get-FohInstalledHandTable -Text $withVoice -Name 'lock') -ceq $wantLock) 'installed-lock-table-unchanged-by-voice'
    $voiceToml = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Happening $wantHappening -Lock $wantLock -Voice $wantVoice
    Assert ((Test-FohHubToml -Exe $HubExe -Text $voiceToml -Dir $checkDir) -like '*: OK*') 'hub-toml-check-accepts-the-voice-table'
    $badError = ErrorOf { Test-FohHubToml -Exe $HubExe -Text $voiceToml.Replace('VOICE IN', '') -Dir $checkDir }
    Assert (($badError -like '*refused by the hub (exit 2)*') -and $badError.Contains('[voice]')) 'hub-toml-check-refuses-a-voice-without-a-track'
    Assert (@(Get-ChildItem -LiteralPath $checkDir -Force).Count -eq 0) 'hub-toml-check-of-the-eq-table-leaves-no-file'
    # The hosts file keeps its encoding: ANSI (a non-ASCII byte in a comment), UTF-8 with a byte order mark.
    $ansiHosts = Join-Path $base 'hosts-ansi'
    $ansiBytes = [byte[]](@(0x23, 0x20, 0xE9, 0x0D, 0x0A) + [Text.Encoding]::ASCII.GetBytes("127.0.0.1 localhost`r`n"))
    [IO.File]::WriteAllBytes($ansiHosts, $ansiBytes)
    Assert (Set-FohHostsEntry -Path $ansiHosts -Name 'foh.example.org') 'hosts-ansi-entry-written'
    $after = [IO.File]::ReadAllBytes($ansiHosts)
    Assert ((($after[0..($ansiBytes.Length - 1)]) -join ',') -ceq ($ansiBytes -join ',')) 'hosts-ansi-keeps-its-non-ascii-byte'
    $bomHosts = Join-Path $base 'hosts-bom'
    [IO.File]::WriteAllText($bomHosts, "127.0.0.1 localhost`r`n", (New-Object Text.UTF8Encoding $true))
    Assert (Set-FohHostsEntry -Path $bomHosts -Name 'foh.example.org') 'hosts-bom-entry-written'
    $after = [IO.File]::ReadAllBytes($bomHosts)
    Assert ($after[0] -eq 0xEF -and $after[1] -eq 0xBB -and $after[2] -eq 0xBF -and $after[3] -eq 0x31) 'hosts-bom-keeps-one-byte-order-mark'
    Assert (-not (Set-FohHostsEntry -Path $bomHosts -Name 'foh.example.org')) 'hosts-bom-second-run-writes-nothing'
    # cloudflared: a release with --token-file, an older one without, none.
    $cloudflared = Join-Path $base 'cloudflared.cmd'
    [IO.File]::WriteAllText($cloudflared, "@echo off`r`necho    --token value        The Tunnel token.`r`necho    --token-file value   Filepath at which to read the tunnel token.`r`n")
    $oldCloudflared = Join-Path $base 'cloudflared-old.cmd'
    [IO.File]::WriteAllText($oldCloudflared, "@echo off`r`necho    --token value        The Tunnel token.`r`n")
    Assert ((ErrorOf { Test-FohCloudflared -Exe $cloudflared }) -ceq '') 'cloudflared-with-token-file-accepted'
    Assert ((ErrorOf { Test-FohCloudflared -Exe $oldCloudflared }) -like '*too old*') 'cloudflared-without-token-file-refused'
    Assert ((ErrorOf { Test-FohCloudflared -Exe (Join-Path $base 'none.exe') }) -like '*cloudflared not found*') 'cloudflared-missing-refused'
    # The HTTPS port: free, or taken by another program.
    $taken = New-Object Net.Sockets.TcpListener ([Net.IPAddress]::Any, 0)
    $taken.Start()
    try {
        $takenPort = ([Net.IPEndPoint]$taken.LocalEndpoint).Port
        Assert ((ErrorOf { Test-FohPortFree -Port $takenPort -DataDir $data }) -like "*port $takenPort is in use by powershell*") 'https-port-taken-is-refused'
    } finally { $taken.Stop() }
    Assert ((ErrorOf { Test-FohPortFree -Port $takenPort -DataDir $data }) -ceq '') 'https-port-free-is-accepted'
    # The tunnel service under a test name: created, never started, restarted
    # on failure, its command line corrected, read back (removed at the end).
    $svcBin = Get-FohTunnelCommand -Exe $cloudflared -TokenFile (Join-Path $tunnelTest 'tunnel-token') -MetricsPort 20241
    Assert (Set-FohTunnelService -BinPath $svcBin -Name $tunnelSvc -NoStart) 'tunnel-service-created'
    $svc = Get-CimInstance -ClassName Win32_Service -Filter ("Name = '{0}'" -f $tunnelSvc)
    Assert ($svc.PathName -ceq $svcBin -and "$($svc.StartMode)" -eq 'Auto' -and "$($svc.State)" -eq 'Stopped' -and $svc.StartName -eq 'LocalSystem') 'tunnel-service-automatic-localsystem-not-started'
    $failure = (& sc.exe qfailure $tunnelSvc | Out-String)
    Assert (([regex]::Matches($failure, 'RESTART -- Delay = (20000|60000)')).Count -eq 3 -and $failure -match 'RESET_PERIOD \(in seconds\)\s*: 86400') "tunnel-service-restarts-after-a-failure ($failure)"
    Assert (-not (Set-FohTunnelService -BinPath $svcBin -Name $tunnelSvc -NoStart)) 'tunnel-service-second-run-changes-nothing'
    $svcBin2 = Get-FohTunnelCommand -Exe $cloudflared -TokenFile (Join-Path $tunnelTest 'tunnel-token') -MetricsPort 20242
    Assert (Set-FohTunnelService -BinPath $svcBin2 -Name $tunnelSvc -NoStart) 'tunnel-service-command-line-corrected'
    Assert ((Get-FohServicePath -Name $tunnelSvc) -ceq $svcBin2) 'tunnel-service-reads-back-the-new-command-line'

    # ---- the bundle ----
    $out = Join-Path $base 'out'
    New-Item -ItemType Directory -Force -Path $out | Out-Null
    # The Max for Live devices (#151; #210 Listen; #220 Claps; #289 Pilot), built as the bundle job builds them.
    $deviceDir = Join-Path $base 'devices'
    New-Item -ItemType Directory -Force -Path $deviceDir | Out-Null
    $buildAmxd = Join-Path $repo 'live-device\FohMixer-LUFS\build_amxd.py'
    foreach ($patch in @('live-device\FohMixer-LUFS\FohMixer LUFS.maxpat', 'live-device\FohMixer-Meter\FohMixer Meter.maxpat',
            'live-device\FohMixer-Listen\FohMixer Listen.maxpat', 'live-device\FohMixer-Claps\FohMixer Claps.maxpat',
            'live-device\FohMixer-Pilot\FohMixer Pilot.maxpat')) {
        $name = [IO.Path]::GetFileNameWithoutExtension($patch) + '.amxd'
        & python $buildAmxd --patch (Join-Path $repo $patch) --out (Join-Path $deviceDir $name)
        if ($LASTEXITCODE -ne 0) { throw "build_amxd.py failed for $patch ($LASTEXITCODE)" }
    }
    $e = ErrorOf { New-FohBundle -RepoRoot $repo -HubExe $HubExe -TrayExe (Join-Path $base 'no-tray.exe') -DeviceDir $deviceDir -OutDir $out -Sha $sha }
    Assert ($e -like '*the tray*does not exist*') "bundle-refuses-a-missing-tray ($e)"
    $noDevices = Join-Path $base 'no-devices'
    New-Item -ItemType Directory -Force -Path $noDevices | Out-Null
    Copy-Item -LiteralPath (Join-Path $deviceDir 'FohMixer LUFS.amxd') -Destination $noDevices
    $e = ErrorOf { New-FohBundle -RepoRoot $repo -HubExe $HubExe -TrayExe $TrayExe -DeviceDir $noDevices -OutDir $out -Sha $sha }
    Assert ($e -like '*FohMixer Meter.amxd does not exist*') "bundle-refuses-a-missing-device ($e)"
    [IO.File]::WriteAllText((Join-Path $noDevices 'FohMixer Meter.amxd'), '{"patcher": {}}')
    $e = ErrorOf { New-FohBundle -RepoRoot $repo -HubExe $HubExe -TrayExe $TrayExe -DeviceDir $noDevices -OutDir $out -Sha $sha }
    Assert ($e -like '*not a Max device of its kind*FohMixer Meter.amxd*') "bundle-refuses-a-file-that-is-no-device ($e)"
    # (#220) The Claps device must be a MIDI effect: an audio effect's header under its name is refused.
    $wrongKind = Join-Path $base 'wrong-kind'
    New-Item -ItemType Directory -Force -Path $wrongKind | Out-Null
    Copy-Item -LiteralPath (Join-Path $deviceDir 'FohMixer Listen.amxd') -Destination (Join-Path $wrongKind 'FohMixer Claps.amxd')
    $e = ErrorOf { Test-FohAmxd -Path (Join-Path $wrongKind 'FohMixer Claps.amxd') }
    Assert ($e -like '*not a Max device of its kind*FohMixer Claps.amxd*') "a-claps-device-with-an-audio-header-is-refused ($e)"
    Test-FohAmxd -Path (Join-Path $deviceDir 'FohMixer Claps.amxd')
    # (#289) The Pilot device is an audio effect: a MIDI effect's header under its name is refused.
    Copy-Item -LiteralPath (Join-Path $deviceDir 'FohMixer Claps.amxd') -Destination (Join-Path $wrongKind 'FohMixer Pilot.amxd')
    $e = ErrorOf { Test-FohAmxd -Path (Join-Path $wrongKind 'FohMixer Pilot.amxd') }
    Assert ($e -like '*not a Max device of its kind*FohMixer Pilot.amxd*') "a-pilot-device-with-a-midi-header-is-refused ($e)"
    Test-FohAmxd -Path (Join-Path $deviceDir 'FohMixer Pilot.amxd')
    $b1 = New-FohBundle -RepoRoot $repo -HubExe $HubExe -TrayExe $TrayExe -DeviceDir $deviceDir -OutDir $out -Sha $sha
    Assert ((Get-FohSha256 (Join-Path $b1.stage 'fohmixer-tray.exe')) -ceq (Get-FohSha256 $TrayExe)) 'bundle-holds-the-built-tray'
    $v1 = $b1.version
    Assert ($v1 -ceq (Get-FohScriptVersion -Path (Join-Path $repo 'live-script\FohMixer\version.py'))) 'bundle-version-is-the-workspace-version'
    Assert ($b1.name -ceq "fohmixer-windows-$v1-$sha" -and (Test-Path -LiteralPath $b1.zip -PathType Leaf)) 'bundle-named-by-version-and-commit'
    $zip = [IO.Compression.ZipFile]::OpenRead($b1.zip)
    try { $entries = @($zip.Entries | ForEach-Object { $_.FullName }) } finally { $zip.Dispose() }
    foreach ($n in @('VERSION', 'SHA256SUMS', 'fohmixer-hub.exe', 'Install-Fohmixer.ps1', 'FohmixerPc.psm1', 'FohmixerLivePrefs.ps1', 'FohmixerFirewall.ps1', 'FohmixerRemote.ps1', 'Start-FohmixerHub.ps1',
            'Stop-FohmixerHub.ps1', 'FohMixer/__init__.py', 'FohMixer/Config.py', 'FohMixer/version.py', 'FohMixer/transport/server.py',
            'fohmixer-tray.exe', 'FohmixerTray.ps1', 'FohmixerHubProcess.ps1', 'FohmixerTasks.ps1', 'FohmixerHeld.ps1', 'THIRD-PARTY-NOTICES.md',
            'live-device/FohMixer LUFS.amxd', 'live-device/FohMixer Meter.amxd', 'live-device/FohMixer Listen.amxd',
            'live-device/FohMixer Claps.amxd', 'live-device/FohMixer Pilot.amxd')) {
        Assert ($entries -ccontains $n) "bundle-holds-$n"
    }
    foreach ($d in @('FohMixer LUFS.amxd', 'FohMixer Meter.amxd', 'FohMixer Listen.amxd', 'FohMixer Claps.amxd', 'FohMixer Pilot.amxd')) {
        Assert ((Get-FohSha256 (Join-Path $b1.stage "live-device\$d")) -ceq (Get-FohSha256 (Join-Path $deviceDir $d))) "bundle-holds-the-built-$d"
    }
    # The IJG credit jpeg-encoder's licence asks of the shipped hub's documentation (#71).
    $noticeText = [IO.File]::ReadAllText((Join-Path $b1.stage 'THIRD-PARTY-NOTICES.md'))
    Assert ($noticeText.Contains('This software is based in part on the work of the Independent JPEG Group.')) 'bundle-notices-credit-the-ijg'
    Assert (@($entries | Where-Object { $_ -match '(^|/)(__pycache__|logs|tests)/|\.pyc$' }).Count -eq 0) 'bundle-without-tests-caches-or-logs'
    Assert (@($entries | Where-Object { $_.Contains('\') }).Count -eq 0) 'bundle-entries-use-forward-slashes'
    Assert ((Test-FohBundle -Root $b1.stage) -ceq $v1) 'bundle-reads-back-against-its-sums'

    # ---- bad input changes nothing ----
    $none = Join-Path $base 'data-refused'
    # Live does not see a User Library it is not set to (#9: the master user's
    # Library.cfg had <UserLibrary />, so Live never listed FohMixer).
    $noLibrary = Join-Path $base 'prefs-no-user-library'
    New-FakeLiveCfg -Prefs $noLibrary -Version '11.3.35' -UserLibrary $masterLib
    New-FakeLiveCfg -Prefs $noLibrary -Version '12.2' -UserLibrary ''
    $elsewhere = Join-Path $base 'prefs-elsewhere'
    New-FakeLiveCfg -Prefs $elsewhere -Version '12.2' -UserLibrary (Join-Path $base 'Users\band-user\OneDrive\Ableton\User Library')
    $noPrefs = Join-Path $base 'prefs-none'
    New-Item -ItemType Directory -Force -Path $noPrefs | Out-Null
    $refusals = @(
        @{ over = @{ MasterAbletonPrefs = $noLibrary }; says = '*has no User Library set*Settings > Library*'; what = 'a-live-user-without-a-user-library' },
        @{ over = @{ BandAbletonPrefs = $elsewhere }; says = '*uses the User Library*OneDrive*'; what = 'a-user-library-live-does-not-use' },
        @{ over = @{ BandAbletonPrefs = $noPrefs }; says = '*no Library.cfg of Live*'; what = 'a-user-without-live-preferences' },
        @{ over = @{ BandUserLibrary = (Join-Path $base 'Users\nobody\Documents\Ableton\User Library') }; says = "*Live's User Library not found*"; what = 'a-missing-user-library' },
        @{ over = @{ MasterPort = 39181 }; says = '*the ports must differ*'; what = 'two-instances-on-one-port' },
        @{ over = @{ MasterUser = 'band-user' }; says = '*two accounts*'; what = 'one-user-for-both' },
        @{ over = @{ BandUser = 'PC\band' }; says = '*user name refused*'; what = 'a-domain-user-name' },
        @{ over = @{ BundleZip = (Join-Path $base 'missing.zip') }; says = '*bundle not found*'; what = 'a-missing-bundle' })
    $badLayout = Join-Path $base 'bad-layout.json'
    [IO.File]::WriteAllText($badLayout, '{ not json')
    $refusals += @{ over = @{ Layout = $badLayout }; says = '*is not JSON*'; what = 'a-layout-that-is-not-json' }
    foreach ($r in $refusals) {
        $o = $r.over
        $o['DataDir'] = $none
        $res = Invoke-Ps $install (Get-InstallArgs $o)
        Assert ($res.code -ne 0 -and $res.out -like $r.says) "install-refuses-$($r.what)"
        Assert (-not (Test-Path -LiteralPath $none)) "install-refused-$($r.what)-before-any-change"
    }

    # A bundle changed after its sums: refused naming the file, nothing installed.
    $stage3 = Join-Path $base 'stage-tampered'
    [IO.Compression.ZipFile]::ExtractToDirectory($b1.zip, $stage3)
    Add-Content -LiteralPath (Join-Path $stage3 'FohMixer\surface.py') -Value '# changed after the sums'
    $zip3 = Join-Path $base 'tampered.zip'
    [IO.Compression.ZipFile]::CreateFromDirectory($stage3, $zip3)
    $data3 = Join-Path $base 'data-tampered'
    $res = Invoke-Ps $install (Get-InstallArgs @{ BundleZip = $zip3; DataDir = $data3 })
    Assert ($res.code -ne 0 -and $res.out -cmatch 'FohMixer/surface\.py: sha256 [0-9a-f]{64}, SHA256SUMS says [0-9a-f]{64}') 'install-refuses-a-tampered-bundle-naming-the-file'
    Assert (@(Get-ChildItem -LiteralPath (Join-Path $data3 'app') -Force).Count -eq 0 -and
        -not (Test-Path -LiteralPath (Join-Path $data3 'fohmixer-hub.toml'))) 'tampered-bundle-installs-nothing-and-leaves-no-unpack-folder'
    Assert (-not (Test-Path -LiteralPath (Join-Path $bandLib 'Remote Scripts')) -and
        -not (Test-Path -LiteralPath (Join-Path $masterLib 'Remote Scripts'))) 'refused-installs-wrote-no-user-copy'

    # ---- install 1 ----
    $r1 = Invoke-Ps $install (Get-InstallArgs)
    Assert ($r1.code -eq 0) 'install-1-exits-0'
    $appV1 = Join-Path $data "app\$v1"
    Assert (Test-FohSameTree -A $b1.stage -B $appV1) 'install-1-app-folder-is-the-bundle'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'app\current.txt')) -ceq ($appV1 + "`r`n")) 'install-1-current-txt-points-at-the-version'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'fohmixer-hub.toml')) -ceq $wantToml) 'install-1-writes-the-toml'
    # (#71) A first install leaves the Pro-Q 4 screen off: no [eq] table.
    Assert (-not ([IO.File]::ReadAllText((Join-Path $data 'fohmixer-hub.toml'))).Contains('[eq]')) 'install-1-writes-no-eq-table'
    Assert ((Get-FohSha256 (Join-Path $data 'layout.json')) -ceq (Get-FohSha256 $layout)) 'install-1-copies-the-layout'
    $bandCopy = Join-Path $bandLib 'Remote Scripts\FohMixer'
    $masterCopy = Join-Path $masterLib 'Remote Scripts\FohMixer'
    Assert-Copy -Copy $bandCopy -Bundle (Join-Path $appV1 'FohMixer') -Instance 'band' -Port 39181 -What 'install-1-band'
    Assert-Copy -Copy $masterCopy -Bundle (Join-Path $appV1 'FohMixer') -Instance 'master' -Port 39182 -What 'install-1-master'
    # (#151) The audio effects in each user's User Library, where Live's browser lists them (#289: the Pilot too).
    $bandDevices = Join-Path $bandLib 'Presets\Audio Effects\Max Audio Effect'
    $masterDevices = Join-Path $masterLib 'Presets\Audio Effects\Max Audio Effect'
    foreach ($lib in @($bandDevices, $masterDevices)) {
        foreach ($d in @('FohMixer LUFS.amxd', 'FohMixer Meter.amxd', 'FohMixer Listen.amxd', 'FohMixer Pilot.amxd')) {
            $installed = Join-Path $lib $d
            Assert ((Test-Path -LiteralPath $installed -PathType Leaf) -and
                (Get-FohSha256 $installed) -ceq (Get-FohSha256 (Join-Path $appV1 "live-device\$d"))) "install-1-puts-$d-into-each-user-library"
        }
        Assert (@(Get-ChildItem -LiteralPath $lib -File).Count -eq 4) 'install-1-leaves-no-temp-file-beside-the-devices'
    }
    # (#220) The Claps MIDI effect in each user's MIDI effects, alone there.
    foreach ($lib in @($bandLib, $masterLib)) {
        $midi = Join-Path $lib 'Presets\MIDI Effects\Max MIDI Effect'
        $installed = Join-Path $midi 'FohMixer Claps.amxd'
        Assert ((Test-Path -LiteralPath $installed -PathType Leaf) -and
            (Get-FohSha256 $installed) -ceq (Get-FohSha256 (Join-Path $appV1 'live-device\FohMixer Claps.amxd'))) 'install-1-puts-the-claps-device-into-the-midi-effects'
        Assert (@(Get-ChildItem -LiteralPath $midi -File).Count -eq 1) 'install-1-leaves-no-temp-file-beside-the-claps-device'
    }
    Assert ($r1.out -like "*the band user's Max devices in Presets\Audio Effects\Max Audio Effect and Presets\MIDI Effects\Max MIDI Effect (written: FohMixer LUFS.amxd, FohMixer Meter.amxd, FohMixer Listen.amxd, FohMixer Claps.amxd, FohMixer Pilot.amxd)*") 'install-1-says-which-devices-it-wrote'
    # In-process on a library of its own: a changed device is written again, an equal one never, a missing library refused.
    $devLib = Join-Path $base 'devices-lib'
    New-Item -ItemType Directory -Force -Path $devLib | Out-Null
    $w = @(Install-FohUserDevices -Source (Join-Path $appV1 'live-device') -UserLibrary $devLib)
    Assert ($w.Count -eq 5) 'devices-first-run-writes-all-five'
    Assert ((Get-FohDevicePresets -Name 'FohMixer Claps.amxd') -ceq 'Presets\MIDI Effects\Max MIDI Effect' -and
        (Get-FohDevicePresets -Name 'FohMixer Listen.amxd') -ceq 'Presets\Audio Effects\Max Audio Effect' -and
        (Get-FohDevicePresets -Name 'FohMixer Pilot.amxd') -ceq 'Presets\Audio Effects\Max Audio Effect') 'devices-a-midi-effect-goes-to-the-midi-effects'
    Assert (@(Install-FohUserDevices -Source (Join-Path $appV1 'live-device') -UserLibrary $devLib).Count -eq 0) 'devices-second-run-writes-nothing'
    [IO.File]::WriteAllText((Join-Path $devLib 'Presets\Audio Effects\Max Audio Effect\FohMixer Meter.amxd'), 'frozen by hand')
    $w = @(Install-FohUserDevices -Source (Join-Path $appV1 'live-device') -UserLibrary $devLib)
    Assert ($w.Count -eq 1 -and $w[0] -ceq 'FohMixer Meter.amxd') "devices-a-changed-one-is-written-again ($($w -join ', '))"
    # (#151) -Hold (a Live runs): a differing device is held, never replaced; a missing one is still written.
    [IO.File]::WriteAllText((Join-Path $devLib 'Presets\Audio Effects\Max Audio Effect\FohMixer Meter.amxd'), 'loaded by a running Live')
    Remove-Item -LiteralPath (Join-Path $devLib 'Presets\Audio Effects\Max Audio Effect\FohMixer LUFS.amxd')
    $held = [System.Collections.Generic.List[string]]::new()
    $w = @(Install-FohUserDevices -Source (Join-Path $appV1 'live-device') -UserLibrary $devLib -Hold -Held $held)
    Assert ($w.Count -eq 1 -and $w[0] -ceq 'FohMixer LUFS.amxd') "devices-hold-writes-a-missing-one ($($w -join ', '))"
    Assert ($held.Count -eq 1 -and $held[0] -ceq 'FohMixer Meter.amxd') "devices-hold-names-the-held-one ($($held -join ', '))"
    Assert ([IO.File]::ReadAllText((Join-Path $devLib 'Presets\Audio Effects\Max Audio Effect\FohMixer Meter.amxd')) -ceq 'loaded by a running Live') 'devices-hold-leaves-the-loaded-file-alone'
    $w = @(Install-FohUserDevices -Source (Join-Path $appV1 'live-device') -UserLibrary $devLib)
    Assert ($w.Count -eq 1 -and $w[0] -ceq 'FohMixer Meter.amxd') "devices-without-hold-replaces-it ($($w -join ', '))"
    $e = ErrorOf { Install-FohUserDevices -Source (Join-Path $appV1 'live-device') -UserLibrary (Join-Path $base 'no-such-lib') }
    Assert ($e -like "*Live's User Library not found*") "devices-refuse-a-missing-user-library ($e)"

    # ---- the real hub, started and stopped exactly as the tasks do it ----
    $idle = Stop-FohHub -DataDir $data -TaskPath $taskFolder
    Assert (-not $idle.stopped -and $idle.text -ceq 'no hub was running') 'stop-with-no-hub-running-does-nothing'
    $s0 = Invoke-Ps (Join-Path $appV1 'Stop-FohmixerHub.ps1') @('-DataDir', $data)
    Assert ($s0.code -eq 0 -and (Read-FohStopResult -DataDir $data -TimeoutSeconds 1).message -ceq 'no hub running') 'stop-script-with-no-hub-running-reports-code-0'
    Remove-Item -LiteralPath (Join-Path $data 'logs\hub-stop.result.json')
    $launcher = Start-AsTask (Join-Path $appV1 'Start-FohmixerHub.ps1')
    $answer = Wait-FohHubReady -HttpPort 18481 -Version $v1 -TimeoutSeconds 60
    Assert ($answer.version -ceq $v1) "hub-answers-the-bundle-version-on-the-installed-toml ($($answer.version))"
    $hubs = @(Get-FohHubProcess -DataDir $data)
    Assert ($hubs.Count -eq 1 -and $hubs[0].path -eq (Join-Path $appV1 'fohmixer-hub.exe')) 'hub-runs-from-the-version-folder'
    Assert (Test-Path -LiteralPath (Join-Path $data 'secrets') -PathType Container) 'hub-keeps-its-secrets-in-the-data-folder'
    $e = ErrorOf { Stop-FohHub -DataDir $data -TaskPath $taskFolder }
    Assert ($e -like '*fohmixer-hub-stop is missing*') "stop-without-the-stop-task-refuses ($e)"
    Assert (@(Get-FohHubProcess -DataDir $data).Count -eq 1) 'stop-without-the-stop-task-leaves-the-hub-running'
    $stopScript = Join-Path $appV1 'Stop-FohmixerHub.ps1'
    $stopper = Start-AsTask $stopScript
    $stopPs = $null
    try {
        $stopPs = Get-ScriptProcess $stopScript
        Assert ($stopPs.WaitForExit(60000)) 'stop-script-ends'
        # The script's own exit code (conhost drops it): 0xC000013A would be
        # the stop script ended by its own Ctrl-Break before it wrote a result.
        Assert ($stopPs.ExitCode -eq 0) ('stop-script-exits-0-it-is-not-a-target-of-its-own-ctrl-break (exit 0x{0:X8})' -f $stopPs.ExitCode)
        $result = Read-FohStopResult -DataDir $data -TimeoutSeconds 1
        Assert ([int]$result.code -eq 0 -and $result.message -like "Ctrl-Break sent to pid $($hubs[0].pid) *") "stop-script-in-its-own-console-reports-code-0 ($($result.message))"
        Assert ($stopper.WaitForExit(30000)) 'stop-task-console-ends'
        Assert (@(Wait-FohHubExit -DataDir $data -TimeoutSeconds 10).Count -eq 0) 'hub-exits-within-10-s-of-ctrl-break'
        Assert ($launcher.WaitForExit(15000)) 'launcher-ends-with-the-hub'
    } catch {
        Show-StopDiagnostics -DataDir $data -StopPs $stopPs
        throw
    }
    $hubLog = [IO.File]::ReadAllText((Join-Path $data 'logs\hub.out.log'))
    Write-Host $hubLog
    Assert ($hubLog.Contains('Ctrl-Break: stopping') -and $hubLog.Contains('fohmixer-hub stopped')) 'hub-stopped-gracefully-on-ctrl-break'
    Assert (-not $hubLog.Contains([string][char]27)) 'hub-log-without-colour-codes'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'logs\hub-stop.log')) -like "*Ctrl-Break sent to pid $($hubs[0].pid)*") 'stop-log-names-the-pid'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'logs\hub-launch.log')) -like "*pid $($hubs[0].pid) exited with 0*") 'hub-exit-code-0-in-the-launch-log'

    # ---- a hub that dies at work is started again (#360) ----
    Assert (Test-FohHubBack -ExitCode 1 -Seconds 60 -MinSeconds 60) 'a-hub-that-dies-at-work-comes-back'
    Assert (Test-FohHubBack -ExitCode -1073740791 -Seconds 3600 -MinSeconds 60) 'a-hub-that-crashes-comes-back'
    Assert (-not (Test-FohHubBack -ExitCode 0 -Seconds 3600 -MinSeconds 60)) 'a-hub-that-was-stopped-stays-down'
    Assert (-not (Test-FohHubBack -ExitCode 2 -Seconds 59.9 -MinSeconds 60)) 'a-hub-that-refuses-its-config-is-not-tried-for-ever'
    # The launcher itself, over a hub that dies the first time and is stopped the second.
    $diesDir = Join-Path $base 'dies'
    $diesData = Join-Path $base 'dies-data'
    New-Item -ItemType Directory -Force -Path $diesDir, $diesData | Out-Null
    Get-ChildItem -LiteralPath $appV1 -File | Where-Object { $_.Extension -in '.ps1', '.psm1' } | Copy-Item -Destination $diesDir
    Add-Type -OutputType ConsoleApplication -OutputAssembly (Join-Path $diesDir 'fohmixer-hub.exe') -TypeDefinition 'public static class Dies { public static int Main() { string f = System.IO.Path.Combine(System.Environment.GetEnvironmentVariable("FOHMIXER_DATA"), "runs"); System.IO.File.AppendAllText(f, "x"); return System.IO.File.ReadAllText(f).Length == 1 ? 3 : 0; } }'
    $dies = Invoke-Ps (Join-Path $diesDir 'Start-FohmixerHub.ps1') @('-DataDir', $diesData, '-BackAfterSeconds', '0')
    $diesLog = [IO.File]::ReadAllText((Join-Path $diesData 'logs\hub-launch.log'))
    Assert ($dies.code -eq 0 -and [IO.File]::ReadAllText((Join-Path $diesData 'runs')) -ceq 'xx') "launcher-starts-a-hub-that-died-once-more ($($dies.out) $diesLog)"
    Assert ($diesLog -like '*exited with 3*started again*exited with 0*') "launch-log-says-that-the-hub-came-back ($diesLog)"

    # ---- the tray (#39), started and ended exactly as its tasks do it ----
    $idleTray = Stop-FohTray -DataDir $data -TaskPath $taskFolder
    Assert (-not $idleTray.stopped -and $idleTray.text -ceq 'no tray was running') 'tray-stop-with-no-tray-running-does-nothing'
    $trayRun = Get-FohTrayCommand -AppDir $appV1 -DataDir $data
    $trayExit = Get-FohTrayCommand -AppDir $appV1 -DataDir $data -Stop
    Assert ($trayRun.execute -eq (Join-Path $appV1 'fohmixer-tray.exe') -and $trayRun.arguments -ceq ('--data "' + $data + '"')) "tray-command-runs-the-version-folders-tray-on-the-data-folder ($($trayRun.arguments))"
    Assert ($trayExit.execute -eq $trayRun.execute -and $trayExit.arguments -ceq '--exit') 'tray-stop-command-is-a-second-start-with-exit'
    # --exit with no tray running: it has nobody to end and exits at once.
    $mark = (Get-TrayLogText).Length
    $lone = Start-Process -FilePath $trayExit.execute -ArgumentList $trayExit.arguments -WorkingDirectory $data -WindowStyle Hidden -PassThru
    $null = $lone.Handle
    Assert ($lone.WaitForExit(60000)) 'tray-exit-with-no-tray-running-ends'
    Assert ($lone.ExitCode -eq 0) "tray-exit-with-no-tray-running-exits-0 ($($lone.ExitCode))"
    Assert (Wait-TrayLog -Text 'no tray was running; nothing to end' -Since $mark) 'tray-exit-with-no-tray-running-logs-it'
    Assert (@(Get-FohTrayProcess -DataDir $data).Count -eq 0) 'tray-exit-with-no-tray-running-leaves-no-tray'
    # What Windows reads in the exe itself (its build.rs, #323): the name and version it lists a hidden
    # icon by, the drawn icon (a cap's colour in the 32 px one; without an icon it is Windows' own), and
    # the manifest that knows of scaled displays.
    $trayInfo = (Get-Item -LiteralPath $trayRun.execute).VersionInfo
    Assert ($trayInfo.FileDescription -ceq 'fohmixer-tray' -and $trayInfo.FileVersion -ceq $v1) "tray-exe-has-its-name-and-version ($($trayInfo.FileDescription) $($trayInfo.FileVersion))"
    Add-Type -AssemblyName System.Drawing
    $trayIcon = [Drawing.Icon]::ExtractAssociatedIcon($trayRun.execute).ToBitmap()
    Assert ($trayIcon.Width -eq 32 -and $trayIcon.GetPixel(16, 12).ToArgb() -eq [Drawing.Color]::FromArgb(255, 160, 40).ToArgb()) "tray-exe-has-the-drawn-icon ($($trayIcon.Width) px, $($trayIcon.GetPixel(16, 12)))"
    Assert ([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($trayRun.execute)).Contains('>PerMonitorV2, PerMonitor</dpiAwareness>')) 'tray-exe-knows-of-scaled-displays'
    # The installed tray on the installed toml (port 18481; the hub is down now).
    $mark = (Get-TrayLogText).Length
    $trayPs = Start-Process -FilePath $trayRun.execute -ArgumentList $trayRun.arguments -WorkingDirectory $data -WindowStyle Hidden -PassThru
    $null = $trayPs.Handle
    try {
        $deadline = (Get-Date).AddSeconds(30)
        while (@(Get-FohTrayProcess -DataDir $data).Count -eq 0 -and -not $trayPs.HasExited -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 250 }
        $trays = @(Get-FohTrayProcess -DataDir $data)
        Assert ($trays.Count -eq 1 -and $trays[0].path -eq $trayRun.execute -and $trays[0].pid -eq $trayPs.Id) 'tray-runs-from-the-version-folder'
        Assert (Wait-TrayLog -Text 'version_url=http://127.0.0.1:18481/api/version' -Since $mark) 'tray-reads-the-installed-toml'
        Assert (Wait-TrayLog -Text 'the hub does not answer' -Since $mark) 'tray-polls-the-hub-and-logs-it-down'
        Assert (Wait-TrayLog -Text 'the icon is there' -Since $mark) 'tray-icon-is-taken-by-the-bar'
        Assert (Wait-TrayLog -Text 'the icon says over="fohmixer: hub not answering"' -Since $mark) 'tray-icon-says-that-the-hub-does-not-answer'
        # The toml is read again while the tray runs: a public name written in comes into the menu (its
        # Copy URL), and goes with it.
        $trayToml = Join-Path $data 'fohmixer-hub.toml'
        $tomlBytes = [IO.File]::ReadAllBytes($trayToml)
        try {
            [IO.File]::AppendAllText($trayToml, "`r`n[tls]`r`nname = `"foh.example.org`"`r`n")
            Assert (Wait-TrayLog -Text 'public=Some("https://foh.example.org/")' -Since $mark) 'tray-follows-a-public-name-written-into-the-toml'
            $gone = (Get-TrayLogText).Length
        } finally {
            [IO.File]::WriteAllBytes($trayToml, $tomlBytes)
        }
        Assert (Wait-TrayLog -Text 'public=None' -Since $gone) 'tray-follows-a-public-name-taken-out-of-the-toml'
        # A second start without --exit: this session has a tray, so it goes.
        $twin = Start-Process -FilePath $trayRun.execute -ArgumentList $trayRun.arguments -WorkingDirectory $data -WindowStyle Hidden -PassThru
        $null = $twin.Handle
        Assert ($twin.WaitForExit(60000) -and $twin.ExitCode -eq 0) "tray-second-start-ends-by-itself ($($twin.ExitCode))"
        Assert (Wait-TrayLog -Text 'a second start ignored' -Since $mark) 'tray-second-start-says-so'
        $e = ErrorOf { Stop-FohTray -DataDir $data -TaskPath $taskFolder }
        Assert ($e -like '*fohmixer-tray-stop is missing*') "tray-stop-without-the-stop-task-refuses ($e)"
        Assert (@(Get-FohTrayProcess -DataDir $data).Count -eq 1) 'tray-stop-without-the-stop-task-leaves-the-tray-running'
        # The stop task's command: a second start with --exit ends it.
        $second = Start-Process -FilePath $trayExit.execute -ArgumentList $trayExit.arguments -WorkingDirectory $data -WindowStyle Hidden -PassThru
        $null = $second.Handle
        Assert ($second.WaitForExit(60000)) 'tray-second-start-with-exit-ends'
        Assert ($second.ExitCode -eq 0) "tray-second-start-with-exit-exits-0 ($($second.ExitCode))"
        Assert (@(Wait-FohTrayExit -DataDir $data -TimeoutSeconds 10).Count -eq 0) 'tray-exits-within-10-s-of-exit'
        Assert ($trayPs.WaitForExit(5000)) 'tray-process-ends'
        Assert ($trayPs.ExitCode -eq 0) "tray-exits-0-on-exit ($($trayPs.ExitCode))"
        Assert (Wait-TrayLog -Text 'asks this tray to exit' -Since $mark) 'tray-log-names-the-exit-request'
        Assert (Wait-TrayLog -Text 'the tray exits' -Since $mark) 'tray-log-says-it-exits'
    } catch {
        Write-Host "---- tray log (this run) ----`n$((Get-TrayLogText).Substring($mark))"
        throw
    }

    # ---- install 2: the same bundle and parameters write nothing ----
    New-Item -ItemType Directory -Force -Path (Join-Path $bandCopy 'logs') | Out-Null
    [IO.File]::WriteAllText((Join-Path $bandCopy 'logs\FohMixer.log'), "Live's log`n")
    [IO.File]::WriteAllText((Join-Path $bandCopy 'stale.py'), "# not in the bundle`n")
    $watched = @{}
    $watched[$appV1] = $oldApp
    foreach ($p in @($bandCopy, $masterCopy, $bandDevices, $masterDevices, (Join-Path $data 'fohmixer-hub.toml'), (Join-Path $data 'layout.json'), (Join-Path $data 'app\current.txt'))) {
        $watched[$p] = $old
    }
    Set-Stamps $watched
    $r2 = Invoke-Ps $install (Get-InstallArgs)
    Assert ($r2.code -eq 0) 'install-2-exits-0'
    $newer = @(Get-ChangedFiles $watched)
    Assert ($newer.Count -eq 0) "install-2-writes-nothing ($($newer -join ', '))"
    Assert (Test-Path -LiteralPath (Join-Path $bandCopy 'stale.py')) 'install-2-keeps-a-copy-of-the-same-version'

    # ---- install 3: another master port rewrites the master Config.py and the toml only ----
    $r3 = Invoke-Ps $install (Get-InstallArgs @{ MasterPort = 39183 })
    Assert ($r3.code -eq 0) 'install-3-exits-0'
    $newer = @(Get-ChangedFiles $watched | ForEach-Object { $_.Substring($base.Length) }) | Sort-Object
    $wantNewer = @(
        (Join-Path $masterCopy 'Config.py').Substring($base.Length),
        (Join-Path $data 'fohmixer-hub.toml').Substring($base.Length)) | Sort-Object
    Assert (($newer -join ',') -ceq ($wantNewer -join ',')) "install-3-writes-the-master-config-py-and-the-toml-only ($($newer -join ', '))"
    Assert-Copy -Copy $masterCopy -Bundle (Join-Path $appV1 'FohMixer') -Instance 'master' -Port 39183 -What 'install-3-master'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'fohmixer-hub.toml')) -like '*port = 39183*') 'install-3-toml-has-the-new-port'

    # ---- install 4: a new version replaces both copies; Live's logs stay ----
    $v2 = '9.9.9-selftest.2'
    $stage2 = Join-Path $base 'stage-v2'
    [IO.Compression.ZipFile]::ExtractToDirectory($b1.zip, $stage2)
    [IO.File]::WriteAllText((Join-Path $stage2 'VERSION'), "$v2`n")
    $vp = Join-Path $stage2 'FohMixer\version.py'
    [IO.File]::WriteAllText($vp, [regex]::Replace([IO.File]::ReadAllText($vp), '(?m)^VERSION[ \t]*=[^\r\n]*', "VERSION = `"$v2`""))
    $zip2 = Join-Path $base "fohmixer-windows-$v2-$sha.zip"
    New-FohBundleZip -Stage $stage2 -Zip $zip2
    $r4 = Invoke-Ps $install (Get-InstallArgs @{ BundleZip = $zip2; MasterPort = 39183 })
    Assert ($r4.code -eq 0) 'install-4-exits-0'
    $appV2 = Join-Path $data "app\$v2"
    Assert (Test-FohSameTree -A $stage2 -B $appV2) 'install-4-app-folder-is-the-new-bundle'
    Assert (Test-Path -LiteralPath (Join-Path $appV1 'fohmixer-hub.exe')) 'install-4-keeps-the-earlier-version'
    Assert ([IO.File]::ReadAllText((Join-Path $data 'app\current.txt')) -ceq ($appV2 + "`r`n")) 'install-4-current-txt-points-at-the-new-version'
    Assert-Copy -Copy $bandCopy -Bundle (Join-Path $appV2 'FohMixer') -Instance 'band' -Port 39181 -What 'install-4-band'
    Assert-Copy -Copy $masterCopy -Bundle (Join-Path $appV2 'FohMixer') -Instance 'master' -Port 39183 -What 'install-4-master'
    Assert (-not (Test-Path -LiteralPath (Join-Path $bandCopy 'stale.py'))) 'install-4-removes-a-file-the-bundle-dropped'
    Assert ([IO.File]::ReadAllText((Join-Path $bandCopy 'logs\FohMixer.log')) -ceq "Live's log`n") 'install-4-keeps-lives-logs'

    # ---- install 5: remote access (#17), -NoTask (no service in CI), the token on stdin ----
    $dataR = Join-Path $base 'data-remote'
    $hostsR = Join-Path $base 'hosts-remote'
    [IO.File]::WriteAllText($hostsR, "127.0.0.1 localhost`r`n")
    $deskR = Join-Path $base 'desktop-remote'
    New-Item -ItemType Directory -Force -Path $deskR | Out-Null
    $tunnelR = Join-Path $base 'tunnel-remote'
    $remoteOver = @{
        DataDir = $dataR; PublicName = 'foh.example.org'; HttpsPort = 18443
        AccessTeam = 'team.cloudflareaccess.com'; AccessAud = 'aud-1, aud-2'; HostsFile = $hostsR; BandDesktop = $deskR
        TunnelDir = $tunnelR; TunnelMetricsPort = 20299; AbleSetName = 'ableset.example.org'; AbleSetAccessAud = 'aud-a'
        IemUrl = 'https://iem.example.org/'
        # -NoTask registers no service: the fake answers the --token-file check.
        CloudflaredExe = $cloudflared
    }
    $argsR = Get-InstallArgs $remoteOver
    $noneR = Join-Path $base 'data-remote-refused'
    foreach ($r in @(
            # $null removes the argument (powershell.exe -File drops an empty one).
            @{ over = @{ AccessAud = $null }; says = '*-AccessTeam and -AccessAud together*'; what = 'an-access-team-without-its-aud' },
            @{ over = @{ PublicName = 'foh' }; says = '*public name refused*'; what = 'a-bad-public-name' },
            @{ over = @{ HttpsPort = 18481 }; says = '*the ports must differ*'; what = 'https-on-the-http-port' },
            @{ over = @{ BandDesktop = (Join-Path $base 'no-desktop') }; says = "*desktop not found*"; what = 'a-missing-desktop' },
            @{ over = @{ CloudflaredExe = (Join-Path $base 'no-cloudflared.exe') }; says = '*cloudflared not found*'; what = 'a-missing-cloudflared' },
            @{ over = @{ CloudflaredExe = $oldCloudflared }; says = '*too old*'; what = 'a-cloudflared-without-token-file' },
            # AbleSet's name (#90): the hub checks it is the same site; these are refused before.
            @{ over = @{ AbleSetName = 'FOH.example.org' }; says = '*AbleSet needs a name of its own*'; what = 'ablesets-name-equal-to-the-public-name' },
            @{ over = @{ AccessTeam = $null; AccessAud = $null }; says = '*-AbleSetAccessAud needs -AccessTeam*'; what = 'an-ableset-aud-without-an-access-team' },
            @{ over = @{ AbleSetName = $null }; says = '*give -AbleSetName*'; what = 'an-ableset-aud-without-ablesets-name' },
            @{ over = @{ AbleSetName = $null; AbleSetAccessAud = $null; AbleSetTitle = 'Set' }; says = '*give -AbleSetName*'; what = 'an-ableset-title-without-ablesets-name' },
            # iemmixer's page (#166): the hub checks the address; this is refused before.
            @{ over = @{ IemUrl = $null; IemTitle = 'Monitors' }; says = '*give -IemUrl*'; what = 'an-iem-title-without-iems-address' })) {
        $o = $remoteOver.Clone()
        foreach ($k in @($r.over.Keys)) {
            if ($null -eq $r.over[$k]) { $o.Remove($k) } else { $o[$k] = $r.over[$k] }
        }
        $o['DataDir'] = $noneR
        $res = Invoke-PsInput $install ((Get-InstallArgs $o) + '-SetTunnelToken') $fakeToken
        Assert ($res.code -ne 0 -and $res.out -like $r.says) "install-refuses-$($r.what)"
        Assert (-not (Test-Path -LiteralPath $noneR) -and -not (Test-Path -LiteralPath $tunnelR)) "install-refused-$($r.what)-before-any-change"
    }
    $taken = New-Object Net.Sockets.TcpListener ([Net.IPAddress]::Any, 0)
    $taken.Start()
    try {
        $o = $remoteOver.Clone()
        $o['DataDir'] = $noneR
        $o['HttpsPort'] = ([Net.IPEndPoint]$taken.LocalEndpoint).Port
        $res = Invoke-PsInput $install ((Get-InstallArgs $o) + '-SetTunnelToken') $fakeToken
        Assert ($res.code -ne 0 -and $res.out -like '*is in use by*' -and -not (Test-Path -LiteralPath $noneR)) 'install-refuses-a-taken-https-port-before-any-change'
    } finally { $taken.Stop() }
    $res = Invoke-PsInput $install ($argsR + '-SetTunnelToken') 'not-a-token'
    Assert ($res.code -ne 0 -and $res.out -like '*tunnel token refused*' -and -not (Test-Path -LiteralPath $dataR)) 'install-refuses-a-bad-tunnel-token-before-any-change'
    foreach ($o in @(@{ AccessTeam = 'team.cloudflareaccess.com' }, @{ HttpsPort = 8443 }, @{ HostsFile = $hostsR },
            @{ AbleSetName = 'ableset.example.org' }, @{ AbleSetAccessAud = 'aud-a' }, @{ AbleSetTitle = 'Set' },
            @{ IemUrl = 'https://iem.example.org/' }, @{ IemTitle = 'Monitors' })) {
        $o['DataDir'] = $noneR
        $res = Invoke-Ps $install (Get-InstallArgs $o)
        Assert ($res.code -ne 0 -and $res.out -like '*need -PublicName*' -and -not (Test-Path -LiteralPath $noneR)) "install-refuses-$(@($o.Keys | Where-Object { $_ -ne 'DataDir' })[0])-without-a-public-name"
    }

    $r5 = Invoke-PsInput $install ($argsR + '-SetTunnelToken') $fakeToken
    Assert ($r5.code -eq 0) 'install-5-remote-exits-0'
    Assert (-not $r5.out.Contains($fakeToken)) 'install-5-never-prints-the-tunnel-token'
    $tablesR = @{ Name = 'foh.example.org'; HttpsPort = 18443; AccessTeam = 'team.cloudflareaccess.com'
        AccessAud = @('aud-1', 'aud-2'); Tunnel = $true; TunnelMetricsPort = 20299 }
    $wantR = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Remote (Get-FohRemoteToml @tablesR `
        -AbleSetName 'ableset.example.org' -AbleSetAccessAud @('aud-a') -IemUrl 'https://iem.example.org/')
    Assert ([IO.File]::ReadAllText((Join-Path $dataR 'fohmixer-hub.toml')) -ceq $wantR) 'install-5-toml-has-the-remote-tables'
    # Contains, not -like: '[' opens a wildcard character class.
    Assert ($wantR.Contains('ready_url = "http://127.0.0.1:20299/ready"') -and $wantR.Contains('aud = ["aud-1", "aud-2"]') -and
        $wantR.EndsWith("`r`n[ableset]`r`nname = `"ableset.example.org`"`r`naccess_aud = [`"aud-a`"]`r`n$wantIem")) 'install-5-toml-tunnel-audiences-then-ableset-and-iem-last'
    Assert ([IO.File]::ReadAllText($hostsR) -ceq ("127.0.0.1 localhost`r`n" + $hostsBlock2)) 'install-5-maps-both-names-to-this-pc'
    Assert ($r5.out -like '*foh.example.org and ableset.example.org -> 127.0.0.1 in the hosts file*' -and -not $r5.out.Contains('the LAN only')) 'install-5-says-both-names'
    Assert ([IO.File]::ReadAllText((Join-Path $deskR 'fohmixer.url')) -ceq "[InternetShortcut]`r`nURL=https://foh.example.org:18443/`r`n") 'install-5-desktop-shortcut'
    Assert ([IO.File]::ReadAllText((Join-Path $tunnelR 'tunnel-token')) -ceq $fakeToken -and @(Test-FohTunnelDirAcl -Path $tunnelR).Count -eq 0) 'install-5-stores-the-token-for-system-and-administrators'
    # Again without -SetTunnelToken: the stored token keeps the tunnel; nothing changes.
    $watchR = @{}
    foreach ($p in @((Join-Path $dataR 'fohmixer-hub.toml'), $hostsR, (Join-Path $deskR 'fohmixer.url'), (Join-Path $tunnelR 'tunnel-token'))) { $watchR[$p] = $old }
    Set-Stamps $watchR
    $r6 = Invoke-Ps $install $argsR
    Assert ($r6.code -eq 0) 'install-6-remote-again-exits-0'
    $newer = @(Get-ChangedFiles $watchR)
    Assert ($newer.Count -eq 0) "install-6-remote-again-writes-nothing ($($newer -join ', '))"
    # A routine update without -PublicName keeps the installed remote access.
    $r7 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataR })
    Assert ($r7.code -eq 0 -and $r7.out -like '*remote access kept as installed*') 'install-7-without-a-public-name-exits-0'
    $newer = @(Get-ChangedFiles $watchR)
    Assert ($newer.Count -eq 0) "install-7-keeps-the-remote-access ($($newer -join ', '))"
    Assert ([IO.File]::ReadAllText((Join-Path $dataR 'fohmixer-hub.toml')) -ceq $wantR) 'install-7-keeps-the-ableset-and-iem-tables'
    Set-Stamps $watchR
    # ---- install 8: the Stream Deck tab (#52): -CompanionHost writes [companion], an update keeps it ----
    $dataC = Join-Path $base 'data-companion'
    $r8 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataC; CompanionHost = '10.0.0.7:16700' })
    Assert ($r8.code -eq 0) "install-8-companion-exits-0 ($($r8.out))"
    $wantC = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Companion (Get-FohCompanionToml -Endpoint '10.0.0.7:16700')
    Assert ([IO.File]::ReadAllText((Join-Path $dataC 'fohmixer-hub.toml')) -ceq $wantC) 'install-8-toml-has-the-companion-table'
    $r9 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataC })
    Assert ($r9.code -eq 0) 'install-9-without-companion-host-exits-0'
    Assert ([IO.File]::ReadAllText((Join-Path $dataC 'fohmixer-hub.toml')) -ceq $wantC) 'install-9-without-companion-host-keeps-the-table'
    $noneC = Join-Path $base 'data-companion-refused'
    $res = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $noneC; CompanionHost = 'host:0' })
    Assert ($res.code -ne 0 -and $res.out -like '*Companion endpoint refused*' -and -not (Test-Path -LiteralPath $noneC)) 'install-refuses-a-bad-companion-host-before-any-change'
    # ---- install 9b: Presenter's stage tab (#90): -PresenterUrl writes [presenter], an update keeps it ----
    $dataP = Join-Path $base 'data-presenter'
    $rP = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataP; PresenterUrl = 'http://10.0.0.9:8080' })
    Assert ($rP.code -eq 0) "install-9b-presenter-exits-0 ($($rP.out))"
    $wantPT = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Presenter (Get-FohPresenterToml -Url 'http://10.0.0.9:8080')
    Assert ([IO.File]::ReadAllText((Join-Path $dataP 'fohmixer-hub.toml')) -ceq $wantPT) 'install-9b-toml-has-the-presenter-table'
    $rP2 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataP })
    Assert ($rP2.code -eq 0) 'install-9b-without-presenter-url-exits-0'
    Assert ([IO.File]::ReadAllText((Join-Path $dataP 'fohmixer-hub.toml')) -ceq $wantPT) 'install-9b-without-presenter-url-keeps-the-table'
    $noneP = Join-Path $base 'data-presenter-refused'
    $res = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $noneP; PresenterUrl = 'http://8.8.8.8:8080' })
    Assert ($res.code -ne 0 -and $res.out.Contains('[presenter] url') -and -not (Test-Path -LiteralPath (Join-Path $noneP 'fohmixer-hub.toml'))) 'install-refuses-a-public-presenter-address-before-any-change'
    # ---- install 10 (#71): an [eq] table written by hand, as the deploy rule's steps do, is kept ----
    $tomlC = Join-Path $dataC 'fohmixer-hub.toml'
    $instancesEnd = "port = 39182`r`n"
    Assert ($wantC.Contains($instancesEnd + "`r`n[companion]")) 'install-10-the-companion-table-follows-the-instances'
    $handC = $wantC.Replace($instancesEnd, $instancesEnd + "[eq]`r`nbackend = `"windows`"`r`n")
    # Windows PowerShell 5.1's own UTF-8 (Set-Content -Encoding UTF8) has a byte order mark.
    [IO.File]::WriteAllText($tomlC, $handC, (New-Object System.Text.UTF8Encoding $true))
    $r10 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataC })
    Assert ($r10.code -eq 0 -and $r10.out.Contains('the [eq] table kept as installed')) "install-10-with-an-eq-table-exits-0 ($($r10.out))"
    # Kept as the install writes a table: a blank line before it, after the instances, before [companion].
    $wantEqC = $wantC.Replace($instancesEnd, $instancesEnd + "`r`n[eq]`r`nbackend = `"windows`"`r`n")
    Assert ([IO.File]::ReadAllText($tomlC) -ceq $wantEqC) 'install-10-keeps-eq-backend-windows-after-the-instances'
    $watchE = @{}
    $watchE[$tomlC] = $old
    Set-Stamps $watchE
    $r11 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataC })
    Assert ($r11.code -eq 0) 'install-11-again-exits-0'
    $newer = @(Get-ChangedFiles $watchE)
    Assert ($newer.Count -eq 0 -and [IO.File]::ReadAllText($tomlC) -ceq $wantEqC) "install-11-again-keeps-the-eq-table-writing-nothing ($($newer -join ', '))"
    # ---- install 11b (#220): a [claps] table written by hand after [companion] is kept ----
    $wantClapsC = $wantEqC + "`r`n[claps]`r`nnotes = [52, 57]`r`n"
    [IO.File]::WriteAllText($tomlC, $wantClapsC)
    $r11b = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataC })
    Assert ($r11b.code -eq 0 -and $r11b.out.Contains('the [claps] table kept as installed')) "install-11b-with-a-claps-table-exits-0 ($($r11b.out))"
    Assert ([IO.File]::ReadAllText($tomlC) -ceq $wantClapsC) 'install-11b-keeps-the-claps-table-after-companion'
    Assert ($r11b.out -match '"claps":\s*true') 'install-11b-result-says-claps'
    # ---- install 11c (#299): a [takes] table written by hand after it is kept too ----
    $wantTakesC = $wantClapsC + "`r`n[takes]`r`ninstance = `"band`"`r`nswitch = `"TAKES #`"`r`npairs = [`r`n  { vocal = `"Vox 1`", helper = `"Vox 1 REC take`" },`r`n]`r`n"
    [IO.File]::WriteAllText($tomlC, $wantTakesC)
    $r11c = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataC })
    Assert ($r11c.code -eq 0 -and $r11c.out.Contains('the [takes] table kept as installed')) "install-11c-with-a-takes-table-exits-0 ($($r11c.out))"
    Assert ([IO.File]::ReadAllText($tomlC) -ceq $wantTakesC) 'install-11c-keeps-the-takes-table-after-claps'
    Assert ($r11c.out -match '"takes":\s*true') 'install-11c-result-says-takes'
    # ---- install 11d (#320): a [review] table written by hand after it is kept too ----
    $wantReviewC = $wantTakesC + "`r`n[review]`r`ninstance = `"master`"`r`ntrack = `"Band In`"`r`npath = [`r`n  { instance = `"band`", track = `"To Hall`" },`r`n  { instance = `"master`", track = `"Band In`" },`r`n]`r`nsongs = `"band`"`r`nfolder = 'C:\FohmixerReview'`r`n"
    [IO.File]::WriteAllText($tomlC, $wantReviewC)
    $r11d = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataC })
    Assert ($r11d.code -eq 0 -and $r11d.out.Contains('the [review] table kept as installed')) "install-11d-with-a-review-table-exits-0 ($($r11d.out))"
    Assert ([IO.File]::ReadAllText($tomlC) -ceq $wantReviewC) 'install-11d-keeps-the-review-table-after-takes'
    Assert ($r11d.out -match '"review":\s*true') 'install-11d-result-says-review'
    # ---- install 11e (#334): a [happening] table written by hand after it is kept too ----
    $wantHappeningC = $wantReviewC + "`r`n[happening]`r`nspeech = [{ instance = `"master`", label = `"Hand1`" }]`r`nmusic = [{ instance = `"band`", label = `"PA BAND`" }]`r`nsongs = `"band`"`r`n"
    [IO.File]::WriteAllText($tomlC, $wantHappeningC)
    $r11e = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataC })
    Assert ($r11e.code -eq 0 -and $r11e.out.Contains('the [happening] table kept as installed')) "install-11e-with-a-happening-table-exits-0 ($($r11e.out))"
    Assert ([IO.File]::ReadAllText($tomlC) -ceq $wantHappeningC) 'install-11e-keeps-the-happening-table-after-review'
    Assert ($r11e.out -match '"happening":\s*true') 'install-11e-result-says-happening'
    # ---- install 11f (#360): a [voice] table written by hand is kept too ----
    $wantVoiceC = $wantHappeningC + $wantLock + $wantVoice
    [IO.File]::WriteAllText($tomlC, $wantVoiceC)
    $r11f = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataC })
    Assert ($r11f.code -eq 0 -and $r11f.out.Contains('the [voice] table kept as installed')) "install-11f-with-a-voice-table-exits-0 ($($r11f.out))"
    Assert ([IO.File]::ReadAllText($tomlC) -ceq $wantVoiceC) 'install-11f-keeps-the-voice-table-after-lock'
    Assert ($r11f.out -match '"voice":\s*true') 'install-11f-result-says-voice'
    # Back to the toml the later steps expect.
    [IO.File]::WriteAllText($tomlC, $wantEqC)
    # A config the hub refuses stops the install before any change: checked
    # by the new hub itself (the kept [tls] on the new HTTP port included).
    foreach ($r in @(
            # (No '[' in a -like pattern: it opens a character class.)
            @{ remote = $false; over = @{ HttpPort = 18443 }; says = '*port 18443 is the HTTP port*'; what = 'the-kept-https-port-as-the-http-port' },
            # A backslash reaches the hub as given (escaped in the toml), and the hub refuses it. (No quote
            # here: Windows PowerShell 5.1 passes one to powershell.exe unescaped, and it is lost.)
            @{ remote = $true; over = @{ AccessAud = 'aud\x' }; says = '*AUD tag*'; what = 'a-backslash-in-an-aud' },
            @{ remote = $true; over = @{ AccessAud = 'aud-1, aud.2' }; says = '*AUD tag*'; what = 'a-dot-in-an-aud' },
            @{ remote = $true; over = @{ AbleSetName = 'ableset.example.net' }; says = '*(the same site)*'; what = 'a-cross-site-ableset-name' })) {
        $o = @{}
        if ($r.remote) { $o = $remoteOver.Clone() }
        foreach ($k in @($r.over.Keys)) { $o[$k] = $r.over[$k] }
        $o['DataDir'] = $dataR
        $res = Invoke-Ps $install (Get-InstallArgs $o)
        Assert ($res.code -ne 0 -and $res.out -like $r.says) "install-refuses-$($r.what)"
        $newer = @(Get-ChangedFiles $watchR)
        Assert ($newer.Count -eq 0) "install-refused-$($r.what)-before-any-change ($($newer -join ', '))"
        $left = @(Get-ChildItem -LiteralPath (Join-Path $dataR 'app') -Force | Where-Object { $_.Name.StartsWith('.') })
        # (No .Name on the array: an empty one has none under Set-StrictMode.)
        $leftNames = ($left | ForEach-Object { $_.Name }) -join ', '
        Assert ($left.Count -eq 0) "install-refused-$($r.what)-leaves-no-unpacked-bundle-or-check-file ($leftNames)"
    }
    # ---- the checking hub's image held (#250): Test-FohmixerHeld.ps1 ----
    . (Join-Path $here 'Test-FohmixerHeld.ps1')

    # ---- installs 12 and 13 (#90): AbleSet's name for the LAN only, then taken out (the rollback) ----
    $o = $remoteOver.Clone()
    $o.Remove('AbleSetAccessAud')
    $r12 = Invoke-Ps $install (Get-InstallArgs $o)
    Assert ($r12.code -eq 0 -and $r12.out -like "*AbleSet's name ableset.example.org without -AbleSetAccessAud: the LAN only*") 'install-12-ableset-for-the-lan-only-says-so'
    $want12 = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Remote (Get-FohRemoteToml @tablesR -AbleSetName 'ableset.example.org' -IemUrl 'https://iem.example.org/')
    Assert ([IO.File]::ReadAllText((Join-Path $dataR 'fohmixer-hub.toml')) -ceq $want12) 'install-12-toml-ableset-without-access-aud'
    Assert ([IO.File]::ReadAllText($hostsR) -ceq ("127.0.0.1 localhost`r`n" + $hostsBlock2)) 'install-12-hosts-block-keeps-both-names'
    $o.Remove('AbleSetName')
    $r13 = Invoke-Ps $install (Get-InstallArgs $o)
    Assert ($r13.code -eq 0) 'install-13-without-ablesets-name-exits-0'
    $want13 = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Remote (Get-FohRemoteToml @tablesR -IemUrl 'https://iem.example.org/')
    Assert ([IO.File]::ReadAllText((Join-Path $dataR 'fohmixer-hub.toml')) -ceq $want13) 'install-13-removes-the-ableset-table'
    Assert ([IO.File]::ReadAllText($hostsR) -ceq ("127.0.0.1 localhost`r`n" + $hostsBlock)) 'install-13-hosts-block-back-to-the-public-name'
    # iemmixer's page (#166): taken out as AbleSet's, with -PublicName and without -IemUrl.
    $o.Remove('IemUrl')
    $r13b = Invoke-Ps $install (Get-InstallArgs $o)
    Assert ($r13b.code -eq 0) 'install-13b-without-iems-address-exits-0'
    $want13b = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -Remote (Get-FohRemoteToml @tablesR)
    Assert ([IO.File]::ReadAllText((Join-Path $dataR 'fohmixer-hub.toml')) -ceq $want13b) 'install-13b-removes-the-iem-table'

    # ---- the MBC PC and the FOH install's link (#184 PR D): Test-FohmixerMbc.ps1 ----
    . (Join-Path $here 'Test-FohmixerMbc.ps1')

    # ---- the tasks, registered for this user in a test folder (never started) ----
    Register-FohHubTasks -AppDir $appV1 -DataDir $data -User $me -TaskPath $taskFolder
    $system = Join-Path $env:SystemRoot 'System32'
    $conhost = Join-Path $system 'conhost.exe'
    $ps = Join-Path $system 'WindowsPowerShell\v1.0\powershell.exe'
    foreach ($n in @('fohmixer-hub', 'fohmixer-hub-stop')) {
        $t = Get-ScheduledTask -TaskPath $taskFolder -TaskName $n
        $st = $t.Settings
        Assert ("$($t.Principal.LogonType)" -eq 'Interactive' -and "$($t.Principal.RunLevel)" -eq 'Limited') "task-$n-interactive-limited"
        Assert ($st.ExecutionTimeLimit -eq 'PT0S' -and "$($st.MultipleInstances)" -eq 'IgnoreNew') "task-$n-no-time-limit-ignorenew"
        Assert (-not $st.AllowHardTerminate) "task-$n-never-ended-hard"
        Assert (-not $st.DisallowStartIfOnBatteries -and -not $st.StopIfGoingOnBatteries -and -not $st.IdleSettings.StopOnIdleEnd -and $st.Priority -eq 4) "task-$n-no-battery-or-idle-stop-normal-priority"
        Assert ($t.Actions[0].Execute -eq $conhost -and $t.Actions[0].WorkingDirectory -eq $data) "task-$n-runs-in-a-headless-console-in-the-data-folder"
        Assert ("$($t.State)" -ne 'Running') "task-$n-not-started"
    }
    $h = Get-ScheduledTask -TaskPath $taskFolder -TaskName 'fohmixer-hub'
    $wantArgs = '--headless "{0}" -NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File "{1}" -DataDir "{2}"'
    Assert ($h.Actions[0].Arguments -ceq ($wantArgs -f $ps, (Join-Path $appV1 'Start-FohmixerHub.ps1'), $data)) "task-hub-runs-the-launcher ($($h.Actions[0].Arguments))"
    Assert (@($h.Triggers).Count -eq 1 -and $h.Triggers[0].CimClass.CimClassName -eq 'MSFT_TaskLogonTrigger' -and
        (Get-FohSid ([string]$h.Triggers[0].UserId)) -ceq $meSid) 'task-hub-starts-at-the-users-logon'
    Assert ($h.Settings.RestartCount -eq 3 -and $h.Settings.RestartInterval -eq 'PT1M') 'task-hub-restarts-after-a-failed-start-3x1min'
    $st = Get-ScheduledTask -TaskPath $taskFolder -TaskName 'fohmixer-hub-stop'
    Assert ($st.Actions[0].Arguments -ceq ($wantArgs -f $ps, (Join-Path $appV1 'Stop-FohmixerHub.ps1'), $data)) 'task-stop-runs-the-stop-script'
    Assert ($null -eq $st.Triggers -or @($st.Triggers).Count -eq 0) 'task-stop-has-no-trigger'
    Assert ($st.Settings.RestartCount -eq 0) 'task-stop-never-restarts'
    # The tray's two tasks (#39): the same settings, the tray exe itself as the action.
    Register-FohTrayTasks -AppDir $appV1 -DataDir $data -User $me -TaskPath $taskFolder
    foreach ($n in @('fohmixer-tray', 'fohmixer-tray-stop')) {
        $t = Get-ScheduledTask -TaskPath $taskFolder -TaskName $n
        $st = $t.Settings
        Assert ("$($t.Principal.LogonType)" -eq 'Interactive' -and "$($t.Principal.RunLevel)" -eq 'Limited') "task-$n-interactive-limited"
        Assert ($st.ExecutionTimeLimit -eq 'PT0S' -and "$($st.MultipleInstances)" -eq 'IgnoreNew') "task-$n-no-time-limit-ignorenew"
        Assert (-not $st.AllowHardTerminate) "task-$n-never-ended-hard"
        Assert ($t.Actions[0].Execute -eq (Join-Path $appV1 'fohmixer-tray.exe') -and $t.Actions[0].WorkingDirectory -eq $data) "task-$n-runs-the-tray-in-the-data-folder"
        Assert ("$($t.State)" -ne 'Running') "task-$n-not-started"
    }
    $tt = Get-ScheduledTask -TaskPath $taskFolder -TaskName 'fohmixer-tray'
    Assert ($tt.Actions[0].Arguments -ceq ('--data "' + $data + '"')) "task-tray-names-the-data-folder ($($tt.Actions[0].Arguments))"
    Assert (@($tt.Triggers).Count -eq 1 -and $tt.Triggers[0].CimClass.CimClassName -eq 'MSFT_TaskLogonTrigger' -and
        (Get-FohSid ([string]$tt.Triggers[0].UserId)) -ceq $meSid) 'task-tray-starts-at-the-users-logon'
    Assert ($tt.Settings.RestartCount -eq 3 -and $tt.Settings.RestartInterval -eq 'PT1M') 'task-tray-restarts-after-a-failed-start-3x1min'
    $ts = Get-ScheduledTask -TaskPath $taskFolder -TaskName 'fohmixer-tray-stop'
    Assert ($ts.Actions[0].Arguments -ceq '--exit') 'task-tray-stop-is-a-second-start-with-exit'
    Assert ($null -eq $ts.Triggers -or @($ts.Triggers).Count -eq 0) 'task-tray-stop-has-no-trigger'
    Assert ($ts.Settings.RestartCount -eq 0) 'task-tray-stop-never-restarts'
    Register-FohHubTasks -AppDir $appV2 -DataDir $data -User $me -TaskPath $taskFolder
    Register-FohTrayTasks -AppDir $appV2 -DataDir $data -User $me -TaskPath $taskFolder
    Assert (@(Get-ScheduledTask -TaskPath $taskFolder).Count -eq 4) 'tasks-updated-in-place-by-the-next-install'
    $h = Get-ScheduledTask -TaskPath $taskFolder -TaskName 'fohmixer-hub'
    Assert ($h.Actions[0].Arguments -ceq ($wantArgs -f $ps, (Join-Path $appV2 'Start-FohmixerHub.ps1'), $data)) 'task-hub-runs-the-new-version'
    $tt = Get-ScheduledTask -TaskPath $taskFolder -TaskName 'fohmixer-tray'
    Assert ($tt.Actions[0].Execute -eq (Join-Path $appV2 'fohmixer-tray.exe')) 'task-tray-runs-the-new-version'

    # ---- the firewall rule, as a disabled test rule ----
    Assert (Set-FohFirewallRule -Port 18481 -Name $fwName -Disabled) 'firewall-rule-created'
    $fr = Get-NetFirewallRule -Name $fwName
    $pf = $fr | Get-NetFirewallPortFilter
    Assert ("$($fr.Direction)" -eq 'Inbound' -and "$($fr.Action)" -eq 'Allow' -and "$($fr.Enabled)" -eq 'False' -and
        "$($pf.Protocol)" -eq 'TCP' -and "$(@($pf.LocalPort))" -eq '18481') 'firewall-rule-inbound-tcp-on-the-http-port'
    Assert ((((@("$($fr.Profile)" -split ',\s*') | Sort-Object)) -join ',') -eq 'Domain,Private') 'firewall-rule-on-the-domain-and-private-profiles'
    Assert (-not (Set-FohFirewallRule -Port 18481 -Name $fwName -Disabled)) 'firewall-rule-second-run-changes-nothing'
    Set-NetFirewallRule -Name $fwName -LocalPort 18482
    Assert ((Set-FohFirewallRule -Port 18481 -Name $fwName -Disabled) -and "$(@(($fr | Get-NetFirewallPortFilter).LocalPort))" -eq '18481') 'firewall-rule-drift-is-repaired'

    # ---- the data folder's DACL ----
    $aclDir = Join-Path $base 'acl'
    New-Item -ItemType Directory -Force -Path (Join-Path $aclDir 'secrets') | Out-Null
    [IO.File]::WriteAllText((Join-Path $aclDir 'secrets\key'), 'x')
    Set-FohDataDirAcl -Path $aclDir -User $me
    Assert (@(Test-FohDataDirAcl -Path $aclDir -User $me).Count -eq 0) 'dacl-reads-back'
    $below = Get-Acl -LiteralPath (Join-Path $aclDir 'secrets\key')
    $sids = @($below.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]) | Where-Object { $_.IsInherited } |
            ForEach-Object { $_.IdentityReference.Value } | Sort-Object)
    Assert (($sids -join ',') -ceq ((@('S-1-5-18', 'S-1-5-32-544', $meSid) | Sort-Object) -join ',')) "dacl-inherited-by-the-files-below ($($sids -join ','))"
    $acl = [IO.Directory]::GetAccessControl($aclDir)
    $acl.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule((New-Object Security.Principal.SecurityIdentifier 'S-1-5-32-545'),
        [Security.AccessControl.FileSystemRights]::ReadAndExecute, [Security.AccessControl.InheritanceFlags]'ContainerInherit, ObjectInherit',
        [Security.AccessControl.PropagationFlags]::None, [Security.AccessControl.AccessControlType]::Allow)))
    [IO.Directory]::SetAccessControl($aclDir, $acl)
    Assert ((@(Test-FohDataDirAcl -Path $aclDir -User $me) -join '; ') -like '*a rule for S-1-5-32-545*') 'dacl-read-back-reports-another-users-rule'
} finally {
    # A hub still running after a failure above is asked to stop once more, never ended.
    try {
        if (Test-Path -LiteralPath $data) {
            if (@(Get-FohHubProcess -DataDir $data).Count -gt 0) {
                $ErrorActionPreference = 'Continue'
                & powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File (Join-Path $here 'Stop-FohmixerHub.ps1') -DataDir $data
                $left = @(Wait-FohHubExit -DataDir $data -TimeoutSeconds 10)
                if ($left.Count -gt 0) { Write-Host "cleanup: a hub still runs (pid $($left[0].pid)); not ended by force" }
                $ErrorActionPreference = 'Stop'
            }
        }
    } catch { Write-Host "cleanup: hub ($($_.Exception.Message))" }
    # A tray still running after a failure above is asked to exit once more (--exit), never ended.
    try {
        if (Test-Path -LiteralPath $data) {
            foreach ($t in @(Get-FohTrayProcess -DataDir $data)) {
                $bye = Start-Process -FilePath $t.path -ArgumentList '--exit' -WindowStyle Hidden -PassThru
                $null = $bye.WaitForExit(30000)
            }
            $left = @(Wait-FohTrayExit -DataDir $data -TimeoutSeconds 10)
            if ($left.Count -gt 0) { Write-Host "cleanup: a tray still runs (pid $($left[0].pid)); not ended by force" }
        }
    } catch { Write-Host "cleanup: tray ($($_.Exception.Message))" }
    foreach ($tf in @($taskFolder, $clashFolder)) {
        try {
            $inFolder = @(Get-ScheduledTask | Where-Object { $_.TaskPath -eq $tf })
            foreach ($t in $inFolder) {
                Unregister-ScheduledTask -TaskPath $tf -TaskName $t.TaskName -Confirm:$false
            }
            if ($inFolder.Count -gt 0) {
                $sch = New-Object -ComObject 'Schedule.Service'
                $sch.Connect()
                $sch.GetFolder('\').DeleteFolder($tf.Trim('\'), 0)
            }
        } catch { Write-Host "cleanup: task folder $tf ($($_.Exception.Message))" }
    }
    try {
        if ($null -ne (Get-FohFirewallRule -Name $fwName)) { Remove-NetFirewallRule -Name $fwName }
    } catch { Write-Host "cleanup: firewall rule $fwName ($($_.Exception.Message))" }
    try {
        if ($null -ne (Get-FohServicePath -Name $tunnelSvc)) {
            & sc.exe delete $tunnelSvc | Out-Null
            if ($LASTEXITCODE -ne 0) { Write-Host "cleanup: sc.exe delete $tunnelSvc exited $LASTEXITCODE" }
        }
    } catch { Write-Host "cleanup: service $tunnelSvc ($($_.Exception.Message))" }
    try {
        if ($clashSid) { Remove-LocalUser -SID (New-Object Security.Principal.SecurityIdentifier $clashSid) }
    } catch { Write-Host "cleanup: the local user $clashSid ($($_.Exception.Message))" }
    try { Remove-Item -LiteralPath $base -Recurse -Force } catch { Write-Host "cleanup: $base ($($_.Exception.Message))" }
}
Write-Host 'Test-Fohmixer: all passed'
