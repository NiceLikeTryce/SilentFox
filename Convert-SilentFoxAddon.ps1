param(
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$Output,
    [string]$ChromiumBuild
)

$ErrorActionPreference = 'Stop'
$sourcePath = (Resolve-Path -LiteralPath $Source).Path
$outputPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
$browser = Join-Path $PSScriptRoot 'SilentFox.exe'
if (!(Test-Path -LiteralPath $browser -PathType Leaf)) {
    $browser = Join-Path $PSScriptRoot 'native/target/release/silentfox.exe'
}
$log = [IO.Path]::GetTempFileName()
try {
    $arguments = @('--convert-addon', ('"' + $sourcePath + '"'), ('"' + $outputPath + '"'))
    if ($ChromiumBuild) {
        $arguments += ('"' + (Resolve-Path -LiteralPath $ChromiumBuild).Path + '"')
    }
    $process = Start-Process -FilePath $browser -ArgumentList $arguments -WindowStyle Hidden -PassThru -Wait -RedirectStandardError $log
    if ($process.ExitCode -ne 0) {
        $message = (Get-Content -LiteralPath $log -Raw)
        if (!$message) { $message = 'SilentFox could not convert the package.' }
        throw $message
    }
    if (!(Test-Path -LiteralPath $outputPath -PathType Leaf)) {
        throw 'Use a SilentFox build that supports add-on conversion.'
    }
    Get-Item -LiteralPath $outputPath
} finally {
    Remove-Item -LiteralPath $log
}
