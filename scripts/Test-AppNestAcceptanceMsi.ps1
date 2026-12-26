# Read-only static validation of the unique AppNest acceptance fixture MSI.
# Does not install, uninstall, evaluate actions, or modify the registry.
[CmdletBinding()]
param([Parameter(Mandatory=$true)][string]$MsiPath)
$ErrorActionPreference='Stop'
$MsiPath=(Resolve-Path -LiteralPath $MsiPath).Path
if([IO.Path]::GetFileName($MsiPath) -ne 'AppNestAcceptanceFixture.msi'){throw 'Expected the named fixture MSI only'}
$installer=New-Object -ComObject WindowsInstaller.Installer
$db=$installer.GetType().InvokeMember('OpenDatabase','InvokeMethod',$null,$installer,@($MsiPath,0))
function Query-Msi([string]$Sql,[int]$Columns){
    $view=$db.GetType().InvokeMember('OpenView','InvokeMethod',$null,$db,@($Sql))
    try{
        $null=$view.GetType().InvokeMember('Execute','InvokeMethod',$null,$view,$null)
        while($null -ne ($row=$view.GetType().InvokeMember('Fetch','InvokeMethod',$null,$view,$null))){
            $values=@();for([int]$k=1;$k -le $Columns;$k++){
                $values+=$row.GetType().InvokeMember('StringData','GetProperty',$null,$row,[object[]]@([int]$k))
            }; $values -join '|'
        }
    }finally{$null=$view.GetType().InvokeMember('Close','InvokeMethod',$null,$view,$null)}
}
$props=@{}; foreach($line in @(Query-Msi 'SELECT `Property`,`Value` FROM `Property`' 2)){$parts=$line.Split('|',2);$props[$parts[0]]=$parts[1]}
if($props.ProductCode -ne '{6434453E-1AFA-4673-ACAF-1AF674191A4E}' -or $props.ProductName -ne 'AppNest Acceptance MSI Fixture 6434453E' -or $props.Manufacturer -ne 'AppNest Acceptance Test' -or $props.ProductVersion -ne '1.0.0' -or $props.ContainsKey('ALLUSERS')){throw 'Unexpected fixture identity or machine-wide install setting'}
$tables=@(Query-Msi 'SELECT `Name` FROM `_Tables`' 1)
$allowed=@('File','Registry','RemoveFile','Component','Directory','CustomAction','Feature','FeatureComponents','Property','AdminUISequence','AdminExecuteSequence','AdvtExecuteSequence','InstallUISequence','InstallExecuteSequence','Media','MsiFileHash','_Validation')
if(Compare-Object $allowed $tables){throw 'Unexpected MSI table(s)'}
$ca=@(Query-Msi 'SELECT `Action`,`Type`,`Source`,`Target` FROM `CustomAction`' 4)
if($ca.Count -ne 1 -or $ca[0] -ne 'SetARPINSTALLLOCATION|51|ARPINSTALLLOCATION|[INSTALLFOLDER]'){throw 'Unexpected custom action'}
$file=@(Query-Msi 'SELECT `Component_`,`FileName`,`FileSize` FROM `File`' 3)
if($file.Count -ne 1 -or $file[0] -notmatch '^FixturePayload\|(?:[^|]+\|)?appnest-fixture\.txt\|102$'){throw 'Unexpected fixture file'}
$reg=@(Query-Msi 'SELECT `Root`,`Key`,`Name`,`Value`,`Component_` FROM `Registry`' 5)
if($reg.Count -ne 1 -or $reg[0] -ne '1|Software\AppNestAcceptanceMSI-6434453E|Installed|#1|FixturePayload'){throw 'Unexpected registry resource'}
$remove=@(Query-Msi 'SELECT `Component_`,`FileName`,`DirProperty`,`InstallMode` FROM `RemoveFile`' 4)
if($remove.Count -ne 1 -or $remove[0] -ne 'FixturePayload||INSTALLFOLDER|2'){throw 'Unexpected deletion rule'}
$dirs=@(Query-Msi 'SELECT `Directory`,`Directory_Parent`,`DefaultDir` FROM `Directory`' 3)
if($dirs.Count -ne 3 -or @($dirs|Where-Object{$_ -match '^INSTALLFOLDER\|LocalAppDataFolder\|(?:[^|]+\|)?AppNestAcceptanceMSI-6434453E$'}).Count -ne 1){throw 'Unexpected fixture target directory'}
$components=@(Query-Msi 'SELECT `Component`,`ComponentId`,`Directory_`,`Attributes` FROM `Component`' 4)
if($components.Count -ne 1 -or $components[0] -ne 'FixturePayload|{A585D9B0-8E4F-4E58-B232-18955F07B9E4}|INSTALLFOLDER|260'){throw 'Unexpected component'}
$actions=@(Query-Msi 'SELECT `Action` FROM `InstallExecuteSequence`' 1)
if($actions -contains 'RemoveExistingProducts' -or $actions -contains 'InstallServices' -or $actions -contains 'StartServices' -or $actions -notcontains 'SetARPINSTALLLOCATION'){throw 'Unexpected execution sequence'}
$summary=$db.GetType().InvokeMember('SummaryInformation','GetProperty',$null,$db,@(0))
$template=$summary.GetType().InvokeMember('Property','GetProperty',$null,$summary,@(7));$flags=[int]$summary.GetType().InvokeMember('Property','GetProperty',$null,$summary,@(15))
if($template -ne 'x64;1033' -or ($flags -band 8) -eq 0){throw 'Unexpected architecture or elevation flag'}
[pscustomobject]@{ProductCode=$props.ProductCode;Template=$template;Scope='per-user';FileCount=1;CustomActions='SetARPINSTALLLOCATION only';SHA256=(Get-FileHash -LiteralPath $MsiPath -Algorithm SHA256).Hash;Result='Static fixture checks passed; not installed'}
