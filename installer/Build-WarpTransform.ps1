param(
    [Parameter(Mandatory=$true)][string]$Package,
    [Parameter(Mandatory=$true)][string]$Output
)

$ErrorActionPreference = 'Stop'
$packagePath = (Resolve-Path -LiteralPath $Package).Path
$expected = 'AB3138DBEBDF132AF076B5EBCB25B42345D29258ACB76267C3BD1F8CFEA57A53'
if ((Get-FileHash -LiteralPath $packagePath).Hash -ne $expected) {
    throw 'The Cloudflare MSI does not match the version pinned by VPN setup.'
}

$scratch = Join-Path (Split-Path -Parent $Output) ('warp-transform-' + [Guid]::NewGuid().ToString('N') + '.msi')
$transform = $Output + '.' + [Guid]::NewGuid().ToString('N') + '.mst'
Copy-Item -LiteralPath $packagePath -Destination $scratch
$installer = New-Object -ComObject WindowsInstaller.Installer
$original = $edited = $null

function Remove-ExactRow($database, [string]$query, [string]$deletion) {
    $view = $database.OpenView($query)
    try {
        $view.Execute()
        if ($null -eq $view.Fetch() -or $null -ne $view.Fetch()) {
            throw "Expected exactly one Cloudflare startup row for $query"
        }
    }
    finally { $view.Close() }
    $view = $database.OpenView($deletion)
    try { $view.Execute() }
    finally { $view.Close() }
}

try {
    $original = $installer.OpenDatabase($packagePath, 0)
    $edited = $installer.OpenDatabase($scratch, 1)
    $registry = 'WHERE `Root` = 2 AND `Key` = ''SOFTWARE\Microsoft\Windows\CurrentVersion\Run'' AND `Name` = ''CloudflareWARP'' AND `Value` = ''[#Cloudflare_WARP.exe]'''
    $launch = 'WHERE `Action` = ''LaunchGUICA'''
    Remove-ExactRow $edited ('SELECT `Registry` FROM `Registry` ' + $registry) ('DELETE FROM `Registry` ' + $registry)
    Remove-ExactRow $edited ('SELECT `Action` FROM `InstallExecuteSequence` ' + $launch) ('DELETE FROM `InstallExecuteSequence` ' + $launch)
    $edited.Commit()
    $null = $edited.GenerateTransform($original, $transform)
    $null = $edited.CreateTransformSummaryInfo($original, $transform, 0, 0)
    if (-not (Test-Path -LiteralPath $transform -PathType Leaf)) { throw 'WARP transform was not generated.' }
    Move-Item -LiteralPath $transform -Destination $Output -Force
}
finally {
    foreach ($object in @($edited, $original, $installer)) {
        if ($null -ne $object) { $null = [Runtime.InteropServices.Marshal]::ReleaseComObject($object) }
    }
    Remove-Item -LiteralPath $scratch,$transform -ErrorAction SilentlyContinue
}
