# Shared allow-list for the builder, setup and source-tree verification.
$Profiles=@(
    [pscustomobject]@{
        Family='Win10'; Builds=@(19045); CatalogOS='10_VB_X64'; Class='SoftwareComponent'
        Clsid='{D22C0B6A-CBAA-4E95-AB97-1132A464B491}'
        Component='component/g321peq.inf'; Extension='extension/g321extension.inf'
        Dll='component/g321_apo.dll'
    },
    [pscustomobject]@{
        Family='Win11'; Builds=@(26100,26200); CatalogOS='10_GE_X64,10_25H2_X64'; Class='AudioProcessingObject'
        Clsid='{397317F1-6AF3-4D20-86E7-D52903C60B1A}'
        Component='win11/component/g321peq11.inf'; Extension='win11/extension/g321extension11.inf'
        Dll='win11/component/g321_apo.dll'
    }
)
function Select-PackageProfile([int]$Build,[string]$Architecture,[string]$Edition,[bool]$Native64){
    if($Edition -ne 'Client' -or $Architecture -ne 'AMD64' -or !$Native64){
        throw 'Requires a Windows x64 client and native 64-bit PowerShell.'
    }
    foreach($item in $Profiles){if($Build -in $item.Builds){return $item}}
    throw "Unsupported Windows build $Build. Expected 19045, 26100 or 26200."
}
$DriverFiles=foreach($item in $Profiles){
    $item.Component; $item.Extension; $item.Dll
    [IO.Path]::ChangeExtension($item.Component,'cat')
    [IO.Path]::ChangeExtension($item.Extension,'cat')
}
$SetupFiles=@('Setup-G321.cmd','Setup-G321.ps1','Manage-G321.ps1','PackageFiles.ps1','AppDeployment.ps1','CatalogTrust.ps1')
$PresetFiles=@('Default','Presence + Treble','Bass Boost','Talking','Gaming') |
    ForEach-Object { 'preset/'+$_+'.json' }
$AppFiles=@('g321-control.exe','g321-control-gui.exe','THIRD-PARTY-NOTICES.txt','preset/SOURCES.md') + $PresetFiles
$PackageFiles=@(
    'Backup-G321.ps1','Test-G321Recovery.ps1','README.md','MILESTONES.md','DEVICE_PROTOCOL.md','package/DEPLOYMENT.md'
) + $DriverFiles + $SetupFiles + $AppFiles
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
        if($AfterSigning -and $file -in $DriverFiles){continue}
        if(!$manifest.ContainsKey($file) -or $manifest[$file] -ne (Get-FileHash -LiteralPath (Join-Path $Root $file) -Algorithm SHA256).Hash){
            throw "Missing or changed package file: $file"
        }
    }
}