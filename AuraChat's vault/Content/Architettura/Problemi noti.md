---
tags: [aurachat, problemi-noti]
---

# Problemi noti

← [[Architettura - Overview]]

Elenco dei limiti confermati sul codice al 17 ottobre 2026.

## Regole remote e cronologia legacy

Il client salva ora `config` e `tree` come mappe native in `users/{uid}`.
Il percorso condiviso `data/tree` non viene piu usato. Nessuna migrazione
remota pendente: il 17 ottobre 2026 il vecchio albero e stato assegnato
all'unico account verificato e `data/tree` eliminato, con backup locale.
Le vecchie configurazioni stringificate vengono lette e convertite al salvataggio.

Le regole proprietario sono state pubblicate il 17 ottobre 2026 e verificate con
403 su un percorso valido di un altro UID; la regola globale permissiva è stata
rimossa. Regole e indici restano gestiti manualmente in console (la v3 li versiona
nel repository, non ancora pubblicati), vedi
[[Firebase - trasporto e push]].
La cronologia è stata separata dal documento utente: tree leggero nel parent,
conversazioni e messaggi nelle subcollection per UID. Il limite del parent resta
1 MiB, ma i testi e gli allegati non lo occupano più. Migrazione e verifica CRUD
remota completate; dettagli in [[Firebase - trasporto e push]].

## AuraChat v3 non ancora attivata — 2 dicembre 2026

Il codice v3 è sul ramo di integrazione e non in uso. Limiti confermati:

- **Migrazione e regole non eseguite.** Nessun account reale migrato; le
  regole v3 di `firestore.rules` non sono pubblicate. Un `firebase deploy` senza
  `--only functions` le pubblicherebbe, vedi [[Firebase - trasporto e push]].
  Il percorso di migrazione e rollback è pronto e provato su dati sintetici
  (Firestore finto ed emulatore): `desktop/scripts/migration-v3.ps1`, vedi
  [[Desktop gateway - Tauri]]. Limiti: dopo nuove scritture v3 il rollback è
  rifiutato salvo perdita accettata; il comportamento con un account reale non è
  provato.
- **Notifiche degli agenti.** Su iOS manca l'avatar (serve una Notification
  Service Extension da costruire su Mac). Su Windows il clic dal Centro notifiche
  richiede un attivatore COM e un app ID registrati dall'installazione; nelle
  build di sviluppo il nome dell'app nel toast è «Windows PowerShell». FCM/APNs
  reali e telefoni fisici non sono stati provati.

## Scostamenti grafici dei Super agents dal prototipo — 2 dicembre 2026

Revisione contro le 8 schermate dell'anteprima approvata: le differenze dei
componenti nuovi sono corrette; restano quelle della base AuraChat, che
cambierebbero tutte le chat e aspettano una scelta dell'utente:

- barra dei menu nativa e voce «Account» in fondo alla barra laterale;
- icone di «Progetti» e «Recenti» visibili al passaggio (il prototipo le
  disegna sempre visibili); il «+» di «Recenti» è sempre visibile;
- intestazione della chat con i pulsanti della base («token», opzioni,
  riepilogo) e senza il sottotitolo «progetto · modello» nelle chat normali;
- spazio tra i messaggi, righe di azioni sotto i messaggi dell'utente e riga
  «Ragionamento e attività»; composer più alto di 8 px;
- card di `ask_user` sopra il composer e non dentro il messaggio, con la X di
  chiusura anche in addestramento;
- dock del piano dentro la scheda «Riepilogo» della base;
- permessi «Accesso completo»: il pannello scrive «Agisce senza chiedere
  conferma» perché la modalità completa non chiede prima di push ed
  eliminazioni come scrive il prototipo; per quella frase serve una nuova
  protezione, non un testo.

Pulsante «Gestione squadra» e gruppo «Altre impostazioni» sono aggiunte
necessarie al piano che il prototipo non disegna. Le notifiche di sistema non
si possono fotografare in modo automatico: verificate sull'XML del toast.

## iOS e turni live — 18 ottobre 2026

iOS non è ancora verificato su dispositivo reale. L'app Firebase con bundle
`com.ridney.aurachat` e `GoogleService-Info.plist` sono pronti; mancano chiave
APNs, abilitazione Push Notifications sull'App ID e build su macOS. Un appId
Android usato su iOS aveva causato la chiusura immediata (`invalid GOOGLE_APP_ID`).

Per i turni live, un arresto del desktop lascia il documento `live_turns` in
stato `running`; il telefono lo ignora dopo 20 secondi, quindi non resta un
loader permanente. I documenti terminali vengono eliminati dal desktop dopo
60 secondi. La scrittura è troncata per rispettare il limite Firestore.

## Copertura delle verifiche UI

Suite UI e Rust passate. Verificati separatamente provider reale con file locale,
trascrizione CPU reale, migrazione Firestore e CRUD/conflitti sul database.
La prova completa con microfono fisico e dialoghi permessi nel WebView Tauri
resta manuale. Dimensioni provate, advisory del detector e screenshot in
[[UI desktop - Refactor flat]].

Aggiornamento 2 novembre 2026: molti test UI legacy non sono più verdi per mock
superati, non per regressioni. L'avvio chiama `refresh_data`, gestito solo da
`voice-flow.cjs`, e il compositore è un `div` contenteditable, quindi
`inputValue()` fallisce. Anche correggendo i mock in copie temporanee restano
rossi, identici prima e dopo l'ultima correzione: `background-chats`,
`lazy-history`, `sidebar-selection`, `ui-smoke` e `skills`.

Aggiornamento 12 novembre 2026: `background-chats`, `lazy-history` e le altre
suite eseguite (`history-save`, `chat-reading`, `chat-progress`, `chat-tools`,
`pending-guidance`, `permissions`, `questions`, `composer-stop`,
`image-attachments`, `voice-flow`, `activity-panel`, `image-annotations`) sono
verdi. Restano in timeout `ui-smoke.cjs` (riga 85) e `sidebar-selection.cjs`
(riga 54), negli stessi punti anche su `fd7a8dd` e `7fb417e`, quindi non dovuti
alle ultime modifiche; `skills.cjs` non è stato rieseguito.

## Titolo AI perso in corsa con il salvataggio — 2 novembre 2026

Risolto l'11 novembre 2026: `chat_inner` inizializza titolo provvisorio,
`title_state: pending` e modello sotto `history_save_lock` e li persiste prima
di avviare il titolo AI in parallelo al primo turno. La UI conserva il titolo
aggiornato anche se un salvataggio o il risultato del turno arriva in ritardo.
Regressioni native e UI per metadati, titolo durante il turno, risposte tardive
e rinomine manuali. Dettagli in [[Desktop gateway - Tauri]].


## Lettura estesa dei vault

Risolto il limite applicativo di otto passaggi che produceva `project tool limit
reached; narrow the request`; rimosso anche il tetto cumulativo di 512 KiB.
Regressione oltre entrambe le soglie verificata. Il modello può continuare
l'esplorazione fino alla risposta; il provider conserva i propri limiti di
contesto e servizio. Non è stata ripetuta dall'agente la lettura completa del
vault Centro cinofilo dopo il fix. Dettagli in [[Desktop gateway - Tauri]].

## Stato dopo impostazioni e dettatura — 17 ottobre 2026

Corretti: modello vocale occupato scambiato per assente; attesa opaca dopo Stop
al primo uso; richieste vocali sovrapposte dopo annullamento; doppia riga di
reasoning con estratti intermittenti. Dettagli in [[Desktop gateway - Tauri]]
e [[UI desktop - Refactor flat]]. Verificate due trascrizioni CPU consecutive
sul campione locale e regressioni browser con microfono simulato.

Restano da verificare microfono fisico e permessi nel WebView nativo. Annullare
una trascrizione scarta il risultato ma attende il blocco ONNX in corso. Provider
esterni non richiamati in questo intervento. Chiavi provider e refresh token
conservano i limiti di storage già documentati; nessuna nuova cifratura dedicata
o modifica delle regole remote. Vedi [[Impostazioni e provider di modelli]] e
[[Account - Login e ripristino sessione]].

## Caricamento del modello all'avvio — 17 ottobre 2026

Il tempo di verifica e caricamento del modello Cohere (~2 GB) non è più opaco:
il modello viene preparato all'apertura dell'app e il microfono mostra un loader
sull'icona finché non è pronto, disabilitando il click anticipato. In
Impostazioni → Voce lo stato distingue preparazione, modello caricato in memoria
e pronto per la dettatura; durante il caricamento download e rimozione sono
disabilitati. Annullare una trascrizione continua ad attendere il blocco ONNX già
in corso (il risultato viene scartato), ma questo non riguarda più il primo avvio.
Dettagli in [[Desktop gateway - Tauri]] e [[UI desktop - Refactor flat]].

## Qualità della lettura italiana — 12 novembre 2026

La lettura locale Kokoro produce audio, ma la qualità italiana è stata giudicata
insoddisfacente dall'utente. `kokoro-micro` 1.3.0 converte il testo in fonemi con
regole approssimate: accenti delle parole e distinzione delle vocali aperte/chiuse
non sono equivalenti alla pipeline di riferimento Kokoro con eSpeak NG.

Corretti il rallentamento forzato al 65% e le pause mancanti fra blocchi Markdown;
aggiunti loader immediato e annullamento durante la preparazione. Questi interventi
non risolvono il limite della fonemizzazione. Le prove reali verificano campioni
audio e ritmo, non garantiscono pronuncia corretta o naturalezza percepita.
Dettagli e gestione del modello in [[Desktop gateway - Tauri]].

## Blocco della UI all'invio — 12 novembre 2026

Risolto. Con cronologie lunghe la UI si bloccava prima di mostrare il fumetto
dell'utente e di nuovo dopo **Preparazione invio…**: `renderMessages`
ricostruiva l'intera cronologia due volte per invio e `chat-scroll.js` forzava un
layout per ogni dettaglio chiuso. Ora i messaggi invariati riusano il loro nodo e
lo scroll viene ripristinato solo per i dettagli aperti; nel benchmark simulato il
fumetto appare in circa 55 ms con 60 turni (prima 1,5 s) e 98 ms con 120 (prima
5,4 s). Provato dall'utente con un invio reale sulla Prod installata: esito
positivo. Dettagli in [[Desktop gateway - Tauri]].

## Script e installer — 22 ottobre 2026

- `install-prod.sh` e `package-installer.sh` (macOS) sono controllati solo con
  `bash -n`: non sono ancora stati eseguiti su un Mac.
- Installer non firmati: SmartScreen su Windows, tasto destro → Apri su macOS.
  Mancano firma Authenticode, Developer ID e notarizzazione.
- La versione resta `0.1.0`: va incrementata a mano prima di distribuire.
Dettagli in [[Build e distribuzione]].

## Allucinazione di commit/push Git da parte del modello — 27 ottobre 2026

L'agente a volte dichiara di aver creato un commit o eseguito un push senza averlo
fatto o verificato (es. cita hash inesistenti). Non è un difetto della UI Git,
che richiede già conferme esplicite; è un comportamento del modello. Mitigato nel
system prompt del progetto (`desktop/src-tauri/src/project_files.rs`, `context()`):
l'agente deve rileggere `git status --short --branch` e `git log --oneline -1`
dopo le operazioni e riportare hash e stato reali, senza inventare hash o
dichiarare successo senza l'output del tool. La regola si propaga anche ai
sub-agenti, che clonano lo stesso contesto.

## Binari di test senza manifest comctl32 — 8 dicembre 2026

Risolto, con un passaggio in più da ricordare. I binari di test di `cargo test`
non partivano (`STATUS_ENTRYPOINT_NOT_FOUND`): importano `TaskDialogIndirect`,
che esiste solo nel comctl32 v6, e a differenza dell'app non hanno il manifest
che lo richiede. Il manifest esterno (`<exe>.manifest`) non viene letto: va
incorporato nel binario appena compilato, e rifatto dopo ogni ricompilazione.

```
mt.exe -manifest tests.manifest -outputresource:"C:/act/debug/deps/aurachat_lib-<hash>.exe;#1"
```

Il manifest contiene solo la dipendenza `Microsoft.Windows.Common-Controls`
6.0.0.0 (x64, token `6595b64144ccf1df`).

Ricordare anche che `cargo check` e `cargo test` vogliono lo stesso ambiente
della build: `vcvars64` e `CARGO_TARGET_DIR=C:\act`. Con il target dentro il
repo la sotto-build Vulkan di `whisper.cpp` fallisce per la lunghezza dei
percorsi (`cl.exe` non è long-path aware: `C1041` sul `.pdb`, oppure «No
CMAKE_C_COMPILER» dal generatore Visual Studio). Non è un problema di Visual
Studio 18. Dettagli in [[Desktop gateway - Tauri]] e [[Build e distribuzione]].

## Dettatura ovunque e area di notifica — 30 dicembre 2026

Limiti aperti della 0.3.2, verificati sul codice o nella prova reale. Dettagli
in [[Desktop gateway - Tauri]] e [[Superwhisper - Analisi locale]].

- **Conflitto con Superwhisper.** Il suo hook di tastiera di basso livello
  intercetta Ctrl+Spazio prima di AuraChat; `RegisterHotKey` va a buon fine
  comunque, quindi il conflitto non è rilevabile. Va chiuso Superwhisper o
  scelta un'altra scorciatoia.
- **Solo Windows.** La dettatura ovunque (`dictation/native.rs`) esiste solo su
  Windows. Area di notifica, chiusura e avvio automatico su macOS sono scritti
  ma non ancora compilati né provati.
- **Uscire non avvisa.** Il dialogo sui lavori in corso (`tray_mode.rs`,
  `close_requested`) compare solo chiudendo verso l'area di notifica. Con
  «chiudi nell'area di notifica» disattivato, o con «Esci» dal menu
  dell'icona, `quit_app` (`lib.rs`) chiude subito anche con chat, terminali o
  sincronizzazione in corso.
- **Memoria video.** Dopo una dettatura il modello Whisper resta caricato
  (circa 3,9 GB di memoria video, 4,4 GB impegnati) finché non passano 5 minuti
  senza dettature. Lo scarico automatico vale solo con la finestra chiusa: con
  AuraChat aperto i pesi restano in memoria. La prima dettatura dopo lo scarico
  è più lenta.
- **Titolo del modello fisso.** La scheda Voce mostra sempre «Whisper Large v3»
  (`voice.transcribe_title` in `it.json` ed `en.json`) anche se nel menu è
  scelto un altro modello.
- **Finestre da amministratore.** Non accettano l'input simulato: il testo
  resta negli appunti e una notifica chiede di premere Ctrl+V. Anche Superwhisper
  ha un messaggio per questo caso.
- **Segnale di inizio nel microfono.** La cattura parte prima del suono di
  inizio (`begin` in `dictation/native.rs`), quindi il segnale può finire nella
  registrazione. Non è stato osservato nelle prove.
- **Avvio ridotto.** La finestra principale non è nascosta in
  `tauri.conf.json`: con «avvia ridotto» viene creata e subito distrutta da
  `tray_mode::enter`. Un eventuale lampo non è stato verificato; l'avvio paga
  comunque la creazione della webview.
- **Installazione locale.** `install-prod.ps1` senza `CARGO_TARGET_DIR` installa
  il vecchio installer 0.1.6 rimasto in `desktop\src-tauri\target`; l'update
  NSIS con `/S /UPDATE /NS` è uscito con codice `2`. `vcvars64` non esiste più
  dopo la rimozione di Visual Studio 18: l'ambiente si imposta a mano. Vedi
  [[Build e distribuzione]].