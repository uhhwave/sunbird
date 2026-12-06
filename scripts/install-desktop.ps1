<#
.SYNOPSIS
Installs this checkout's desktop build as the Sunbird that the shortcuts launch.

.DESCRIPTION
Copies a desktop launcher and loader from target/<profile> (release-fast when
present, else release) to %LOCALAPPDATA%\Sunbird, writes version.txt from the
checkout's commit, creates the Start Menu and Desktop shortcuts when they are
missing, and pins auto_update=false in launcher.conf so the official catalog
cannot replace this fork. Build first with scripts/dev.ps1 -Desktop -Release
-NoLaunch, or pass -Profile release for the exact shipped build.

.EXAMPLE
.\scripts\install-desktop.ps1

.EXAMPLE
.\scripts\install-desktop.ps1 -KeepUpdates
#>
param(
   [switch]$KeepUpdates,
   [string]$Profile
)

$ErrorActionPreference = 'Stop'
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $RepoRoot 'target' }
# Prefer the fast local profile when it exists, so a standalone run after
# `dev.ps1 -Desktop -Release` finds the build it just made.
if (-not $Profile) {
   $Profile = if (Test-Path (Join-Path $TargetDir 'release-fast\phoenix.dll')) { 'release-fast' } else { 'release' }
}
$built = Join-Path $TargetDir $Profile
$launcher = Join-Path $built 'phoenix-inject.exe'
$loader = Join-Path $built 'phoenix.dll'
if (-not (Test-Path $launcher) -or -not (Test-Path $loader)) {
   throw "No $Profile build in $built. Run scripts/dev.ps1 -Desktop -Release -NoLaunch first."
}
if (-not $env:LOCALAPPDATA) { throw 'LOCALAPPDATA is unset, so there is nowhere to install Sunbird.' }

$installDir = Join-Path $env:LOCALAPPDATA 'Sunbird'
New-Item -ItemType Directory -Force $installDir | Out-Null

# A running launcher or mapped DLL can be renamed but not overwritten.
function Install-File([string]$source, [string]$target) {
   if (-not (Test-Path $target)) {
      Copy-Item $source $target -Force
      return
   }
   try {
      Copy-Item $source $target -Force
   } catch {
      $old = "$target.old"
      Remove-Item $old -Force -ErrorAction SilentlyContinue
      Move-Item $target $old -Force
      Copy-Item $source $target -Force
   }
}

Install-File $launcher (Join-Path $installDir 'sunbird.exe')
Install-File $loader (Join-Path $installDir 'phoenix.dll')

$env:TZ = 'UTC0'
$version = (git -C $RepoRoot log -1 --no-show-signature --format=%cd-%h --date=format-local:%Y.%m.%d.%H%M 2>$null)
if (-not $version) { $version = '0' }
Set-Content (Join-Path $installDir 'version.txt') $version.Trim() -NoNewline

$confDir = Join-Path $env:LOCALAPPDATA 'DiscordPhoenix\sunbird'
New-Item -ItemType Directory -Force $confDir | Out-Null
$confPath = Join-Path $confDir 'launcher.conf'
$lines = if (Test-Path $confPath) {
   @(Get-Content $confPath)
} else {
   @(
      'onboarded=true',
      'auto_start=true',
      'start_minimized=false',
      'auto_update=true',
      'patch_build_expiry=true',
      'developer_mode=false'
   )
}
$updates = if ($KeepUpdates) { 'true' } else { 'false' }
$text = $lines -join "`n"
if ($text -match '(?m)^auto_update=') {
   $text = $text -replace '(?m)^auto_update=.*$', "auto_update=$updates"
} else {
   $text = $text.TrimEnd() + "`nauto_update=$updates"
}
Set-Content $confPath $text -NoNewline

$shell = New-Object -ComObject WScript.Shell
foreach ($shortcut in @(
   (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Sunbird.lnk'),
   (Join-Path $env:USERPROFILE 'Desktop\Sunbird.lnk')
)) {
   if (-not (Test-Path $shortcut)) {
      $link = $shell.CreateShortcut($shortcut)
      $link.TargetPath = Join-Path $installDir 'sunbird.exe'
      $link.WorkingDirectory = $installDir
      $link.Save()
   }
}

Write-Output "Installed Sunbird $version in $installDir (auto_update=$updates)."
