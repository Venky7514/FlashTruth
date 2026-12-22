# Only run on a disposable Windows runner. Never replace an existing installation.
$ErrorActionPreference = "Stop"
if ($env:GITHUB_ACTIONS -ne "true" -or $env:FT_RUNNER_ENVIRONMENT -ne "github-hosted" -or !$IsWindows) {
    throw "Requires a disposable GitHub-hosted Windows runner"
}
Set-Location (Join-Path $PSScriptRoot "..")
$install = Join-Path $env:LOCALAPPDATA "Programs\FlashTruth"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\FlashTruth"
$link = Join-Path ([Environment]::GetFolderPath("Programs")) "FlashTruth.lnk"
foreach ($path in @($install, $key, $link)) {
    if (Test-Path -LiteralPath $path) { throw "Existing FlashTruth installation detected" }
}
$app = Get-Item dist/FlashTruth.exe
$version = $app.VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+-beta\.1$') { throw "Wrong executable metadata" }
$setup = Get-Item "dist/FlashTruth-$version-Setup.exe"
if ($setup.VersionInfo.ProductVersion -ne $version) { throw "Wrong installer metadata" }
$manifest = @(Get-Content dist/SHA256SUMS.txt)
if ($manifest.Count -ne 2) { throw "Expected two SHA-256 digests" }
foreach ($file in @($app, $setup)) {
    $digest = (Get-FileHash $file.FullName -Algorithm SHA256).Hash
    if ("$digest  $($file.Name)" -notin $manifest) { throw "Checksum mismatch" }
}
function Invoke-Installer([string]$File) {
    $process = Start-Process -FilePath $File -ArgumentList "/S" -PassThru
    if (!$process.WaitForExit(60000) -or $process.ExitCode -ne 0) { throw "Installer failed" }
}
function Assert-Installed([string]$ExpectedVersion) {
    if ((Get-ItemProperty $key).InstallLocation -ne $install) { throw "Incorrect install directory" }
    if ((Get-ItemProperty $key).DisplayVersion -ne $ExpectedVersion) { throw "Incorrect registry version" }
    if (!(Test-Path $link) -or !(Test-Path "$install\Uninstall.exe")) { throw "Missing shortcut or uninstaller" }
    if ((Get-FileHash "$install\FlashTruth.exe").Hash -ne (Get-FileHash $app.FullName).Hash) {
        throw "Installed executable differs from the package"
    }
}
# Install must fail before overwriting a common filename in an unrelated folder.
$occupied = Join-Path $env:RUNNER_TEMP ("occupied-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $occupied | Out-Null
$fixtureFile = Join-Path $occupied "README.md"
Set-Content $fixtureFile "existing user document"
$before = (Get-FileHash $fixtureFile).Hash
$blocked = Start-Process -FilePath $setup.FullName -ArgumentList "/S /D=$occupied" -PassThru
if (!$blocked.WaitForExit(60000) -or $blocked.ExitCode -eq 0) { throw "Accepted occupied folder" }
if ((Get-FileHash $fixtureFile).Hash -ne $before -or @(Get-ChildItem -Force $occupied).Count -ne 1 -or
    (Test-Path $key) -or (Test-Path $link)) { throw "Refused install modified existing data" }
# Exercise an in-place upgrade using an older registration with the current payload.
$fixture = Join-Path $env:RUNNER_TEMP "FlashTruth-fixture.exe"
$nsis = Join-Path ${env:ProgramFiles(x86)} "NSIS\makensis.exe"
& $nsis "/DVERSION=0.3.0" "/DBINARY=$($app.FullName)" "/DOUTPUT=$fixture" packaging/windows.nsi
if ($LASTEXITCODE) { throw "Could not create upgrade fixture" }
Invoke-Installer $fixture
Assert-Installed "0.3.0-beta.1"
$sentinel = Join-Path $install "user-file.txt"
Set-Content $sentinel "preserve"
Invoke-Installer $setup.FullName
Assert-Installed $version
# A copy of the uninstaller in an unrelated folder must leave both folders intact.
$copy = Join-Path $occupied "Uninstall.exe"
Copy-Item -LiteralPath "$install\Uninstall.exe" -Destination $copy
$refused = Start-Process -FilePath $copy -ArgumentList "/S" -PassThru -Wait
if ((Get-FileHash $fixtureFile).Hash -ne $before -or !(Test-Path $copy)) {
    throw "Unregistered uninstall changed an unrelated directory"
}
Assert-Installed $version
Remove-Item -LiteralPath $copy
Remove-Item -LiteralPath $fixtureFile
Remove-Item -LiteralPath $occupied
Invoke-Installer "$install\Uninstall.exe"
# The NSIS uninstaller can hand off to a temporary copy.
for ($i = 0; $i -lt 60 -and ((Test-Path "$install\Uninstall.exe") -or (Test-Path $key)); $i++) { Start-Sleep 1 }
if ((Get-Content $sentinel) -ne "preserve") { throw "User file changed" }
Remove-Item -LiteralPath $sentinel
if ((Get-ChildItem -Force $install) -or (Test-Path $link) -or (Test-Path $key)) { throw "Incomplete removal" }
Remove-Item -LiteralPath $install
Invoke-Installer $setup.FullName
Assert-Installed $version
Invoke-Installer "$install\Uninstall.exe"
for ($i = 0; $i -lt 60 -and ((Test-Path $install) -or (Test-Path $key)); $i++) { Start-Sleep 1 }
if ((Test-Path $install) -or (Test-Path $link) -or (Test-Path $key)) { throw "Clean uninstall failed" }
