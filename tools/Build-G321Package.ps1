param([Parameter(Mandatory)][string]$InfVerif,[Parameter(Mandatory)][string]$Inf2Cat)
$ErrorActionPreference='Stop'
$verify=(Resolve-Path -LiteralPath $InfVerif).Path
$catalog=(Resolve-Path -LiteralPath $Inf2Cat).Path
$project=Split-Path $PSScriptRoot
Push-Location $project
try{
    & cargo build --release --workspace --locked
    if($LASTEXITCODE){throw 'Release build failed.'}
    $out=New-Item -ItemType Directory -Path ("target/packages/"+[guid]::NewGuid().ToString('N')+'/G321-Control-Win10-x64')
    Copy-Item package/component,package/extension $out -Recurse
    Copy-Item target/release/g321_apo.dll (Join-Path $out 'component')
    Copy-Item package/Manage-G321.ps1,package/DEPLOYMENT.md,tools/Backup-G321.ps1,tools/Test-G321Recovery.ps1 $out
    Copy-Item target/release/g321-control-gui.exe,target/release/g321-control.exe,MILESTONES.md,DEVICE_PROTOCOL.md $out
    $presetDir=New-Item -ItemType Directory -Path (Join-Path $out 'preset')
    foreach($name in @('Default','Presence + Treble','Bass Boost','Talking','Gaming')){
        Copy-Item -LiteralPath (Join-Path $project ('preset/'+$name+'.json')) -Destination $presetDir.FullName
    }
    Copy-Item -LiteralPath (Join-Path $project 'preset/SOURCES.md') -Destination $presetDir.FullName
    $readme=(Get-Content -Raw -Encoding UTF8 README.md).Replace('](package/DEPLOYMENT.md)','](DEPLOYMENT.md)')
    Set-Content -Encoding UTF8 -LiteralPath (Join-Path $out 'README.md') -Value $readme
    $metadata=& cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-msvc
    if($LASTEXITCODE){throw 'Cargo dependency inventory failed.'}
    $notices=foreach($crate in ($metadata | ConvertFrom-Json).packages | Where-Object source){
        $root=Split-Path $crate.manifest_path
        $files=@(Get-ChildItem -LiteralPath $root -File | Where-Object Name -match '^(license|notice|copying|unlicense)')
        if($crate.name -eq 'hidapi'){$files+=@(Get-ChildItem -LiteralPath (Join-Path $root 'etc/hidapi') -File -Filter 'LICENSE*')}
        if(!$files.Count){throw "Missing notices for $($crate.name)"}
        foreach($file in $files){
            "$($crate.name) $($crate.version) / $($file.FullName.Substring($root.Length+1))"
            Get-Content -Raw -Encoding UTF8 -LiteralPath $file.FullName
        }
    }
    Set-Content -Encoding UTF8 -LiteralPath (Join-Path $out 'THIRD-PARTY-NOTICES.txt') -Value $notices
    foreach($inf in Get-ChildItem -LiteralPath $out -Filter '*.inf' -Recurse){
        & $verify /u $inf.FullName
        if($LASTEXITCODE){throw "InfVerif failed: $inf"}
        & $catalog "/driver:$($inf.DirectoryName)" /os:10_VB_X64
        if($LASTEXITCODE){throw "Inf2Cat failed: $inf"}
    }
    $sums=Get-ChildItem -LiteralPath $out -Recurse -File | Sort-Object FullName | ForEach-Object {
        ((Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant()+'  '+$_.FullName.Substring($out.FullName.Length+1).Replace('\','/'))
    }
    [IO.File]::WriteAllLines((Join-Path $out 'SHA256SUMS.txt'), [string[]]$sums, [Text.UTF8Encoding]::new($false))
    $zip=Join-Path $out.Parent.FullName 'G321-Control-Win10-x64-unsigned.zip'
    Compress-Archive -LiteralPath $out.FullName -DestinationPath $zip
    Get-Item -LiteralPath $zip
}finally{Pop-Location}

