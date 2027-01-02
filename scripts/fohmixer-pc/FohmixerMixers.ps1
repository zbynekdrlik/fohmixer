#Requires -Version 5.1
# The mixers that are no Live (#379, #385) in the hub's toml, dot-sourced by
# FohmixerPc.psm1 and shipped in the bundle next to it. Windows PowerShell
# 5.1, ASCII only.
# - The instance mbc, smixer on the mixing computer (Get-FohMbcMixerToml,
#   Resolve-FohMbcMixer): written with -MbcMixer, kept by an update without it.
# - A mixer in turn with the master Live (Resolve-FohMasterMixer): the same way
#   with -MasterMixer, beside the Live's port (#390).
# The hub checks an address (config check: config::is_mixer_url); here only
# what could break the TOML line is refused. No site value lives here: the
# addresses come as parameters.

function Test-FohMixerAddress {
    # Whether $Mixer can stand in the toml as a mixer's address.
    param([Parameter(Mandatory)][AllowEmptyString()][string]$Mixer)
    return ($Mixer -cmatch '\Ahttp://[^\s"\\]+\z')
}

function Get-FohMbcMixerToml {
    # The [[instances]] table of the instance mbc (CRLF lines), the mixer at
    # $Mixer.
    param([Parameter(Mandatory)][string]$Mixer)
    if (-not (Test-FohMixerAddress $Mixer)) { throw "MBC mixer refused: [$Mixer] (http://<address>:<port>)" }
    $lines = @('', '[[instances]]', 'name = "mbc"', ('mixer = "{0}"' -f $Mixer))
    return (($lines -join "`r`n") + "`r`n")
}

function Get-FohInstalledMbcMixerToml {
    # The tables of an installed fohmixer-hub.toml's text that hold an
    # instance beside band and master: each from the line end before it to
    # the next table, as it is (the new hub checks it, so an address of an
    # older way is refused before any change and not lost in silence); looked
    # for only before [tls] (from there on the text is the remote tables,
    # kept or rewritten as a whole); '' without one.
    param([Parameter(Mandatory)][AllowEmptyString()][string]$Text)
    $head = $Text
    $tls = [regex]::Match($Text, '\r?\n\[tls\]\r?\n')
    if ($tls.Success) { $head = $Text.Substring(0, $tls.Index) }
    $out = ''
    foreach ($m in [regex]::Matches($head, '(?s)\r?\n\[\[instances\]\]\r?\n.*?(?=\r?\n\[|\z)')) {
        if ($m.Value -cnotmatch '(?m)^name[ \t]*=[ \t]*"(band|master)"') { $out += $m.Value }
    }
    return $out
}

function Resolve-FohMbcMixer {
    # The install's instance mbc, checked before any change: -MbcMixer's when
    # given, else the installed toml's as it is (a routine update keeps it),
    # else ''.
    param([Parameter(Mandatory)][string]$DataDir, [AllowEmptyString()][string]$MbcMixer = '')
    if ($MbcMixer) { return (Get-FohMbcMixerToml -Mixer $MbcMixer) }
    $toml = Join-Path (Resolve-FohPath $DataDir) 'fohmixer-hub.toml'
    if (-not (Test-Path -LiteralPath $toml -PathType Leaf)) { return '' }
    return (Get-FohInstalledMbcMixerToml -Text ([IO.File]::ReadAllText($toml)))
}

function Get-FohInstalledMasterMixer {
    # The address of the mixer in turn with the master Live (#385) in an
    # installed fohmixer-hub.toml's text, as New-FohHubToml wrote it (up to
    # 2.22 without the Live's port, #390); '' when the master is a Live alone.
    param([Parameter(Mandatory)][AllowEmptyString()][string]$Text)
    $m = [regex]::Match($Text, '(?m)^name = "master"\r?\n(?:port = \d+\r?\n)?mixer = "([^"\r\n]+)"')
    if ($m.Success) { return $m.Groups[1].Value }
    return ''
}

function Resolve-FohMasterMixer {
    # The mixer in turn with the master Live (#385), checked before any change:
    # -MasterMixer's address, '' for its word live (the Live alone), else what
    # the installed toml has (a routine update keeps it).
    param([Parameter(Mandatory)][string]$DataDir, [AllowEmptyString()][string]$MasterMixer = '')
    if ($MasterMixer -ceq 'live') { return '' }
    if ($MasterMixer) {
        if (-not (Test-FohMixerAddress $MasterMixer)) { throw "master mixer refused: [$MasterMixer] (http://<address>:<port>, or live)" }
        return $MasterMixer
    }
    $toml = Join-Path (Resolve-FohPath $DataDir) 'fohmixer-hub.toml'
    if (-not (Test-Path -LiteralPath $toml -PathType Leaf)) { return '' }
    return (Get-FohInstalledMasterMixer -Text ([IO.File]::ReadAllText($toml)))
}
