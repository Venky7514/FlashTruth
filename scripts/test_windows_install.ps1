# Only run on a disposable Windows runner. Never replace an existing installation.
$ErrorActionPreference = "Stop"
if ($env:GITHUB_ACTIONS -ne "true" -or $env:FT_RUNNER_ENVIRONMENT -ne "github-hosted" -or !$IsWindows) {
    throw "Requires a disposable Windows runner hosted by GitHub"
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
$beta = (Get-Content -Raw packaging/beta-number.txt).Trim()
if ($version -notmatch '^\d+\.\d+\.\d+-beta\.\d+$' -or !$version.EndsWith("-beta.$beta")) { throw "Wrong executable metadata" }
$setup = Get-Item "dist/FlashTruth-$version-Setup.exe"
if ($setup.VersionInfo.ProductVersion -ne $version) { throw "Wrong installer metadata" }
$manifest = @(Get-Content dist/SHA256SUMS.txt)
if ($manifest.Count -ne 2) { throw "Expected two SHA256 digests" }
foreach ($file in @($app, $setup)) {
    $digest = (Get-FileHash $file.FullName -Algorithm SHA256).Hash
    if ("$digest  $($file.Name)" -notin $manifest) { throw "Checksum mismatch" }
}
function Invoke-Installer([string]$File) {
    $process = Start-Process -FilePath $File -ArgumentList "/S" -PassThru
    if (!$process.WaitForExit(60000) -or $process.ExitCode -ne 0) { throw "Installer failed" }
}
function Assert-WorkerStartup([string]$Path) {
    # Malformed input exercises the loader and parser without running a workload.
    $start = [Diagnostics.ProcessStartInfo]::new($Path, "--internal-worker")
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    $start.RedirectStandardError = $true
    $process = [Diagnostics.Process]::Start($start)
    try {
        $process.StandardInput.WriteLine("!")
        $process.StandardInput.Close()
        if (!$process.WaitForExit(10000)) {
            $process.Kill()
            throw "Installed worker timed out"
        }
        if ($process.ExitCode -ne 1 -or $process.StandardError.ReadToEnd() -notmatch "expected value at line 1 column 1") {
            throw "Installed worker failed loader or parser check (exit $($process.ExitCode))"
        }
    } finally {
        $process.Dispose()
    }
}
function Assert-Installed([string]$ExpectedVersion) {
    Assert-WorkerStartup "$install\FlashTruth.exe"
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
# The initial preflight proved this disposable profile had no product key.
# Refuse empty, partially populated and explicitly empty uninstall records.
# Fresh runner profiles can lack the entire per-user Uninstall path.
# CreateSubKey creates missing ancestors and preserves existing sibling entries.
# Never force-create the product key over an existing registration.
$parent = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Microsoft\Windows\CurrentVersion\Uninstall')
$parent.Dispose()
if (Test-Path -LiteralPath $key) { throw "Unexpected existing FlashTruth registration" }
New-Item -Path $key | Out-Null
try {
    foreach ($stage in 0..2) {
        if ($stage -eq 1) { New-ItemProperty $key -Name DisplayName -Value "Preserve me" | Out-Null }
        if ($stage -eq 2) { New-ItemProperty $key -Name UninstallString -Value "" | Out-Null }
        $blocked = Start-Process -FilePath $setup.FullName -ArgumentList "/S" -PassThru
        if (!$blocked.WaitForExit(60000) -or $blocked.ExitCode -ne 2) { throw "Accepted incomplete registration" }
        $record = Get-Item -LiteralPath $key
        if ($record.ValueCount -ne $stage -or ($stage -ge 1 -and $record.GetValue("DisplayName") -cne "Preserve me") -or
            ($stage -eq 2 -and $record.GetValue("UninstallString") -cne "") -or (Test-Path $install) -or (Test-Path $link)) {
            throw "Refused installation modified the incomplete registration or created files"
        }
    }
} finally {
    Remove-Item -LiteralPath $key
}
# Exercise an in-place upgrade using an older registration with the current payload.
$fixture = Join-Path $env:RUNNER_TEMP "FlashTruth-fixture.exe"
$nsis = Join-Path ${env:ProgramFiles(x86)} "NSIS\makensis.exe"
& $nsis "/DVERSION=0.3.0" "/DBINARY=$($app.FullName)" "/DOUTPUT=$fixture" packaging/windows.nsi
if ($LASTEXITCODE) { throw "Could not create upgrade fixture" }
# Use a separate non-distributable installer to exercise the failure path.
$failure = Join-Path $env:RUNNER_TEMP "FlashTruth-rollback.exe"
& $nsis "/DTEST_REGISTRATION_FAILURE" "/DVERSION=0.3.2" "/DBINARY=$($app.FullName)" "/DOUTPUT=$failure" packaging/windows.nsi
if ($LASTEXITCODE) { throw "Could not create rollback fixture" }
function Assert-FailedInstall {
    $process = Start-Process -FilePath $failure -ArgumentList "/S" -PassThru
    if (!$process.WaitForExit(60000) -or $process.ExitCode -eq 0) { throw "Registration failure went unnoticed" }
}
Assert-FailedInstall
if ((Test-Path $key) -or (Test-Path $link) -or (Test-Path "$install\FlashTruth.exe")) {
    throw "Failed install left files or registration behind"
}
Invoke-Installer $fixture
Assert-Installed "0.3.0-beta.$beta"
$sentinel = Join-Path $install "user-file.txt"
Set-Content $sentinel "preserve"
$oldFiles = Get-ChildItem -File -Force -Recurse $install | Get-FileHash
Assert-FailedInstall
Assert-Installed "0.3.0-beta.$beta"
foreach ($old in $oldFiles) {
    if ((Get-FileHash -LiteralPath $old.Path).Hash -ne $old.Hash) { throw "Upgrade rollback changed a previous file" }
}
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
