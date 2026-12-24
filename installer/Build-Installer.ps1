param(
    [string]$Browser = (Join-Path $PSScriptRoot '..\SilentFox.exe')
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$output = Join-Path $root 'target\installer'
New-Item -ItemType Directory -Path $output -Force | Out-Null

$browserPath = (Resolve-Path -LiteralPath $Browser).Path
$icon = (Resolve-Path -LiteralPath (Join-Path $root 'silentfox.ico')).Path
$manifest = (Resolve-Path -LiteralPath (Join-Path $root 'SilentFox.VisualElementsManifest.xml')).Path
$ve150 = (Resolve-Path -LiteralPath (Join-Path $root 'runtime\browser\VisualElements\VisualElements_150.png')).Path
$ve70 = (Resolve-Path -LiteralPath (Join-Path $root 'runtime\browser\VisualElements\VisualElements_70.png')).Path

$compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$installer = Join-Path $output 'SilentFoxSetup.exe'

$arguments = @(
    '/nologo', '/target:winexe', '/platform:x64', '/optimize+', '/codepage:65001',
    '/reference:System.Windows.Forms.dll', '/reference:System.Drawing.dll',
    "/win32icon:$icon",
    "/resource:$browserPath,SilentFox.exe",
    "/resource:$icon,silentfox.ico",
    "/resource:$manifest,SilentFox.VisualElementsManifest.xml",
    "/resource:$ve150,VisualElements_150.png",
    "/resource:$ve70,VisualElements_70.png",
    "/out:$installer",
    (Join-Path $PSScriptRoot 'Setup.cs')
)

& $compiler @arguments
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Get-Item -LiteralPath $installer
