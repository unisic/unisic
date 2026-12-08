# Wrap the portable bundle deploy.sh staged into an MSIX package for the
# Microsoft Store. Run from pwsh after deploy.sh (not from an MSYS2 shell,
# which rewrites makeappx's /switches as paths):
#
#   pwsh packaging/windows/pack-msix.ps1 -BundleDir dist-win -OutDir msix `
#        -IdentityName <Package/Identity/Name> -Publisher "CN=..." `
#        -PublisherDisplayName <name>
#
# The three identity values come from Partner Center (Product identity) once
# the app name is reserved; anything else builds a package the Store refuses,
# which is still good enough for the CI install test. The package is left
# UNSIGNED: the Store signs what it publishes, so this file is what gets
# uploaded. The version is the project() version plus ".0".
param(
    [Parameter(Mandatory)] [string] $BundleDir,
    [Parameter(Mandatory)] [string] $OutDir,
    [Parameter(Mandatory)] [string] $IdentityName,
    [Parameter(Mandatory)] [string] $Publisher,
    [Parameter(Mandatory)] [string] $PublisherDisplayName
)
$ErrorActionPreference = 'Stop'
$repo = Resolve-Path (Join-Path $PSScriptRoot '..\..')

$m = Select-String -Path (Join-Path $repo 'CMakeLists.txt') -Pattern '^project\(unisic VERSION ([0-9]+\.[0-9]+\.[0-9]+)'
if (-not $m) { throw 'project(unisic VERSION x.y.z) not found in CMakeLists.txt' }
$version = "$($m.Matches[0].Groups[1].Value).0"

# makeappx ships with the Windows SDK, under a versioned folder: take the newest.
$kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
$makeappx = Get-ChildItem $kits -Recurse -Filter makeappx.exe -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match '\\x64\\' } | Sort-Object FullName -Descending | Select-Object -First 1
if (-not $makeappx) { throw "makeappx.exe not found under $kits (install the Windows SDK)" }

$layout = Join-Path ([IO.Path]::GetTempPath()) "unisic-msix-$PID"
if (Test-Path $layout) { Remove-Item -Recurse -Force $layout }
New-Item -ItemType Directory $layout | Out-Null
try {
    foreach ($d in 'bin', 'share') {
        Copy-Item -Recurse (Join-Path $BundleDir $d) (Join-Path $layout $d)
    }
    Copy-Item -Recurse (Join-Path $PSScriptRoot 'msix-assets') (Join-Path $layout 'Assets')

    # XML-escape: a Publisher is a distinguished name and may hold quotes or &.
    $esc = { param($v) [Security.SecurityElement]::Escape($v) }
    $manifest = (Get-Content -Raw (Join-Path $PSScriptRoot 'AppxManifest.xml.in')).
        Replace('@IDENTITY_NAME@', (& $esc $IdentityName)).
        Replace('@PUBLISHER@', (& $esc $Publisher)).
        Replace('@PUBLISHER_DISPLAY_NAME@', (& $esc $PublisherDisplayName)).
        Replace('@VERSION@', $version)
    if ($manifest -match '@[A-Z_]+@') { throw "unfilled placeholder in the manifest: $($Matches[0])" }
    [IO.File]::WriteAllText((Join-Path $layout 'AppxManifest.xml'), $manifest, (New-Object Text.UTF8Encoding $false))

    New-Item -ItemType Directory -Force $OutDir | Out-Null
    $out = Join-Path (Resolve-Path $OutDir) "Unisic-$version-x64.msix"
    & $makeappx.FullName pack /o /h SHA256 /d $layout /p $out
    if ($LASTEXITCODE -ne 0) { throw "makeappx exited with $LASTEXITCODE" }
    "packed $out ($([math]::Round((Get-Item $out).Length / 1MB)) MB)"
} finally {
    Remove-Item -Recurse -Force $layout
}
