<#
.SYNOPSIS
  Builds a release exe and renders winget manifests for it.
.EXAMPLE
  ./packaging/build-release.ps1 -InstallerUrl https://github.com/<you>/kb1k-config/releases/download/v0.1.0/kb1k-config-0.1.0-x64.exe
#>
param(
    [string]$InstallerUrl,
    [string]$PackageId = "Natthasath.KB1KConfigurator",
    [string]$Publisher = "Natthasath"
)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot
Push-Location $root
try {
    $version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
    cargo test --lib --quiet
    cargo build --release
    if ($LASTEXITCODE) { throw "cargo build failed" }

    $dist = Join-Path $root "dist"
    New-Item -ItemType Directory -Force $dist | Out-Null
    $exeName = "kb1k-config-$version-x64.exe"
    Copy-Item target\release\kb1k-config.exe (Join-Path $dist $exeName) -Force
    $sha = (Get-FileHash (Join-Path $dist $exeName) -Algorithm SHA256).Hash
    if (-not $InstallerUrl) { $InstallerUrl = "https://example.com/REPLACE-ME/$exeName" }

    $out = Join-Path $dist "winget\$version"
    New-Item -ItemType Directory -Force $out | Out-Null
    $names = @{ "version.yaml" = "$PackageId.yaml"; "installer.yaml" = "$PackageId.installer.yaml"; "defaultLocale.yaml" = "$PackageId.locale.en-US.yaml" }
    foreach ($template in $names.Keys) {
        (Get-Content "packaging\winget\$template" -Raw).
            Replace("{{ID}}", $PackageId).Replace("{{VERSION}}", $version).
            Replace("{{URL}}", $InstallerUrl).Replace("{{SHA256}}", $sha).Replace("{{PUBLISHER}}", $Publisher) |
            Set-Content (Join-Path $out $names[$template]) -NoNewline:$false
    }
    "Built $exeName  sha256=$sha"
    "Manifests: $out"
    if (Get-Command winget -ErrorAction SilentlyContinue) { winget validate --manifest $out }
} finally {
    Pop-Location
}
