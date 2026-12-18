# Run only in a test account with no existing copy of this installer.
[CmdletBinding()]
param(
    [string] $Setup,
    [string] $Binary
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
if (!$Setup) { $Setup = Join-Path $target 'installer\DynamicIsland-Setup.exe' }
if (!$Binary) { $Binary = Join-Path $target 'release\DynamicIsland.exe' }
$Setup = (Resolve-Path -LiteralPath $Setup).Path
$expected = (Get-FileHash -LiteralPath $Binary -Algorithm SHA256).Hash
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{B6671718-78D8-4A61-A48B-150E188D8EF3}_is1'
if (Test-Path -LiteralPath $uninstallKey) { throw 'Already installed in this account' }
$menu = [Environment]::GetFolderPath('Programs')
if (Test-Path -LiteralPath (Join-Path $menu 'Dynamic Island.lnk')) { throw 'Existing Start shortcut' }
$testDir = Join-Path $target ("Install check " + [Guid]::NewGuid())
$installed = Join-Path $testDir 'DynamicIsland.exe'
$remove = Join-Path $testDir 'unins000.exe'
$flags = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART')
function Invoke-SetupCheck([string]$Path, [string[]]$Options) {
    $p = Start-Process -FilePath $Path -ArgumentList $Options -WindowStyle Hidden -PassThru -Wait
    if ($p.ExitCode -ne 0) { throw "$Path returned $($p.ExitCode)" }
}
try {
    Invoke-SetupCheck $Setup ($flags + @('/NOICONS', '/LANG=ru', ('"/DIR=' + $testDir + '"')))
    if ((Get-FileHash -LiteralPath $installed -Algorithm SHA256).Hash -ne $expected) {
        throw 'The installed EXE differs from the portable build'
    }
    if (!(Test-Path -LiteralPath $uninstallKey)) { throw 'Missing uninstall entry' }
    if (!(Test-Path -LiteralPath (Join-Path $testDir 'docs\privacy.md'))) { throw 'Missing documentation' }
    Write-Output 'Installation, SHA-256 and registration verified'
} finally {
    if (Test-Path -LiteralPath $remove) {
        Invoke-SetupCheck $remove $flags
    }
}
if ((Test-Path -LiteralPath $installed) -or (Test-Path -LiteralPath $uninstallKey)) {
    throw 'Uninstall did not clean up its own application or entry'
}
Write-Output 'Uninstall verified'
