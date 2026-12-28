; Un installer con due soli pulsanti: "Installa" e "Apri".
; Tauri lo include prima delle sue pagine (bundle > windows > nsis > installerHooks).
;
; Dopo il benvenuto si va avanti come fa un aggiornamento: niente domande su cosa
; fare della versione vecchia (si installa sopra, e i dati restano) e niente scelta
; della cartella. Prima di copiare i file si torna al modo normale, altrimenti
; mancherebbero i collegamenti e l'ultima pagina.

Var NovaFromWelcome

; ---------- Testi ----------

MiscButtonText "< Indietro" "Installa" "Annulla" "Chiudi"
!define MUI_WELCOMEPAGE_TITLE "Un launcher fatto a isole"
!define MUI_WELCOMEPAGE_TEXT "Ogni tuo profilo di Minecraft diventa un'isola, con la sua versione, le sue mod e i suoi mondi.$\r$\n$\r$\nHai già una versione precedente? La aggiorno: mondi, mod, foto e impostazioni restano al loro posto.$\r$\n$\r$\nCi vuole qualche secondo."
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE NovaWelcomeLeave

!macro NSIS_HOOK_PREINSTALL
  ${If} $NovaFromWelcome = 1
    StrCpy $PassiveMode 0
    StrCpy $UpdateMode 0
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREFINISHPAGE
  ; Sta qui perché più in alto gli interruttori di Tauri non esistono ancora
  Function NovaWelcomeLeave
    StrCpy $NovaFromWelcome 1
    StrCpy $PassiveMode 1
    StrCpy $UpdateMode 1
  FunctionEnd

  ; Finito di copiare si passa da soli all'ultima pagina
  !undef MUI_FINISHPAGE_NOAUTOCLOSE
  !define MUI_FINISHPAGE_TITLE "La tua isola è pronta"
  !define MUI_FINISHPAGE_TEXT "Da adesso NovaCraft si aggiorna da solo: non dovrai più tornare qui."
  !define MUI_FINISHPAGE_RUN_TEXT "Apri NovaCraft"
  !undef MUI_FINISHPAGE_SHOWREADME_TEXT
  !define MUI_FINISHPAGE_SHOWREADME_TEXT "Metti l'icona sul desktop"
!macroend
