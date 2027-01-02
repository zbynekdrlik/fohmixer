#Requires -Version 5.1
# Self-test of the mixers that are no Live (#379, #385, FohmixerMixers.ps1),
# dot-sourced by Test-Fohmixer.ps1 inside its try (its helpers and variables:
# Assert, ErrorOf, Invoke-Ps, Get-InstallArgs, $install, $HubExe, $checkDir,
# $dataR). Covered:
# - the instance mbc (-MbcMixer): written after the band and master
#   instances, read back from an installed toml (never after [tls]), checked
#   by the hub, kept by an update without -MbcMixer, and a table written by
#   hand at the end (the FOH PC's [autotune]) kept by both;
# - a mixer in turn with the master Live (-MasterMixer): written beside its
#   port (#390), kept by an update, also from the way before, where it stood in
#   the port's place, and taken out again with `live`;
# - an address the hub refuses, and an installed link to another hub (the way
#   before #379): refused before any change, with what to write instead.
Set-StrictMode -Version Latest

# ---- the instance mbc (#379) ----
$mixer = 'http://10.0.0.5:8490'
$wantMixer = "`r`n[[instances]]`r`nname = `"mbc`"`r`nmixer = `"$mixer`"`r`n"
Assert ((Get-FohMbcMixerToml -Mixer $mixer) -ceq $wantMixer) 'mbc-mixer-toml'
foreach ($bad in @('ws://10.0.0.5:39201', 'https://10.0.0.5:8490', 'http://10.0.0.5 :8490', 'http://"x":1', 'http://a\b:1', '10.0.0.5:8490')) {
    Assert ((ErrorOf { Get-FohMbcMixerToml -Mixer $bad }) -like '*MBC mixer refused*(http://<address>:<port>)*') "mbc-mixer-toml-refuses-[$bad]"
}
$withMixer = New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3 -MbcMixerToml $wantMixer -Eq "`r`n[eq]`r`nbackend = `"windows`"`r`n"
Assert ($withMixer.Contains("port = 3`r`n" + $wantMixer + "`r`n[eq]")) 'mbc-mixer-after-the-local-instances-before-eq'
Assert ((Get-FohInstalledMbcMixerToml -Text $withMixer) -ceq $wantMixer) 'mbc-installed-mixer-read-back'
Assert ((Get-FohInstalledMbcMixerToml -Text (New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3)) -ceq '') 'mbc-installed-mixer-none-without-one'
Assert ((Get-FohInstalledMbcMixerToml -Text ((New-FohHubToml -HttpPort 1 -BandPort 2 -MasterPort 3) + "`r`n[tls]`r`nname = `"x`"`r`n" + $wantMixer)) -ceq '') 'mbc-installed-mixer-never-after-tls'
$fohMixer = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -MbcMixerToml $wantMixer
Assert ((Test-FohHubToml -Exe $HubExe -Text $fohMixer -Dir $checkDir) -like '*: OK*') 'mbc-hub-toml-check-accepts-the-mixer'

# ---- a mixer in turn with the master Live (#385, #390) ----
$hall = 'http://127.0.0.1:8500'
$fohHall = New-FohHubToml -HttpPort 18481 -BandPort 39181 -MasterPort 39182 -MbcMixerToml $wantMixer -MasterMixer $hall
$masterLive = "name = `"master`"`r`nport = 39182`r`n"
Assert ($fohHall -ceq $fohMixer.Replace($masterLive, $masterLive + "mixer = `"$hall`"`r`n") -and $fohHall -cne $fohMixer) 'master-mixer-stands-beside-the-port'
Assert ((Test-FohHubToml -Exe $HubExe -Text $fohHall -Dir $checkDir) -like '*: OK*') 'master-mixer-hub-toml-check-accepts-it'
Assert ((Get-FohInstalledMasterMixer -Text $fohHall) -ceq $hall) 'master-mixer-read-back'
$fohHallBefore = $fohHall.Replace("port = 39182`r`n", '')
Assert ($fohHallBefore -cne $fohHall -and (Get-FohInstalledMasterMixer -Text $fohHallBefore) -ceq $hall) 'master-mixer-read-back-without-a-port'
Assert ((Get-FohInstalledMbcMixerToml -Text $fohHall) -ceq $wantMixer) 'master-mixer-is-not-the-instance-mbc'
Assert ((Get-FohInstalledMasterMixer -Text $fohMixer) -ceq '') 'master-mixer-none-with-a-live'
foreach ($bad in @('https://127.0.0.1:8500', 'http://a b:1', 'http://"x":1', 'http://a\b:1', 'Live', '127.0.0.1:8500')) {
    Assert ((ErrorOf { Resolve-FohMasterMixer -DataDir $checkDir -MasterMixer $bad }) -like '*master mixer refused*') "master-mixer-refuses-[$bad]"
}

# ---- the installs: written, kept by an update, the PC's own tables kept ----
$tomlR = Join-Path $dataR 'fohmixer-hub.toml'
$autotune = "`r`n[autotune]`r`nengage_delay_ms = 1000`r`n"
$beforeR = [IO.File]::ReadAllText($tomlR) + $autotune
[IO.File]::WriteAllText($tomlR, $beforeR)
$x1 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataR; MbcMixer = $mixer })
Assert ($x1.code -eq 0) "mixers-install-1-with-the-mbc-mixer-exits-0 ($($x1.out))"
$wantR1 = $beforeR.Replace("port = 39182`r`n", "port = 39182`r`n" + $wantMixer)
Assert ($wantR1 -cne $beforeR -and [IO.File]::ReadAllText($tomlR) -ceq $wantR1) 'mixers-install-1-toml-has-the-mbc-mixer-and-keeps-autotune'
$x2 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataR })
Assert ($x2.code -eq 0 -and [IO.File]::ReadAllText($tomlR) -ceq $wantR1) 'mixers-install-2-keeps-the-mbc-mixer-and-autotune'
# A mixer in turn with the master Live (#385, #390), kept by an update, and taken out again.
$x3 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataR; MasterMixer = $hall })
Assert ($x3.code -eq 0) "mixers-install-3-with-a-master-mixer-exits-0 ($($x3.out))"
$wantR3 = $wantR1.Replace($masterLive, $masterLive + "mixer = `"$hall`"`r`n")
Assert ($wantR3 -cne $wantR1 -and [IO.File]::ReadAllText($tomlR) -ceq $wantR3) 'mixers-install-3-toml-has-the-mixer-beside-the-masters-port'
$x4 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataR })
Assert ($x4.code -eq 0 -and [IO.File]::ReadAllText($tomlR) -ceq $wantR3) 'mixers-install-4-keeps-the-master-mixer'
# An install of 2.22 had the mixer in the port's place: an update gives the Live its port back.
[IO.File]::WriteAllText($tomlR, $wantR3.Replace("port = 39182`r`n", ''))
$x4b = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataR })
Assert ($x4b.code -eq 0 -and [IO.File]::ReadAllText($tomlR) -ceq $wantR3) 'mixers-install-4b-puts-the-port-beside-the-master-mixer'
$x5 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataR; MasterMixer = 'live' })
Assert ($x5.code -eq 0 -and [IO.File]::ReadAllText($tomlR) -ceq $wantR1) 'mixers-install-5-has-the-master-live-alone'
$x6 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataR; MbcMixer = 'http://10.0.0.5:0' })
Assert ($x6.code -ne 0 -and [IO.File]::ReadAllText($tomlR) -ceq $wantR1) 'mixers-install-refuses-an-address-the-hub-refuses-before-any-change'
# An installed link to another hub (#184, over with #379): never dropped in
# silence; the new hub refuses it, and -MbcMixer puts the mixer in its place.
$linkedR = $wantR1.Replace("mixer = `"$mixer`"", 'link = "ws://10.0.0.5:39201"')
[IO.File]::WriteAllText($tomlR, $linkedR)
$x7 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataR })
Assert ($linkedR -cne $wantR1 -and $x7.code -ne 0 -and $x7.out.Contains('link leads to another hub') -and $x7.out.Contains('write mixer =')) 'mixers-install-7-refuses-an-installed-link-and-says-what-to-write'
Assert ([IO.File]::ReadAllText($tomlR) -ceq $linkedR) 'mixers-install-7-refused-before-any-change'
$x8 = Invoke-Ps $install (Get-InstallArgs @{ DataDir = $dataR; MbcMixer = $mixer })
Assert ($x8.code -eq 0 -and [IO.File]::ReadAllText($tomlR) -ceq $wantR1) 'mixers-install-8-puts-the-mixer-in-the-links-place'
