Unicode true
!include MUI2.nsh
!include x64.nsh
Name "KotoBar"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\KotoBar"
RequestExecutionLevel user
SetCompressor zlib
VIProductVersion "1.0.0.9"
VIAddVersionKey "ProductName" "KotoBar"
VIAddVersionKey "FileDescription" "KotoBar Setup"
VIAddVersionKey "FileVersion" "1.0.0-beta.9"
VIAddVersionKey "LegalCopyright" "KotoBar contributors"
!define REGKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\KotoBar"
!define MUI_ICON "kotobar.ico"
!define MUI_UNICON "kotobar.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "Install KotoBar for your Windows account. Setup includes the offline Japanese dictionary, speech and translation models.$\r$\n$\r$\nClose KotoBar before continuing."
!insertmacro MUI_PAGE_WELCOME
!define MUI_COMPONENTSPAGE_NODESC
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\app\kotobar.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch KotoBar"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
Function .onInit
 ${IfNot} ${RunningX64}
 MessageBox MB_OK "KotoBar requires 64-bit Windows."
 Abort
 ${EndIf}
FunctionEnd
Section "KotoBar and offline models"
 SectionIn RO
 !include "${INSTALL_FILES}"
 SetOutPath "$INSTDIR"
 File "kotobar.ico"
 WriteUninstaller "$INSTDIR\Uninstall.exe"
 CreateShortcut "$SMPROGRAMS\KotoBar.lnk" "$INSTDIR\app\kotobar.exe" "" "$INSTDIR\kotobar.ico"
 WriteRegStr HKCU "${REGKEY}" "DisplayName" "KotoBar"
 WriteRegStr HKCU "${REGKEY}" "DisplayVersion" "1.0.0-beta.9"
 WriteRegStr HKCU "${REGKEY}" "DisplayIcon" "$INSTDIR\kotobar.ico"
 WriteRegStr HKCU "${REGKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
 WriteRegDWORD HKCU "${REGKEY}" "NoModify" 1
 WriteRegDWORD HKCU "${REGKEY}" "NoRepair" 1
SectionEnd
Section /o "Create a desktop shortcut"
 CreateShortcut "$DESKTOP\KotoBar.lnk" "$INSTDIR\app\kotobar.exe" "" "$INSTDIR\kotobar.ico"
 WriteRegDWORD HKCU "${REGKEY}" "DesktopShortcut" 1
SectionEnd
Section "Uninstall"
 !include "${REMOVE_FILES}"
 Delete "$SMPROGRAMS\KotoBar.lnk"
 ReadRegDWORD $0 HKCU "${REGKEY}" "DesktopShortcut"
 StrCmp $0 1 0 +2
 Delete "$DESKTOP\KotoBar.lnk"
 Delete "$INSTDIR\kotobar.ico"
 Delete "$INSTDIR\Uninstall.exe"
 DeleteRegKey HKCU "${REGKEY}"
 RMDir "$INSTDIR"
SectionEnd
