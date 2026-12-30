; Per-user installation; no service, startup task, account or administrator request.
Unicode true
!include "MUI2.nsh"
!define /file BETA "beta-number.txt"
!ifndef VERSION
!define VERSION "0.3.1"
!endif
!ifndef BINARY
!define BINARY "..\target\release\flashtruth.exe"
!endif
Name "FlashTruth"
!ifndef OUTPUT
!define OUTPUT "..\dist\FlashTruth-${VERSION}-beta.${BETA}-Setup.exe"
!endif
OutFile "${OUTPUT}"
!define MUI_ICON "..\assets\flashtruth.ico"
!define MUI_UNICON "..\assets\flashtruth.ico"
VIProductVersion "${VERSION}.${BETA}"
VIAddVersionKey /LANG=1033 "ProductName" "FlashTruth"
VIAddVersionKey /LANG=1033 "CompanyName" "FlashTruth contributors"
VIAddVersionKey /LANG=1033 "FileDescription" "FlashTruth installer for the current user"
VIAddVersionKey /LANG=1033 "LegalCopyright" "FlashTruth contributors"
VIAddVersionKey /LANG=1033 "FileVersion" "${VERSION}.${BETA}"
VIAddVersionKey /LANG=1033 "ProductVersion" "${VERSION}-beta.${BETA}"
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
Var PreviousRegistration
Function CheckDestination
  ; Only ERROR_FILE_NOT_FOUND proves this is a fresh installation. An
  ; unreadable or partial entry (even an empty key) belongs to its owner.
  StrCpy $PreviousRegistration 0
  System::Call 'advapi32::RegOpenKeyExW(p 0x80000001, w "${APPKEY}", i 0, i 1, *p .r1) i .r0'
  ${If} $0 == 0
    System::Call 'advapi32::RegCloseKey(p r1)'
    StrCpy $PreviousRegistration 1
    ReadRegStr $0 HKCU "${APPKEY}" "UninstallString"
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

  StrCmp $0 2 0 occupied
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

; Only snapshot paths owned by this package. Never copy or recurse through
; unrelated user files in an existing installation.
Var Transaction
Var PreviousUninstall
Var PreviousLocation
Var PreviousVersion
Var PreviousName
Var PreviousModify
Var PreviousRepair
Var RestoreFailed

!macro ManagedFiles operation
  !insertmacro ${operation} "$INSTDIR" "FlashTruth.exe"
  !insertmacro ${operation} "$INSTDIR" "LICENSE"
  !insertmacro ${operation} "$INSTDIR" "README.md"
  !insertmacro ${operation} "$INSTDIR" "QUICKSTART.txt"
  !insertmacro ${operation} "$INSTDIR" "SAFETY.md"
  !insertmacro ${operation} "$INSTDIR" "BENCHMARK_METHODOLOGY.md"
  !insertmacro ${operation} "$INSTDIR" "BUILDING.md"
  !insertmacro ${operation} "$INSTDIR" "ARCHITECTURE.md"
  !insertmacro ${operation} "$INSTDIR" "CONTRIBUTING.md"
  !insertmacro ${operation} "$INSTDIR" "docs\STATUS.md"
  !insertmacro ${operation} "$INSTDIR" "docs\VALIDATION.md"
  !insertmacro ${operation} "$INSTDIR" "docs\REQUIREMENTS_AUDIT.md"
  !insertmacro ${operation} "$INSTDIR" "docs\REFERENCE_VALIDATION.md"
  !insertmacro ${operation} "$INSTDIR" "${OWNER}"
  !insertmacro ${operation} "$INSTDIR" "Uninstall.exe"
  !insertmacro ${operation} "$SMPROGRAMS" "FlashTruth.lnk"
!macroend

!macro BackupFile dir file
  ${If} ${FileExists} "${dir}\${file}"
    System::Call 'kernel32::CopyFileW(w "${dir}\${file}", w "$PLUGINSDIR\old\${file}", i 1) i .r0'
    StrCmp $0 0 backup_failed
  ${EndIf}
!macroend

!macro RestoreFile dir file
  ${If} ${FileExists} "$PLUGINSDIR\old\${file}"
    System::Call 'kernel32::CopyFileW(w "$PLUGINSDIR\old\${file}", w "${dir}\${file}", i 0) i .r0'
    ${If} $0 == 0
      StrCpy $RestoreFailed 1
    ${EndIf}
  ${Else}
    Delete "${dir}\${file}"
  ${EndIf}
!macroend

Function BeginInstall
  InitPluginsDir
  ClearErrors
  CreateDirectory "$PLUGINSDIR\old\docs"
  IfErrors backup_failed
  !insertmacro ManagedFiles BackupFile
  ${If} $PreviousRegistration == 1
    ; Require a complete snapshot before changing an existing registration.
    ; Legacy installations may omit InstallLocation.
    ReadRegStr $PreviousLocation HKCU "${APPKEY}" "InstallLocation"
    ClearErrors
    ReadRegStr $PreviousUninstall HKCU "${APPKEY}" "UninstallString"
    ReadRegStr $PreviousVersion HKCU "${APPKEY}" "DisplayVersion"
    ReadRegStr $PreviousName HKCU "${APPKEY}" "DisplayName"
    ReadRegDWORD $PreviousModify HKCU "${APPKEY}" "NoModify"
    ReadRegDWORD $PreviousRepair HKCU "${APPKEY}" "NoRepair"
    IfErrors backup_failed
  ${EndIf}
  StrCpy $Transaction 1
  ClearErrors
  Return
  backup_failed:
    SetErrorLevel 3
    Abort "Cannot back up the existing installation. No application files were changed."
FunctionEnd

Function Rollback
  StrCmp $Transaction 1 0 done
  StrCpy $Transaction 0
  SetOutPath "$PLUGINSDIR"
  ClearErrors
  !insertmacro ManagedFiles RestoreFile
  ${If} $PreviousRegistration == 0
    DeleteRegKey HKCU "${APPKEY}"
    RMDir "$INSTDIR\docs"
    RMDir "$INSTDIR"
  ${Else}
    ${If} $PreviousLocation == ""
      DeleteRegValue HKCU "${APPKEY}" "InstallLocation"
    ${Else}
      WriteRegStr HKCU "${APPKEY}" "InstallLocation" "$PreviousLocation"
    ${EndIf}
    WriteRegStr HKCU "${APPKEY}" "DisplayVersion" "$PreviousVersion"
    WriteRegStr HKCU "${APPKEY}" "DisplayName" "$PreviousName"
    WriteRegStr HKCU "${APPKEY}" "UninstallString" "$PreviousUninstall"
    WriteRegDWORD HKCU "${APPKEY}" "NoModify" $PreviousModify
    WriteRegDWORD HKCU "${APPKEY}" "NoRepair" $PreviousRepair
  ${EndIf}
  ${If} ${Errors}
  ${OrIf} $RestoreFailed == 1
    DetailPrint "Rollback could not restore every installation record. Check file and registry permissions."
  ${EndIf}
  SetErrorLevel 3
  done:
FunctionEnd

Function .onInstFailed
  Call Rollback
FunctionEnd

AllowSkipFiles off
Section "FlashTruth"
  SetShellVarContext current
  Call CheckDestination
  Call BeginInstall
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
  IfErrors install_failed
  WriteINIStr "$INSTDIR\${OWNER}" "FlashTruth" "Directory" "$INSTDIR"
  IfErrors install_failed
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  IfErrors install_failed
  CreateShortcut "$SMPROGRAMS\FlashTruth.lnk" "$INSTDIR\FlashTruth.exe"
  IfErrors install_failed
  WriteRegStr HKCU "${APPKEY}" "InstallLocation" "$INSTDIR"
  IfErrors install_failed
  WriteRegStr HKCU "${APPKEY}" "DisplayName" "FlashTruth"
  IfErrors install_failed
  WriteRegStr HKCU "${APPKEY}" "DisplayVersion" "${VERSION}-beta.${BETA}"
  IfErrors install_failed
  WriteRegStr HKCU "${APPKEY}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  IfErrors install_failed
  WriteRegDWORD HKCU "${APPKEY}" "NoModify" 1
  IfErrors install_failed
  WriteRegDWORD HKCU "${APPKEY}" "NoRepair" 1
  IfErrors install_failed
  !ifdef TEST_REGISTRATION_FAILURE
    Goto install_failed
  !endif
  StrCpy $Transaction 0
  Goto install_done
  install_failed:
    Call Rollback
    Abort "FlashTruth installation failed. Check file and registry permissions before retrying."
  install_done:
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
