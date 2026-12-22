; Per-user installation; no service, startup task, account or administrator request.
Unicode true
!include "MUI2.nsh"
!ifndef VERSION
!define VERSION "0.3.1"
!endif
!ifndef BINARY
!define BINARY "..\target\release\flashtruth.exe"
!endif
Name "FlashTruth"
!ifndef OUTPUT
!define OUTPUT "..\dist\FlashTruth-${VERSION}-beta.1-Setup.exe"
!endif
OutFile "${OUTPUT}"
!define MUI_ICON "..\assets\flashtruth.ico"
!define MUI_UNICON "..\assets\flashtruth.ico"
VIProductVersion "${VERSION}.1"
VIAddVersionKey /LANG=1033 "ProductName" "FlashTruth"
VIAddVersionKey /LANG=1033 "CompanyName" "FlashTruth contributors"
VIAddVersionKey /LANG=1033 "FileDescription" "FlashTruth per-user installer"
VIAddVersionKey /LANG=1033 "LegalCopyright" "FlashTruth contributors"
VIAddVersionKey /LANG=1033 "FileVersion" "${VERSION}.1"
VIAddVersionKey /LANG=1033 "ProductVersion" "${VERSION}-beta.1"
InstallDir "$LOCALAPPDATA\Programs\FlashTruth"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
Section "FlashTruth"
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File /oname=FlashTruth.exe "${BINARY}"
  File "..\LICENSE"
  File "..\README.md"
  File "..\QUICKSTART.txt"
  File "..\SAFETY.md"
  File "..\BENCHMARK_METHODOLOGY.md"
  File "..\BUILDING.md"
  File "..\ARCHITECTURE.md"
  File "..\CONTRIBUTING.md"
  SetOutPath "$INSTDIR\docs"
  File "..\docs\STATUS.md"
  File "..\docs\VALIDATION.md"
  File "..\docs\REQUIREMENTS_AUDIT.md"
  File "..\docs\REFERENCE_VALIDATION.md"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\FlashTruth.lnk" "$INSTDIR\FlashTruth.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\FlashTruth" "DisplayName" "FlashTruth"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\FlashTruth" "DisplayVersion" "${VERSION}-beta.1"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\FlashTruth" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\FlashTruth" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\FlashTruth" "NoRepair" 1
SectionEnd
Section "Uninstall"
  SetShellVarContext current
  Delete "$SMPROGRAMS\FlashTruth.lnk"
  Delete "$INSTDIR\FlashTruth.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\QUICKSTART.txt"
  Delete "$INSTDIR\SAFETY.md"
  Delete "$INSTDIR\BENCHMARK_METHODOLOGY.md"
  Delete "$INSTDIR\BUILDING.md"
  Delete "$INSTDIR\ARCHITECTURE.md"
  Delete "$INSTDIR\CONTRIBUTING.md"
  Delete "$INSTDIR\docs\STATUS.md"
  Delete "$INSTDIR\docs\VALIDATION.md"
  Delete "$INSTDIR\docs\REQUIREMENTS_AUDIT.md"
  Delete "$INSTDIR\docs\REFERENCE_VALIDATION.md"
  RMDir "$INSTDIR\docs"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\FlashTruth"
  ; User-saved reports, preferences and recovery claims are preserved.
SectionEnd
