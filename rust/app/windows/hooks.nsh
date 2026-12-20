; Tauri's "Delete the application data" box only removes the folders named after the identifier. The bots, their
; sign-in and the speech models are in %APPDATA%\GucciBot, so take that too, but only when the box is ticked.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    RmDir /r "$APPDATA\GucciBot"
  ${EndIf}
!macroend
