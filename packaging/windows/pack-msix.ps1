# Wraps the Windows zip's folder into an MSIX package for the Microsoft Store:
#
#   pwsh packaging/windows/pack-msix.ps1 -Bin <folder with unisic-gpui.exe> -OutDir <dir> `
#        -IdentityName <Package/Identity/Name> -Publisher "CN=..." -PublisherDisplayName <name>
#
# The three identity values come from Partner Center (Product identity); with others the
# Store refuses the package. It is left UNSIGNED: the Store signs what it publishes.
param(
    [Parameter(Mandatory)] [string] $Bin,
    [Parameter(Mandatory)] [string] $OutDir,
    [Parameter(Mandatory)] [string] $IdentityName,
    [Parameter(Mandatory)] [string] $Publisher,
    [Parameter(Mandatory)] [string] $PublisherDisplayName
)
$ErrorActionPreference = 'Stop'

$m = Select-String -Path (Join-Path $PSScriptRoot '..\..\Cargo.toml') -Pattern '^version = "(\d+\.\d+\.\d+)' | Select-Object -First 1
if (-not $m) { throw 'version = "x.y.z" not found in Cargo.toml' }
$version = "$($m.Matches[0].Groups[1].Value).0"

# makeappx ships with the Windows SDK, under a versioned folder: take the newest.
$kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
$makeappx = Get-ChildItem $kits -Recurse -Filter makeappx.exe -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match '\\x64\\' } | Sort-Object FullName -Descending | Select-Object -First 1
if (-not $makeappx) { throw "makeappx.exe not found under $kits (install the Windows SDK)" }

$layout = Join-Path ([IO.Path]::GetTempPath()) "unisic-msix-$PID"
New-Item -ItemType Directory $layout | Out-Null
try {
    Copy-Item -Recurse $Bin (Join-Path $layout 'bin')
    Copy-Item -Recurse (Join-Path $PSScriptRoot 'msix-assets') (Join-Path $layout 'Assets')

    # XML-escape: a Publisher is a distinguished name and may hold quotes or &.
    $esc = { param($v) [Security.SecurityElement]::Escape($v) }
    $manifest = (Get-Content -Raw (Join-Path $PSScriptRoot 'AppxManifest.xml.in')).
        Replace('@IDENTITY_NAME@', (& $esc $IdentityName)).
        Replace('@PUBLISHER@', (& $esc $Publisher)).
        Replace('@PUBLISHER_DISPLAY_NAME@', (& $esc $PublisherDisplayName)).
        Replace('@VERSION@', $version)
    [IO.File]::WriteAllText((Join-Path $layout 'AppxManifest.xml'), $manifest, (New-Object Text.UTF8Encoding $false))

    New-Item -ItemType Directory -Force $OutDir | Out-Null
    $out = Join-Path (Resolve-Path $OutDir) "Unisic-$version-x64.msix"
    & $makeappx.FullName pack /o /h SHA256 /d $layout /p $out
    if ($LASTEXITCODE -ne 0) { throw "makeappx exited with $LASTEXITCODE" }
} finally {
    Remove-Item -Recurse -Force $layout
}
