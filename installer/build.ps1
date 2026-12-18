# Build the user-scoped installer from an existing Cargo release build.
[CmdletBinding()]
param(
    [string] $Compiler = $env:ISCC,
    [string] $Binary,
    [string] $Output,
    [switch] $FetchCompiler
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
if (!$Binary) { $Binary = Join-Path $target 'release\DynamicIsland.exe' }
if (!$Output) { $Output = Join-Path $target 'installer' }
$Binary = (Resolve-Path -LiteralPath $Binary).Path
$Output = [IO.Directory]::CreateDirectory($Output).FullName

if ($FetchCompiler) {
    # Keep the compiler inside the build directory. Never install it on the host.
    $version = '6.7.3'
    $digest = 'f780898e402ff80612cc8d9fcb8c6e02932bd1cb4c900ffdaa31f9341cfb49f4'
    $url = "https://api.nuget.org/v3-flatcontainer/tools.innosetup/$version/tools.innosetup.$version.nupkg"
    $archive = Join-Path $target "innosetup-$version.zip"
    $destination = Join-Path $target "innosetup-$version"
    if (!(Test-Path -LiteralPath $archive)) {
        Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $archive
    }
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $archive).Hash -ne $digest) {
        throw "Unexpected SHA-256 for $archive"
    }
    Expand-Archive -LiteralPath $archive -DestinationPath $destination -Force
    $Compiler = Join-Path $destination 'tools\ISCC.exe'
}
if (!$Compiler) {
    $Compiler = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source
}
if (!$Compiler) {
    throw 'Specify -Compiler with the full path to ISCC.exe, or use -FetchCompiler.'
}
$manifest = Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') {
    throw 'Expected a three-part version in Cargo.toml.'
}
$arguments = @('/Qp', "/DAppVersion=$($Matches[1])", "/DAppBinary=$Binary", "/O$Output")
if ($env:ISLAND_REPOSITORY) {
    if ($env:ISLAND_REPOSITORY -notmatch '^[\w.-]+/[\w.-]+$') { throw 'Invalid ISLAND_REPOSITORY' }
    $arguments += "/DRepository=$env:ISLAND_REPOSITORY"
}
$arguments += Join-Path $PSScriptRoot 'DynamicIsland.iss'
$quoted = $arguments | ForEach-Object { '"' + $_ + '"' }
$process = Start-Process -FilePath $Compiler -ArgumentList $quoted -WindowStyle Hidden -Wait -PassThru
if ($process.ExitCode -ne 0) { throw "ISCC failed with exit code $($process.ExitCode)" }
Get-Item -LiteralPath (Join-Path $Output 'DynamicIsland-Setup.exe')
