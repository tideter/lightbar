param(
    [string]$Release = (Join-Path $PSScriptRoot '..\target\release'),
    [string]$Output = (Join-Path $PSScriptRoot '..\dist'),
    [string]$Toolchain,
    [switch]$PortableOnly
)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Release = (Resolve-Path $Release).Path
$Output = (New-Item $Output -ItemType Directory -Force).FullName
[string[]]$CargoArgs = if ($Toolchain) { @("+$Toolchain") } else { @() }
$Metadata = cargo @CargoArgs metadata --locked --format-version 1 --manifest-path (Join-Path $Root 'Cargo.toml') | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Could not load dependency metadata.' }
$Version = ($Metadata.packages | Where-Object name -eq 'lightbar').version
$Work = Join-Path $env:TEMP ('Lightbar-package-' + [guid]::NewGuid().ToString())
$Payload = Join-Path $Work 'payload'
$null = New-Item $Payload -ItemType Directory -Force
$Files = @('lightbar.exe', 'lightbar-settings.exe', 'LICENSE', 'THIRD-PARTY-NOTICES.txt', 'Install-Lightbar.cmd')
foreach ($Name in $Files[0..1]) {
    $Source = Join-Path $Release $Name
    $Bytes = [IO.File]::ReadAllBytes($Source)
    $Header = [BitConverter]::ToInt32($Bytes, 0x3C)
    if ([BitConverter]::ToUInt16($Bytes, $Header + 4) -ne 0x8664) {
        throw "$Name is not a Windows x64 binary."
    }
    Copy-Item -LiteralPath $Source -Destination $Payload
}
Copy-Item -LiteralPath (Join-Path $Root 'LICENSE') -Destination $Payload
@'
@echo off
"%~dp0lightbar.exe" --install
exit /b %errorlevel%
'@ | Set-Content -LiteralPath (Join-Path $Payload 'Install-Lightbar.cmd') -Encoding ascii
$Notices = Join-Path $Payload 'THIRD-PARTY-NOTICES.txt'
'Lightbar dependency licenses' | Set-Content -LiteralPath $Notices -Encoding utf8
foreach ($Package in $Metadata.packages | Sort-Object name,version) {
    if ($Package.name -eq 'lightbar') { continue }
    Add-Content -LiteralPath $Notices -Value ("{0} {1} ({2})" -f $Package.name, $Package.version, $Package.license)
    $Directory = Split-Path $Package.manifest_path
    $Licenses = Get-ChildItem $Directory -File | Where-Object Name -Match '^(license|copying|notice|unlicense|copyright)([._-]|$)'
    foreach ($License in $Licenses) {
        Add-Content -LiteralPath $Notices -Value (Get-Content -Raw -LiteralPath $License.FullName)
    }
}
$Sysroot = rustc @CargoArgs --print sysroot
$RustLicenses = Join-Path $Sysroot 'share\doc\rust'
if (Test-Path $RustLicenses) {
    Add-Content -LiteralPath $Notices -Value 'Rust standard library and toolchain notices'
    foreach ($License in Get-ChildItem $RustLicenses -File | Where-Object Name -Match '^(license|copying|notice|copyright)([._-]|$)') {
        Add-Content -LiteralPath $Notices -Value (Get-Content -Raw -LiteralPath $License.FullName)
    }
}
$Archive = Join-Path $Output "Lightbar-$Version-windows-x64.zip"
Compress-Archive -Path (Join-Path $Payload '*') -DestinationPath $Archive -Force
Get-Item -LiteralPath $Archive
if ($PortableOnly) { return }
$Setup = Join-Path $Output "Lightbar-$Version-setup-x64.exe"
foreach ($Name in $Files[0..3]) {
    $Source = [IO.File]::OpenRead((Join-Path $Payload $Name))
    try {
        $Destination = [IO.File]::Create((Join-Path $Payload "$Name.gz"))
        try {
            $Gzip = [IO.Compression.GZipStream]::new($Destination, [IO.Compression.CompressionLevel]::Optimal)
            try { $Source.CopyTo($Gzip) } finally { $Gzip.Dispose() }
        } finally { $Destination.Dispose() }
    } finally { $Source.Dispose() }
}
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'setup.rs') -Destination $Work
$SetupManifest = Join-Path $Work 'Cargo.toml'
@"
[package]
name = "lightbar-setup"
version = "$Version"
edition = "2021"

[[bin]]
name = "lightbar-setup"
path = "setup.rs"

[dependencies]
flate2 = "=1.1.11"

[profile.release]
strip = true
"@ | Set-Content -LiteralPath $SetupManifest -Encoding ascii
cargo @CargoArgs build --release --offline --manifest-path $SetupManifest --target-dir (Join-Path $Work 'build')
if ($LASTEXITCODE -ne 0) { throw 'Could not build the optional installer.' }
Copy-Item -LiteralPath (Join-Path $Work 'build\release\lightbar-setup.exe') -Destination $Setup -Force
Get-Item -LiteralPath $Setup
