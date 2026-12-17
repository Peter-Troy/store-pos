; Extra steps added to the Windows installer and uninstaller.
;
; The store's data (C:\StorePOS\data) and backups (C:\StorePOS\backups) live
; outside the program folder on purpose, so installing, updating or removing
; the program can never touch them. The uninstaller says so, so nobody thinks
; the sales history has gone.

!macro NSIS_HOOK_POSTUNINSTALL
  ; Skip the message for silent uninstalls (scripts).
  IfSilent +2
  MessageBox MB_OK|MB_ICONINFORMATION "Store POS has been removed from this PC.$\r$\n$\r$\nThe store's data and backups were NOT deleted. They are still in C:\StorePOS. Installing Store POS again picks up where it left off."
!macroend
