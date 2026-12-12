[CmdletBinding(DefaultParameterSetName='Build')]
param(
    [Parameter(Mandatory,ParameterSetName='Build')][string]$InfVerif,
    [Parameter(Mandatory,ParameterSetName='Build')][string]$Inf2Cat,
    [Parameter(Mandatory,ParameterSetName='Signed')][string]$SignedPackage,
    [Parameter(Mandatory,ParameterSetName='Signed')][string]$SignTool
)
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot
. (Join-Path $project 'package/PackageFiles.ps1')
$signed=$PSCmdlet.ParameterSetName -eq 'Signed'
if($signed){
    $source=(Resolve-Path -LiteralPath $SignedPackage).Path
    $sign=(Resolve-Path -LiteralPath $SignTool).Path
}else{
    $verify=(Resolve-Path -LiteralPath $InfVerif).Path
    $catalog=(Resolve-Path -LiteralPath $Inf2Cat).Path
}
Push-Location $project
try{
    $out=New-Item -ItemType Directory -Path ("target/packages/"+[guid]::NewGuid().ToString('N')+'/G321-Control-Windows-x64')
    foreach($subdir in @('component','extension','win11/component','win11/extension','preset','package')){
        New-Item -ItemType Directory -Path (Join-Path $out $subdir) | Out-Null
    }
    if($signed){
        # Rebuild in a new directory. Do not overwrite the original ZIP or regenerate signed CATs.
        Assert-PackageFiles $source -AfterSigning
        $scripts=@('tools/Backup-G321.ps1','tools/Test-G321Recovery.ps1')+@($SetupFiles | ForEach-Object {'package/'+$_})
        foreach($script in $scripts){
            $file=Join-Path $source (Split-Path $script -Leaf)
            if((Get-FileHash -LiteralPath $file).Hash -ne (Get-FileHash -LiteralPath $script).Hash){
                throw "Package script differs from this checkout: $script"
            }
        }
        foreach($file in $PackageFiles){
            Copy-Item -LiteralPath (Join-Path $source $file) -Destination (Join-Path $out $file)
        }
        foreach($inf in ($DriverFiles | Where-Object {$_ -like '*.inf'})){
            $cat=Join-Path $out ([IO.Path]::ChangeExtension($inf,'cat'))
            if((Get-AuthenticodeSignature -LiteralPath $cat).Status -ne 'Valid'){throw "Invalid catalog: $cat"}
            $members=@($inf)
            if($inf -like '*g321peq*.inf'){$members+=Join-Path (Split-Path $inf) 'g321_apo.dll'}
            foreach($member in $members){
                & $sign verify /v /kp /c $cat (Join-Path $out $member)
                if($LASTEXITCODE){throw "Signature verification failed: $member"}
            }
        }
        $kind='signed'
    }else{
        $triple='x86_64-pc-windows-msvc'
        $target=Join-Path $project 'target'
        & cargo build --release --workspace --locked --target $triple --target-dir $target
        if($LASTEXITCODE){throw 'Release build failed.'}
        $release=Join-Path $target "$triple/release"
        foreach($item in $Profiles){
            foreach($inf in @($item.Component,$item.Extension)){
                Copy-Item -LiteralPath (Join-Path $project ('package/'+$inf)) -Destination (Join-Path $out $inf)
            }
            Copy-Item -LiteralPath (Join-Path $release 'g321_apo.dll') -Destination (Join-Path $out $item.Dll)
        }
        foreach($file in $SetupFiles){Copy-Item -LiteralPath ('package/'+$file) -Destination $out}
        Copy-Item package/DEPLOYMENT.md (Join-Path $out 'package')
        Copy-Item tools/Backup-G321.ps1,tools/Test-G321Recovery.ps1 $out
        Copy-Item (Join-Path $release 'g321-control-gui.exe'),(Join-Path $release 'g321-control.exe') $out
        Copy-Item MILESTONES.md,DEVICE_PROTOCOL.md $out
        foreach($file in ($PresetFiles + 'preset/SOURCES.md')){
            Copy-Item -LiteralPath (Join-Path $project $file) -Destination (Join-Path $out $file)
        }
        Copy-Item README.md $out
        $metadata=& cargo metadata --locked --offline --format-version 1 --filter-platform $triple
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
        foreach($item in $Profiles){
            foreach($relative in @($item.Component,$item.Extension)){
                $inf=Get-Item -LiteralPath (Join-Path $out $relative)
                & $verify /u $inf.FullName
                if($LASTEXITCODE){throw "InfVerif failed: $inf"}
                & $catalog "/driver:$($inf.DirectoryName)" "/os:$($item.CatalogOS)"
                if($LASTEXITCODE){throw "Inf2Cat failed: $inf"}
            }
        }
        $kind='unsigned'
    }
    $sums=Get-PackageHashes $out.FullName
    [IO.File]::WriteAllLines((Join-Path $out 'SHA256SUMS.txt'), [string[]]$sums, [Text.UTF8Encoding]::new($false))
    Assert-PackageFiles $out.FullName
    $zip=Join-Path $out.Parent.FullName "G321-Control-Windows-x64-$kind.zip"
    Compress-Archive -LiteralPath $out.FullName -DestinationPath $zip
    Get-Item -LiteralPath $zip
}finally{Pop-Location}

