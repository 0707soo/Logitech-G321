# Direct user-mode registration only. No driver, service, policy, endpoint ACL or system enhancement changes.
[CmdletBinding()]
param(
    [ValidateSet('Menu','Plan','Install','Status','Remove','Verify','SelfTest')][string]$Action='Plan',
    [switch]$SelfTest
)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
$clsid='{D22C0B6A-CBAA-4E95-AB97-1132A464B491}'
$deviceClass='{397317F1-6AF3-4D20-86E7-D52903C60B1A}'
$classes='SOFTWARE\Classes'
$com="$classes\CLSID\$clsid"
$engine="$classes\AudioEngine\AudioProcessingObjects\$clsid"
$audio='SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio'
$effectId='{D04E05A6-594B-4FB6-A80D-01AF5EED7D1D}'
$modeId='{D3993A3F-99C2-4402-B5EC-A92A0367664B}'
$defaultMode='{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}'
$disabled='{1DA5D803-D492-4EDD-8C23-E0C0FFEE7F0E},5'
$parentProperty='{B3F8FA53-0004-438E-9003-51A46E139BFC},2'
$renderPrefix='SWD\MMDEVAPI\{0.0.0.00000000}.'
$presets=@('Default','Presence + Treble','Bass Boost','Talking','Gaming') | ForEach-Object {'preset/'+$_+'.json'}
$AppFiles=@('g321-control-gui.exe','g321-control.exe','THIRD-PARTY-NOTICES.txt','preset/SOURCES.md')+$presets
$required=$AppFiles+@('g321_apo.dll','AppDeployment.ps1','Setup-G321Direct.cmd','Setup-G321Direct.ps1','README.md','BUILD-INFO.txt')

function Assert-Platform([int]$Build,[string]$Arch,[string]$Type,[bool]$Native){
    if(!$Native -or $Arch -ne 'AMD64' -or $Type -ne 'Client' -or $Build -notin @(19045,26100,26200)){
        throw 'Windows 10 22H2 또는 Windows 11 24H2·25H2의 x64 Windows PowerShell이 필요합니다.'
    }
}
# Inspect PE metadata without loading an unsigned DLL into the setup process.
function Get-FileOffset($Sections,[long]$Rva){
    foreach($s in $Sections){
        $delta=$Rva-$s.Start
        if($delta -ge 0 -and $delta -lt $s.Size){return $s.Offset+$delta}
    }
    throw 'Invalid PE section mapping.'
}
function Assert-Exports($Reader,[long]$Pe){
    $Reader.BaseStream.Position=$Pe+6
    $count=$Reader.ReadUInt16()
    $Reader.BaseStream.Position=$Pe+20
    $size=$Reader.ReadUInt16()
    if($count -lt 1 -or $count -gt 96 -or $size -lt 120){throw 'Invalid PE header.'}
    $Reader.BaseStream.Position=$Pe+24+112
    $directory=$Reader.ReadUInt32()
    $sections=foreach($i in 0..($count-1)){
        $Reader.BaseStream.Position=$Pe+24+$size+40*$i+12
        [pscustomobject]@{Start=$Reader.ReadUInt32();Size=$Reader.ReadUInt32();Offset=$Reader.ReadUInt32()}
    }
    $baseOffset=Get-FileOffset $sections $directory
    $Reader.BaseStream.Position=$baseOffset+24
    $names=$Reader.ReadUInt32()
    if($names -lt 3 -or $names -gt 4096){throw 'Invalid APO exports.'}
    $Reader.BaseStream.Position=$baseOffset+32
    $table=Get-FileOffset $sections ($Reader.ReadUInt32())
    $exports=foreach($i in 0..($names-1)){
        $Reader.BaseStream.Position=$table+4*$i
        $Reader.BaseStream.Position=Get-FileOffset $sections ($Reader.ReadUInt32())
        $bytes=$Reader.ReadBytes(256)
        $length=[array]::IndexOf($bytes,[byte]0)
        if($length -lt 1){throw 'Invalid export name.'}
        [Text.Encoding]::ASCII.GetString($bytes,0,$length)
    }
    foreach($symbol in 'DllGetClassObject','DllCanUnloadNow','G321DirectRegistrationBuild'){
        if($exports -cnotcontains $symbol){throw "Missing direct APO export: $symbol"}
    }
}
function Assert-Image([string]$File,[bool]$Dll){
    $reader=[IO.BinaryReader]::new([IO.File]::OpenRead($File))
    try{
        if($reader.ReadUInt16() -ne 0x5A4D){throw "Not an executable: $File"}
        $reader.BaseStream.Position=60
        $offset=$reader.ReadUInt32()
        $reader.BaseStream.Position=$offset
        if($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664){throw "Expected x64 PE: $File"}
        $reader.BaseStream.Position=$offset+22
        if([bool]($reader.ReadUInt16() -band 0x2000) -ne $Dll -or $reader.ReadUInt16() -ne 0x20B){
            throw "Unexpected x64 image type: $File"
        }
        if($Dll){Assert-Exports $reader $offset}
    }finally{$reader.Dispose()}
}
function Get-VerifiedPackage([string]$Root){
    $manifest=Join-Path $Root 'SHA256SUMS.txt'
    $files=@{}
    $allowed=$required
    if((Get-Item -LiteralPath $Root).Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Extract to a regular folder.'}
    foreach($item in Get-ChildItem -LiteralPath $Root -Force -Recurse){
        if($item.Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Package links are not supported.'}
        if($item.PSIsContainer){continue}
        $relative=$item.FullName.Substring($Root.TrimEnd('\').Length+1).Replace('\','/')
        if($relative -eq 'SHA256SUMS.txt'){continue}
        if($relative -notin $allowed){throw "Unexpected file: $relative"}
        $files[$relative]=(Get-FileHash -Algorithm SHA256 -LiteralPath $item.FullName).Hash
    }
    $listed=@{}
    foreach($line in Get-Content -LiteralPath $manifest -Encoding UTF8){
        if($line -notmatch '^([0-9a-f]{64})  (.+)$'){throw 'Invalid SHA256SUMS.txt.'}
        $relative=$Matches[2].Replace('\','/')
        if($listed.ContainsKey($relative) -or $files[$relative] -ne $Matches[1]){throw "Invalid checksum: $relative"}
        $listed[$relative]=$Matches[1]
    }
    foreach($name in ($required+@($files.Keys))){if(!$listed.ContainsKey($name)){throw "Missing file or hash: $name"}}
    foreach($name in 'g321-control-gui.exe','g321-control.exe','g321_apo.dll'){
        Assert-Image (Join-Path $Root $name) ($name -like '*.dll')
    }
    $files
}
function Assert-Identity([string]$Instance,[string]$Parent){
    if(!$Instance.StartsWith($renderPrefix,[StringComparison]::OrdinalIgnoreCase) -or
       $Parent -notmatch '^USB\\VID_046D&PID_0B39&MI_00\\[A-Za-z0-9&._-]+\z'){
        throw 'Expected G321 USB render device.'
    }
    $suffix=$Instance.Substring($renderPrefix.Length)
    $id=[guid]::ParseExact($suffix,'B').ToString('B')
    if($suffix -ne $id){throw 'Invalid render endpoint GUID.'}
    [pscustomobject]@{Endpoint=$id;Parent=$Parent}
}
function Assert-UsbParent($Target,[switch]$AllowMissing){
    $key=[Microsoft.Win32.Registry]::LocalMachine.OpenSubKey("$audio\Render\$($Target.Endpoint)")
    if(!$key){
        if($AllowMissing){return}
        throw 'Missing render endpoint.'
    }
    try{
        $properties=$key.OpenSubKey('Properties')
        try{
            if(!$properties -or $properties.GetValue($parentProperty) -ne ('{1}.'+$Target.Parent)){throw 'USB identity changed.'}
            if(!$AllowMissing -and $key.GetValue('DeviceState') -ne 1){throw 'Inactive render endpoint.'}
        }finally{if($properties){$properties.Dispose()}}
    }finally{$key.Dispose()}
}
function Get-DirectTarget {
    $candidates=@(foreach($dev in Get-PnpDevice -PresentOnly -Class AudioEndpoint){
        if(!$dev.InstanceId.StartsWith($renderPrefix,[StringComparison]::OrdinalIgnoreCase)){continue}
        $parent=(Get-PnpDeviceProperty -InstanceId $dev.InstanceId -KeyName 'DEVPKEY_Device_Parent').Data
        if($parent -notlike 'USB\VID_046D&PID_0B39&MI_00\*'){continue}
        Assert-Identity $dev.InstanceId $parent
    })
    if($candidates.Count -ne 1){throw 'G321 LIGHTSPEED USB 수신기를 한 대만 연결하고 헤드폰 재생 장치를 활성화하세요.'}
    $target=$candidates[0]
    $parents=@(Get-PnpDevice -PresentOnly -InstanceId $target.Parent)
    if($parents.Count -ne 1 -or $parents[0].InstanceId -ne $target.Parent -or $parents[0].Status -ne 'OK'){throw 'USB parent not ready.'}
    Assert-UsbParent $target
    $target
}
function Assert-SameTarget($Expected,$Actual){
    if($Actual.Endpoint -ne $Expected.Endpoint -or $Actual.Parent -ne $Expected.Parent){throw 'G321 connection changed.'}
}
function Assert-ExistingFx([hashtable]$Values){
    $known=@{
        "$effectId,0"='{DFF21CE2-F70F-11D0-B917-00A0C9223196}'
        "$effectId,3"='{5860E1C5-F95C-4A7A-8EC8-8AEF24F379A1}'
        "$effectId,5"='{62DC1A93-AE24-464C-A43E-452F824C4250}'
        "$effectId,6"='{637C490D-EEE3-4C0A-973F-371958802DA2}'
        "$modeId,5"=$defaultMode
        "$modeId,6"=$defaultMode
    }
    if($Values["$effectId,0"] -ne $known["$effectId,0"]){throw 'Expected a headphone node.'}
    if($Values.ContainsKey($disabled) -and ($Values[$disabled] -isnot [int] -or $Values[$disabled] -ne 0)){throw 'Windows audio enhancements are disabled. No settings were changed.'}
    foreach($name in $Values.Keys){
        if($name -like "$effectId,*" -or $name -like "$modeId,*"){
            if(!$known.ContainsKey($name) -or ($Values[$name] -join '|') -ne $known[$name]){
                throw "Existing or unrecognized audio effect: $name"
            }
        }
    }
}
function New-Registration($Target,[string]$Dll){
    $fx="$audio\Render\$($Target.Endpoint)\FxProperties"
    $entries=[ordered]@{}
    $entries[$com]=[ordered]@{G321DirectEndpoint=$Target.Endpoint;''='G321 Control PEQ'}
    $entries["$com\InprocServer32"]=[ordered]@{''=$Dll;ThreadingModel='Both'}
    $entries[$engine]=[ordered]@{
        FriendlyName='G321 Control PEQ';Copyright='';MajorVersion=1;MinorVersion=0;Flags=15
        MinInputConnections=1;MaxInputConnections=1;MinOutputConnections=1;MaxOutputConnections=1
        MaxInstances=-1;NumAPOInterfaces=1;APOInterface0='{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}'
    }
    # The endpoint is bound last and unbound first.
    $entries[$fx]=[ordered]@{"$modeId,7"=[string[]]@($defaultMode);"$effectId,7"=$clsid}
    [pscustomobject]@{Target=$Target;Fx=$fx;Keys=$entries}
}
function Read-DirectKey([string]$Path){
    $key=[Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($Path)
    if(!$key){return}
    try{
        $values=@{}
        $types=@{}
        foreach($name in $key.GetValueNames()){
            $values[$name]=$key.GetValue($name,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $types[$name]=$key.GetValueKind($name).ToString()
        }
        [pscustomobject]@{Values=$values;Types=$types;Children=$key.GetSubKeyNames()}
    }finally{$key.Dispose()}
}
function Value-Type($Value){
    if($Value -is [int]){return 'DWord'}
    if($Value -is [string[]]){return 'MultiString'}
    if($Value -is [string]){return 'String'}
    throw 'Invalid property type.'
}
function Assert-KeyState($Spec,[string]$Path,$Actual,[string]$Mode){
    $fx=$Path -eq $Spec.Fx
    if(!$Actual){
        if($Mode -eq 'Complete' -or ($fx -and $Mode -eq 'New')){throw "Missing required key: $Path"}
        return
    }
    if($Mode -eq 'New'){
        if(!$fx){throw "Existing COM or APO registration: $Path"}
        Assert-ExistingFx $Actual.Values
        return
    }
    $expected=$Spec.Keys[$Path]
    if(!$fx){
        foreach($child in $Actual.Children){
            if($Path -ne $com -or $child -ne 'InprocServer32'){throw "Foreign registry child: $Path"}
        }
        foreach($name in $Actual.Values.Keys){if(!$expected.Contains($name)){throw "Foreign registration value: $Path"}}
    }
    foreach($name in $expected.Keys){
        if(!$Actual.Values.ContainsKey($name)){
            if($Mode -eq 'Complete'){throw "Missing registration value: $Path $name"}
            continue
        }
        if($Actual.Types[$name] -ne (Value-Type $expected[$name]) -or
           ($Actual.Values[$name] -join '|') -ine ($expected[$name] -join '|')){
            throw "Registration changed. Refusing to replace or delete: $Path $name"
        }
    }
}
function Assert-NoForeignBinding($Spec,[string]$Flow,[string]$Endpoint,[string]$Name,$Value){
    # Only this one value belongs to setup; Assert-KeyState validates it separately.
    if($Flow -eq 'Render' -and $Endpoint -eq $Spec.Target.Endpoint -and $Name -eq "$effectId,7"){return}
    $ref=[guid]::Empty
    foreach($entry in $Value){
        if($entry -is [string] -and [guid]::TryParse($entry,[ref]$ref) -and $ref -eq [guid]$clsid){
            throw "An unmanaged $Flow effect references the same global APO: $Endpoint $Name"
        }
    }
}
function Assert-RegistryState($Spec,[ValidateSet('New','Owned','Complete')]$Mode){
    foreach($path in $Spec.Keys.Keys){Assert-KeyState $Spec $path (Read-DirectKey $path) $Mode}
    if($Mode -eq 'Owned'){
        $owner=Read-DirectKey $com
        if(!$owner -or !$owner.Values.ContainsKey('G321DirectEndpoint')){
            $binding=Read-DirectKey $Spec.Fx
            if(($owner -and ($owner.Values.Count -or $owner.Children.Count)) -or (Read-DirectKey $engine) -or
               ($binding -and ($binding.Values.ContainsKey("$effectId,7") -or $binding.Values.ContainsKey("$modeId,7")))){
                throw 'Direct registration ownership marker is missing. Automatic cleanup stopped.'
            }
        }
    }
    foreach($flow in 'Capture','Render'){
        $root=[Microsoft.Win32.Registry]::LocalMachine.OpenSubKey("$audio\$flow")
        if(!$root){throw "Missing $flow registry."}
        try{
            foreach($id in $root.GetSubKeyNames()){
                $fx=$root.OpenSubKey("$id\FxProperties")
                if(!$fx){continue}
                try{
                    foreach($name in $fx.GetValueNames()){
                        if($fx.GetValueKind($name).ToString() -notin 'String','MultiString','ExpandString'){continue}
                        $value=$fx.GetValue($name,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                        Assert-NoForeignBinding $Spec $flow $id $name $value
                    }
                }finally{$fx.Dispose()}
            }
        }finally{$root.Dispose()}
    }
    if($Mode -eq 'New'){
        foreach($path in "$classes\CLSID\$deviceClass","$classes\AudioEngine\AudioProcessingObjects\$deviceClass"){
            if(Read-DirectKey $path){throw 'Another G321 registration exists.'}
        }
    }
}
function Open-WritableKey([string]$Path){
    $key=[Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($Path,
        [Microsoft.Win32.RegistryKeyPermissionCheck]::ReadWriteSubTree,
        [Security.AccessControl.RegistryRights]'QueryValues,SetValue')
    if(!$key){throw "Cannot access $Path. No permissions will be changed."}
    $key
}
function Write-Registration($Spec){
    foreach($path in $Spec.Keys.Keys){
        if($path -eq $Spec.Fx){
            Assert-SameTarget $Spec.Target (Get-DirectTarget)
            Assert-KeyState $Spec $path (Read-DirectKey $path) 'New'
        }else{
            # No -Force: never adopt a concurrently created registration.
            $created=New-Item -Path ("HKLM:\"+$path) -ErrorAction Stop
            $created.Dispose()
        }
        $key=Open-WritableKey $path
        try{
            foreach($entry in $Spec.Keys[$path].GetEnumerator()){
                if($key.GetValueNames() -contains $entry.Key){throw 'Registration appeared during setup.'}
                $key.SetValue($entry.Key,$entry.Value,[Microsoft.Win32.RegistryValueKind](Value-Type $entry.Value))
            }
            $key.Flush()
        }finally{$key.Dispose()}
    }
    Assert-SameTarget $Spec.Target (Get-DirectTarget)
    Assert-RegistryState $Spec Complete
}
function Undo-Registration($Spec){
    Assert-UsbParent $Spec.Target -AllowMissing
    Assert-RegistryState $Spec Owned
    [array]$paths=@($Spec.Keys.Keys)
    [array]::Reverse($paths)
    foreach($path in $paths){
        $current=Read-DirectKey $path
        if(!$current){continue}
        Assert-KeyState $Spec $path $current Owned
        [array]$names=@($Spec.Keys[$path].Keys)
        [array]::Reverse($names)
        foreach($name in $names){
            if(!$current.Values.ContainsKey($name)){continue}
            $key=Open-WritableKey $path
            try{
                Assert-KeyState $Spec $path (Read-DirectKey $path) Owned
                $key.DeleteValue($name,$false)
                $key.Flush()
            }finally{$key.Dispose()}
        }
        if($path -ne $Spec.Fx){
            $after=Read-DirectKey $path
            if($after -and ($after.Values.Count -or $after.Children.Count)){throw "Non-empty registration: $path"}
            [Microsoft.Win32.Registry]::LocalMachine.DeleteSubKey($path,$false)
        }
    }
}
function Get-Digest([string]$Path){(Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash}
function Write-Journal($Target){
    # All values we add must have been absent. Restore deletes only those exact values.
    $record=[ordered]@{
        id=[guid]::NewGuid().ToString('N');version=1;endpoint=$Target.Endpoint;parent=$Target.Parent
        manifest=$packageDigest;dll=$verified['g321_apo.dll'];original='COM, APO, EFX and EFX modes absent'
    }
    $archive=Join-Path $backups ('Direct-'+$record.id+'.json')
    $bytes=[Text.Encoding]::UTF8.GetBytes(($record | ConvertTo-Json -Compress))
    $file=[IO.File]::Open($archive,'CreateNew','Write','None')
    try{$file.Write($bytes,0,$bytes.Length);$file.Flush($true)}finally{$file.Dispose()}
    Protect-NewPath $archive -Private
    $temp=$archive+'.tmp'
    [IO.File]::Copy($archive,$temp,$false)
    Protect-NewPath $temp -Private
    [IO.File]::Move($temp,$journal)
}
function Read-Journal {
    foreach($path in $installRoot,$backups,$journal){Assert-ProtectedPath $path}
    $record=[IO.File]::ReadAllText($journal) | ConvertFrom-Json
    $id=[guid]::ParseExact($record.id,'N').ToString('N')
    $archive=Join-Path $backups ('Direct-'+$id+'.json')
    Assert-ProtectedPath $archive
    if($record.version -ne 1 -or $record.manifest -ne $packageDigest -or $record.dll -ne $verified['g321_apo.dll'] -or
       (Get-Digest $journal) -ne (Get-Digest $archive)){throw 'Use the exact installer that created this registration.'}
    Assert-Identity ($renderPrefix+$record.endpoint) $record.parent
}
function Assert-DirectFiles {
    Assert-AppState
    if(Test-Path -LiteralPath $direct){
        Assert-ProtectedPath $direct
        foreach($file in Get-ChildItem -LiteralPath $direct -Force){
            Assert-ProtectedPath $file.FullName
            if($file.PSIsContainer -or $file.Name -ne 'g321_apo.dll' -or (Get-Digest $file.FullName) -ne $verified['g321_apo.dll']){
                throw 'Unrecognized file or changed APO in Direct. Cleanup stopped.'
            }
        }
    }
}
function Remove-Direct {
    $target=Read-Journal
    Assert-DirectFiles
    $spec=New-Registration $target $dll
    Undo-Registration $spec
    # If Windows still has the DLL mapped, keep the journal and retry after a restart.
    if([IO.File]::Exists($dll)){[IO.File]::Delete($dll)}
    if([IO.Directory]::Exists($direct)){[IO.Directory]::Delete($direct)}
    Remove-Application
    [IO.File]::Delete($journal)
}
function Protect-DirectPayload([string]$Path){
    # Only called for the new Direct directory and its DLL. Do not rely on
    # LOCAL SERVICE being a member of BUILTIN\Users. No write or owner rights.
    Protect-NewPath $Path
    $sid=[Security.Principal.SecurityIdentifier]::new('S-1-5-19')
    $access=[Security.AccessControl.FileSystemRights]::ReadAndExecute
    $acl=Get-Acl -LiteralPath $Path
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($sid,$access,[Security.AccessControl.AccessControlType]::Allow))
    Set-Acl -LiteralPath $Path -AclObject $acl
    Assert-ProtectedPath $Path
}
function Install-Direct {
    if((Test-Path -LiteralPath $journal) -or (Test-Path -LiteralPath $direct) -or
       (Test-Path -LiteralPath $appRoot) -or (Test-Path -LiteralPath $shortcut)){
        throw '기존 설치가 남아 있습니다. 기존 설치 파일로 먼저 제거하세요.'
    }
    Assert-AppState
    $target=Get-DirectTarget
    $spec=New-Registration $target $dll
    Assert-RegistryState $spec New
    # Probe existing write permissions before touching disk. Never relax the endpoint ACL.
    (Open-WritableKey $spec.Fx).Dispose()
    Initialize-InstallRoot
    Write-Journal $target
    try{
        New-Item -ItemType Directory -Path $direct | Out-Null
        Protect-DirectPayload $direct
        [IO.File]::Copy($sourceDll,$dll,$false)
        Protect-DirectPayload $dll
        Publish-Application
        Assert-DirectFiles
        foreach($file in $AppFiles){
            if((Get-Digest (Join-Path $appRoot $file)) -ne $verified[$file]){throw 'Application package changed during setup.'}
        }
        Assert-SameTarget $target (Get-DirectTarget)
        Assert-RegistryState $spec New
        Write-Registration $spec
    }catch{
        $failure=$_
        try{Remove-Direct}
        catch{throw "Install failed: $($failure.Exception.Message) Rollback incomplete: $($_.Exception.Message) Keep this ZIP and retry Remove."}
        throw $failure
    }
}
function Test-Direct {
    function Reject([scriptblock]$Case){
        try{& $Case | Out-Null}catch{return}
        throw 'Unsafe fixture accepted.'
    }
    foreach($build in 19045,26100,26200){Assert-Platform $build AMD64 Client $true}
    Reject {Assert-Platform 26300 AMD64 Client $true}
    Reject {Assert-Platform 26200 ARM64 Client $true}
    Reject {Assert-Platform 19045 AMD64 Server $true}
    $id='{abcdef12-3456-7890-abcd-ef0123456789}'
    $usb='USB\VID_046D&PID_0B39&MI_00\unit-1'
    $target=Assert-Identity ($renderPrefix+$id) $usb
    Reject {Assert-Identity ($renderPrefix+$id) ($usb+'\extra')}
    Reject {Assert-Identity ($renderPrefix+$id) $usb.Replace('MI_00','MI_03')}
    Reject {Assert-Identity ($renderPrefix.Replace('0.0.','0.1.')+$id) $usb}
    Reject {Assert-SameTarget $target (Assert-Identity ($renderPrefix+$id) ($usb+'2'))}
    $spec=New-Registration $target 'C:\Fixture\g321_apo.dll'
    $fx=[pscustomobject]@{Values=@{"$effectId,0"='{DFF21CE2-F70F-11D0-B917-00A0C9223196}'};Types=@{};Children=@()}
    Assert-KeyState $spec $spec.Fx $fx New
    Assert-NoForeignBinding $spec Render $id "$effectId,7" $clsid
    Assert-NoForeignBinding $spec Capture $id "$effectId,15" ([string[]]@($defaultMode,$deviceClass))
    Reject {Assert-NoForeignBinding $spec Render $deviceClass "$effectId,15" ([string[]]@($defaultMode,$clsid))}
    Reject {Assert-NoForeignBinding $spec Capture $id "$effectId,7" $clsid}
    Reject {Assert-NoForeignBinding $spec Render $id "$effectId,5" $clsid}
    Reject {Assert-NoForeignBinding $spec Render $id "$effectId,15" ([string[]]@($deviceClass,([guid]$clsid).ToString('D')))}
    foreach($name in $disabled,"$effectId,7","$effectId,15","$modeId,7","$effectId,5"){
        $fx.Values[$name]=1
        Reject {Assert-KeyState $spec $spec.Fx $fx New}
        $fx.Values.Remove($name)
    }
    if($spec.Keys[$engine].APOInterface0 -ne '{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}' -or
       $spec.Keys[$com].G321DirectEndpoint -ne $id -or $spec.Keys[$spec.Fx].Count -ne 2 -or
       (Value-Type $spec.Keys[$spec.Fx]["$modeId,7"]) -ne 'MultiString'){throw 'Unexpected registration schema.'}
    foreach($path in $spec.Keys.Keys){
        $current=[pscustomobject]@{Values=@{};Types=@{};Children=@()}
        foreach($name in $spec.Keys[$path].Keys){
            $current.Values[$name]=$spec.Keys[$path][$name]
            $current.Types[$name]=Value-Type $current.Values[$name]
            Assert-KeyState $spec $path $current Owned
        }
        Assert-KeyState $spec $path $current Complete
        Reject {Assert-KeyState $spec $path $current New}
        $current.Values[$name]='changed'
        Reject {Assert-KeyState $spec $path $current Owned}
    }
    'PASS: OS, device identity, disabled enhancements, effect conflicts, shared APO references, registration types, partial state and ownership. No device or registry access.'
}
if($SelfTest -or $Action -eq 'SelfTest'){Test-Direct;return}
$menu=$Action -eq 'Menu'
if($menu){
    Write-Host 'G321 Control | 시험용 오디오 효과 직접 등록'
    Write-Host '1. 설치 전 확인   2. 설치   3. 등록 상태   4. 제거   0. 닫기'
    $choice=switch(Read-Host '번호를 입력하세요'){
        '1' {'Plan'}
        '2' {'Install'}
        '3' {'Status'}
        '4' {'Remove'}
        default {'Cancel'}
    }
    if($choice -eq 'Cancel'){return}
    $Action=$choice
}
$verified=Get-VerifiedPackage $PSScriptRoot
$packageDigest=Get-Digest (Join-Path $PSScriptRoot 'SHA256SUMS.txt')
if($Action -eq 'Verify'){'PASS: file inventory, SHA-256, x64 images and direct APO exports. Not publisher authentication.';return}
if($Action -eq 'Plan'){
    '파일 검사 통과. Windows 10 22H2 또는 Windows 11 24H2·25H2 x64에서 G321 USB 수신기 한 대가 필요합니다.'
    '설치하면 시작 메뉴에 앱을 추가하고 해당 헤드폰 출력에만 미서명 오디오 효과를 등록합니다.'
    '드라이버를 설치하거나 보호 설정을 변경하지 않습니다. Windows가 효과 로드를 거부할 수 있습니다.'
    '장치와 실제 등록 상태는 Status에서 확인하세요. 이 단계에서는 PC를 변경하지 않았습니다.'
    return
}
$os=Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$arch=(Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE
Assert-Platform ([int]$os.CurrentBuildNumber) $arch $os.InstallationType ([Environment]::Is64BitProcess)
$direct=Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'G321 Control\Direct'
$dll=Join-Path $direct 'g321_apo.dll'
if($Action -eq 'Status'){
    $target=Get-DirectTarget
    $spec=New-Registration $target $dll
    $fx=Read-DirectKey $spec.Fx
    if(!$fx){throw 'G321 output effect properties are unavailable.'}
    $bound=$fx.Values["$effectId,7"] -eq $clsid
    if($bound){
        Assert-RegistryState $spec Complete
        if((Get-Digest $dll) -ne $verified['g321_apo.dll']){throw 'Installed APO differs from this build.'}
    }
    [pscustomobject]@{Endpoint=$target.Endpoint;DirectRegistered=$bound;EffectsDisabled=[bool]$fx.Values[$disabled];AudioEngineLoad='Not verified'}
    return
}
if($Action -notin 'Install','Remove'){throw 'Unsupported direct operation.'}
$principal=[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if(!$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)){
    if(!$menu){throw 'Use elevated Windows PowerShell for Install/Remove, or start Setup-G321Direct.cmd.'}
    $params='-NoLogo -NoProfile -File "'+$PSCommandPath+'" -Action '+$Action
    $process=Start-Process -FilePath "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -ArgumentList $params -Verb RunAs -Wait -PassThru
    if($process.ExitCode -ne 0){throw '완료하지 못했습니다. 관리자 PowerShell에서 같은 명령을 실행해 오류를 확인하세요.'}
    Write-Host '작업을 마쳤습니다. 재생을 다시 시작한 후 상태를 확인하세요. 등록만으로 실제 음향 적용을 보장하지 않습니다.'
    return
}
. (Join-Path $PSScriptRoot 'AppDeployment.ps1')
$sourceDll=Join-Path $PSScriptRoot 'g321_apo.dll'
# The shared app deployer derives its ownership receipt from the family and selected payload hashes.
$selectedProfile=[pscustomobject]@{Family='Direct'}
$infs=@($sourceDll)
Set-AppLayout $PSScriptRoot
$journal=Join-Path $backups 'Direct-active.json'
$mutex=[Threading.Mutex]::new($false,'Global\G321Control-Package-D22C0B6A')
$owns=$false
try{
    try{$owns=$mutex.WaitOne(0)}catch [Threading.AbandonedMutexException]{$owns=$true}
    if(!$owns){throw 'Another setup operation is active.'}
    if($Action -eq 'Install'){
        Install-Direct
        'G321 Control 앱과 오디오 효과를 등록했습니다. 재생을 다시 시작하세요. 실제 오디오 엔진 로드는 확인되지 않았습니다.'
    }else{
        Remove-Direct
        '직접 등록한 효과와 앱을 제거했습니다. 개인 프리셋과 백업은 유지했습니다.'
    }
}finally{
    if($owns){$mutex.ReleaseMutex()}
    $mutex.Dispose()
}