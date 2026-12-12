[CmdletBinding()]
param([string]$Directory = (Join-Path $PSScriptRoot '../backups'))
$ErrorActionPreference = 'Stop'
$render = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render'
$targets = @(Get-ChildItem -LiteralPath $render | Where-Object {
    $_.GetValue('DeviceState') -eq 1 -and
    (Get-Item -LiteralPath ($_.PSPath+'\Properties')).GetValue('{b3f8fa53-0004-438e-9003-51a46e139bfc},2') -match '^\{1\}\.USB\\VID_046D&PID_0B39&MI_00\\[^\\]+$'
})
if ($targets.Count -ne 1) { throw "Expected one active G321 render endpoint; found $($targets.Count)." }
$folder = Join-Path $Directory ([DateTime]::UtcNow.ToString('yyyyMMddTHHmmssfffffffZ'))
New-Item -ItemType Directory -Path $folder -ErrorAction Stop | Out-Null
$key = $targets[0]
$reg = Join-Path $folder 'endpoint.reg'
$regExe=Join-Path $env:SystemRoot 'System32/reg.exe'
& $regExe export $key.Name $reg
if ($LASTEXITCODE -ne 0) {throw 'Endpoint export failed.'}
$acl = @($key) + @(Get-ChildItem -LiteralPath $key.PSPath -Recurse) | ForEach-Object {
    [ordered]@{key=$_.Name; sddl=(Get-Acl -LiteralPath $_.PSPath).Sddl}
}
$fx = Get-Item -LiteralPath ($key.PSPath+'\FxProperties') -ErrorAction SilentlyContinue
$snapshotHash=(Get-FileHash -LiteralPath $reg).Hash
[ordered]@{endpoint=$key.PSChildName; registry=$key.Name; sha256=$snapshotHash; acl=$acl; fxNames=@(if($fx){$fx.GetValueNames()})} |
    ConvertTo-Json -Depth 6 | Set-Content -Encoding UTF8 (Join-Path $folder 'manifest.json')
$second=Join-Path $folder 'verification.tmp'
& $regExe export $key.Name $second
if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $second).Hash -ne $snapshotHash -or
    (Get-FileHash -LiteralPath $reg).Hash -ne $snapshotHash) {throw 'Snapshot changed during backup.'}
Remove-Item -LiteralPath $second
Resolve-Path -LiteralPath $folder
