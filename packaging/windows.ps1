param([switch]$NoBuild, [string]$CertificateThumbprint = "", [switch]$RequireSignature)
$ErrorActionPreference = "Stop"
$arguments = @()
if ($NoBuild) { $arguments += "--no-build" }
if ($RequireSignature) { $arguments += "--require-signature" }
if ($CertificateThumbprint) { $arguments += @("--certificate", $CertificateThumbprint) }
& python (Join-Path $PSScriptRoot "windows_package.py") @arguments
if ($LASTEXITCODE) { throw "Windows packaging failed" }
