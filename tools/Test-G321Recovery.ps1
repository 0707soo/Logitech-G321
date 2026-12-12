[CmdletBinding(DefaultParameterSetName='Recovery')]
param(
    [Parameter(Mandatory,ParameterSetName='Recovery')][string]$Backup,
    [Parameter(Mandatory,ParameterSetName='Check')][switch]$SelfTest
)
$ErrorActionPreference='Stop'
function ConvertTo-ScratchSnapshot([string[]]$Lines,[guid]$Endpoint,[guid]$Token){
    $root='HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\'+$Endpoint.ToString('B')
    $tempRoot='HKEY_CURRENT_USER\Software\G321Control-RecoveryTest-'+$Token.ToString('N')
    $header='^\['+[regex]::Escape($root)+'(?<suffix>(?:\\[^\x00-\x1f\\\[\]]+)*)\]\z'
    $value='^(?:@|"(?:[^"\\]|\\["\\])*")=(?<data>.*)\z'
    $bytes='^(?:[0-9a-f]{2}(?:,[0-9a-f]{2})*(?:,\\)?)?\z'
    if($Lines.Count -lt 2 -or $Lines[0] -cne 'Windows Registry Editor Version 5.00'){throw 'Invalid snapshot.'}
    $Lines[0]
    $seenRoot=$false
    $continued=$false
    foreach($line in $Lines[1..($Lines.Count-1)]){
        if($line -match '[\x00-\x1f]'){throw 'Control character in snapshot.'}
        if($continued){
            if(!$line.StartsWith('  ') -or $line.Length -le 2 -or $line.Substring(2) -notmatch $bytes){throw 'Invalid binary continuation.'}
            $continued=$line.EndsWith('\')
        }elseif($line -match $header){
            # Never copy a registry header from the snapshot, even if GUID casing differs.
            $suffix=$Matches['suffix']
            if(!$seenRoot -and $suffix.Length){throw 'Missing endpoint root.'}
            $seenRoot=$true
            '['+$tempRoot+$suffix+']'
            continue
        }elseif($line.Length){
            if(!$seenRoot -or $line -notmatch $value){throw 'Unexpected registry export syntax.'}
            $data=$Matches['data']
            if($data -match '^hex(?:\([0-9a-f]{1,8}\))?:(.*)\z'){
                if($Matches[1] -notmatch $bytes){throw 'Invalid binary data.'}
                $continued=$line.EndsWith('\')
            }elseif($data -notmatch '^(?:"(?:[^"\\]|\\["\\])*"|dword:[0-9a-f]{8})\z'){throw 'Unexpected registry value.'}
        }
        $line
    }
    if(!$seenRoot -or $continued){throw 'Incomplete snapshot.'}
}
if($SelfTest){
    $endpoint=[guid]'3aa111ab-bbbb-ccc0-9876-abcdefabcdef'
    $token=[guid]::NewGuid()
    $root='HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\'+$endpoint.ToString('B').ToUpperInvariant()
    $scratch='HKEY_CURRENT_USER\Software\G321Control-RecoveryTest-'+$token.ToString('N')
    $sample=@('Windows Registry Editor Version 5.00','',"[$root]",'"DeviceState"=dword:00000001',"[$root\Properties]",'"Device"="USB\\abc"','"bytes"=hex(7):01,00,\','  ff,00','')
    $result=@(ConvertTo-ScratchSnapshot $sample $endpoint $token)
    if($result.Count -ne $sample.Count -or $result[2] -cne "[$scratch]" -or $result[4] -cne "[$scratch\Properties]"){throw 'Scratch root mismatch.'}
    foreach($bad in @('[HKEY_LOCAL_MACHINE\Other]',"[-$root]",'@=-','"bad"=dword:0','"bytes"=hex:ab,\','"bad"="x"extra')){
        try{ConvertTo-ScratchSnapshot ($sample+$bad) $endpoint $token | Out-Null}
        catch{continue}
        throw 'Unexpected syntax accepted.'
    }
    'PASS: synthetic uppercase endpoint, HKCU remap, values, continuations and rejection. No registry access.'
    return
}
$user=[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if($user.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)){throw 'Use non-elevated PowerShell for recovery rehearsal.'}
$manifest=Get-Content -Raw -LiteralPath (Join-Path $Backup 'manifest.json') | ConvertFrom-Json
$snapshot=Join-Path $Backup 'endpoint.reg'
$bytes=[IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $snapshot).Path)
$sha=[Security.Cryptography.SHA256]::Create()
try{$hash=[BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-','')}finally{$sha.Dispose()}
if($hash -ne $manifest.sha256){throw 'Snapshot checksum mismatch.'}
$id=[guid]$manifest.endpoint
$root='HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render\'+$id.ToString('B')
if($manifest.registry -ne $root){throw 'Unexpected registry root.'}
if($bytes.Length -lt 2 -or $bytes[0] -ne 255 -or $bytes[1] -ne 254){throw 'Expected UTF-16LE registry export.'}
$raw=[Text.UnicodeEncoding]::new($false,$false,$true).GetString($bytes,2,$bytes.Length-2)
$token=[guid]::NewGuid()
$leaf='Software\G321Control-RecoveryTest-'+$token.ToString('N')
$tempRoot="HKEY_CURRENT_USER\$leaf"
$remapped=@(ConvertTo-ScratchSnapshot ($raw -split '\r?\n') $id $token)
$folder=Join-Path ([IO.Path]::GetTempPath()) ('G321Recovery-'+$token.ToString('N'))
$import=Join-Path $folder 'scratch.reg'
$export=Join-Path $folder 'verified.reg'
$reg=Join-Path $env:SystemRoot 'System32/reg.exe'
if([Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($leaf)){throw 'Scratch key exists.'}
New-Item -ItemType Directory -Path $folder | Out-Null
try{
    $expected=$remapped -join [Environment]::NewLine
    [IO.File]::WriteAllText($import,$expected,[Text.Encoding]::Unicode)
    & $reg import $import
    if($LASTEXITCODE -ne 0){throw 'Scratch import failed.'}
    & $reg export $tempRoot $export
    if($LASTEXITCODE -ne 0){throw 'Scratch export failed.'}
    $restored=Get-Content -Raw -LiteralPath $export -Encoding Unicode
    if($restored -cne $expected){throw 'Round-trip mismatch.'}
    'Verified endpoint values and registry types in an isolated scratch key.'
} finally {
    [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($leaf,$false)
    foreach($file in @($import,$export)){if(Test-Path -LiteralPath $file){Remove-Item -LiteralPath $file}}
    [IO.Directory]::Delete($folder)
}
