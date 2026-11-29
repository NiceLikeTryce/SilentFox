param(
    [string]$Browser = (Join-Path $PSScriptRoot '..\native\target\release\silentfox.exe'),
    [string]$WarpMsi
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$output = Join-Path $root 'target\installer'
$cache = Join-Path $output 'cache'
New-Item -ItemType Directory -Path $cache -Force | Out-Null

if (!$WarpMsi) {
    $WarpMsi = Join-Path $cache 'Cloudflare-WARP-2026.8.2115.0.msi'
    if (!(Test-Path -LiteralPath $WarpMsi)) {
        Invoke-WebRequest -UseBasicParsing -Uri 'https://downloads.cloudflareclient.com/v1/download/windows/version/2026.8.2115.0' -OutFile $WarpMsi
    }
}
$warpTransform = Join-Path $cache 'Cloudflare-WARP-NoStartup.mst'
& (Join-Path $PSScriptRoot 'Build-WarpTransform.ps1') -Package $WarpMsi -Output $warpTransform

$browserPath = (Resolve-Path -LiteralPath $Browser).Path
$bootstrapper = Join-Path $cache 'MicrosoftEdgeWebView2Setup.exe'
if (!(Test-Path -LiteralPath $bootstrapper)) {
    Invoke-WebRequest -UseBasicParsing -Uri 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $bootstrapper
}
$signature = Get-AuthenticodeSignature -LiteralPath $bootstrapper
if ($signature.Status -ne 'Valid' -or
    $signature.SignerCertificate.GetNameInfo('SimpleName', $false) -ne 'Microsoft Corporation') {
    throw 'The WebView2 bootstrapper must have a valid Microsoft signature.'
}

$compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$installer = Join-Path $output 'SilentFoxSetup.exe'
$icon = Join-Path $root 'silentfox.ico'
$vpnSetup = Join-Path $output 'SilentFoxVPNSetup.exe'
$arguments = @(
    '/nologo', '/target:winexe', '/platform:x64', '/optimize+', '/codepage:65001',
    '/reference:System.Windows.Forms.dll', '/reference:System.Drawing.dll',
    '/reference:System.Web.Extensions.dll', '/reference:Microsoft.CSharp.dll',
    "/win32icon:$icon"
)
$sources = @((Join-Path $PSScriptRoot 'Setup.cs'), (Join-Path $PSScriptRoot 'Installation.cs'))
$warpResource = "/resource:$warpTransform,Cloudflare-WARP-NoStartup.mst"
& $compiler @arguments $warpResource /define:VPN_ONLY "/out:$vpnSetup" @sources
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$resources = @(
    "/resource:$browserPath,SilentFox.exe",
    "/resource:$bootstrapper,MicrosoftEdgeWebView2Setup.exe",
    "/resource:$vpnSetup,SilentFoxVPNSetup.exe"
)
& $compiler @arguments $warpResource @resources "/out:$installer" @sources
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Get-Item -LiteralPath $installer
