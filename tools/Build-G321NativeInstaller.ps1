[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$AppZip,
    [Parameter(Mandatory)][ValidatePattern('^[A-Fa-f0-9]{64}$')][string]$AppZipSha256,
    [Parameter(Mandatory)][ValidatePattern('^[A-Fa-f0-9]{40}(-local)?$')][string]$InstallerSource,
    [Parameter(Mandatory)][string]$Output,
    [switch]$Preview4Recovery,
    [string]$Preview6Installer
)
# Developer build tool only. The generated setup EXE never invokes PowerShell.
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
$source=Join-Path (Split-Path $PSScriptRoot -Parent) 'package/native'
if($Preview4Recovery -and $Preview6Installer){throw 'Choose only one recovery edition.'}
$compiler=Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if(!(Test-Path -LiteralPath $compiler -PathType Leaf)){throw 'The Windows x64 .NET Framework compiler is not available.'}
if($Preview4Recovery -and ($InstallerSource -ne 'd5c704fd5e7e765f9b8b83ff61b6470b283c671b' -or
   $AppZipSha256 -ne 'a1c9dc0b42554be7d787aae5c91a4740693a9598e81fc02bf6db3665a05684f1')){
    throw 'Preview.4 recovery must use the exact released application payload and source reference.'
}
$inputZip=(Resolve-Path -LiteralPath $AppZip).ProviderPath
if((Get-FileHash -LiteralPath $inputZip -Algorithm SHA256).Hash -ne $AppZipSha256){throw 'Verified application ZIP SHA-256 differs.'}
$fullOutput=$ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
if(Test-Path -LiteralPath $fullOutput){throw 'Output already exists.'}
$null=New-Item -ItemType Directory -Force -Path (Split-Path -Parent $fullOutput)
$stage=(New-Item -ItemType Directory -Path (Join-Path $env:TEMP ('g321-native-build-'+[guid]::NewGuid().ToString('N')))).FullName
Add-Type -AssemblyName System.IO.Compression,System.IO.Compression.FileSystem
try{
    $payload=Join-Path $stage 'payload.zip'
    $allowed=@('g321-control-gui.exe','g321-control.exe','g321_apo.dll','THIRD-PARTY-NOTICES.txt','BUILD-INFO.txt',
        'preset/Default.json','preset/Presence + Treble.json','preset/Bass Boost.json','preset/Talking.json','preset/Gaming.json','preset/SOURCES.md')
    $raw=[IO.Compression.ZipFile]::OpenRead($inputZip)
    try{
        $all=@{}
        foreach($entry in $raw.Entries){
            $name=$entry.FullName.Replace('\','/')
            if($name -cnotin $allowed){continue}
            if($all.ContainsKey($name) -or $entry.Length -le 0 -or $entry.Length -gt 12582912){throw "Invalid input: $name"}
            $stream=$entry.Open()
            $memory=[IO.MemoryStream]::new()
            try{$stream.CopyTo($memory); $all[$name]=$memory.ToArray()}finally{$stream.Dispose();$memory.Dispose()}
        }
    }finally{$raw.Dispose()}
    if($all.Count -ne $allowed.Count){throw 'An application payload file is missing.'}
    $baseInfo=[Text.Encoding]::ASCII.GetString([byte[]]$all['BUILD-INFO.txt']).Trim()
    $all['BUILD-INFO.txt']=[Text.Encoding]::ASCII.GetBytes($baseInfo+[char]10+'Native installer source: '+$InstallerSource+[char]10)
    $hash=[Security.Cryptography.SHA256]::Create()
    try{
        $manifest=foreach($name in ($allowed | Sort-Object -CaseSensitive)){
            ([BitConverter]::ToString($hash.ComputeHash([byte[]]$all[$name])).Replace('-','').ToLowerInvariant()+'  '+$name)
        }
    }finally{$hash.Dispose()}
    $all['SHA256SUMS.txt']=[Text.Encoding]::ASCII.GetBytes(($manifest -join [char]10)+[char]10)
    $outputZip=[IO.Compression.ZipFile]::Open($payload,[IO.Compression.ZipArchiveMode]::Create)
    try{
        foreach($name in ($all.Keys | Sort-Object -CaseSensitive)){
            $member=$outputZip.CreateEntry($name,[IO.Compression.CompressionLevel]::Optimal)
            $stream=$member.Open()
            [byte[]]$bytes=$all[$name]
            try{$stream.Write($bytes,0,$bytes.Length)}finally{$stream.Dispose()}
        }
    }finally{$outputZip.Dispose()}
    $stageExe=Join-Path $stage 'G321-Control-Setup.exe'
    $sources=@('Program.cs','DirectRegistry.cs','DirectFiles.cs','AudioService.cs') | ForEach-Object {Join-Path $source $_}
    $define=@()
    if(!$Preview4Recovery){
        $sources+=Join-Path $source 'InstalledProcess.cs'
        $sources+=Join-Path $source 'AppShortcuts.cs'
    }
    if($Preview4Recovery){
        $repoRoot=Split-Path $PSScriptRoot -Parent
        $tag=git -C $repoRoot rev-parse --verify refs/tags/v0.1.0-preview.4
        if($LASTEXITCODE -ne 0 -or $tag -ne $InstallerSource){throw 'The exact preview.4 source tag is required.'}
        $archive=Join-Path $stage 'preview4-source.zip'
        git -C $repoRoot archive --format=zip --output=$archive $tag package/native/DirectRegistry.cs
        if($LASTEXITCODE -ne 0){throw 'Extracting preview.4 registry source failed.'}
        $oldSource=Join-Path $stage 'preview4-source'
        [IO.Compression.ZipFile]::ExtractToDirectory($archive,$oldSource)
        $recoveryBase=git -C $repoRoot rev-parse --verify refs/tags/v0.1.0-preview.9
        if($LASTEXITCODE -ne 0 -or $recoveryBase -ne '5cbc9271ad65ac79ba81da4a84452823de53e8c2'){
            throw 'The exact preview.9 recovery host source tag is required.'
        }
        $hostZip=Join-Path $stage 'preview4-recovery-host.zip'
        git -C $repoRoot archive --format=zip --output=$hostZip $recoveryBase package/native/Program.cs package/native/DirectFiles.cs package/native/AudioService.cs
        if($LASTEXITCODE -ne 0){throw 'Extracting the recovery host source failed.'}
        [IO.Compression.ZipFile]::ExtractToDirectory($hostZip,$oldSource)
        $sources=@('Program.cs','DirectRegistry.cs','DirectFiles.cs','AudioService.cs') |
            ForEach-Object {Join-Path $oldSource ('package/native/'+$_)}
        $define=@('/define:PREVIEW4_RECOVERY')
    }
    $legacyResources=@()
    if($Preview6Installer){
        $oldExe=(Resolve-Path -LiteralPath $Preview6Installer).ProviderPath
        if((Get-FileHash -LiteralPath $oldExe -Algorithm SHA256).Hash -ne '723065EC517A941DB3F3E3BF28F6D15E7E593CA64883495416D6AD93B5F54024'){
            throw 'Use the exact published v0.1.0-preview.6 installer for its recovery record.'
        }
        # Read a verified release's embedded payload without invoking its entry point.
        $oldAssembly=[Reflection.Assembly]::Load([IO.File]::ReadAllBytes($oldExe))
        $oldPayload=$oldAssembly.GetManifestResourceStream('G321.Setup.Payload.zip')
        if(!$oldPayload){throw 'The preview.6 payload is missing.'}
        $oldZip=Join-Path $stage 'preview6-recovery.zip'
        try{
            $out=[IO.File]::Open($oldZip,'CreateNew','Write','None')
            try{$oldPayload.CopyTo($out)}finally{$out.Dispose()}
        }finally{$oldPayload.Dispose()}
        $legacyResources=@("/resource:$oldZip,G321.Setup.Preview6Payload.zip")
    }

    & $compiler @define @legacyResources /nologo /target:exe /langversion:5 /platform:x64 /optimize+ /warn:4 /warnaserror+ /codepage:65001 /reference:System.IO.Compression.dll /reference:System.IO.Compression.FileSystem.dll "/win32manifest:$(Join-Path $source 'Setup.manifest')" "/resource:$payload,G321.Setup.Payload.zip" "/out:$stageExe" @sources
    if($LASTEXITCODE -ne 0){throw 'Installer compilation failed.'}
    & $stageExe --verify
    if($LASTEXITCODE -ne 0){throw 'Built installer verification failed.'}
    & $stageExe --self-test
    if($LASTEXITCODE -ne 0){throw 'Built installer self-test failed.'}
    [IO.File]::Copy($stageExe,$fullOutput,$false)
    Get-FileHash -LiteralPath $fullOutput -Algorithm SHA256
}finally{Remove-Item -LiteralPath $stage -Recurse -Force}
