param([Parameter(Mandatory)][guid]$Endpoint,[switch]$Benchmark)
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot
$vswhere=Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs=& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
Import-Module (Join-Path $vs 'Common7/Tools/Microsoft.VisualStudio.DevShell.dll')
Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64' | Out-Null
Push-Location (Join-Path $project 'target/release')
try {
    & cl.exe /nologo /EHsc /O2 /std:c++17 (Join-Path $PSScriptRoot 'Test-Apo.cpp') ole32.lib propsys.lib uuid.lib ksuser.lib psapi.lib
    if ($LASTEXITCODE -ne 0) {throw 'Test host build failed.'}
    $extra=@()
    if($Benchmark){$extra=@('--benchmark')}
    & ./Test-Apo.exe (Join-Path (Get-Location) 'g321_apo.dll') $Endpoint.ToString('B') @extra
    if ($LASTEXITCODE -ne 0) {throw 'Endpoint isolation test failed.'}
} finally { Pop-Location }

