; Extra steps for the Telemetry installer (Tauri NSIS hooks).

!macro NSIS_HOOK_PREUNINSTALL
  ; The self-updater leaves the previous exe as *.old until the next launch.
  Delete "$INSTDIR\*.old"
  ; and the in-app updater's installer, if one was left behind.
  Delete "$INSTDIR\update-setup.exe"
  ; A real uninstall (not an update) also removes Telemetry's own weekly junk check task.
  ${If} $UpdateMode <> 1
    nsExec::Exec 'schtasks /Delete /TN "\Telemetry\Weekly junk check" /F'
    Pop $0
  ${EndIf}
!macroend
