; Hooks for Tauri's NSIS installer template (bundle > windows > nsis > installerHooks).

; Up to 0.25.0 the app was tauri-app.exe, with browsitory.cmd starting it (#1391). The bundler
; deletes the old binary only when the install's registry names it (MainBinaryName); an update
; overwrites files but removes none, so the stale browsitory.cmd would stay.
!macro NSIS_HOOK_POSTINSTALL
  Delete "$INSTDIR\browsitory.cmd"
  Delete "$INSTDIR\tauri-app.exe"
!macroend
