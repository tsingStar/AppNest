<#
.SYNOPSIS
  Create new synthetic AppNest acceptance data on two explicitly chosen NTFS
  parents in a disposable Windows VM. Does not modify existing data or settings.
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory=$true)][string]$SourceParent,
  [Parameter(Mandatory=$true)][string]$DestinationParent
)
$ErrorActionPreference = "Stop"
function Get-PhysicalTestParent([string]$Path) {
  $item = Get-Item -LiteralPath $Path -Force -ErrorAction Stop
  if (-not $item.PSIsContainer -or -not $item.PSDrive -or $item.PSDrive.Provider.Name -ne "FileSystem") {
    throw "Expected an existing filesystem folder."
  }
  $resolved = $item.FullName
  $volume = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($resolved))
  if ($volume.DriveFormat -ne "NTFS" -or $volume.DriveType -ne [IO.DriveType]::Fixed -or
      $resolved.TrimEnd('\') -eq $volume.RootDirectory.FullName.TrimEnd('\')) {
    throw "Choose an existing dedicated folder on a fixed local NTFS drive, not a drive root."
  }
  for ($parent = $item; $null -ne $parent; $parent = $parent.Parent) {
    if ($parent.Attributes -band [IO.FileAttributes]::ReparsePoint) {
      throw "A parent directory is a reparse point."
    }
  }
  # Never use broad Windows, Program Files, ProgramData, or user-profile roots.
  foreach ($protected in @($env:WINDIR,$env:ProgramFiles,$env:ProgramData,$env:USERPROFILE,$env:APPDATA,$env:LOCALAPPDATA)) {
    if ($protected -and ($resolved.TrimEnd('\') -ieq $protected.TrimEnd('\') -or
        $protected.StartsWith($resolved.TrimEnd('\')+'\',[StringComparison]::OrdinalIgnoreCase))) {
      throw "Choose a dedicated test folder, not a broad system/data location."
    }
  }
  if ($env:WINDIR -and $resolved.StartsWith($env:WINDIR.TrimEnd('\')+'\',[StringComparison]::OrdinalIgnoreCase)) {
    throw "Windows system directory is not a test location."
  }
  return $resolved
}
$sourceBase = Get-PhysicalTestParent $SourceParent
$destBase = Get-PhysicalTestParent $DestinationParent
if ([IO.Path]::GetPathRoot($sourceBase) -ieq [IO.Path]::GetPathRoot($destBase)) {
  throw "For actual cross-volume VM acceptance choose two separate NTFS drives."
}
$id = "AppNestAcceptance-" + [Guid]::NewGuid().ToString("N")
$source = Join-Path $sourceBase "$id-source"
$vault = Join-Path $destBase "$id-vault"
if ((Test-Path -LiteralPath $source) -or (Test-Path -LiteralPath $vault)) {
  throw "Fixture path collision; no existing directory is reused."
}
$null = [IO.Directory]::CreateDirectory($source)
$null = [IO.Directory]::CreateDirectory($vault)
$null = [IO.Directory]::CreateDirectory((Join-Path $source "nested"))
$null = [IO.Directory]::CreateDirectory((Join-Path $source "empty"))
$utf8 = [Text.UTF8Encoding]::new($false)
[IO.File]::WriteAllText((Join-Path $source "AppNestAcceptance.marker"), "AppNest synthetic acceptance fixture v1"+[char]10, $utf8)
[IO.File]::WriteAllText((Join-Path $source "config.ini"), "initial-synthetic-config"+[char]10, $utf8)
[IO.File]::WriteAllBytes((Join-Path $source "nested\payload.bin"), [byte[]](0..255))
[pscustomobject]@{ Source = $source; DestinationVault = $vault; Note = "Synthetic only. No existing files were altered. Copy the harmless fixture EXEs into Source before testing managed launch. Review both locations in AppNest." } | Format-List