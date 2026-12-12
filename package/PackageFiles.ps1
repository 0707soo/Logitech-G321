# Repository-only file inventory. Never execute scripts from the ZIP to validate it.
$PresetFiles=@('Default','Presence + Treble','Bass Boost','Talking','Gaming') |
    ForEach-Object { 'preset/'+$_+'.json' }
$PackageFiles=@(
    'component/g321peq.inf','component/g321peq.cat','component/g321_apo.dll',
    'extension/g321extension.inf','extension/g321extension.cat',
    'Manage-G321.ps1','Backup-G321.ps1','Test-G321Recovery.ps1',
    'g321-control.exe','g321-control-gui.exe','THIRD-PARTY-NOTICES.txt',
    'README.md','MILESTONES.md','DEVICE_PROTOCOL.md','DEPLOYMENT.md','preset/SOURCES.md'
) + $PresetFiles
function Get-PackageHashes([string]$Root) {
    foreach($file in ($PackageFiles | Sort-Object)){
        $hash=(Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $Root $file)).Hash
        $hash.ToLowerInvariant()+'  '+$file
    }
}
function Assert-PackageFiles([string]$Root,[switch]$PresetsOnly,[switch]$AfterSigning) {
    $expected=if($PresetsOnly){$PresetFiles + 'preset/SOURCES.md'}else{$PackageFiles}
    $manifest=@{}
    foreach($line in Get-Content -LiteralPath (Join-Path $Root 'SHA256SUMS.txt') -Encoding UTF8){
        if($line -notmatch '^([0-9a-f]{64})  (.+)$'){throw 'Malformed SHA256SUMS entry.'}
        $file=$Matches[2].Replace('\','/')
        if($manifest.ContainsKey($file)){throw "Duplicate checksum: $file"}
        $manifest[$file]=$Matches[1]
    }
    if(!$PresetsOnly){
        if($manifest.Count -ne $expected.Count){throw 'Unexpected package manifest inventory.'}
        foreach($item in Get-ChildItem -LiteralPath $Root -Recurse -Force){
            if($item.Attributes -band [IO.FileAttributes]::ReparsePoint){throw "Package link not allowed: $item"}
            if(!$item.PSIsContainer){
                $file=$item.FullName.Substring($Root.TrimEnd('\').Length+1).Replace('\','/')
                if($file -ne 'SHA256SUMS.txt' -and $file -notin $expected){throw "Unexpected package file: $file"}
            }
        }
    }
    # Read only paths on our fixed list; no paths supplied by the manifest.
    foreach($file in $expected){
        if($AfterSigning -and $file -match '^(component|extension)/'){continue}
        if(!$manifest.ContainsKey($file) -or $manifest[$file] -ne (Get-FileHash -LiteralPath (Join-Path $Root $file) -Algorithm SHA256).Hash){
            throw "Missing or changed package file: $file"
        }
    }
}