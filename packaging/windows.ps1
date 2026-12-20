param([switch]$NoBuild, [string]$CertificateThumbprint = "")
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
if (!$NoBuild) { cargo build --locked --release -p flashtruth; if ($LASTEXITCODE) {throw "Cargo build failed"} }
$version = (Select-String '^version = "([^"]+)"' Cargo.toml).Matches[0].Groups[1].Value
New-Item -ItemType Directory -Force dist | Out-Null
if ($CertificateThumbprint) {
    $certificate = Get-Item "Cert:\CurrentUser\My\$CertificateThumbprint"
    $result = Set-AuthenticodeSignature target/release/flashtruth.exe $certificate -HashAlgorithm SHA256
    if ($result.Status -ne "Valid") {throw "Executable signature failed: $($result.Status)"}
}
$nsis = Get-Command makensis.exe -ErrorAction SilentlyContinue
if ($nsis) {$nsisPath = $nsis.Source} else {$nsisPath = "${env:ProgramFiles(x86)}\NSIS\makensis.exe"}
& $nsisPath "/DVERSION=$version" packaging/windows.nsi
if ($LASTEXITCODE) {throw "Installer build failed"}
if ($CertificateThumbprint) {
    $result = Set-AuthenticodeSignature "dist/FlashTruth-$version-Setup.exe" $certificate -HashAlgorithm SHA256
    if ($result.Status -ne "Valid") {throw "Installer signature failed"}
}
Get-ChildItem dist/*.exe | Get-FileHash -Algorithm SHA256 | Format-Table -AutoSize | Out-File dist/SHA256SUMS.txt
