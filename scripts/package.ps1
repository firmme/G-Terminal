param([switch]$SkipBuild, [string]$Executable = '')
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path $PSScriptRoot -Parent
Set-Location $projectRoot
if ($Executable -and -not $SkipBuild) {
    throw '-Executable requires -SkipBuild; build the selected binary first.'
}
if (-not $SkipBuild) {
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\build.ps1" -Release
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
}
if (-not $Executable) { $Executable = "$projectRoot\target\release\g-terminal.exe" }
$Executable = (Resolve-Path -LiteralPath $Executable).Path
if (-not ('GTerminalPackageIcon' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class GTerminalPackageIcon {
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    public static extern uint ExtractIconEx(string path, int index, IntPtr large, IntPtr small, uint count);
}
'@
}
$iconCount = [GTerminalPackageIcon]::ExtractIconEx($Executable, -1, [IntPtr]::Zero, [IntPtr]::Zero, 0)
if ($iconCount -eq 0 -or $iconCount -eq [uint32]::MaxValue) {
    throw "The Windows executable has no readable application icon: $Executable"
}
$metadataJson = & cargo metadata --locked --format-version 1
if ($LASTEXITCODE -ne 0) { throw 'Could not read Cargo dependency metadata.' }
$metadata = $metadataJson | ConvertFrom-Json
$version = ($metadata.packages | Where-Object { $_.name -eq 'g-terminal' }).version
$packageName = "G-Terminal-$version-windows-x64"
$packageDir = Join-Path $projectRoot "dist\$packageName"
New-Item -ItemType Directory -Path $packageDir -Force | Out-Null
Copy-Item -LiteralPath $Executable -Destination (Join-Path $packageDir 'g-terminal.exe') -Force
Copy-Item -LiteralPath "$projectRoot\README.md", "$projectRoot\LICENSE" -Destination $packageDir -Force
$docsDir = Join-Path $packageDir 'docs'
New-Item -ItemType Directory -Path $docsDir -Force | Out-Null
Copy-Item -LiteralPath "$projectRoot\docs\onedrive-sync.md", "$projectRoot\docs\macos-signing.md" -Destination $docsDir -Force
$notices = [System.Collections.Generic.List[string]]::new()
$notices.Add('G-Terminal third-party dependencies (Cargo.lock, including platform-specific build dependencies).')
$notices.Add('License text files are included in licenses/ when provided at the crate root.')
foreach ($package in $metadata.packages | Sort-Object name,version) {
    if ($package.name -eq 'g-terminal') { continue }
    $notices.Add("`n$($package.name) $($package.version)`nLicense: $($package.license)`nSource: $($package.repository)")
    $crateRoot = Split-Path $package.manifest_path -Parent
    $licenseFiles = Get-ChildItem -LiteralPath $crateRoot -File | Where-Object { $_.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE)' }
    if ($licenseFiles) {
        $licenseDir = Join-Path $packageDir "licenses\$($package.name)-$($package.version)"
        New-Item -ItemType Directory -Path $licenseDir -Force | Out-Null
        foreach ($licenseFile in $licenseFiles) { Copy-Item -LiteralPath $licenseFile.FullName -Destination $licenseDir -Force }
    }
}
[System.IO.File]::WriteAllLines((Join-Path $packageDir 'THIRD-PARTY-NOTICES.txt'), $notices)
# Crate archives can carry timestamps before the ZIP epoch (1980), which makes
# Compress-Archive fail; the copied files' mtimes carry no meaning.
$stamp = Get-Date
Get-ChildItem -LiteralPath $packageDir -Recurse -File | ForEach-Object { $_.LastWriteTime = $stamp }
$archive = Join-Path $projectRoot "dist\$packageName.zip"
Compress-Archive -LiteralPath $packageDir -DestinationPath $archive -Force
$hash = Get-FileHash -LiteralPath $archive -Algorithm SHA256
[System.IO.File]::WriteAllText("$archive.sha256", "$($hash.Hash.ToLowerInvariant())  $packageName.zip`n")
Get-Item -LiteralPath $archive | Select-Object FullName,Length

