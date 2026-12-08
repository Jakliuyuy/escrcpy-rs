; NSIS Installer Script for escrcpy-rs (x64)
; Packages escrcpy-rs.exe, runtime/scrcpy/, and runtime/gnirehtet/.
; NEVER creates or packages a .portable sentinel file.
; Preserves %APPDATA%\escrcpy-rs\ on uninstall unless the user explicitly opts in.

!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef SOURCE_EXE
  !define SOURCE_EXE "..\..\target\release\escrcpy-rs.exe"
!endif
!ifndef RUNTIME_DIR
  !define RUNTIME_DIR "..\..\runtime"
!endif
!ifndef LICENSE_FILE
  !define LICENSE_FILE "..\..\LICENSE"
!endif
!ifndef ICON_FILE
  !define ICON_FILE "..\icons\app.ico"
!endif
!ifndef OUTFILE
  !define OUTFILE "..\..\dist\escrcpy-rs-setup-x64.exe"
!endif

!define APP_NAME "escrcpy-rs"
!define UNINSTALL_REG_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"

Name "${APP_NAME} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\${APP_NAME}"
InstallDirRegKey HKLM "${UNINSTALL_REG_KEY}" "InstallLocation"
RequestExecutionLevel admin
Unicode True
SetCompressor /SOLID lzma

!define MUI_ICON "${ICON_FILE}"
!define MUI_UNICON "${ICON_FILE}"
!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${LICENSE_FILE}"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES

!define MUI_FINISHPAGE_RUN "$INSTDIR\escrcpy-rs.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${APP_NAME}"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"

Section "${APP_NAME} (Required)" SecMain
  SectionIn RO
  SetRegView 64
  SetOutPath "$INSTDIR"

  File "/oname=escrcpy-rs.exe" "${SOURCE_EXE}"
  File "/oname=LICENSE.txt" "${LICENSE_FILE}"

  ; Ensure installed mode never has a .portable sentinel
  Delete "$INSTDIR\.portable"

  ; Bundled verified runtimes
  SetOutPath "$INSTDIR\runtime\scrcpy"
  File /r "${RUNTIME_DIR}\scrcpy\*.*"

  SetOutPath "$INSTDIR\runtime\gnirehtet"
  File /r "${RUNTIME_DIR}\gnirehtet\*.*"

  ; Start Menu shortcuts
  SetShellVarContext all
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\escrcpy-rs.exe" "" "$INSTDIR\escrcpy-rs.exe" 0
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk" "$INSTDIR\uninstall.exe" "" "$INSTDIR\uninstall.exe" 0

  ; Uninstaller & Add/Remove Programs registration
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "Publisher" "escrcpy-rs Contributors"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "DisplayIcon" "$INSTDIR\escrcpy-rs.exe"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKLM "${UNINSTALL_REG_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTALL_REG_KEY}" "NoRepair" 1
SectionEnd

Section "Desktop Shortcut" SecDesktop
  SetShellVarContext all
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\escrcpy-rs.exe" "" "$INSTDIR\escrcpy-rs.exe" 0
SectionEnd

LangString DESC_SecMain ${LANG_ENGLISH} "Core application executable and verified scrcpy/gnirehtet runtimes."
LangString DESC_SecDesktop ${LANG_ENGLISH} "Create a shortcut on the Desktop."
LangString DESC_SecMain ${LANG_SIMPCHINESE} "主程序与经过校验的 scrcpy / gnirehtet 运行时。"
LangString DESC_SecDesktop ${LANG_SIMPCHINESE} "在桌面创建快捷方式。"

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} $(DESC_SecMain)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} $(DESC_SecDesktop)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  SetRegView 64
  SetShellVarContext all

  Delete "$INSTDIR\escrcpy-rs.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /r "$INSTDIR\runtime"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"
  Delete "$DESKTOP\${APP_NAME}.lnk"

  DeleteRegKey HKLM "${UNINSTALL_REG_KEY}"

  ; Preserve %APPDATA%\escrcpy-rs\ by default unless user explicitly opts in
  SetShellVarContext current
  IfFileExists "$APPDATA\${APP_NAME}\*.*" 0 done_appdata
    IfSilent done_appdata
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 \
        "Do you also want to delete your configuration, keymaps, and workflows in $APPDATA\${APP_NAME}?$\r$\nChoose No to keep your settings for future installations." \
        IDYES remove_appdata IDNO done_appdata
    remove_appdata:
      RMDir /r "$APPDATA\${APP_NAME}"
  done_appdata:
SectionEnd
