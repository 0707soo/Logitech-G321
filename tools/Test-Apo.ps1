[CmdletBinding(DefaultParameterSetName='Device')]
param(
    [Parameter(Mandatory,ParameterSetName='Device')][guid]$Endpoint,
    [Parameter(ParameterSetName='Device')][switch]$Benchmark,
    [Parameter(Mandatory,ParameterSetName='Private')][switch]$PrivateOnly,
    [switch]$Win11,
    [string]$Dll
)
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot
if(!$Dll){$Dll=Join-Path $project 'target/release/g321_apo.dll'}
$Dll=(Resolve-Path -LiteralPath $Dll).Path
$vswhere=Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs=& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
Import-Module (Join-Path $vs 'Common7/Tools/Microsoft.VisualStudio.DevShell.dll')
Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=x64 -host_arch=x64' | Out-Null
$scratch=New-Item -ItemType Directory -Path (Join-Path $project ('target/apo-test/'+[guid]::NewGuid().ToString('N')))
Push-Location -LiteralPath $scratch.FullName
try {
    & cl.exe /nologo /EHsc /O2 /std:c++17 (Join-Path $PSScriptRoot 'Test-Apo.cpp') ole32.lib propsys.lib uuid.lib ksuser.lib psapi.lib
    if ($LASTEXITCODE -ne 0) {throw 'Test host build failed.'}
    $extra=@()
    if($Benchmark){$extra=@('--benchmark')}
    if($Win11){$extra+=@('--win11')}
    $mode=if($PrivateOnly){'--private'}else{$Endpoint.ToString('B')}
    & ./Test-Apo.exe $Dll $mode @extra
    if ($LASTEXITCODE -ne 0) {throw 'Endpoint isolation test failed.'}
} finally { Pop-Location; Remove-Item -LiteralPath $scratch.FullName -Recurse -Force }

