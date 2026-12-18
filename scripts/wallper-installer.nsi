Unicode True

!ifndef APP_VERSION
    !define APP_VERSION "1.0.0"
!endif
!ifndef STAGE_DIR
    !define STAGE_DIR "."
!endif
!ifndef OUT_FILE
    !define OUT_FILE "Wallper-Setup.exe"
!endif
!ifndef ICON_PATH
    !define ICON_PATH "..\assets\wallper.ico"
!endif
!ifndef LICENSE_PATH
    !define LICENSE_PATH "..\LICENSE"
!endif

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

Name "Wallper"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\Wallper"
InstallDirRegKey HKCU "Software\Wallper" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey "ProductName" "Wallper"
VIAddVersionKey "CompanyName" "Arthur-101"
VIAddVersionKey "FileDescription" "Wallper Installer"
VIAddVersionKey "FileVersion" "${APP_VERSION}.0"
VIAddVersionKey "ProductVersion" "${APP_VERSION}"
VIAddVersionKey "LegalCopyright" "Copyright (c) 2026 Arthur-101"

!define MUI_ICON "${ICON_PATH}"
!define MUI_UNICON "${ICON_PATH}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\wallper-ui.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Wallper now"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${LICENSE_PATH}"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Section "Wallper Core" SecCore
    SectionIn RO

    nsExec::ExecToStack 'taskkill /F /IM wallper-ui.exe /T'
    Pop $0
    Pop $1
    nsExec::ExecToStack 'taskkill /F /IM wallper-core.exe /T'
    Pop $0
    Pop $1
    nsExec::ExecToStack 'taskkill /F /IM wallper-web-host.exe /T'
    Pop $0
    Pop $1
    Sleep 350

    SetOutPath "$INSTDIR"
    File "${STAGE_DIR}\wallper-core.exe"
    File "${STAGE_DIR}\wallper-ui.exe"
    File "${STAGE_DIR}\wallper-web-host.exe"
    File "${STAGE_DIR}\README.md"
    File "${STAGE_DIR}\LICENSE"

    SetOutPath "$INSTDIR\wallpapers"
    File /r "${STAGE_DIR}\wallpapers\*.*"

    SetOutPath "$INSTDIR"
    CreateDirectory "$SMPROGRAMS\Wallper"
    CreateShortcut "$SMPROGRAMS\Wallper\Wallper.lnk" "$INSTDIR\wallper-ui.exe" "" "$INSTDIR\wallper-ui.exe" 0
    CreateShortcut "$SMPROGRAMS\Wallper\Uninstall Wallper.lnk" "$INSTDIR\Uninstall.exe"

    WriteUninstaller "$INSTDIR\Uninstall.exe"

    ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wallper" "DisplayName" "Wallper"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wallper" "DisplayVersion" "${APP_VERSION}"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wallper" "Publisher" "Arthur-101"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wallper" "DisplayIcon" "$INSTDIR\wallper-ui.exe"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wallper" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wallper" "InstallLocation" "$INSTDIR"
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wallper" "NoModify" 1
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wallper" "NoRepair" 1
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wallper" "EstimatedSize" $0

    WriteRegStr HKCU "Software\Wallper" "InstallDir" "$INSTDIR"
SectionEnd

Section "Desktop Shortcut" SecDesktop
    SetOutPath "$INSTDIR"
    CreateShortcut "$DESKTOP\Wallper.lnk" "$INSTDIR\wallper-ui.exe" "" "$INSTDIR\wallper-ui.exe" 0
SectionEnd

Section /o "Start with Windows" SecAutostart
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Wallper" '"$INSTDIR\wallper-core.exe"'
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
    !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "Installs Wallper core files, wallpapers, and Start Menu shortcuts."
    !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Creates a Wallper shortcut on the desktop."
    !insertmacro MUI_DESCRIPTION_TEXT ${SecAutostart} "Starts Wallper automatically when you sign in to Windows."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
    nsExec::ExecToStack 'taskkill /F /IM wallper-ui.exe /T'
    Pop $0
    Pop $1
    nsExec::ExecToStack 'taskkill /F /IM wallper-core.exe /T'
    Pop $0
    Pop $1
    nsExec::ExecToStack 'taskkill /F /IM wallper-web-host.exe /T'
    Pop $0
    Pop $1
    Sleep 350

    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Wallper"
    DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wallper"
    DeleteRegKey HKCU "Software\Wallper"

    Delete "$DESKTOP\Wallper.lnk"
    RMDir /r "$SMPROGRAMS\Wallper"

    RMDir /r "$INSTDIR\wallpapers"
    Delete "$INSTDIR\*.exe"
    Delete "$INSTDIR\README.md"
    Delete "$INSTDIR\LICENSE"
    RMDir "$INSTDIR"
SectionEnd
