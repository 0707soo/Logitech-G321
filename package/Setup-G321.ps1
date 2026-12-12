[CmdletBinding()]
param([ValidateSet('Menu','Plan','Install','Remove','Status')][string]$Action='Plan')
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'PackageFiles.ps1')
Assert-PackageFiles $PSScriptRoot
. (Join-Path $PSScriptRoot 'Manage-G321.ps1')
. (Join-Path $PSScriptRoot 'CatalogTrust.ps1')
. (Join-Path $PSScriptRoot 'AppDeployment.ps1')

$os=Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$native=(Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE
$selection=Select-PackageProfile ([int]$os.CurrentBuildNumber) $native $os.InstallationType ([Environment]::Is64BitProcess)
Set-DriverProfile $selection $PSScriptRoot
Assert-DriverIdentity $selection $PSScriptRoot
Set-AppLayout $PSScriptRoot
$identity=[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
$elevated=$identity.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$menu=$Action -eq 'Menu'
if($menu){
    Write-Host "G321 Control | $($selection.Family) x64 ($($os.CurrentBuildNumber))"
    Write-Host '1. 설치 전 확인   2. 설치   3. 설치 상태 확인   4. 제거   0. 닫기'
    $chosen=switch(Read-Host '번호를 입력하세요'){
        '1' {'Plan'}
        '2' {'Install'}
        '3' {'Status'}
        '4' {'Remove'}
        default {'Cancel'}
    }
    if($chosen -eq 'Cancel'){return}
    $Action=$chosen
}
if($Action -in @('Plan','Status')){
    [pscustomobject]@{Windows=$selection.Family;Build=$os.CurrentBuildNumber;Class=$selection.Class;GuiInstalled=[IO.File]::Exists($guiPath)}
    foreach($inf in $infs){
        $cat=[IO.Path]::ChangeExtension($inf,'cat')
        [pscustomobject]@{Catalog=$cat;Signature=(Get-AuthenticodeSignature -LiteralPath $cat).Status.ToString()}
    }
    Get-CheckedTarget
    return
}
if($Action -eq 'Install'){Assert-InstallCatalogs}
if(!$elevated){
    if(!$menu){throw 'Run Install or Remove in an elevated x64 Windows PowerShell, or use Setup-G321.cmd.'}
    # Re-run all package checks in the elevated process. The menu only passes a fixed action.
    $params='-NoLogo -NoProfile -File "'+$PSCommandPath+'" -Action '+$Action
    $proc=Start-Process -FilePath "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -ArgumentList $params -Verb RunAs -Wait -PassThru
    if($proc.ExitCode -eq 3010){Write-Warning 'Windows를 다시 시작한 다음 같은 설치 프로그램으로 설치를 마치세요.';return}
    if($proc.ExitCode -ne 0){throw "설치 또는 제거를 완료하지 못했습니다. 관리자 PowerShell에서 같은 작업을 실행해 오류를 확인하세요. ($($proc.ExitCode))"}
    Write-Host '작업이 끝났습니다. 설치 상태를 확인하세요. 재시작 안내가 있었다면 먼저 Windows를 다시 시작하세요.'
    return
}
$mutex=[Threading.Mutex]::new($false,'Global\G321Control-Package-D22C0B6A')
$owns=$false
try{
    try{$owns=$mutex.WaitOne(0)}catch [Threading.AbandonedMutexException]{$owns=$true}
    if(!$owns){throw 'Another package operation is active.'}
    Assert-AppState
    $before=Get-PackageState
    if($Action -eq 'Remove'){
        Remove-Pair
        foreach($inf in $infs){if(Get-Published $inf){throw "Removal pending for $inf"}}
        Remove-Application
        Write-Host '제거를 마쳤습니다. PC의 개인 프리셋과 설치 전 백업은 남겨 두었습니다.'
        return
    }
    if($Action -ne 'Install'){throw 'Unexpected setup action.'}
    $target=Get-CheckedTarget
    Initialize-InstallRoot
    $backup=(& (Join-Path $PSScriptRoot 'Backup-G321.ps1') -Directory $backups | Select-Object -Last 1).Path
    Write-Host "Backup: $backup"
    $manifest=Get-Content -LiteralPath (Join-Path $backup 'manifest.json') -Raw | ConvertFrom-Json
    if($manifest.endpoint -ne $target.Endpoint -or (Get-CheckedTarget).Endpoint -ne $target.Endpoint){throw 'Endpoint changed while backing up.'}
    $current=Get-PackageState
    foreach($inf in $infs){if($before[$inf] -ne $current[$inf]){throw 'Driver store changed during backup.'}}
    if(Invoke-InstallTransaction $before){
        Write-Warning 'Windows를 다시 시작한 다음 같은 설치 프로그램으로 설치를 마치세요.'
        exit 3010
    }
    Write-Host '시작 메뉴에서 G321 Control을 실행하세요. 상태 확인에서 PEQ 등록 여부를 확인할 수 있습니다. 실제 소리 반영은 별도 확인이 필요합니다.'
}finally{
    if($owns){$mutex.ReleaseMutex()}
    $mutex.Dispose()
}