param(
    [Parameter(Mandatory)][string]$AppDirectory,
    [string]$Tar = 'tar.exe'
)
$ErrorActionPreference = 'Stop'
$destination = Join-Path (Resolve-Path -LiteralPath $AppDirectory) 'silentfox-media'
$stage = Join-Path ([IO.Path]::GetTempPath()) ('silentfox-media-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $stage | Out-Null
function Get-PinnedFile($url, $name, $hash) {
    $file = Join-Path $stage $name
    Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $file
    if ((Get-FileHash -LiteralPath $file).Hash -ne $hash) { throw "Invalid checksum for $name" }
}
try {
    Get-PinnedFile 'https://github.com/yt-dlp/yt-dlp/releases/download/2026.10.26/yt-dlp.exe' 'yt-dlp.exe' 'f5389d3698ecde4ef06f4e6b1ce0294fe9ac1396228c8990b8d3416d6d177a7d'
    Get-PinnedFile 'https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261111/mpv-x86_64-20261111-git-bcde6b93cc.7z' 'mpv.7z' 'f259b5fd4b5c395617c948a4fadcdf55bba1c5282fb7c13e88626b3f71072baf'
    & $Tar -xf (Join-Path $stage 'mpv.7z') -C $stage
    if ($LASTEXITCODE) { throw 'Extraction failed. Use a bsdtar build with 7z/LZMA support via -Tar.' }
    New-Item -ItemType Directory -Force -Path $destination | Out-Null
    foreach ($name in 'mpv.exe','yt-dlp.exe','d3dcompiler_43.dll') {
        Copy-Item -LiteralPath (Join-Path $stage $name) -Destination $destination -Force
    }
} finally {
    if ((Resolve-Path -LiteralPath $stage).Path -eq $stage -and (Split-Path $stage -Leaf) -match '^silentfox-media-[0-9a-f-]{36}$') {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
