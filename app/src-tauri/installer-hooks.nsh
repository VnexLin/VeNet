; VeNet NSIS installer hooks (used by tauri.bundle.json, release builds only).
; The installer runs elevated (installMode perMachine).

!macro NSIS_HOOK_PREINSTALL
  ; Upgrade: a running core service locks venet-core.exe / mihomo.exe.
  ; Stopping it also gives traffic its original path back (VeNet releases
  ; the takeover on shutdown); the takeover resumes when it starts again.
  nsExec::Exec '"$SYSDIR\sc.exe" stop VeNetCore'
  Sleep 3000
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; If the service was installed before (upgrade), start it with the new files.
  ; On a fresh install this does nothing (no such service yet).
  nsExec::Exec '"$SYSDIR\sc.exe" start VeNetCore'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Remove the service and restore what VeNet changed (system proxy, adapter
  ; metrics, Clash Verge script, VeNet's virtual adapter). Data in
  ; %ProgramData%\VeNet is kept. Skipped when the uninstaller only runs as
  ; part of an update.
  ${If} $UpdateMode <> 1
    IfFileExists "$INSTDIR\venet-core.exe" 0 +2
      nsExec::Exec '"$INSTDIR\venet-core.exe" uninstall'
    ; Launch-at-login entry written by the GUI (Settings > Startup).
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "VeNet"
  ${EndIf}
!macroend
