; Per-user Windows installer for the folder the release zip holds (unisic.exe,
; ffmpeg.exe and ffprobe.exe from ffmpeg.sh, onnxruntime.dll and the Visual C++ runtime
; DLLs it links, share\unisic\models).
; Built with NSIS 3 on any OS:
;
;   makensis -DVERSION=<x.y.z[-suffix]> -DVERSION_NUMERIC=<x.y.z.0>
;            -DBUNDLE=<abs path to the zip folder> -DOUTDIR=<abs dir>
;            packaging/windows/unisic.nsi
;
; It installs into %LOCALAPPDATA%\Programs\Unisic and never asks for admin rights.
; Over the original (Qt) Unisic's per-user install it takes its place: the old
; files, Start menu entry, uninstall entry and login item go; settings, history and
; logs are the original's (%LOCALAPPDATA%\unisic, %APPDATA%\Unisic\unisic), shared
; with it, and are the user's data: uninstall leaves them.

!ifndef VERSION
  !error "Pass -DVERSION=<x.y.z[-suffix]>"
!endif
!ifndef VERSION_NUMERIC
  !error "Pass -DVERSION_NUMERIC=<x.y.z.0>"
!endif
!ifndef BUNDLE
  !error "Pass -DBUNDLE=<the zip folder, absolute>"
!endif
!ifndef OUTDIR
  !define OUTDIR "."
!endif

!define EXE "unisic.exe"
; The Run value Unisic writes for "Start at login" (unisic_capture::DESKTOP_ID).
!define APP_ID "app.unisic.Unisic"
; The unisic:// link scheme, per user.
!define URL_KEY "Software\Classes\unisic"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_ID}"
; The original's Inno Setup entry (packaging/windows/unisic.iss in the Qt tree).
!define QT_UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\{E5B31D14-31A5-4639-800D-2E19950EFEC3}_is1"
; The builds up to 0.9.0-beta, which had names of their own.
!define BETA_EXE "unisic-gpui.exe"
!define BETA_ID "app.unisic.UnisicGpui"
!define BETA_UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${BETA_ID}"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define APPROVED_KEY "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"

Unicode true
SetCompressor /SOLID lzma
; ffmpeg.exe and ffprobe.exe are nearly the same 110 MB: a dictionary longer than one of
; them stores the second as a copy. Setup needs that much memory while it unpacks.
SetCompressorDictSize 128
RequestExecutionLevel user
ManifestDPIAware true

Name "Unisic"
OutFile "${OUTDIR}\Unisic-${VERSION}-windows-x64-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\Unisic"

VIProductVersion "${VERSION_NUMERIC}"
VIAddVersionKey /LANG=0 "ProductName" "Unisic"
VIAddVersionKey /LANG=0 "FileDescription" "Unisic Setup"
VIAddVersionKey /LANG=0 "CompanyName" "Unisic"
VIAddVersionKey /LANG=0 "LegalCopyright" "GPL-3.0-or-later"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"

!include "MUI2.nsh"
!include "x64.nsh"

!define MUI_ICON "${__FILEDIR__}\..\..\resources\unisic.ico"
!define MUI_UNICON "${__FILEDIR__}\..\..\resources\unisic.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Polish"

; Unisic stays in the tray, so its files are in use: close it (and the ffmpeg it
; started) before they are replaced or removed.
!macro CloseUnisic
  nsExec::Exec 'taskkill /IM "${EXE}" /T /F'
  Pop $0
  nsExec::Exec 'taskkill /IM "${BETA_EXE}" /T /F'
  Pop $0
  Sleep 500
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Unisic needs 64-bit Windows."
    Abort
  ${EndIf}
  !insertmacro MUI_LANGDLL_DISPLAY
  ; Over the original or the beta: its folder, where the user may have moved it.
  ReadRegStr $0 HKCU "${QT_UNINSTALL_KEY}" "InstallLocation"
  ${If} $0 == ""
    ReadRegStr $0 HKCU "${BETA_UNINSTALL_KEY}" "InstallLocation"
  ${EndIf}
  ${If} $0 != ""
  ${AndIfNot} ${FileExists} "$INSTDIR\${EXE}"
    StrCpy $INSTDIR $0
  ${EndIf}
FunctionEnd

; The original's files go: Qt's bin\, its Inno uninstaller and the entries that
; point at them. Its settings and history stay where they are. Its login item has
; this app's name and starts this app from now on, unless it is switched off.
; The beta's login item is left to the first start (autostart::adopt_beta).
Function ReplaceOriginal
  ; The user may have picked another folder for this app than the original's.
  ReadRegStr $1 HKCU "${QT_UNINSTALL_KEY}" "InstallLocation"
  ${If} $1 != ""
  ${AndIf} ${FileExists} "$1\bin\unisic.exe"
    RMDir /r "$1\bin"
    RMDir /r "$1\share"
    Delete "$1\unins*.exe"
    Delete "$1\unins*.dat"
    Delete "$1\unins*.msg"
    ; Only when nothing else is in it.
    RMDir "$1"
  ${EndIf}
  ; Only a folder that holds the original: the user may point the wizard anywhere.
  ${If} ${FileExists} "$INSTDIR\bin\unisic.exe"
    RMDir /r "$INSTDIR\bin"
    RMDir /r "$INSTDIR\share"
    Delete "$INSTDIR\unins*.exe"
    Delete "$INSTDIR\unins*.dat"
    Delete "$INSTDIR\unins*.msg"
  ${EndIf}
  DeleteRegKey HKCU "${QT_UNINSTALL_KEY}"
  ReadRegStr $0 HKCU "${RUN_KEY}" "${APP_ID}"
  ${If} $0 != ""
    WriteRegStr HKCU "${RUN_KEY}" "${APP_ID}" '"$INSTDIR\${EXE}" --tray-only'
  ${EndIf}
  Delete "$INSTDIR\${BETA_EXE}"
  DeleteRegKey HKCU "${BETA_UNINSTALL_KEY}"
  RMDir /r "$LOCALAPPDATA\Unisic\unisic\updates-gpui"
  ; Its desktop shortcut, if the user had one, now starts this app.
  ${If} ${FileExists} "$DESKTOP\Unisic.lnk"
    CreateShortcut "$DESKTOP\Unisic.lnk" "$INSTDIR\${EXE}"
  ${EndIf}
  ; The first beta installer's own folder.
  ${If} "$INSTDIR" != "$LOCALAPPDATA\Programs\UnisicGpui"
    RMDir /r "$LOCALAPPDATA\Programs\UnisicGpui"
  ${EndIf}
FunctionEnd

Section "Unisic" SecMain
  SectionIn RO
  !insertmacro CloseUnisic
  ; An upgrade starts from an empty folder, so nothing the new version dropped stays.
  Call ReplaceOriginal
  RMDir /r "$INSTDIR\share\unisic"
  RMDir "$INSTDIR\share"
  SetOutPath "$INSTDIR"
  File "${BUNDLE}\${EXE}"
  File "${BUNDLE}\ffmpeg.exe"
  File "${BUNDLE}\ffprobe.exe"
  File "${BUNDLE}\ffmpeg-LICENSE.txt"
  File "${BUNDLE}\FFMPEG.txt"
  File "${BUNDLE}\onnxruntime.dll"
  File "${BUNDLE}\onnxruntime-LICENSE.txt"
  File "${BUNDLE}\onnxruntime-ThirdPartyNotices.txt"
  ; onnxruntime.dll links the Visual C++ runtime, which a clean Windows lacks; the
  ; exe has it built in. App-local copies from Microsoft's vc_redist.x64.exe.
  File "${BUNDLE}\msvcp140.dll"
  File "${BUNDLE}\msvcp140_1.dll"
  File "${BUNDLE}\vcruntime140.dll"
  File "${BUNDLE}\vcruntime140_1.dll"
  File /r "${BUNDLE}\share"

  CreateShortcut "$SMPROGRAMS\Unisic.lnk" "$INSTDIR\${EXE}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Unisic"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Unisic"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "https://unisic.app"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

  ; unisic:// links: a theme of the gallery, a file of a Funic server.
  WriteRegStr HKCU "${URL_KEY}" "" "URL:Unisic"
  WriteRegStr HKCU "${URL_KEY}" "URL Protocol" ""
  WriteRegStr HKCU "${URL_KEY}\DefaultIcon" "" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "${URL_KEY}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
SectionEnd

Section /o "$(^DesktopLink)" SecDesktop
  CreateShortcut "$DESKTOP\Unisic.lnk" "$INSTDIR\${EXE}"
SectionEnd

Section "Uninstall"
  !insertmacro CloseUnisic
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\ffmpeg.exe"
  Delete "$INSTDIR\ffprobe.exe"
  Delete "$INSTDIR\ffmpeg-LICENSE.txt"
  Delete "$INSTDIR\FFMPEG.txt"
  Delete "$INSTDIR\onnxruntime.dll"
  Delete "$INSTDIR\onnxruntime-LICENSE.txt"
  Delete "$INSTDIR\onnxruntime-ThirdPartyNotices.txt"
  Delete "$INSTDIR\msvcp140.dll"
  Delete "$INSTDIR\msvcp140_1.dll"
  Delete "$INSTDIR\vcruntime140.dll"
  Delete "$INSTDIR\vcruntime140_1.dll"
  RMDir /r "$INSTDIR\share\unisic"
  RMDir "$INSTDIR\share"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Unisic.lnk"
  Delete "$DESKTOP\Unisic.lnk"
  ; The builds the app downloaded for itself; settings, history and logs stay.
  RMDir /r "$LOCALAPPDATA\Unisic\unisic\updates"
  ; Windows would try to start the deleted exe at every login.
  DeleteRegValue HKCU "${RUN_KEY}" "${APP_ID}"
  DeleteRegValue HKCU "${APPROVED_KEY}" "${APP_ID}"
  DeleteRegValue HKCU "${RUN_KEY}" "${BETA_ID}"
  DeleteRegValue HKCU "${APPROVED_KEY}" "${BETA_ID}"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${URL_KEY}"
SectionEnd

Function un.onInit
  !insertmacro MUI_UNGETLANGUAGE
FunctionEnd
