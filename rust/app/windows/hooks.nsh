; Before it was GucciBot, the app was T3Bot: installed in a folder of that name, with shortcuts and an entry in Apps of
; that name. Installing GucciBot, also as the update from it, takes that old app away the way its own uninstaller does,
; but never its data, which GucciBot goes on using. If T3Bot opened at login, GucciBot does.
!ifndef OLD_PRODUCTNAME
  !define OLD_PRODUCTNAME "T3Bot"
!endif
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

Var OldOpensAtLogin

!macro NSIS_HOOK_PREINSTALL
  ReadRegStr $OldOpensAtLogin HKCU "${RUN_KEY}" "${OLD_PRODUCTNAME}"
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
  ${If} $OldOpensAtLogin != ""
    WriteRegStr HKCU "${RUN_KEY}" "${PRODUCTNAME}" '"$INSTDIR\${MAINBINARYNAME}.exe"'
  ${EndIf}
!macroend

; Tauri's "Delete the application data" box only removes the folders named after the identifier. The bots, their
; sign-in and the speech models are in %APPDATA%\GucciBot, or still in %APPDATA%\T3Bot on a computer that had T3Bot, so
; take those too, but only when the box is ticked.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    RmDir /r "$APPDATA\${PRODUCTNAME}"
    RmDir /r "$APPDATA\${OLD_PRODUCTNAME}"
  ${EndIf}
!macroend
