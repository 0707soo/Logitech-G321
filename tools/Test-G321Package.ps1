param([Parameter(Mandatory)][string]$Package)
$ErrorActionPreference='Stop'
$Package=(Resolve-Path -LiteralPath $Package).Path
. (Join-Path $Package 'Manage-G321.ps1')
$target=Get-Target
if($target.PEQ){throw 'Unsigned rehearsal expects the baseline target.'}
try{
    & (Join-Path $Package 'Manage-G321.ps1') Install
    throw 'Unsigned install accepted.'
}catch{if($_.Exception.Message -notlike 'Trusted signed catalog required:*'){throw}}
foreach($inf in $infs){
    $cat=[IO.Path]::ChangeExtension($inf,'cat')
    if((Get-AuthenticodeSignature -LiteralPath $cat).Status -ne 'NotSigned'){throw 'Expected an unsigned catalog.'}
}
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
# Rehearse the controller with an in-memory driver store and injected PnP failure.
$store=@{}
$actions=[Collections.Generic.List[string]]::new()
function Get-Published([string]$Inf){$store[$Inf]}
function Invoke-Pnp([string[]]$Arguments){
    if($Arguments[0] -eq '/add-driver'){
        $inf=$Arguments[1]
        $actions.Add("add "+[IO.Path]::GetFileName($inf))
        $store[$inf]=if($inf -eq $infs[0]){'oem92.inf'}else{'oem93.inf'}
        if($fail -and $inf -eq $infs[1]){throw 'injected PnP failure'}
    }else{
        $published=$Arguments[1]
        $actions.Add("remove "+$published)
        foreach($k in @($store.Keys)){if($store[$k] -eq $published){$store.Remove($k)}}
    }
}
$fail=$false
Install-Pair
Remove-Owned $infs[1]
Remove-Owned $infs[0]
Remove-Owned $infs[0]
if($store.Count -or ($actions -join '|') -ne 'add g321peq.inf|add g321extension.inf|remove oem93.inf|remove oem92.inf'){throw 'Install/remove order mismatch'}
$fail=$true
foreach($preexisting in @($false,$true)){
    if($preexisting){$store[$infs[0]]='oem92.inf'}
    try{Install-Pair;throw 'Failure was not propagated'}catch{if($_.Exception.Message -ne 'injected PnP failure'){throw}}
    if($store.Count -ne [int]$preexisting -or $store.ContainsKey($infs[1])){throw 'Rollback ownership mismatch'}
}
"PASS: actual INF registry types, G321 baseline, unsigned refusal, install/remove order, retry and partial rollback."
