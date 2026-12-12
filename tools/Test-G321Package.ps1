[CmdletBinding(DefaultParameterSetName='Package')]
param(
    [Parameter(Mandatory,ParameterSetName='Package')][string]$Package,
    [Parameter(ParameterSetName='Package')][switch]$PresetsOnly,
    [Parameter(ParameterSetName='Package')][switch]$ManifestOnly,
    [Parameter(Mandatory,ParameterSetName='Mocks')][switch]$MockOnly
)
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot
. (Join-Path $project 'package/PackageFiles.ps1')
if(!$MockOnly){
    if($PresetsOnly -and $ManifestOnly){throw 'Select one verification mode.'}
    $Package=(Resolve-Path -LiteralPath $Package).Path
    Assert-PackageFiles $Package -PresetsOnly:$PresetsOnly
    foreach($relative in $PresetFiles){
        $path=Join-Path $Package $relative
        $data=Get-Content -Raw -Encoding UTF8 -LiteralPath $path | ConvertFrom-Json
        if($data.version -ne 1 -or $null -eq $data.bands -or $null -eq $data.preamp -or $null -eq $data.bypass){
            throw "Invalid bundled preset: $relative"
        }
    }
    if($PresetsOnly){'PASS: bundled preset JSON, attribution and SHA-256.';return}
    if($ManifestOnly){'PASS: complete inventory and file hashes (not publisher authentication).';return}
}
# Only load trusted source code. Never run Install or execute anything from the package.
. (Join-Path $project 'package/Manage-G321.ps1')
function Test-PackageMocks {
    $store=@{}
    $actions=[Collections.Generic.List[string]]::new()
    $badHash=$null
    $failAdd=$false
    $removeMode='ok'
    $restartAdd=$false
    $memberChecks=[Collections.Generic.List[string]]::new()
    function Assert-CatalogMembers([string]$Catalog,[string[]]$Members){
        foreach($member in $Members){$memberChecks.Add($member)}
    }
    $catalogs=@('NotSigned','NotSigned')
    function Get-AuthenticodeSignature([string]$LiteralPath){
        $i=if($LiteralPath -like '*g321peq*.cat'){0}else{1}
        [pscustomobject]@{Status=$catalogs[$i]}
    }
    function Get-Published([string]$Inf){
        if($Inf -eq $badHash){throw 'Revision mismatch'}
        $store[$Inf]
    }
    function Invoke-Pnp([string[]]$Arguments){
        if($Arguments[0] -eq '/add-driver'){
            $inf=$Arguments[1]
            $actions.Add("add "+[IO.Path]::GetFileName($inf))
            $store[$inf]=if($inf -eq $infs[0]){'oem92.inf'}else{'oem93.inf'}
            if($failAdd -and $inf -eq $infs[1]){throw 'injected PnP failure'}
            return $restartAdd
        }
        $published=$Arguments[1]
        $actions.Add("remove "+$published)
        if($removeMode -eq 'fail'){throw 'injected delete failure'}
        if($removeMode -eq 'pending'){return $false}
        foreach($k in @($store.Keys)){if($store[$k] -eq $published){$store.Remove($k)}}
        return $removeMode -eq 'restart'
    }
    function Expect-Failure([scriptblock]$Run,[string]$Pattern){
        try{& $Run | Out-Null}
        catch{if($_.Exception.Message -like $Pattern){return};throw}
        throw "Expected failure: $Pattern"
    }
    foreach($build in @(19044,19046,22000,22631,26101,26201,26300,28000)){
        Expect-Failure {Select-PackageProfile $build 'AMD64' 'Client' $true} 'Unsupported Windows build*'
    }
    Expect-Failure {Select-PackageProfile 26100 'ARM64' 'Client' $true} 'Requires*'
    Expect-Failure {Select-PackageProfile 26100 'AMD64' 'Server' $true} 'Requires*'
    Expect-Failure {Select-PackageProfile 26100 'AMD64' 'Client' $false} 'Requires*'
    foreach($build in @(19045,26100,26200)){
        $expectedFamily=if($build -eq 19045){'Win10'}else{'Win11'}
        if((Select-PackageProfile $build 'AMD64' 'Client' $true).Family -ne $expectedFamily){throw 'OS selection failed'}
    }
    Assert-UnsignedRehearsal
    Expect-Failure {Assert-InstallCatalogs} 'Trusted signed catalog required:*'
    $catalogs[1]='Valid'
    Expect-Failure {Assert-UnsignedRehearsal} 'Unsigned rehearsal requires*'
    $catalogs[0]='Valid'
    Expect-Failure {Assert-UnsignedRehearsal} 'Unsigned rehearsal requires*'
    Assert-InstallCatalogs
    if($actions.Count){throw 'Signing checks invoked PnP.'}
    if(($memberChecks -join '|') -ne (@($infs[0],$dll,$infs[1]) -join '|')){throw 'Incomplete checks for selected driver pair'}
    $store[$otherInfs[0]]='oem91.inf'
    Expect-Failure {Remove-Pair} 'Driver package for another Windows family*'
    Expect-Failure {Install-Pair} 'Driver package for another Windows family*'
    if($actions.Count){throw 'Cross-family changes attempted'}
    $store.Clear()
    if(Install-Pair){throw 'Unexpected restart.'}
    Remove-Pair
    Remove-Pair
    $order='add '+[IO.Path]::GetFileName($infs[0])+'|add '+[IO.Path]::GetFileName($infs[1])+'|remove oem93.inf|remove oem92.inf'
    if($store.Count -or ($actions -join '|') -ne $order){throw 'Install/remove order mismatch'}
    foreach($badHash in $infs){
        $actions.Clear()
        $store[$infs[0]]='oem92.inf'
        $store[$infs[1]]='oem93.inf'
        Expect-Failure {Remove-Pair} 'Revision mismatch'
        if($actions.Count -or $store.Count -ne 2){throw 'Revision mismatch allowed partial removal'}
    }
    $badHash=$null
    foreach($removeMode in @('pending','restart')){
        $actions.Clear()
        Expect-Failure {Remove-Pair} 'Removal pending*'
        if($actions.Count -ne 1 -or !$store[$infs[0]]){throw 'Pending extension did not protect component'}
    }
    $removeMode='ok'
    $store.Clear()
    $restartAdd=$true
    if(!(Install-Pair) -or $store.Count -ne 1 -or !$store[$infs[0]]){throw 'Component restart did not pause installation'}
    $restartAdd=$false
    $store.Clear()
    $failAdd=$true
    foreach($preexisting in @($false,$true)){
        if($preexisting){$store[$infs[0]]='oem92.inf'}
        Expect-Failure {Install-Pair} 'injected PnP failure'
        if($store.Count -ne [int]$preexisting -or $store.ContainsKey($infs[1])){throw 'Rollback ownership mismatch'}
    }
    $store.Clear()
    $removeMode='fail'
    Expect-Failure {Install-Pair} 'Install failed:*injected PnP failure*Rollback incomplete:*injected delete failure*'
    if($store.Count -ne 2){throw 'Failed rollback detached the dependent component'}
    $store.Clear()
    $failAdd=$false
    $removeMode='ok'
    $failPublish=$true
    function Publish-Application {if($failPublish){throw 'injected file failure'}}
    $store[$infs[0]]='oem92.inf'
    $snapshot=Get-PackageState
    Expect-Failure {Invoke-InstallTransaction $snapshot} 'injected file failure'
    if($store.Count -ne 1 -or !$store[$infs[0]]){throw 'Application rollback changed existing component'}
    $failPublish=$false
    if((Invoke-InstallTransaction $snapshot) -or $store.Count -ne 2){throw 'Application handoff failed'}
    "PASS: $($selectedProfile.Family) platform, INF identity, mock trust, dependency order, restart and app/driver rollback."
}
$trusted=Join-Path $project 'package'
foreach($platform in $Profiles){
    Set-DriverProfile $platform $trusted
    Assert-DriverIdentity $platform $trusted
    Test-PackageMocks
}
if($MockOnly){return}
$user=[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if($user.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)){throw 'Use a non-elevated PowerShell for rehearsal.'}
$os=Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$native=(Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE
$chosen=Select-PackageProfile ([int]$os.CurrentBuildNumber) $native $os.InstallationType ([Environment]::Is64BitProcess)
Set-DriverProfile $chosen $trusted
$packageInfs=@((Join-Path $Package $chosen.Component),(Join-Path $Package $chosen.Extension))
Assert-UnsignedRehearsal $packageInfs
for($i=0;$i -lt 2;$i++){
    if((Get-FileHash -LiteralPath $packageInfs[$i]).Hash -ne (Get-FileHash -LiteralPath $infs[$i]).Hash){
        throw 'INF differs from trusted source. Rehearsal refused.'
    }
}
$target=Get-Target
if($target.PEQ){throw 'Unsigned rehearsal expects the baseline target.'}
# Exercise the actual strings, property types and section references using SetupAPI.
# The INF is restricted to the packaged RenderChain and the destination is a new HKCU key.
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class G321InfTest {
    [DllImport("setupapi.dll",CharSet=CharSet.Unicode,SetLastError=true)]
    public static extern IntPtr SetupOpenInfFile(string path,IntPtr cls,uint style,out uint errorLine);
    [DllImport("setupapi.dll",CharSet=CharSet.Unicode,SetLastError=true)]
    public static extern bool SetupInstallFromInfSection(IntPtr hwnd,IntPtr inf,string section,uint flags,IntPtr root,string source,uint copy,IntPtr callback,IntPtr context,IntPtr devices,IntPtr device);
    [DllImport("setupapi.dll")] public static extern void SetupCloseInfFile(IntPtr inf);
}
"@
$ext=$infs[1]
$leaf='Software\G321Control-PackageTest-'+[guid]::NewGuid().ToString('N')
$root=[Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($leaf)
try{
    $line=[uint32]0
    $h=[G321InfTest]::SetupOpenInfFile($ext,0,2,[ref]$line)
    if($h -eq [IntPtr]::new(-1)){throw "Opening extension INF failed at $line : $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"}
    try{
        $ok=[G321InfTest]::SetupInstallFromInfSection(0,$h,'Headphones',4,$root.Handle.DangerousGetHandle(),$null,0,0,0,0,0)
        if(!$ok){throw [ComponentModel.Win32Exception]::new([Runtime.InteropServices.Marshal]::GetLastWin32Error())}
        $group=$root.OpenSubKey('FX\0')
        try{Assert-Chain $group $plus}finally{if($group){$group.Close()}}
        if(($root.GetSubKeyNames() -join '|') -ne 'FX'){throw 'Unexpected interface keys.'}
    }finally{[G321InfTest]::SetupCloseInfFile($h)}
}finally{$root.Close();[Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($leaf)}
'PASS: unsigned package, baseline device, trusted INF property types in HKCU.'
