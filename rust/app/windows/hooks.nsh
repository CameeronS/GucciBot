; Before it was GucciBot, the app was T3Bot: installed in a folder of that name, with shortcuts and an entry in Apps of
; that name. Installing GucciBot, also as the update from it, takes that old app away the way its own uninstaller does,
; but never its data, which GucciBot goes on using. If T3Bot opened at login, GucciBot does.
!ifndef OLD_PRODUCTNAME
  !define OLD_PRODUCTNAME "T3Bot"
!endif
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
; Links with a code to join another computer, such as guccibot://join/7KQ4M2XP.
!define LINK_KEY "Software\Classes\guccibot"

Var OldOpensAtLogin
Var OldHasMenuShortcut
Var OldHasDesktopShortcut

!macro NSIS_HOOK_PREINSTALL
  ReadRegStr $OldOpensAtLogin HKCU "${RUN_KEY}" "${OLD_PRODUCTNAME}"
  StrCpy $OldHasMenuShortcut 0
  StrCpy $OldHasDesktopShortcut 0
  ${If} ${FileExists} "$SMPROGRAMS\${OLD_PRODUCTNAME}.lnk"
    StrCpy $OldHasMenuShortcut 1
  ${EndIf}
  ${If} ${FileExists} "$DESKTOP\${OLD_PRODUCTNAME}.lnk"
    StrCpy $OldHasDesktopShortcut 1
  ${EndIf}
  ReadRegStr $R0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${OLD_PRODUCTNAME}" "UninstallString"
  ${If} $R0 != ""
    ; It's saved in quotes.
    StrCpy $R1 $R0 1
    ${If} $R1 == '"'
      StrCpy $R0 $R0 -1 1
    ${EndIf}
    ${GetParent} $R0 $R1
    ; Without /DELETEAPPDATA it keeps the data. _?= has it run where it is and wait, so it can't delete itself or its
    ; folder: that's done after.
    ExecWait '"$R0" /S _?=$R1'
    Delete "$R0"
    RMDir "$R1"
    ; Where it was installed, which only its uninstaller with the data box ticked removes. The publisher had its name.
    DeleteRegKey HKCU "Software\${OLD_PRODUCTNAME}\${OLD_PRODUCTNAME}"
    DeleteRegKey /ifempty HKCU "Software\${OLD_PRODUCTNAME}"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; An update makes no shortcuts, as it expects the app's own to be there. The old app's went with it, so make the
  ; new app's in their place.
  ${If} $UpdateMode = 1
    StrCpy $UpdateMode 0
    ${If} $OldHasMenuShortcut = 1
      Call CreateOrUpdateStartMenuShortcut
    ${EndIf}
    ${If} $OldHasDesktopShortcut = 1
      Call CreateOrUpdateDesktopShortcut
    ${EndIf}
    StrCpy $UpdateMode 1
  ${EndIf}
  ${If} $OldOpensAtLogin != ""
    WriteRegStr HKCU "${RUN_KEY}" "${PRODUCTNAME}" '"$INSTDIR\${MAINBINARYNAME}.exe"'
  ${EndIf}
  ; An update writes them too, for whoever had a version that didn't open links.
  WriteRegStr HKCU "${LINK_KEY}" "" "URL:GucciBot"
  WriteRegStr HKCU "${LINK_KEY}" "URL Protocol" ""
  WriteRegStr HKCU "${LINK_KEY}\DefaultIcon" "" '"$INSTDIR\${MAINBINARYNAME}.exe",0'
  WriteRegStr HKCU "${LINK_KEY}\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
!macroend

; Tauri's "Delete the application data" box only removes the folders named after the identifier. The bots, their
; sign-in and the speech models are in %APPDATA%\GucciBot, or still in %APPDATA%\T3Bot on a computer that had T3Bot, so
; take those too, but only when the box is ticked.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "${LINK_KEY}"
  ${EndIf}
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    RmDir /r "$APPDATA\${PRODUCTNAME}"
    RmDir /r "$APPDATA\${OLD_PRODUCTNAME}"
    ; The folders of the identifier the app had before.
    RmDir /r "$APPDATA\dev.t3bot.app"
    RmDir /r "$LOCALAPPDATA\dev.t3bot.app"
  ${EndIf}
!macroend
