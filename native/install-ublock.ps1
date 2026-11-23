param([Parameter(Mandatory)][string]$AppDirectory)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $AppDirectory).Path
if (!(Test-Path -LiteralPath (Join-Path $root 'Cove Native.exe'))) { throw 'Select the installed Cove Native directory.' }
$extensions = Join-Path $root 'full-extensions'
$destination = Join-Path $extensions 'uBlock0.chromium'
if (Test-Path -LiteralPath $destination) { throw 'The uBlock Origin package is already present.' }
$null = New-Item -ItemType Directory -Force -Path $extensions
$stage = Join-Path $extensions ([guid]::NewGuid().ToString())
$null = New-Item -ItemType Directory -Path $stage
try {
    $zip = Join-Path $stage 'uBlock0_1.77.0.chromium.zip'
    Invoke-WebRequest -UseBasicParsing 'https://github.com/gorhill/uBlock/releases/download/1.77.0/uBlock0_1.77.0.chromium.zip' -OutFile $zip
    if ((Get-FileHash -LiteralPath $zip).Hash -ne '914f33995161f6c931a07390cd8d5985bf23f10299369c642a8bfb8e298ec8ab') { throw 'uBlock Origin checksum mismatch.' }
    Expand-Archive -LiteralPath $zip -DestinationPath $stage
    $package = Join-Path $stage 'uBlock0.chromium'
    $manifest = Get-Content -LiteralPath (Join-Path $package 'manifest.json') -Raw | ConvertFrom-Json
    if ($manifest.name -ne 'uBlock Origin' -or $manifest.version -ne '1.77.0') { throw 'Unexpected extension manifest.' }
    [IO.Directory]::Move($package, $destination)
} finally {
    if ((Resolve-Path -LiteralPath $stage).Path -eq $stage -and (Split-Path $stage -Parent) -eq $extensions -and (Split-Path $stage -Leaf) -match '^[0-9a-f-]{36}$') {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
