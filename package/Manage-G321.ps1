# Internal helpers. Only Setup-G321.ps1 dispatches live operations.
if($MyInvocation.InvocationName -ne '.'){throw 'Use Setup-G321.ps1.'}
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
$effects='{D04E05A6-594B-4FB6-A80D-01AF5EED7D1D}'
$modes='{D3993A3F-99C2-4402-B5EC-A92A0367664B}'
$default='{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}'
$base=@{
    "$effects,0"='{DFF21CE2-F70F-11D0-B917-00A0C9223196}'
    "$effects,3"='{5860E1C5-F95C-4A7A-8EC8-8AEF24F379A1}'
    "$effects,5"='{62DC1A93-AE24-464C-A43E-452F824C4250}'
    "$effects,6"='{637C490D-EEE3-4C0A-973F-371958802DA2}'
    "$modes,5"=[string[]]@($default)
    "$modes,6"=[string[]]@($default)
    '{B725F130-47EF-101A-A5F1-02608C9EEBAC},10'='Microsoft Audio Home Theater Effects'
}
$plus=$base.Clone()
$plus["$modes,7"]=[string[]]@($default)
function Set-DriverProfile($Selected,[string]$Root) {
    $script:selectedProfile=$Selected
    $script:clsid=$Selected.Clsid
    $script:plus["$effects,7"]=$Selected.Clsid
    $script:infs=@((Join-Path $Root $Selected.Component),(Join-Path $Root $Selected.Extension))
    $script:dll=Join-Path $Root $Selected.Dll
    $other=$Profiles | Where-Object { $_.Family -ne $Selected.Family }
    $script:otherInfs=@((Join-Path $Root $other.Component),(Join-Path $Root $other.Extension))
}
function Assert-DriverIdentity($Selected,[string]$Root){
    $component=Get-Content -LiteralPath (Join-Path $Root $Selected.Component) -Encoding Unicode
    $extension=Get-Content -LiteralPath (Join-Path $Root $Selected.Extension) -Encoding Unicode
    $classId=if($Selected.Family -eq 'Win11'){'{5989FCE8-9CD0-467D-8A6A-5419E31529D4}'}else{'{5C4C3332-344D-483C-8739-259E934C9CC8}'}
    $expected='Clsid="'+$Selected.Clsid+'"'
    if($component -notcontains ('Class='+$Selected.Class) -or $component -notcontains ('ClassGuid='+$classId) -or
       $component -notcontains $expected -or $extension -notcontains $expected -or
       $component -notcontains '%Name%=Effect,SWC\G321Control_PEQ_D22C0B6A' -or
       $extension -notcontains 'ComponentIDs=G321Control_PEQ_D22C0B6A' -or
       $extension -notcontains '%Description%=Headset,USB\VID_046D&PID_0B39&MI_00' -or
       $extension -notcontains 'ExtensionId={e80f4b26-9637-4ab8-865f-2f00e8ef6fb4}' -or
       $component -notcontains 'PETrust=true' -or $component -notcontains 'g321_apo.dll=SignatureAttributes.PETrust'){
        throw "Driver identity mismatch: $($Selected.Family)"
    }
    if($Selected.Family -eq 'Win11' -and (($component -match '^HKCR,') -or !($component -match '^HKR,Classes\\CLSID\\'))){
        throw 'Expected device-relative COM registration.'
    }
}
function Assert-Chain($Key,$Expected) {
    if ($Key.GetValueNames().Count -ne $Expected.Count){throw "Unexpected effect chain at $($Key.Name)"}
    foreach($n in $Expected.Keys){
        $v=$Key.GetValue($n)
        if ($null -eq $v -or $v.GetType() -ne $Expected[$n].GetType() -or
            ($v -join '|') -ne ($Expected[$n] -join '|')){throw "Unexpected property $n at $($Key.Name)"}
    }
}
function Get-Target {
    $targets=@(Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render' | Where-Object {
        $_.GetValue('DeviceState') -eq 1 -and (Get-Item -LiteralPath ($_.PSPath+'\Properties')).GetValue('{b3f8fa53-0004-438e-9003-51a46e139bfc},2') -match '^\{1\}\.USB\\VID_046D&PID_0B39&MI_00\\[^\\]+$'
    })
    if($targets.Count -ne 1){throw "Expected one active G321 render endpoint; found $($targets.Count)."}
    $key=$targets[0]
    $p=Get-Item -LiteralPath ($key.PSPath+'\Properties')
    $parent=$p.GetValue('{b3f8fa53-0004-438e-9003-51a46e139bfc},2').Substring(4)
    $category='{6994AD04-93EF-11D0-A3CC-00A0C9223196}'
    $devicePath='HKLM:\SYSTEM\CurrentControlSet\Control\DeviceClasses\'+$category+'\##?#'+$parent.Replace('\','#')+'#'+$category+'\#GLOBAL\Device Parameters'
    $fx=Get-Item -LiteralPath ($key.PSPath+'\FxProperties')
    $installed=$fx.GetValue("$effects,7") -eq $clsid
    if ($installed){Assert-Chain $fx $plus}else{Assert-Chain $fx $base}
    Assert-Chain (Get-Item -LiteralPath ($devicePath+'\MSFX\1')) $base
    if(Test-Path -LiteralPath ($devicePath+'\FX')){
        $groups=@(Get-ChildItem -LiteralPath ($devicePath+'\FX'))
        if($groups.Count -ne 1 -or $groups[0].PSChildName -ne '0'){throw 'Existing custom FX association.'}
        Assert-Chain $groups[0] $plus
        if(!$installed){throw 'Partial registration; inspect or remove the owned package first.'}
    }elseif($installed){throw 'Endpoint registration disagrees with interface state.'}
    [pscustomobject]@{Endpoint=$key.PSChildName;UsbParent=$parent;PEQ=$installed;MicrosoftSfx=$fx.GetValue("$effects,5");MicrosoftMfx=$fx.GetValue("$effects,6")}
}
function Get-Published([string]$Inf) {
    $filename=[IO.Path]::GetFileName($Inf)
    $matches=@(Get-WindowsDriver -Online | Where-Object { [IO.Path]::GetFileName($_.OriginalFileName) -eq $filename -and $_.ProviderName -eq 'G321 Control' })
    if($matches.Count -gt 1){throw "Multiple installed revisions of $filename; refusing ambiguous removal."}
    if($matches.Count){
        $pkg=$matches[0]
        if($pkg.Driver -notmatch '^oem[0-9]+\.inf$' -or (Get-FileHash -LiteralPath $Inf).Hash -ne (Get-FileHash -LiteralPath $pkg.OriginalFileName).Hash){throw "Stored INF does not match $filename."}
        return $pkg.Driver
    }
}
function Assert-InstallCatalogs {
    foreach($inf in $infs){
        $cat=[IO.Path]::ChangeExtension($inf,'cat')
        if((Get-AuthenticodeSignature -LiteralPath $cat).Status -ne 'Valid'){throw "Trusted signed catalog required: $cat"}
    }
    Assert-CatalogMembers ([IO.Path]::ChangeExtension($infs[0],'cat')) @($infs[0],$dll)
    Assert-CatalogMembers ([IO.Path]::ChangeExtension($infs[1],'cat')) @($infs[1])
}
function Assert-UnsignedRehearsal([string[]]$Inputs=$infs) {
    foreach($inf in $Inputs){
        $cat=[IO.Path]::ChangeExtension($inf,'cat')
        if((Get-AuthenticodeSignature -LiteralPath $cat).Status -ne 'NotSigned'){throw "Unsigned rehearsal requires unsigned catalogs: $cat"}
    }
}
function Get-PackageState {
    # Validate both identities before making any change, including during Remove.
    foreach($other in $otherInfs){
        if(Get-Published $other){throw 'Driver package for another Windows family present. Automatic migration refused.'}
    }
    $state=@{}
    foreach($inf in $infs){$state[$inf]=Get-Published $inf}
    $state
}
function Invoke-Pnp([string[]]$Arguments) {
    & "$env:SystemRoot\System32\pnputil.exe" @Arguments | Out-Host
    if($LASTEXITCODE -eq 3010){return $true}
    if($LASTEXITCODE -ne 0){throw "PnPUtil exit $LASTEXITCODE ($Arguments)"}
    return $false
}
function Remove-Pair([hashtable]$Preserve=@{}) {
    $state=Get-PackageState
    foreach($inf in @($infs[1],$infs[0])){
        $published=$state[$inf]
        if(!$published -or $Preserve[$inf]){continue}
        if($inf -eq $infs[0] -and (Get-Published $infs[1])){
            throw 'Extension still staged. Component retained; inspect package state before retrying.'
        }
        if((Get-Published $inf) -ne $published){throw "Package changed before removal: $inf"}
        if(Invoke-Pnp @('/delete-driver',$published,'/uninstall')){
            throw "Removal pending for $published. Restart Windows, then check the remaining packages."
        }
        if(Get-Published $inf){throw "Removal pending for $published. Check Status before retrying."}
    }
}
function Install-Pair([hashtable]$Before) {
    if(!$Before){$Before=Get-PackageState}
    if($before[$infs[1]] -and !$before[$infs[0]]){
        throw 'Extension present without component. Resolve the incomplete installation before retrying.'
    }
    try {
        foreach($inf in $infs){
            $restart=Invoke-Pnp @('/add-driver',$inf,'/install')
            if(!(Get-Published $inf)){throw "Could not confirm staged package $inf"}
            if($restart){return $true}
        }
        return $false
    } catch {
        $failure=$_
        try{Remove-Pair -Preserve $before}
        catch{
            throw "Install failed: $($failure.Exception.Message) Rollback incomplete: $($_.Exception.Message) Check the driver store before retrying."
        }
        throw $failure
    }
}
function Get-CheckedTarget {
    $target=Get-Target
    foreach($flow in @('Render','Capture')){
        $root="HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\$flow"
        foreach($device in Get-ChildItem -LiteralPath $root){
            if($device.GetValue('DeviceState') -ne 1){continue}
            $fx=Get-Item -LiteralPath ($device.PSPath+'\FxProperties') -ErrorAction SilentlyContinue
            if($fx -and ($fx.GetValue("$effects,7") -in $Profiles.Clsid)){
                if($flow -ne 'Render' -or $device.PSChildName -ne $target.Endpoint){throw "Unexpected PEQ binding: $flow $($device.PSChildName)"}
            }
        }
    }
    $target
}
function Invoke-InstallTransaction([hashtable]$Before){
    # Install-Pair owns rollback up to staging; after that, application failure
    # may only unstage drivers which were absent from this installation's snapshot.
    if(Install-Pair -Before $Before){return $true}
    try{Publish-Application}
    catch{
        $failure=$_
        try{Remove-Pair -Preserve $Before}
        catch{throw "Application failure: $($failure.Exception.Message) Driver rollback incomplete: $($_.Exception.Message)"}
        throw $failure
    }
    return $false
}


