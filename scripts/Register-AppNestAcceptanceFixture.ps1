<#
.SYNOPSIS
  Register or complete an explicitly generated synthetic test uninstall entry.
  FOR DISPOSABLE WINDOWS VM ONLY. Never run on the user's daily host.
  No real software is installed or uninstalled by this script.
#>
[CmdletBinding(SupportsShouldProcess=$true,ConfirmImpact='High')]
param(
  [Parameter(Mandatory=$true)][ValidateSet('Register','Complete')][string]$Action,
  [Parameter(Mandatory=$true)][string]$Source,
  [switch]$DisposableVM
)
$ErrorActionPreference='Stop'
if(-not $DisposableVM){throw 'Only a disposable VM: explicitly set -DisposableVM there.'}
$root=Get-Item -LiteralPath $Source -Force
if(!$root.PSIsContainer -or $root.PSDrive.Provider.Name -ne 'FileSystem' -or
    $root.Name -notmatch '^AppNestAcceptance-([0-9a-f]{32})-source$'){
    throw 'Use only the unique Source created by New-AppNestAcceptanceFixture.ps1.'
}
$id=$Matches[1]
$drive=[IO.DriveInfo]::new([IO.Path]::GetPathRoot($root.FullName))
if($drive.DriveType -ne [IO.DriveType]::Fixed -or $drive.DriveFormat -ne 'NTFS'){throw 'Expected fixed NTFS fixture.'}
for($p=$root;$null -ne $p;$p=$p.Parent){if($p.Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Reparse points are not supported.'}}
foreach($protected in @($env:WINDIR,$env:ProgramFiles,$env:ProgramData,$env:USERPROFILE,$env:APPDATA,$env:LOCALAPPDATA)){
    if($protected -and ($root.FullName -ieq $protected -or $protected.StartsWith($root.FullName.TrimEnd('\')+'\',[StringComparison]::OrdinalIgnoreCase))){
        throw 'Protected or broad folder is not a fixture.'
    }
}
$marker=Get-Item -LiteralPath (Join-Path $root.FullName 'AppNestAcceptance.marker') -Force
if($marker.PSIsContainer -or ($marker.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
    [IO.File]::ReadAllText($marker.FullName) -cne ("AppNest synthetic acceptance fixture v1"+[char]10)){throw 'Wrong fixture marker.'}
$exe=Get-Item -LiteralPath (Join-Path $root.FullName 'AppNestFixtureUninstaller.exe') -Force
if($exe.PSIsContainer -or ($exe.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
    (Get-FileHash -LiteralPath $exe.FullName -Algorithm SHA256).Hash -ne '664A2864CE758B2B1A10A2D03B78B22B33B071150C1C836D2CB52721F75AEEEA'){
    throw 'Expected the exact harmless uninstaller included in this acceptance kit.'
}
$keyName="AppNestAcceptance-$id"
$baseName='Software\Microsoft\Windows\CurrentVersion\Uninstall'
$values=[ordered]@{
    DisplayName="AppNest Acceptance $id";Publisher='AppNest Synthetic Fixture';DisplayVersion='1.0.0';
    InstallLocation=$root.FullName;UninstallString=('"'+$exe.FullName+'"')
}
$base=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($baseName,$true)
if($null -eq $base){throw 'The current-user uninstall registry base is unavailable; stop this test.'}
try{
    if($Action -eq 'Register'){
        $old=$base.OpenSubKey($keyName)
        if($null -ne $old){$old.Dispose();throw 'Fixture registration already exists; do not overwrite.'}
        if($PSCmdlet.ShouldProcess("HKCU\$baseName\$keyName",'Create unique synthetic test registration')){
            $key=$base.CreateSubKey($keyName)
            try{foreach($name in $values.Keys){$key.SetValue($name,$values[$name],[Microsoft.Win32.RegistryValueKind]::String)}}finally{$key.Dispose()}
            Write-Output "Registered synthetic fixture only: $($values.DisplayName)"
        }
    }else{
        $sentinel=Get-Item -LiteralPath (Join-Path $root.FullName 'uninstall-complete.txt') -Force
        if($sentinel.PSIsContainer -or ($sentinel.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
            [IO.File]::ReadAllText($sentinel.FullName) -cne ("synthetic uninstaller exited; no data removed"+[char]10)){
            throw 'Harmless fixture uninstall sentinel missing or invalid. Do not simulate removal yet.'
        }
        $key=$base.OpenSubKey($keyName)
        if($null -eq $key){throw 'No matching synthetic key.'}
        try{
            if($key.GetSubKeyNames().Count -ne 0 -or $key.GetValueNames().Count -ne $values.Count){
                throw 'Unexpected data in registration; leave it untouched.'
            }
            foreach($name in $values.Keys){
                if($key.GetValueKind($name) -ne [Microsoft.Win32.RegistryValueKind]::String -or
                    [string]$key.GetValue($name) -cne [string]$values[$name]){throw 'Fixture key identity changed; refuse removal.'}
            }
        }finally{$key.Dispose()}
        if($PSCmdlet.ShouldProcess("HKCU\$baseName\$keyName",'Remove only exact disposable synthetic registration')){
            $base.DeleteSubKey($keyName,$true)
            Write-Output 'Synthetic registration is now absent. No fixture or real application files were deleted.'
        }
    }
}finally{$base.Dispose()}
