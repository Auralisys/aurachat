---
tags: [aurachat, rea, superwhisper, dettatura, ricerca]
---

# Superwhisper — analisi locale

← [[Overview]] · [[Desktop gateway - Tauri]] · [[ChatGPT desktop - Analisi locale]]

Analisi del 30 dicembre 2026 dell'app Superwhisper per Windows installata su
questo PC, per decidere come replicare in AuraChat la dettatura con scorciatoia
globale. Separa le osservazioni sul prodotto distribuito dalle scelte fatte in
AuraChat. Sono letture statiche di testi e nomi di funzione nel binario, più una
misura della memoria: **nessuna decompilazione** (vedi i limiti) e nessuna
prova del comportamento interno a runtime.

## Target e metodo

- Installazione: `%LOCALAPPDATA%\superwhisper\` (dati in
  `%LOCALAPPDATA%\com.superwhisper.app`, AppID `com.superwhisper.app`).
  L'utente l'ha poi disinstallata: i percorsi non esistono più.
- `Superwhisper.exe`: 162.490.056 byte, PE x86-64, SHA-256
  `1f0fa7fc19e175bd029a63cec529b6cd088e80051e64ee3581bbe785d2fc338c`.
  Versione del prodotto non registrata.
- Accanto: `ggml.dll`, `ggml-base.dll`, `ggml-cpu.dll`, `ggml-vulkan.dll`
  (43 MB) e `transcribe.dll`, cioè whisper.cpp con backend Vulkan.
- REA 6.5.0 (CLI), operazioni senza motore nativo:
  - `inspect_rust_binary`: nessuna sezione `.dep-v0` (dipendenze non
    dichiarate); commit di rustc dedotto `20ddd01716a87c0fcf06ae4752d85a4abc15bcdf`
    da un percorso `/rustc/…`. Evidenza
    `ev_04fbce54f4a60626416bf838033105d3cf6d90bd6ba88c3fe383ca9f42ab3f0b`.
  - `inspect_pe_resources`: evidenza
    `ev_004cc12c7266c05fbdf8a12b51d01b707f6c42a5df640b1485fe07ca5188af35`.
- Scansione delle stringhe ASCII del binario (nomi di crate, API Win32, chiavi
  delle impostazioni, messaggi). Una stringa presente non prova che il percorso
  venga eseguito.

## Cosa risulta dal binario

**Stack.** Tauri 2 + Rust (491 occorrenze di `tauri`), con i plugin `shell`,
`http`, `updater`, `store`, `dialog`, `single-instance`, `opener`,
`notification`, `deep-link`, `fs`, `clipboard-manager`; crate `cpal` (audio,
WASAPI), `arboard` (appunti), `rdev` (input). Interfaccia in WebView2.
Trascrizione locale con whisper.cpp (`whispercpp`, Vulkan) più modelli ONNX e
modalità cloud.

**Scorciatoie.** Chiavi di impostazione separate per avvio/arresto
(`toggleRecordingShortcut`), push to talk (`pushToTalkShortcut`), annulla
(`cancelRecordingShortcut`), scelta modalità (`modeSelectShortcut`) e
`clickToTalkShortcut`. Importa `SetWindowsHookExW`: un hook di tastiera di basso
livello, che serve anche a sapere quando il tasto viene rilasciato.

**Inserimento del testo.** Importa `OpenClipboard`, `SetClipboardData`,
`SendInput`, `GetForegroundWindow`, `SetForegroundWindow`. Messaggi e chiavi
indicano questa sequenza: salva gli appunti, scrive il testo, attende che si
stabilizzino, simula Ctrl+V con `SendInput` e, se fallisce, ripiega su
`WM_PASTE` (messaggio «SendInput sent … events, falling back to WM_PASTE»); poi
ripristina gli appunti dopo `restoreClipboardTimeDelay`. Esiti nominati:
`verified`, `clipboard_write_failed`, `stale_session`,
`clipboard_did_not_settle`, `elevated_foreground`, `overlay_foreground`,
`verification_failed`, `verification_timed_out`. Su una finestra avviata come
amministratore non incolla e avvisa che il testo è negli appunti.

**Altre impostazioni viste.** `autoPaste`, `pauseMediaPlayback`,
`enableSoundEffects`, `soundEffectVolume`, `soundEffectTheme`,
`clipboardBehaviour`, `launchAtLogin`, `audioInputDeviceId`,
`enableSilenceRemoval`, contesto da selezione/appunti/app attiva.

**Suoni.** Asset incorporati nell'eseguibile: `/soundfx/Start.m4a`,
`Stop.m4a`, `StartClassic.m4a`, `StopClassic.m4a`, `StartMechanical.m4a`,
`StopMechanical.m4a`, `PreStop.m4a`, `PreStop_fast.m4a`, `Notification.m4a`,
`NotificationError.m4a`, `noResult1.m4a`, `/sounds/Loop.m4a`. Sono file
proprietari di Superwhisper: **non sono stati estratti né copiati**.

## Memoria misurata

In background il 30 dicembre 2026 alle 11:18:
**941 MB** di working set in 9 processi (431 MB il processo principale, circa
490 MB in 7 processi WebView2, 21 MB un secondo processo) e 3.686 MB di memoria
privata impegnata nel processo principale. Memoria privata nel working set
(colonna «Memoria» di Gestione attività) e memoria video non misurate.

## Applicazione in AuraChat e differenze

Implementato in AuraChat 0.3.2 senza riusare codice o asset del target;
dettagli in [[Desktop gateway - Tauri]] (sezione del 30 dicembre 2026).

- Stessi principi: microfono catturato in Rust con `cpal`, finestra di ascolto
  che non prende il focus, appunti + `SendInput` Ctrl+V, nessun incolla in
  finestre da amministratore, testo lasciato negli appunti, pausa della musica.
- Differenze: scorciatoia con `RegisterHotKey` invece dell'hook di basso
  livello (tocco = avvia/ferma, tenuto premuto = push to talk); pillola
  disegnata in una finestra layered nativa invece di una WebView; nessun
  `WM_PASTE` di ripiego né verifica dell'incolla; suoni sintetizzati nel codice.
- Memoria in background misurata con la stessa grandezza (working set):
  115,5 MB a riposo e 160,3 MB con il modello appena usato, contro 941 MB.
  Con il modello caricato AuraChat occupa però circa 3,9 GB di memoria video,
  liberati dopo 5 minuti senza dettature.

## Limiti dell'analisi

- L'analisi Ghidra 12.1.4 via REA (`list_documents`) si è fermata per timeout
  dopo 330 s, «Ghidra startup deadline elapsed», con un binario da 162 MB.
  Nessuna funzione decompilata: la sequenza di inserimento è ricostruita dalle
  stringhe, non dal codice.
- Il comportamento effettivo di hook, verifica dell'incolla e ripristino degli
  appunti non è stato osservato a runtime.
- I conteggi delle stringhe sono stati ottenuti con una scansione locale, non
  con un'operazione REA, e non hanno un identificativo di evidenza.
