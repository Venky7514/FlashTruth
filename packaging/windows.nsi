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
!define APPKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\FlashTruth"
!define OWNER ".flashtruth-install.ini"
!include "LogicLib.nsh"

; Run in the section as well as for silent installs, after /D or a custom
; directory has been resolved. Never overwrite a different installation.
Function CheckDestination
  ReadRegStr $0 HKCU "${APPKEY}" "UninstallString"
  ${If} $0 != ""
    ${If} $0 != '$\"$INSTDIR\Uninstall.exe$\"'
      Goto occupied
    ${EndIf}
    IfFileExists "$INSTDIR\FlashTruth.exe" 0 occupied
    IfFileExists "$INSTDIR\Uninstall.exe" 0 occupied
    ReadRegStr $1 HKCU "${APPKEY}" "InstallLocation"
    ${If} $1 == ""
      ; Legacy installers recorded only the uninstaller and product name.
      ReadRegStr $1 HKCU "${APPKEY}" "DisplayName"
      StrCmp $1 "FlashTruth" 0 occupied
      IfFileExists "$INSTDIR\${OWNER}" occupied
    ${Else}
      StrCmp $1 "$INSTDIR" 0 occupied
      ReadINIStr $2 "$INSTDIR\${OWNER}" "FlashTruth" "Directory"
      StrCmp $2 "$INSTDIR" 0 occupied
    ${EndIf}
    Return
  ${EndIf}

  IfFileExists "$SMPROGRAMS\FlashTruth.lnk" occupied
  IfFileExists "$INSTDIR\*.*" 0 empty
  FindFirst $0 $1 "$INSTDIR\*.*"
  loop:
    StrCmp $1 "" finished
    StrCmp $1 "." next
    StrCmp $1 ".." next
    FindClose $0
    Goto occupied
  next:
    FindNext $0 $1
    Goto loop
  finished:
    FindClose $0
  empty:
    Return
  occupied:
    MessageBox MB_ICONSTOP|MB_OK "Choose an empty folder or the registered FlashTruth installation. No files were changed." /SD IDOK
    SetErrorLevel 2
    Abort
FunctionEnd

Function un.CheckOwnership
  ReadRegStr $0 HKCU "${APPKEY}" "InstallLocation"
  ReadRegStr $1 HKCU "${APPKEY}" "UninstallString"
  ReadINIStr $2 "$INSTDIR\${OWNER}" "FlashTruth" "Directory"
  StrCmp $0 "$INSTDIR" 0 mismatch
  StrCmp $1 '$\"$INSTDIR\Uninstall.exe$\"' 0 mismatch
  StrCmp $2 "$INSTDIR" 0 mismatch
  Return
  mismatch:
    MessageBox MB_ICONSTOP|MB_OK "Cannot confirm installation ownership. No files were removed." /SD IDOK
    SetErrorLevel 2
    Abort
FunctionEnd

Section "FlashTruth"
  SetShellVarContext current
  Call CheckDestination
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
  ClearErrors
  WriteINIStr "$INSTDIR\${OWNER}" "FlashTruth" "Directory" "$INSTDIR"
  IfErrors 0 +2
    Abort "Cannot write installation ownership information."
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\FlashTruth.lnk" "$INSTDIR\FlashTruth.exe"
  WriteRegStr HKCU "${APPKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${APPKEY}" "DisplayName" "FlashTruth"
  WriteRegStr HKCU "${APPKEY}" "DisplayVersion" "${VERSION}-beta.1"
  WriteRegStr HKCU "${APPKEY}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  WriteRegDWORD HKCU "${APPKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${APPKEY}" "NoRepair" 1
SectionEnd
Section "Uninstall"
  SetShellVarContext current
  Call un.CheckOwnership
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
  Delete "$INSTDIR\${OWNER}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${APPKEY}"
  ; User-saved reports, preferences and recovery claims are preserved.
SectionEnd
