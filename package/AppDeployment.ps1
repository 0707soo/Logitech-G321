# Fixed paths only. Never traverse or remove a user's preset directory.
function Set-AppLayout([string]$PackageRoot){
    $script:appSource=$PackageRoot
    $script:installRoot=Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'G321 Control'
    $script:appRoot=Join-Path $installRoot 'App'
    $script:backups=Join-Path $installRoot 'Backups'
    $script:shortcut=Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'G321 Control.lnk'
    $script:guiPath=Join-Path $appRoot 'g321-control-gui.exe'
    $script:receipt=$selectedProfile.Family+':'+((Get-DriverHashes $infs) -join ':')
}
function Get-DriverHashes([string[]]$Paths){
    foreach($path in $Paths){(Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash}
}
function Assert-ProtectedPath([string]$Path){
    $item=Get-Item -LiteralPath $Path -Force
    if($item.Attributes -band [IO.FileAttributes]::ReparsePoint){throw "Unexpected link: $Path"}
    $acl=Get-Acl -LiteralPath $Path
    $trusted=@('S-1-5-18','S-1-5-32-544','S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464')
    $sid=[Security.Principal.SecurityIdentifier]
    if($acl.GetOwner($sid).Value -notin $trusted){throw "Unexpected owner: $Path"}
    foreach($rule in $acl.GetAccessRules($true,$true,$sid)){
        if($rule.AccessControlType -eq 'Allow' -and !($rule.PropagationFlags -band [Security.AccessControl.PropagationFlags]::InheritOnly) -and
           ($rule.FileSystemRights.value__ -band 0x500D0156) -and $rule.IdentityReference.Value -notin $trusted){
            throw "Non-administrator write access: $Path"
        }
    }
}
function Protect-NewPath([string]$Path,[switch]$Private){
    $sddl='O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)'
    if(!$Private){$sddl+='(A;OICI;0x1200A9;;;BU)'}
    $acl=Get-Acl -LiteralPath $Path
    if(![IO.Directory]::Exists($Path)){$sddl=$sddl.Replace('OICI','')}
    $acl.SetSecurityDescriptorSddlForm($sddl)
    Set-Acl -LiteralPath $Path -AclObject $acl
    Assert-ProtectedPath $Path
}
function Initialize-InstallRoot {
    foreach($dir in @($installRoot,$backups)){
        if(Test-Path -LiteralPath $dir){Assert-ProtectedPath $dir}
        else{
            New-Item -ItemType Directory -Path $dir | Out-Null
            Protect-NewPath $dir -Private:($dir -eq $backups)
        }
    }
}
function Assert-AppTree([string]$Directory){
    Assert-ProtectedPath $Directory
    Assert-ProtectedPath (Join-Path $Directory 'preset')
    $marker=Join-Path $Directory 'installation.txt'
    Assert-ProtectedPath $marker
    if([IO.File]::ReadAllText($marker) -cne $receipt){throw 'Installed OS family or revision differs. Use the original installer to remove it.'}
    foreach($item in Get-ChildItem -LiteralPath $Directory -Force -Recurse){
        $relative=$item.FullName.Substring($Directory.Length+1).Replace('\','/')
        if($relative -notin ($AppFiles+@('installation.txt','preset'))){throw "Unmanaged item in program folder: $relative"}
        Assert-ProtectedPath $item.FullName
    }
    foreach($file in $AppFiles){
        $dest=Join-Path $Directory $file
        if((Get-FileHash -LiteralPath $dest).Hash -ne (Get-FileHash -LiteralPath (Join-Path $appSource $file)).Hash){
            throw "Different application revision: $file"
        }
    }
}
function Assert-AppState {
    if(Test-Path -LiteralPath $installRoot){Assert-ProtectedPath $installRoot}
    if(Test-Path -LiteralPath $appRoot){Assert-AppTree $appRoot}
    if(Test-Path -LiteralPath $shortcut){
        Assert-ProtectedPath $shortcut
        $link=(New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
        if($link.TargetPath -ne $guiPath -or $link.Arguments -or $link.Description -ne $receipt){
            throw 'An unrelated Start menu shortcut already exists.'
        }
    }
    if(Get-Process -Name 'g321-control','g321-control-gui' -ErrorAction SilentlyContinue){
        throw 'Close G321 Control, including the tray app, before continuing.'
    }
}
function Clear-AppFiles([string]$Directory){
    # Only files inside the fixed installation or our private, new staging directory.
    foreach($file in ($AppFiles+'installation.txt')){[IO.File]::Delete((Join-Path $Directory $file))}
    $preset=Join-Path $Directory 'preset'
    if([IO.Directory]::Exists($preset)){[IO.Directory]::Delete($preset)}
    [IO.Directory]::Delete($Directory)
}
function Publish-Application {
    $stage=Join-Path $installRoot ('Stage-'+[guid]::NewGuid().ToString('N'))
    $owned=$null
    $newLink=$false
    try{
        if(!(Test-Path -LiteralPath $appRoot)){
            New-Item -ItemType Directory -Path $stage | Out-Null
            $owned=$stage
            Protect-NewPath $stage
            New-Item -ItemType Directory -Path (Join-Path $stage 'preset') | Out-Null
            Protect-NewPath (Join-Path $stage 'preset')
            foreach($file in $AppFiles){
                $dest=Join-Path $stage $file
                [IO.File]::Copy((Join-Path $appSource $file),$dest,$false)
                Protect-NewPath $dest
            }
            $marker=Join-Path $stage 'installation.txt'
            [IO.File]::WriteAllText($marker,$receipt)
            Protect-NewPath $marker
            Assert-AppTree $stage
            [IO.Directory]::Move($stage,$appRoot)
            $owned=$appRoot
        }else{Assert-AppTree $appRoot}
        if(!(Test-Path -LiteralPath $shortcut)){
            $link=(New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
            $link.TargetPath=$guiPath
            $link.WorkingDirectory=$appRoot
            $link.Description=$receipt
            $link.Save()
            $newLink=$true
            Protect-NewPath $shortcut
        }
    }catch{
        $failure=$_
        try{
            if($newLink){[IO.File]::Delete($shortcut)}
            if($owned){Clear-AppFiles $owned}
        }catch{throw "Deployment failed: $($failure.Exception.Message) File cleanup incomplete: $($_.Exception.Message)"}
        throw $failure
    }
}
function Remove-Application {
    Assert-AppState
    if(Test-Path -LiteralPath $shortcut){[IO.File]::Delete($shortcut)}
    if(Test-Path -LiteralPath $appRoot){Clear-AppFiles $appRoot}
}