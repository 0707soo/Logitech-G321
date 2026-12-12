[CmdletBinding()]
param([Parameter(Mandatory)][string]$Backup)
$ErrorActionPreference='Stop'
$manifest=Get-Content -Raw -LiteralPath (Join-Path $Backup 'manifest.json') | ConvertFrom-Json
$snapshot=Join-Path $Backup 'endpoint.reg'
if((Get-FileHash -LiteralPath $snapshot).Hash -ne $manifest.sha256){throw 'Snapshot checksum mismatch.'}
$id=([guid]$manifest.endpoint).ToString('B')
$root="HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\$id"
if($manifest.registry -ne $root){throw 'Unexpected registry root.'}
$lines=Get-Content -LiteralPath $snapshot -Encoding Unicode
$token=[guid]::NewGuid().ToString('N')
$leaf="Software\G321Control-RecoveryTest-$token"
$tempRoot="HKEY_CURRENT_USER\$leaf"
$rootPattern='^\['+[regex]::Escape($root)+'(?:\\[^\[\]]+)*\]$'
if($lines[0] -ne 'Windows Registry Editor Version 5.00'){throw 'Invalid snapshot.'}
# Only endpoint keys and reg.exe-exported data lines are admitted.
$remapped=foreach($line in $lines){
    if($line -match $rootPattern){$line.Replace($root,$tempRoot)}
    elseif($line -match '^(?:$|Windows Registry Editor Version 5\.00$|"[^"]+"=|  [0-9a-fA-F]{2}(?:,|$))'){$line}
    else{throw "Unexpected registry export syntax."}
}
$folder=(Resolve-Path -LiteralPath $Backup).Path
$import=Join-Path $folder "$token-import.reg"
$export=Join-Path $folder "$token-export.reg"
if([Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($leaf)){throw 'Scratch key exists.'}
try{
    $remapped | Set-Content -LiteralPath $import -Encoding Unicode
    & reg.exe import $import
    if($LASTEXITCODE -ne 0){throw 'Scratch import failed.'}
    & reg.exe export $tempRoot $export
    if($LASTEXITCODE -ne 0){throw 'Scratch export failed.'}
    $restored=(Get-Content -Raw -LiteralPath $export -Encoding Unicode).Replace($tempRoot,$root)
    $original=Get-Content -Raw -LiteralPath $snapshot -Encoding Unicode
    if($restored -cne $original){throw 'Round-trip mismatch.'}
    'Verified endpoint values and registry types in an isolated scratch key.'
} finally {
    # Only the unique, newly generated scratch key is removed.
    [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($leaf,$false)
    foreach($file in @($import,$export)){if(Test-Path -LiteralPath $file){Remove-Item -LiteralPath $file}}
}
