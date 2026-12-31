---
tags: [aurachat, client, tauri, rust]
---

# Desktop gateway — Tauri

← [[Client - Overview]]

App desktop in **Tauri (Rust + frontend web)** con chat e gateway locale.
Il processo resta attivo nel tray; il frontend statico comunica con Rust via IPC.

## Responsabilità

- possedere la API key e la configurazione (`base_url`, `model`, `api_key`), da
  impostazioni locali, mai dal codice;
- chiamare il LLM via HTTP all'endpoint OpenAI-compatible
  `<base_url>/v1/chat/completions`;
- ascoltare Firestore per i prompt in arrivo dal telefono e scrivere le risposte;
- accettare dal telefono comandi di cambio endpoint/modello (la key resta
  locale);
- associare il telefono con lo stesso account email/password; il pairing con
  codice/QR del piano iniziale è stato sostituito;
- stare nel system tray e girare in background.

## Vincoli

- **Firestore da Rust non ha SDK ufficiale**: usare la REST API di Firestore o
  il crate `google-cloud-firestore`. Non aggiungere dipendenze solo per
  comodità senza verificarne la manutenzione.
- La push **non** parte dal desktop: il desktop scrive solo su Firestore; la
  notifica la manda la Cloud Function (vedi [[Firebase - trasporto e push]]).
- La key non deve mai finire nei log o negli errori. Decisione 17 ottobre 2026:
  la key e la lista modelli sono salvate nel documento utente Firestore (vedi
  [[Firebase - trasporto e push]]).

## Permessi e operazioni locali — 17 ottobre 2026

Aggiornamento 20 novembre: i tool file accettano percorsi assoluti, senza
richiedere un indice root. Accesso completo non chiede altri consensi per
riferimenti esterni, entro i permessi del sistema operativo. In Ask/Auto,
lettura, elenco e ricerca fuori dal progetto richiedono una conferma esplicita
**Consenti per questa chat**, mai delegata al reviewer automatico.
Il consenso è di sola lettura sul percorso canonico e sui suoi discendenti
se è una cartella; vale per account, progetto e chat nella sessione dell'app,
inclusi i subagenti della stessa chat, non le nuove chat collegate.
È conservato soltanto in memoria e si perde al logout o all'uscita completa
da AuraChat (nascondere la finestra nel tray non basta). Nessuna modifica a
cartelle del progetto, consensi persistenti o Firestore. Lo spostamento della
chat in un altro progetto o la sua eliminazione rimuove il consenso quando
viene ricaricato o salvato l'albero.
I percorsi vengono ricontrollati dopo l'attesa; scritture e comandi fuori root
non sono autorizzati da un riferimento in sola lettura. Resta necessario il
consenso iniziale a una cartella del progetto per esporre gli strumenti.
La risposta deve specificare `scope: chat_session` per ricordare il consenso:
le risposte dei vecchi client senza scope restano monouso.

Il selettore a sinistra del composer, accanto al +, salva la modalità per
account e progetto: Richiedi approvazione (default), Approva per me e Accesso
completo. Il backend conferma il cambio; full access richiede conferma iniziale.
Il cambio attende che le chat del progetto siano ferme.

Le approvazioni inline sono associate ad account, chat, turno e agente,
monouso, con revisioni monotone e scadenza di dieci minuti. Il diniego non è
ritentabile identico nello stesso turno. Il reviewer automatico è una chiamata
separata al modello: solo JSON valido con allow e rischio low autorizza;
errori e azioni ambigue passano al consenso umano. I token sono conteggiati.

Gli strumenti file richiedono revisione SHA-256 o contenuto precedente;
le sostituzioni puntuali devono essere univoche. Percorso e contenuto sono
ricontrollati dopo l'approvazione. I sub-agenti ereditano modello e permessi,
mantengono reasoning e operazioni e possono essere fermati cancellando le
richieste HTTP e le shell registrate. Gli eventi tardivi non riattivano stati
terminali. Le attività salvate ricostruiscono gli output file.

### Video: preparazione locale e player — 27 novembre 2026

Allegare un video avvia automaticamente il decoder del browser: frame ogni
0,5 secondi, tavole JPEG 2x4 con indice e timestamp e catalogo JSON con durata,
dimensioni e corrispondenza frame/tavola. Si riusa il metodo del riferimento
Codex, senza LLM né FFmpeg per estrazione e catalogazione. Massimo 64 campioni,
ridotti dagli slot immagini già occupati; per video lunghi l'intervallo aumenta
ed è dichiarato. Fino a quattro video, 128 MiB di originali per selezione;
tavole e cataloghi condividono i limiti immagini/testo, poster inclusi nei 6 MiB.

Il modello riceve le tavole e il catalogo, non il video originale. Con DeepSeek
V4 Pro, Flash legge le immagini e passa le descrizioni al Pro tramite il bridge
esistente: questa analisi usa token, la preparazione no. Nessun audio inviato
al modello, nessuna promessa di osservazione continua o tagli frame-accurate.
Le fixture coprono MP4 H.264 e WebM VP8. Sul video di riferimento di 23,614 s
il decoder locale ha catalogato 49 campioni in 7 tavole, senza inviarlo a
DeepSeek. Per VP9 e gli altri codec la riproduzione dipende dal decoder di
sistema; un file non leggibile produce un errore esplicito.

Miniatura con durata e Play in composer, chat, fonti e rail. Il clic apre il
player fullscreen, con controlli, seek e audio originali; il comando laterale
riusa le schede dei documenti, conserva la posizione e permette il ritorno
al fullscreen. Si ferma quando viene nascosto e libera gli URL alla chiusura.
Rimuovere il video elimina dalla bozza anche i soli allegati generati per esso.
Testo preesistente e chat d'origine sono conservati durante la preparazione.

`videos.rs` salva gli originali nella cartella locale `videos`, indicizzati
SHA-256, con scrittura completa prima della pubblicazione e verifica in lettura.
L'IPC di playback riceve solo l'hash; poster e metadati persistono nella chat.
Gli originali non sono caricati nel cloud né eliminati insieme a bozze/chat:
su un altro PC il player chiede di riallegare il file, mentre frame e catalogo
rimangono disponibili. `video-attachments.cjs` e test Rust verificano decoder,
pixel, tempi, limiti, cache, cronologia, errori e navigazione del player.

### Subagenti paralleli e scorciatoie inline — 27 novembre 2026

Il ciclo delle tool call attendeva ogni `create_subagent` prima di avviare il
successivo, anche quando il modello li chiedeva insieme. Ora le deleghe
consecutive nella stessa risposta sono avviate in gruppi di massimo quattro
contemporanei; i risultati tornano ordinati alla chat madre dopo il gruppo.
Gli altri strumenti separano i gruppi e restano sequenziali. I permessi, il
controllo delle revisioni dei file, la cancellazione e il conteggio dei consumi
restano condivisi con il percorso precedente. Il modello è istruito a emettere
insieme gli incarichi indipendenti e a dare file distinti agli editor paralleli;
una delega emessa da sola non può anticipare quelle che il modello non ha creato.

`inherit_context:false` conserva istruzioni di sistema/progetto e permessi, ma
esclude messaggi, allegati e report della chat madre. L'incarico deve essere
autosufficiente. Il valore predefinito conserva il comportamento precedente.
Non c'è più il tetto cumulativo di quattro agenti per turno: ogni nuovo giro
può creare revisori nuovi, sempre con massimo quattro simultanei e senza figli
che generano altri agenti.

La chat mostra **card compatte aggiuntive**, nello stile del riferimento:
icona/loader, nome, stato, tempo e chevron verso destra. Clic o Invio apre
direttamente il dettaglio già esistente nel tab laterale. Riepilogo e lista
Subagenti non sono sostituiti. ID e offset iniziale mantengono la posizione
durante gli aggiornamenti e nella cronologia; nessuna riattivazione dopo
Completato, Errore o Interrotto. Il loader rispetta il movimento ridotto.

La skill personale `/agent-loop [prompt]` è in
`~/.agents/skills/agent-loop/SKILL.md`, condivisa sul PC tramite collegamenti
nelle directory skill di Copilot, Cursor e Claude. Codex e AuraChat leggono
anche la directory `.agents`. Da sola revisiona le modifiche correnti.
Usa revisori nuovi senza cronologia a ogni giro: ROSSO con prove dei problemi,
correzioni della chat madre, verifiche e aggiornamento del vault se presente,
quindi nuovo giro fino a VERDE. Blocchi e assenza di progresso non diventano
VERDE. Nessuna autorizzazione implicita a commit, push, deploy o installazioni.
La skill globale è separata dal repository/installer; l'isolamento di AuraChat
richiede questa nuova implementazione, non la PROD precedente.

Verifiche isolate: test HTTP Rust con quattro richieste figlie trattenute prima
delle risposte, un errore indipendente e un secondo giro con nuovi ID;
`operations-flow.cjs` per card, streaming, tastiera, cambio chat e cronologia.

**Limite effettivo:** le shell usano l'account Windows senza sandbox OS.
La directory di lavoro non limita accesso a file e rete; root autorizzate e
reviewer non sostituiscono isolamento di sistema. Accesso completo consente
operazioni anche fuori dal progetto. SSH e controllo tra dispositivi restano
da implementare. Riferimento esterno e differenze: [[ChatGPT desktop - Analisi locale]].

Codice: `desktop/src-tauri/src/project_files.rs:37` (operazioni file),
`desktop/src-tauri/src/approvals.rs:25` (richieste di consenso),
`desktop/src-tauri/src/agent_runs.rs:21` (ciclo sub-agenti).
Verifiche del 17 ottobre: 32 test Rust passati, quattro prove con servizi
reali escluse dalla suite predefinita; 13 suite UI passate con servizi nativi
simulati. Test HTTP dei sub-agenti con provider locale e file reali;
test shell con processi reali. Account/provider esterni, microfono fisico
e dialoghi WebView non verificati nuovamente in questa sessione.

## Turni live e notifiche selettive — 18 ottobre 2026

`run_chat` emette `live-turn` con `turn_id` all'avvio e alla fine di ogni turno,
anche per le richieste che arrivano dal telefono. In `companion.rs` tre listener
(`live-turn`, `chat-progress`, `agent-activity`) alimentano uno stato per
conversazione; un task ogni secondo pubblica con `relay_upsert`
`users/{uid}/devices/{device}/live_turns/{conversation_id}` con testo parziale,
reasoning, activity, `user_content` e timestamp. Scritture coalescenti
(~1/s), heartbeat ogni 5 s, campi e lista attività troncati, eliminazione dei
documenti terminali dopo 60 s. Un `turn_id` diverso non può sovrascrivere o
chiudere il turno realmente in corso; gli stati con UID sconosciuto vengono
pubblicati sotto la sessione corrente. Il percorso è separato da
`conversations/{id}` per non interferire con le precondizioni di versione.

Il backend conosce la chat aperta tramite il comando `set_viewing_chat`, chiamato
da `openConversation`/`clearChat`. Il toast Windows di fine turno viene soppresso solo se quella chat è aperta
**e** la finestra
principale è a fuoco; tray, minimizzata, finestra non a fuoco o altra chat
notificano normalmente. La push FCM viene sempre pubblicata, indipendentemente
dal focus Windows. Le richieste di approvazione non vengono mai soppresse.
`logout` azzera la chat osservata. Test Rust puro su `viewing_match` e sul
reducer live.

## Decisioni (17 ottobre 2026)

- Il frontend desktop non è più solo settings/pairing: include una **chat ricca**
  con sidebar e cronologia organizzata in **progetti → conversazioni** e chat personali,
  selezione del modello, conteggio token/contesto, loader/timer e i18n it/en.
- La **cronologia** è persistita su **Firestore v2**: riepiloghi e riferimenti nella
  mappa `users/{uid}.tree`, conversazioni e messaggi nelle subcollection per UID.
  Caricamento dei messaggi all’apertura della chat; migrazione reale con backup
  completata. Vedi [[Firebase - trasporto e push]].
- La **configurazione utente** (key LLM + lista modelli + modello attivo) è
  salvata nel documento Firestore `users/{uid}` (vedi [[Firebase - trasporto e push]]);
  in locale restano bootstrap pubblico, email, uid e refresh token; la password
  non viene più serializzata. Vedi [[Account - Login e ripristino sessione]].
- Auth Firestore: **email/password** via REST API (Identity Toolkit), nessun SDK.

## Refactor UI (17 ottobre 2026)

Nel refactor di ottobre la shell aveva una barra stretta per Home, impostazioni
e avatar. La revisione successiva sposta account e impostazioni nella sidebar
Progetti/Recenti e riserva il pannello arrotondato alla chat e alle sue attività.
Restano la barra superiore con navigazione e menu e Nuova chat centrale con scelta facoltativa del progetto;
le chat senza progetto sono salvate in `ChatData.conversations`, con default per
leggere i vecchi alberi. Superfici flat e sfondo viola statico mantenuti.
Dettagli verificati, schermate e limiti in
[[UI desktop - Refactor flat]].

## Correzione account e autologin (17 ottobre 2026)

Login separato dalla configurazione iniziale, ripristino sessione tramite refresh
token, password non più salvata, configurazione LLM recuperata dal documento
utente. Gli errori di rete non riaprono il primo avvio. Stato e verifiche in
[[Account - Login e ripristino sessione]].


## Lettura dei progetti — stato aggiornato 17 ottobre 2026

Le chat associate a un progetto espongono `list_project_files` e
`read_project_file` al modello configurato. Il contesto indica le root locali
consentite e quelle collegate ma ancora da autorizzare. Il consenso è locale,
per UID e progetto; un percorso letto da Firestore non concede accesso al disco.
L'accesso verifica il percorso canonico e blocca traversal, symlink e junction
che escono dalla root. I file pertinenti alla richiesta vengono forniti al
provider configurato; il modello deve supportare tool calling.

Corretto il blocco segnalato leggendo il vault del progetto Centro cinofilo:
`project tool limit reached; narrow the request`. L'app interrompeva la richiesta
dopo otto passaggi. Rimossi sia il numero fisso di passaggi sia il tetto
cumulativo di 512 KiB e il limite di otto chiamate nel singolo batch. Il ciclo
prosegue fino alla risposta del modello, senza sostituirla con un riassunto
parziale imposto dall'app. Restano i limiti per singolo file: UTF-8, 128 KiB,
massimo 400 righe per lettura. Le cartelle restituiscono fino a 200 voci.
Restano inoltre i limiti di contesto e gli eventuali errori del provider.

Riferimenti verificati: `desktop/src-tauri/src/llm.rs:73` (ciclo modello/tool),
`desktop/src-tauri/src/project_files.rs:12` (perimetro di accesso),
`desktop/src-tauri/src/project_files.rs:22` (esplorazione e lettura).
La UI mostra il file o la cartella in lettura durante l'elaborazione.

Verifiche: test del provider reale con fixture locale passato; test di regressione
`project_reads_continue_past_eight_rounds_and_512_kib` passato con nove passaggi
di lettura, oltre 512 KiB e risposta finale. Suite Rust: 20 test passati,
quattro verifiche reali escluse dalla suite predefinita ed eseguite separatamente
nel lavoro precedente. La lettura completa del vault Centro cinofilo non è stata
ripetuta dall'agente dopo questa correzione. Riavviare il debug per applicarla;
una vecchia istanza aperta continua a eseguire il codice precedente.

## Voce locale

Whisper Large v3 (ggml f16, `ggml-large-v3.bin`), scaricabile in Impostazioni →
Voce (~3,1 GB), con verifica SHA-256 e download riprendibile. Inferenza locale con
whisper.cpp (transcribe-rs, feature `whisper-vulkan`) sulla GPU tramite Vulkan;
audio solo in memoria,
mono a 16 kHz, massimo due minuti. Il testo compare mentre si parla in tutti i
campi desktop con microfono, senza interruttore. Stop finalizza nella bozza;
Invio finalizza e invia insieme a testo e allegati; X scarta audio e testo
provvisorio, conservando le modifiche manuali. La forma d'onda
avanza di una barretta ogni 100 ms, indipendentemente dalla frequenza del
microfono (circa 12,5 volte più lenta della versione iniziale a 16 kHz).
Dettagli UI in [[UI desktop - Refactor flat]]. Test browser con AudioWorklet
reale e microfono simulato.
Il microfono fisico e il dialogo permessi del WebView restano da provare manualmente.

**Da Cohere a Whisper.** Whisper sostituisce del tutto Cohere Transcribe INT4
(CPU, ~2 GB): all'avvio `Speech::new` elimina in background
`models/cohere-int4-2c870f89`. Alla finalizzazione il clip intero (≤120 s) va a
`WhisperEngine` con la lingua scelta. Durante la cattura si usano finestre mobili
per le anteprime live. Test reale
(`speech::tests::real_download_and_transcription`, `AURACHAT_TEST_WAV`,
`AURACHAT_TEST_LANG`, `AURACHAT_TEST_EXPECT`) su RX 9070 XT: caricamento ~4,9 s,
frase inglese 2,4 s al primo giro e 0,73 s al secondo, frase italiana 0,8 s,
entrambe esatte. Build: Vulkan SDK in `VULKAN_SDK`, ambiente `vcvars64` e
`CARGO_TARGET_DIR` corto (es. `C:\act`): con il target nel repo MSBuild fallisce
nel sottoprogetto `vulkan-shaders-gen` (FTK1011, «No CMAKE_C_COMPILER»).

### Dettatura sempre live — 26 novembre 2026

`voice.js` usa `preview_audio` per compositore, Ask User e annotazioni. La prima
richiesta parte dopo 1,5 s; tra una risposta e la successiva richiesta servono
almeno 750 ms di nuovo audio. Finestre limitate a 30 s, avanzamento sui timestamp
dei segmenti completi dai 12 s, con l'ultimo secondo ancora rivedibile. Nessun LLM,
nuovo download, servizio esterno o opzione live/batch.

Una sola inferenza alla volta: le anteprime non si accodano, le finalizzazioni FIFO
hanno precedenza. Stop interrompe subito la cattura e attende l'eventuale anteprima
già in corso; X, logout e chiusura ignorano i risultati obsoleti. Bozza, account,
chat, passaggio o commento restano fissati all'avvio. Il testo già presente, gli
allegati e i token file/incolla non vengono ricreati. Le modifiche fuori dal tratto
dettato spostano il suo intervallo; modificare le parole dettate le rende manuali e
protegge il prefisso riconosciuto. La rilettura finale usa tutto l'audio e allinea
quel prefisso, senza scartare la coda non ancora mostrata. Errori espliciti, nessun invio
automatico dopo un errore, testo provvisorio recuperabile.

Il campo aggiunge solo parole su cui concordano due anteprime consecutive (senza
distinguere maiuscole e punteggiatura esterna). In pausa si può fare un'ultima
verifica della coda. Se Whisper rivede o accorcia una frase, quanto già mostrato
rimane fermo. Le parole nuove escono una alla volta (`dripDictation`, 50–220 ms
ciascuna a seconda di quante ne restano): ognuna si scopre da sinistra a destra
con una maschera (`voice-word-wipe`, 380 ms) e nasce in viola `--c-glow`
(`voice-word-ink`, 900 ms). Stop mostra subito la coda (`flushDictation`) e
applica il risultato finale come testo normale, senza
svuotare la bozza né animarla di nuovo. I textarea restano nativi e modificabili:
uno specchio temporaneo, `aria-hidden` e senza eventi, riproduce l'effetto senza
muovere cursore o selezione. Con movimento ridotto il testo appare senza effetto.

Copertura: `voice-flow.cjs`, `question-dictation.cjs`, `image-annotations.cjs` e
`speech::tests::preview_keeps_unfinished_tail_and_bounds_windows`.
`speech::tests::real_live_transcription` usa il modello già installato e una WAV
locale (`AURACHAT_TEST_WAV`, `AURACHAT_TEST_LANG`, `AURACHAT_TEST_EXPECT`), senza
download. Fixture sintetica italiana di 38 s su RX 9070 XT: anteprime ogni 2 s
di audio, inferenze 264–2765 ms nelle due prove, avanzamento su quattro finestre
e testo finale completo. Le ipotesi parziali possono essere corrette dal modello;
i tempi non sono una garanzia di latenza né una misura del microfono fisico.
Il companion mobile, comprese le versioni già installate che supportano la
dettatura, mantiene l'esperienza batch: registra WAV PCM 16 bit, mono, 16 kHz
(massimo 60 s), carica parti da 500000 byte nel relay e invia `action: transcribe`,
`audio_parts`, `language`. Il gateway ricompone la WAV, chiama `transcribe_wav` e
restituisce `{"text": "..."}`; il telefono inserisce il testo e lo invia solo se
era stato richiesto. Nessun modello o live sul telefono, nessun cambio di
protocollo o aggiornamento mobile necessario. Il limite live di 30 s non si
applica al batch, che sul PC resta di 120 s. Restano i controlli di PC connesso,
modello pronto e modello occupato. Il test reale sopra verifica anche che la WAV
mobile intera dia lo stesso testo finale dopo le anteprime live; la prova usa
una fixture locale, non il telefono fisico né Firestore di produzione.

Verifiche finali: percorso WAV mobile di 38 s con risultato identico al batch
desktop dopo le anteprime; 16 test Flutter sui controlli del compositore e sugli
allegati. Il codice mobile e `companion.rs` restano invariati. I test desktop
coprono anche icone condivise, scrollbar, placeholder contestuale e caret dopo
annullamento. Installazione PROD rinviata a una successiva richiesta dell'utente.

### Lettura ad alta voce con Kokoro — 12 novembre 2026

`desktop/src-tauri/src/tts.rs` gestisce Kokoro-82M ONNX e le voci italiane
`if_sara` e `im_nicola` (~337 MiB complessivi). Impostazioni → Voce offre
download riprendibile da revisione fissata, verifica SHA-256, stato installato,
caricamento in memoria al primo uso, scelta della voce e rimozione. Testo e audio
restano sul dispositivo; inferenza su CPU, pesi e libreria Apache 2.0.
Se il modello non è installato, la lettura usa la voce di sistema.

La lettura parte dall'altoparlante sotto la risposta, anche nel dettaglio dei
subagenti, non da una richiesta scritta in chat. `readAloudText` in `app.js`
estrae il testo dal Markdown sanificato e conserva pause fra titoli, paragrafi,
liste e righe delle tabelle. L'`AudioContext` viene creato e sbloccato durante il
clic, prima delle attese native, per evitare il blocco autoplay di WebView2.

Il pulsante mostra subito un loader e lo stato «Caricamento del modello locale…»,
poi «Sintesi vocale in corso…»; diventa «Interrompi lettura» quando parte l'audio.
Durante l'attesa resta utilizzabile per annullare, anche da tastiera. Il risultato
di una richiesta annullata viene scartato, senza interrompere il blocco ONNX già
in corso. Fine lettura, annullamento ed errori ripristinano il pulsante; il loader
rispetta la preferenza di movimento ridotto.

La velocità passata a `kokoro-micro` 1.3.0 è `1.0 / 0.65`, compensando il
rallentamento interno per ottenere la velocità standard del modello: nessuna
accelerazione della riproduzione o modifica del sample rate (24 kHz).
La fonemizzazione italiana resta approssimativa; vedi [[Problemi noti]].

Verifiche: `desktop/tests/chat-tools.cjs` copre le fasi del loader, annullamento,
errori, attivazione audio al clic e pause del testo, con servizi nativi simulati;
`activity-panel.cjs` copre il pannello condiviso. Il test Rust ignorato
`tts::tests::real_download_and_synthesis` verifica entrambe le voci e il rapporto
di durata rispetto al vecchio ritmo. `AURACHAT_TTS_TEST_CONFIG_DIR` permette di
usare in sola lettura i pesi già installati, evitando download e rimozione.
Build Windows 0.1.6 aggiornata e installata sul PC; naturalezza della voce non
considerata risolta dalla sola verifica dei campioni audio.

### Origine e coda della dettatura — 29 ottobre 2026

`desktop/ui/voice.js` fissa chat, account e lingua nella registrazione prima
dell'attesa del modello/microfono. Ogni trascrizione conserva questi dati:
la destinazione non dipende dalla chat aperta quando il risultato arriva.
Stop aggiorna la bozza originale (o il compositore corrente se nel frattempo
si torna alla stessa chat). Invio lascia testo, allegati e parole dettate nel
compositore, bloccato (`contentEditable=false`, `aria-readonly`) con uno spinner
su Invia fino alla rilettura finale; poi prende esattamente ciò che il compositore
mostra (`takeVoiceMessage`) e lo accoda nella chat originale anche in background.
Durante la rilettura di Stop la forma d'onda resta ferma e attenuata e uno spinner
sostituisce Stop, come in Codex.

Una sola cattura del microfono alla volta; durante l'inferenza si puo registrare
in un'altra chat. `voice.jobs` conserva al massimo 8 audio in attesa in memoria;
il worker li trascrive in FIFO con una sola chiamata nativa alla volta.
`voiceBusy(id)` limita i blocchi di invio alla chat interessata; la UI mostra
trascrizione in corso/in coda per la chat aperta. X annulla la cattura corrente
oppure le trascrizioni della chat aperta, non quelle degli altri progetti.
Logout, chiusura nel tray e pagehide invalidano tutte le operazioni.
Un errore di Invio lascia testo/allegati nel compositore così come erano e lo
sblocca; nessun invio alternativo alla chat attiva. Le code non sopravvivono al riavvio.

`desktop/tests/voice-flow.cjs` copre cattura AudioWorklet, cambio chat durante
preparazione/inferenza, ritorno all'origine, seconda trascrizione FIFO con invio
in background, annullamento isolato e recupero bozza/allegati in errore.
Il nativo e simulato nel test browser; nessuna reinstallazione della produzione.

## Output finali e Git — 21 ottobre 2026

Il riepilogo mostra **Modifiche +N −N** sopra **Output**. Solo
`publish_project_output` pubblica un file finale, con `final_output: true`:
scritture sorgente, script e note temporanee non compaiono automaticamente.
Nessuna blacklist di estensioni: Markdown e script richiesti come deliverable
restano pubblicabili. Le pubblicazioni si ricostruiscono anche dai sub-agenti.

La riga Modifiche apre la scheda Git; il menu ellissi separato offre Commit,
Commit e push e dettaglio completo. I primi due inviano un prompt al modello:
solo le modifiche della chat, senza toccare altro lavoro già in stage; se non
si possono separare o il push porterebbe con sé altri commit, chiedere conferma.
Il dettaglio
separa stage reale/non staged, con azioni +/− e operazioni su tutto il gruppo.
Nel gruppo Non staged, cestino per singolo file e Scarta tutti richiedono conferma
con l'elenco dei file. Il ripristino usa l'indice corrente: lo stage, anche
parziale, resta intatto. I file nuovi non tracciati selezionati vengono eliminati
definitivamente senza Cestino; nessuna cancellazione ricorsiva o di file ignorati.
Contenuti/indice/HEAD/branch cambiati invalidano la conferma; errori rileggono
lo stato reale e segnalano eventuali operazioni parziali. Link/junction,
submodule e file oltre 2 MiB vanno gestiti esternamente. Evitare editor concorrenti:
il controllo prima dell'azione non rende atomico il working tree.
Il commit usa esclusivamente l'indice esistente, preserva le modifiche non staged
(dal 30 novembre 2026 parte subito dal pannello, senza anteprima né conferma: vedi
«Elenco del 30 novembre 2026»); **Genera con AI** invia al modello il diff staged e
il contesto della chat, e il messaggio resta modificabile.
Push separato con destinazione esplicita e nessuna operazione forzata.
Revisioni dell'indice/HEAD/branch invalidano le anteprime obsolete.

Stage/unstage spostano immediatamente i file con **In corso…** senza bloccare
gli altri controlli; i clic sono accodati e confermati in ordine. Git restituisce
la nuova revisione senza ripetere tutte le statistiche. La riconciliazione finale
ripristina anche le modifiche parzialmente staged; errori espliciti interrompono
la coda e ricaricano lo stato reale. Poll locale ogni 2 secondi e invalidazione
sulle scritture del modello. Dettagli/limiti in `desktop/README.md`.

## Musica durante la dettatura — 21 ottobre 2026

Le API Media Control di Windows sospendono soltanto le sessioni già in
riproduzione. Nessun tasto globale play/pausa: lettori inizialmente fermi non
vengono avviati. Ripresa a registrazione conclusa, prima dell'inferenza, anche
su annullamento, cambio chat, logout e chiusura nel tray; uscita normale con
pulizia nativa. Riprendono solo le sessioni sospese da quella registrazione,
ancora in pausa sullo stesso brano. Un arresto forzato non può eseguire la pulizia.
Spotify è stato provato e confermato funzionante dall'utente. La trascrizione
non pubblica più notifiche desktop o push; gli errori restano nel compositore.

## Provider e correzione dettatura — 17 ottobre 2026

La configurazione supporta più provider, chiavi indipendenti e modelli/endpoint
modificabili; dettagli e migrazione in [[Impostazioni e provider di modelli]].

Risolta l’apertura delle impostazioni al secondo tentativo di dettatura quando
il modello era occupato: busy produce un messaggio in chat, non viene confuso
con il modello mancante. Prima del microfono, prepare_speech_model verifica e
carica il modello, mostrando uno stato di preparazione; poi l’istanza è riusata.
SHA-256 è ottimizzato anche nelle build di sviluppo, mantenendo la verifica
completa. Prima la prima trascrizione eseguiva la verifica dei 2 GB dopo Stop,
senza distinguerla dal riconoscimento.

La UI conserva l’operazione nativa pendente anche quando si annulla o si cambia
chat: scarta il risultato tardivo e impedisce una seconda acquisizione finché
l’elaborazione termina. Un blocco ONNX già in corso non viene interrotto a forza.
Codice: desktop/src-tauri/src/speech.rs:123 e :132;
desktop/src-tauri/src/lib.rs:80; desktop/ui/voice.js:3, :109 e :166.

Verifica reale locale con campione pubblico JFK: preparazione circa 2,95 s,
prima trascrizione 1,98 s, seconda 1,96 s, stesso testo atteso e modello ancora
ready/non busy. Tempi del campione sul computer di prova, non una garanzia per
qualsiasi registrazione. Test voice-flow.cjs passato con AudioWorklet reale e
microfono simulato, inclusi modello occupato, annullamento della preparazione,
errore di inferenza, recupero e risultati tardivi. Microfono fisico non verificato.
Suite nativa: 35 test passati, quattro verifiche reali escluse dal comando
predefinito; la verifica vocale è stata eseguita separatamente con esito positivo.

## Preparazione del modello all'avvio — 17 ottobre 2026

Prima il modello veniva verificato e caricato solo al primo click sul microfono:
durante quella finestra non si distingueva il caricamento dall'occupato o
dall'annullamento. Ora il caricamento parte da solo all'apertura dell'app e il
microfono mostra il proprio stato.

`ModelStatus` espone `loading` e `loaded` oltre a `ready`/`busy`, letti senza
lock e sempre disponibili (`speech.rs:16`, `speech.rs:41`). Un guard RAII
`Loading` copre tutta la finestra lenta — hash SHA-256 dei file e
`CohereModel::load` (oggi `WhisperEngine::load`) — non solo il termine.
`prepare()` esce subito se il modello è già in memoria, senza occupare `busy`
(`speech.rs:141`); `remove()` azzera `loaded` (`speech.rs:114`).
`prepare_speech_model` emette `speech-model-progress` anche al termine
(`lib.rs:82`), così la UI si riallinea a operazione conclusa.

All'avvio `warmSpeechModel()` verifica lo stato e, se il modello è installato ma
non caricato, invoca `prepare_speech_model` senza bloccare la chat
(`ui/voice.js:45`, `ui/voice.js:251`); lo stesso richiamo segue un download
completato (`ui/voice.js:238`). Finché carica, il microfono è disabilitato con un
loader sull'icona e l'etichetta "Preparazione del modello locale…"; un click
anticipato non produce nulla (`ui/voice.js:66`). In Impostazioni → Voce compaiono
tre stati: preparazione, "Installato · caricato in memoria" (`voice.loaded`) e
"Installato · pronto per la dettatura"; download e rimozione restano disabilitati
durante il caricamento (`ui/voice.js:28`). Dettagli visivi in
[[UI desktop - Refactor flat]]; limiti in [[Problemi noti]].

## Skill e cancellazione figli — 18 ottobre 2026

Tool `list_project_skills`/`load_project_skill`, catalogo autenticato
`project_skills` e menu slash nel composer. Solo root già autorizzate e file
SKILL.md nei percorsi standard del progetto; skill e risorse non ampliano
i permessi. Invocazione esplicita `/nome` registrata nella cronologia.

I processi mantengono il loro stato reale finché non terminano; gli snapshot
shell aggiornano anche la cronologia in streaming. Stop del turno cancella
agenti figli e processi della stessa chat, senza toccare altre conversazioni.
Il telefono può interrompere singoli agenti e shell attraverso ID registrati.

## Trascrizione remota e coda interattiva — 18 ottobre 2026

L'heartbeat del dispositivo pubblica anche `speech` con `ready`, `busy` e
`loading`, così il telefono sa se il modello Cohere è installato e libero prima
di registrare. La nuova azione companion `transcribe` legge le parti audio dalla
collezione `requests` tramite `relay_get`, le decodifica da base64 e ricompone il
WAV in memoria; `speech::transcribe_wav` valida il file 16 kHz mono 16-bit, lo
scrive in una cartella temporanea, carica i campioni con `read_wav_samples` e usa
lo stesso `Speech::transcribe` del desktop. Limite remoto 4 MB (due minuti);
l'`account_lock` viene rilasciato prima dell'inferenza. `execute` ora restituisce
un `Value`: il poll scrive `result` nella richiesta insieme a `completed`, e il
telefono legge `result.text`. Il risultato non viene incluso per le azioni che
non lo producono. Aggiunte le dipendenze `base64` e il test che rifiuta audio non
WAV/troppo grande (`cargo check --tests` verde; l'esecuzione della suite in
questo ambiente si ferma sulla DLL ONNX Runtime).

La bolla della coda desktop non ha più i pulsanti inline: mostra **In coda** e un
menu a tre puntini con **Manda subito**, **Modifica** e **Cancella**. Manda subito
usa `steer_chat` se un turno è in corso, altrimenti sposta la bozza in testa e
chiama `flushQueue`. Modifica rimuove la bozza e la riporta nel composer con gli
allegati; l'editor inline e il relativo lock sono stati eliminati. `flushQueue`
riparte dopo completed **e** dopo cancelled/stopped, mentre solo un failure
sconosciuto mette in pausa. Un invio manuale con coda già presente viene accodato
dopo i draft esistenti. `requestChat` non semina più un turno di background con i
messaggi della chat attiva e non sostituisce `state.messages` se la conversazione
non è quella aperta. Il listener `companion-updated` fa ripartire la coda locale
quando un turno avviato da un altro dispositivo termina.

### Preparazione asincrona dell'invio — 12 novembre 2026

`send` inserisce subito il messaggio nella coda della chat e svuota il composer.
`flushQueue` mostra **Preparazione invio…** e concede un frame al rendering prima
di salvare una nuova chat, individuare il gateway e verificare il consenso alle
cartelle. Il lock e per conversazione, non globale: si puo navigare e scrivere
altri messaggi mentre la preparazione attende. Testo, allegati e destinazione
restano quelli dell'invio originale; il modello parte solo dopo i controlli.
Gli errori lasciano il messaggio visibile e mettono la coda in pausa, ritentabile.
Le nuove chat provvisorie sopravvivono a salvataggi/refresh precedenti; i
salvataggi metadata sono serializzati con uno snapshot delle modifiche.
`background-chats.cjs` e `history-save.cjs` coprono attese sospese, opportunita
di paint prima del salvataggio, navigazione, FIFO, creazioni parallele e riprova.

La correzione e inclusa nella build Windows 0.1.6 installata localmente il
12 novembre 2026, senza incremento di versione o pubblicazione di una release.
Eseguibile installato confrontato con la build e app riaperta; ricevuta e hash
in [[Build e distribuzione]]. Le regressioni browser usano servizi nativi
simulati: non e stato inviato un messaggio di prova al provider dalla Prod.

### Cronologia riusata all'invio — 12 novembre 2026

Il blocco segnalato dopo la 0.1.6 non dipendeva dai controlli asincroni ma dal
rendering: ogni `renderMessages` svuotava `#messages` e ricostruiva tutta la
cronologia due volte per invio, prima del fumetto in preparazione e prima della
chiamata `chat`. In `chat-scroll.js`, `afterRender` ripristinava anche ogni
dettaglio chiuso alternando letture e scritture di `scrollTop`: un layout forzato
per riga di attività. Con 60 turni da 20 attività il fumetto appariva dopo circa
1,5 s; con 120 turni dopo circa 5,4 s.

Ora snapshot e ripristino riguardano solo `.turn-history[open]` e
`.turn-step[open]`, perché quelli chiusi ricalcolano lo scroll al `toggle`.
`renderMessages` riusa il nodo di ogni messaggio invariato tramite una copia
strutturale che condivide le stringhe: copre cloni, risultati nativi e feedback
modificato sul posto. La chiave include anche indice, ultima risposta e retry; i
pulsanti dipendenti da `busy` si aggiornano senza ricostruire. Bozze, coda,
guida pendente e stream restano nodi nuovi e vengono riconciliati con
`reconcileChildren`. Con lo stesso benchmark simulato il fumetto appare in circa
55 ms con 60 turni e circa 98 ms con 120 turni. `background-chats.cjs` verifica
che inviare non ricrei i nodi della cronologia. Poiché i nodi restano, stato del
pulsante di copia e di lettura vocale, focus e menu aperti non vengono più
azzerati dai ridisegni. Provato dall'utente con un invio reale sulla Prod
installata: esito positivo. Installazione locale e hash in
[[Build e distribuzione]].

### Rail di navigazione delle chat lunghe — 13 novembre 2026

Richiesta: nelle chat lunghe, al posto dell'indicatore di scorrimento verticale, un
widget fisso di navigazione (come quello dell'app Copilot) con una card che compare
scorrendo o passando il mouse, con effetto «genie». Correzione dell'utente: il
widget deve stare al centro dello schermo sull'asse verticale (in orizzontale la
posizione era giusta). Il «puntino viola chiaro in basso a destra» era il thumb
nativo di `#messages` (4 px) della build precedente: ora è trasparente finché la
rail è attiva.

**Layout** (`chat-rail.js`, `chat-rail.css`). `<nav id="chat-rail">` è fratello di
`#messages`, non figlio, perché `reconcileChildren` rimuove i nodi estranei. Un
tick per ogni messaggio utente non accodato; se sono troppi ogni tick raggruppa un
intervallo (`room = max(60, min(h−96, 0,72·h))`, `step = clamp(floor(room/n), 6,
12)`, `size = ceil(n / max(2, floor(room/step)))`). La rail è nascosta con meno di due
messaggi o se il contenuto eccede l'area di non più di 8 px: chat brevi e a scambio
singolo mantengono la scrollbar nativa. Orizzontale: bordo destro dell'area
messaggi, dove stava il thumb (a sinistra del dock attività quando è aperto), con
`--rail-inset` = 6 px di respiro dal bordo (4 px sotto 850 px; prima erano ~4 px
tra i tick e la card delle modifiche, nel riferimento ~9). Traccia e card si
spostano insieme, così la distanza tick→card e `--pull` (origine del genie)
restano invariati. Verticale: centro della finestra (`innerHeight/2`), limitato a
stare ad almeno `min(24, (h−lunghezza)/2)` da intestazione e composer.

**Interazione.** Mouse sui tick: card del tick sotto il puntatore e magnificazione
alla Dock (`m = (1+cos(πd/60))/2` entro 60 px). Rotella o tastiera che scorrono la
chat aprono per 900 ms la card del messaggio corrente, ma solo se lo scroll segue un
input dell'utente entro 400 ms: follow, ripristino e salti restano silenziosi
(`lastInput` parte da `-Infinity`, altrimenti uno scroll nei primi 400 ms di vita
della pagina apriva la card). Clic e trascinamento portano al messaggio; frecce,
Home, End, Invio ed Esc con un solo tab stop rotante. La card si apre con un genie
(clip-path e scala dal tick, poi testo in dissolvenza) solo con
`prefers-reduced-motion: no-preference`; altrimenti solo dissolvenze. Titolo =
testo del messaggio; riga meta su un'unica linea di base (flex, `align-items:
baseline`): data e ora a sinistra («Oggi, 10:35», «Ieri, 17:53»), posizione
contratta all'estrema destra («23/40», «23–26/40» se il tick raggruppa più
messaggi; `font-variant-numeric: tabular-nums`). Il testo per gli screen reader
(`aria-label` del tick) resta la forma estesa «Messaggio 23 di 40» /
«Messaggi 23–26 di 40», quindi `chat.rail_position` e `chat.rail_range` restano le
sole chiavi di posizione. Fino a tre miniature con «+N».

**Date dei messaggi.** `ChatMessage.created_at: Option<u64>` (`llm.rs`, millisecondi
Unix, `serde(default, skip_serializing_if)`) è additivo: `prepare_turn` lo imposta
sul nuovo messaggio utente (un retry conserva l'originale); riepilogo ask_user,
segmenti dell'assistente, risposta finale e guida di `steer_chat` usano
`data::now_millis()`. Le versioni precedenti lo ignorano (solo `mcp.rs` ha
`deny_unknown_fields`) e `message_value()` di `firestore.rs` lo sincronizza senza
modifiche. I messaggi già salvati non hanno una data esatta e non se ne inventa una:
`sentAt()` in `chat-rail.js` usa `created_at` se presente; altrimenti l'istante più
antico fra gli eventi di `activity` delle risposte che seguono (`at`, `started_at`
o `created_at`, millisecondi Unix da `data::now_millis()`), fino al messaggio
utente successivo. È un'approssimazione (di norma pochi secondi dopo l'invio);
senza eventi la card mostra solo la posizione. `sameMessage`
ignora `created_at` di primo livello, così il fumetto ottimistico
(`created_at: Date.now()`) viene riusato dal salvataggio.

**Trappole.** `#messages` è centrato con padding (contenuto limitato a 752 px): il
`ResizeObserver` di `chat-scroll.js` sul content box non scatta quando dock o
sidebar cambiano solo il border box, quindi la rail ne osserva uno proprio. Il thumb
si nasconde con `::-webkit-scrollbar-thumb` trasparente, mai con `scrollbar-width` o
`scrollbar-color`, che disattivano gli stili WebKit. Dopo un clic il focus passa a
`#messages`: `focusout` richiama `schedule` perché il tab stop segua il tick
corrente.

Verifiche: `desktop/tests/chat-rail.cjs` (Edge reale, servizi nativi simulati)
copre posizione e respiro dal bordo, centratura con finestra, dock e composer, card
(data a sinistra e posizione contratta a destra sulla stessa linea di base, data
propria o derivata dagli eventi della risposta), anteprime, raggruppamento,
tastiera, scrub e chat brevi; i test Rust su `created_at` sono nei
130 test della libreria (9 ignorati già prima). Più le suite di regressione UI.

## Finestra, MCP e strumenti di progetto — 22 ottobre 2026

**Controlli finestra e Git annidato** (`d440cf0`). Su Windows i pulsanti
riduci/ingrandisci/chiudi tornano nativi (prima erano custom e mancava
ingrandisci). Se la cartella aperta non è un repository, `git.rs` cerca i
repository nelle sottocartelle invece di mostrare l'errore "not a git repository".

**MCP generali** (`d440cf0`, `1a8907c`, `6e66ffe`). Il modello può usare gli
strumenti di qualsiasi server MCP configurato (`mcp.rs`), non solo quelli
predefiniti. Prima di dire che manca uno strumento cerca i server già configurati
negli altri client (configurazioni globali, con i segreti oscurati) e può
importarne uno alla volta con approvazione (`import_mcp_server`, `mcp.rs:103`).
Il prompt distingue le API MCP di un servizio (es. Crashlytics) dall'accesso alla
console via browser e dai comandi CLI non aggiornati. Letture web e chiamate MCP
seguono la modalità permessi della chat (Completo/Auto/Chiedi); solo la scrittura
della configurazione MCP globale chiede sempre conferma. Gli stessi strumenti
valgono per le chat avviate dal telefono.

**Pannello attività** (`6e66ffe`). Le fonti web hanno l'icona globo e si aprono
con un clic; Shell elenca solo processi attivi o in background.

**Notifiche** (`3a76e4f`). Il clic su una notifica desktop porta l'app in primo
piano e apre la chat corrispondente.

**Strumenti file e skill** (`97ed72c`, `f2b0264`). `edit_project_file`
(`project_files.rs:301`) accetta `old_text` con LF anche su file CRLF e conserva
il fine riga del file: prima il modello ripiegava su script PowerShell lunghi e
costosi per modifiche di due righe. Aggiunti `search_project_files` e la lettura
dei file grandi per intervalli di righe; dalle modifiche vengono tolti i prefissi
di numero riga copiati dalla lettura. Le skill sono accettate fino a 128 KiB e
quelle installate in più cartelle agente compaiono una volta sola.

**Progetti multi-repo** (`758932a`). Riepilogo, sidebar e pannello cambiamenti
selezionano il repository con più modifiche, a meno che l'utente ne abbia scelto
uno a mano (`manualRoot`, `ui/git.js:2`).

**Icone per piattaforma** (`43632d8`). Windows usa il logo lavanda trasparente;
macOS usa la versione con sfondo scuro come l'app mobile.

## Dettatura, coda e sidebar — 22 ottobre 2026

La colonna desktop **Progetti e Recenti** ha un separatore sul bordo destro:
248 px di base, fino a 480 px secondo lo spazio rimasto alla chat e al pannello
laterale. La larghezza scelta viene salvata in `localStorage` sul dispositivo,
non nel progetto o nella conversazione. Il cassetto compatto resta indipendente.

**Dettatura** (`8b21617`). Dopo l'invio dell'audio `voice.status`
(`ui/voice.js:83`) resta visibile finché la trascrizione è in corso, con tre
puntini animati e testo shimmer; con riduzione movimento l'animazione è
disattivata. Test in `tests/voice-flow.cjs`.

**Domande interattive** (`d179cad`). `Question::normalize` sostituisce trattini
lunghi con `-` in domande e opzioni (`plain_dashes`, `questions.rs:26`).

**Coda: Manda subito** (`d179cad`). Con un turno in corso il messaggio inviato
tramite `steer_chat` compare come normale messaggio utente
(`chat-progress.js:218`) invece di sparire; "Messaggio in coda" si azzera quando
la coda è vuota (`clearQueuedStatus`, `queue.js:17`).

**Sidebar** (`77c9511`). Una chat in attesa di risposta dell'utente mostra un
pallino giallo da 8 px (`styles.css:554`, `app.js:519`) al posto dell'icona che
veniva tagliata; il pallino viola resta per i messaggi non letti.

Script di build e installazione: [[Build e distribuzione]].

## Progetti e chat tra desktop — 26 ottobre 2026

Le cartelle del progetto non sono piu un unico elenco valido per tutti i
computer: `Project::bind_device_folders` in `desktop/src-tauri/src/data.rs`
salva `source_folders_by_device` usando l'identita del companion. Nome e chat
restano condivisi; i consensi restano nel file locale `folder-permissions.json`.
La scelta di una cartella sul Mac non cambia il collegamento Windows, neppure
fra due computer dello stesso sistema operativo. I collegamenti legacy sono
conservati per la migrazione, ma proposti soltanto sulla piattaforma compatibile.
Se manca una cartella locale, l'invio chiede di sceglierla su quel computer,
senza chiedere di autorizzare il percorso dell'altro sistema.

Il desktop pubblicava gia `live_turns` per il telefono, ma non leggeva quelli
degli altri desktop: per questo una chat in esecuzione sul Mac non mostrava
l'avanzamento su Windows. `remote_chat_snapshot` in
`desktop/src-tauri/src/companion.rs` legge il relay dello stesso account,
esclude il dispositivo locale e quelli senza heartbeat da oltre 60 secondi.
`refreshRemoteTurn` in `desktop/ui/chat-progress.js` segue la chat aperta.
La prima implementazione era in sola lettura; il controllo remoto descritto
sotto sostituisce questo limite. Poll ogni 3 secondi durante il turno, 15 quando
inattivo; con pagina nascosta si seguono soltanto i turni remoti gia attivi.
La lista dispositivi legge i metadati essenziali, non i cataloghi delle skill.
A fine turno viene riletta la cronologia
persistita; in caso di computer offline resta l'ultimo avanzamento ricevuto.
Il relay conserva i limiti di dimensione gia usati dal telefono. Nuovi campi
`keep_count` e `user_message` ricostruiscono anche modifica e rigenerazione.

Entrambe le installazioni vanno aggiornate per usare i collegamenti separati.
Anche posizione, dimensioni e stato massimizzato della finestra sono separati
per computer: `FirestoreClient::load_window` e `save_window` usano
`users/{uid}/devices/{device}/preferences/window`. Il documento e distinto
dall'heartbeat, che non puo sovrascriverlo. Il vecchio campo condiviso
`users/{uid}.window` resta intatto ma non viene importato: al primo avvio della
nuova versione si usa la geometria predefinita del monitor locale, poi ogni
computer conserva la propria disposizione.
Su richiesta non sono stati eseguiti test, build o installazioni; nessuna
modifica all'app di produzione in esecuzione.

## Controllo remoto da desktop — 26 ottobre 2026

Il desktop non e piu soltanto un osservatore: `conversationCommand` e
`requestRemoteChat` in `desktop/ui/chat-progress.js` inoltrano messaggi, guida
**Invia subito**, Stop, risposte alle domande e approvazioni allo stesso relay
usato dal mobile. La coda FIFO prosegue sul computer remoto anche se si cambia
chat; la destinazione resta associata alla conversazione per la sessione.
Il riconoscimento del computer remoto avviene prima di richiedere cartelle locali
o inviare il messaggio, evitando esecuzioni accidentali su Windows.

`remote_chat_request`, `remote_chat_receipt` e `remote_chat_inbox` in
`desktop/src-tauri/src/companion.rs` controllano account, identificativi, presenza
e abilitazione remota. Le richieste hanno ID univoci e vengono create una volta
sola, senza retry automatico in caso di esito ambiguo. Le letture delle ricevute
escludono contenuto e allegati; quelle dei dispositivi escludono i cataloghi skill.
Permessi ed esecuzione degli strumenti restano sul computer di destinazione.
Il protocollo 6 aggiunge allegati testuali, modifica e rigenerazione al relay chat,
il protocollo 8 le immagini, il protocollo 9 i commenti sulle immagini, il 10
gli allegati del telefono in documenti separati;
se il gateway e precedente viene richiesto l'aggiornamento invece di perdere
silenziosamente i campi. Il companion mobile resta compatibile.

`remoteComputerIcon` aggiunge il glifo Lucide Monitor a sinistra del titolo della
chat nella sidebar e nell'intestazione, con tooltip e nome accessibile del
computer. L'indicatore di stato precede il titolo. Errori e offline sono espliciti: mai ripiego
sull'esecuzione locale.

## Titoli sintetici delle chat — 26 ottobre 2026

Il testo troncato del primo messaggio resta soltanto un titolo provvisorio.
Dal fix dell'11 novembre 2026, `chat_inner` inizializza e salva titolo, stato e
modello sotto `history_save_lock`, senza salvare il turno incompleto.
Avvia poi `generate_chat_title` in `desktop/src-tauri/src/lib.rs` come task
asincrono separato, prima di attendere la risposta principale, tramite
`llm::conversation_title` (`desktop/src-tauri/src/llm.rs`). Usa il modello della
chat, nessuno strumento, massimo 2.000 caratteri del primo messaggio (nomi dei
file se il testo e vuoto) e timeout 25 secondi. Non richiede la prima risposta
e non aspetta ragionamento o strumenti. Il prompt chiede 3-6
parole nella lingua dell'utente. Sul dominio ufficiale DeepSeek viene anche
disabilitato il thinking; sugli endpoint custom non vengono imposti parametri
reasoning proprietari. E una chiamata AI aggiuntiva, non un servizio gratuito.

`Conversation::title_state` distingue pending/generating/generated/manual/failed.
`FirestoreClient::update_auto_title` aggiorna il riepilogo condiviso con confronto
del titolo e dello stato attesi e precondizione sulla revisione Firestore. Solo
chi prenota pending -> generating chiama il modello; nessun altro desktop o
telefono deve farlo. Una rinomina manuale annulla l'applicazione del risultato.
Errori o output non valido mantengono il titolo provvisorio, registrano l'errore
e mostrano un avviso sulla chat aperta, senza retry AI automatici.
Un errore o Stop del turno non annulla il titolo gia avviato; riprovare una chat
ancora senza messaggi salvati non resetta gli stati generating/generated/failed/manual.
La UI conserva lo stato piu avanzato quando il risultato del turno o un
salvataggio della sidebar arriva dopo `conversation-title-updated`.

Il desktop riceve `conversation-title-updated`; il relay live e il tree del
companion propagano il titolo a desktop remoto e mobile. La generazione e sempre
sul gateway che esegue il turno. Le vecchie chat non vengono rinominate in massa.

Le notifiche di completamento usano i primi 200 caratteri della risposta
conclusiva del modello, separata dal testo accumulato prima delle chiamate agli
strumenti tramite il callback interno `__final_response`. Non cambiano il testo
della chat. La notifica usa il titolo disponibile al completamento, senza
attendere il task del titolo. Se ancora in corso o fallito, rimane il
provvisorio; Stop ed errori notificano lo stato
esplicitamente, senza riciclare testo di ragionamento o lavoro ancora parziale.

## Notifiche opt-in e relay economico — 30 ottobre 2026

Le push al telefono non arrivano più per ogni fine turno. `PushWatches`
(`companion.rs:87`) tiene in memoria le chat seguite dal telefono per 30 minuti
(`PUSH_WATCH_MS`, `companion.rs:68`). Una chat è seguita quando il telefono la
apre (`watch`) o vi invia una richiesta. La push è consentita anche alla fine di
un turno se il telefono l'ha seguita in qualsiasi momento dall'inizio del turno.
`notify` mantiene sempre il toast locale ma salta outbox ed evento Firestore
quando `phone_push_allowed` lo nega (`companion.rs:112`, `companion.rs:337`).
Le notifiche senza chat (download voce) non vanno al telefono.

Scrivere dal PC smette di seguire la chat. Lo fanno il comando `chat` locale
(`lib.rs:510`) e le richieste `chat`/`steer` di origine desktop arrivate dal
controllo remoto. Il riavvio del PC azzera lo stato.

Il poll (`companion.rs:748`) gestisce `watch` senza claim e la elimina; in caso
di errore la chiude come `completed` (`companion.rs:769`). Il poll resta a 2 s
per 10 minuti (`HOT_MS`, `companion.rs:70`) dopo una richiesta o un `watch`
recente, poi passa a 8 s. Il recupero delle richieste `running` interrotte
avviene una volta per account. Il probe di isolamento resta in cache 10 minuti
(`firestore.rs:74`), con cache azzerata al logout.

Bug corretto in `publish_live` (`companion.rs:646`): l'heartbeat non aggiornava
`updated_at`. Durante pause superiori a 5 s riscriveva lo stesso documento ogni
secondo, e il telefono lo considerava comunque scaduto dopo 20 s. Ora
`live_due` (`companion.rs:127`) decide la cadenza: inizio e fine del turno sono
immediati; con relay attivo 1 s e heartbeat 5 s, altrimenti una scrittura ogni
10 s. `companion/state` viene riscritto solo quando cambia il digest dell'albero
o dopo 10 minuti (`companion.rs:724`).

Un computer che guarda una chat remota in esecuzione invia ogni 4 minuti un
`watch` con `notify:false` (`companion.rs:559`, `companion.rs:576`): il PC remoto
torna reattivo senza abilitare push. Stima: per desktop acceso ~10k letture e
6–8k scritture al giorno. Verifiche: 95 test Rust della lib (inclusi i nuovi
test su watch, throttling e origine richieste), `flutter analyze` e 53 test
mobile. Nessuna reinstallazione, deploy o nuova versione.

## Errore `use_save_conversation` intermittente — 2 novembre 2026

Sintomo: ogni tanto «Errore: use_save_conversation» creando, rinominando o
eliminando una chat, anche appena creata. Non era stato risolto prima: serviva
una sequenza precisa, quindi non si riproduceva a ogni avvio.

Causa: dopo un turno completato nella chat aperta, `state.messages` e la
cronologia in `state.data` erano lo stesso array. Il messaggio del turno
successivo (`dispatchMessage`) finiva così anche nei dati da salvare. Un
`persist()` durante quel turno inviava N+1 messaggi contro gli N in cache, e
`save_tree` lo rifiutava (`firestore.rs:315`); con revisione cambiata l'errore
era `conversation_conflict`. Stesso effetto dopo un turno arrivato dal telefono
(`companion-updated`, `refreshRemoteTurn`).

Correzione solo UI: copie separate in `app.js:191`, `app.js:1067`,
`app.js:1614-1615` e `chat-progress.js:341`. La cronologia salvata non era a
rischio, perché Rust rifiutava la scrittura. La traduzione
`errors.use_save_conversation` (it/en) sostituisce il codice grezzo. Un invio
fallito in background resta recuperabile con Riprova (`failedSend`).

Scheda d'errore (26 novembre 2026): `chatError` classifica rete, chiave rifiutata,
limite di richieste e provider in errore in un titolo con suggerimento
(`chat.error_*` it/en); il testo grezzo resta in «Dettagli tecnici». Riprova
(`canRetryError`, `retryFailedTurn`) compare solo sull'ultimo errore: rimanda il
messaggio fallito o rigenera la risposta. `llm.rs` ritenta due volte (0,8 e
1,6 s) un `send()` caduto prima della risposta. Le bubble utente appena inviate
entrano con `msg--arriving` (260 ms, niente con movimento ridotto).

Verifica: `desktop/tests/history-save.cjs`, con mock fedele a `rebase`
(`data.rs:119`) e `save_tree`, fallisce sul codice precedente e passa ora. Gli
altri test UI danno esiti identici prima e dopo la correzione. Nessuna modifica
Rust né nuova versione.

## Chat creata dal telefono non eliminabile — 27 novembre 2026

Sintomo: la chat «Spegni il computer» (progetto Auralisys) tornava nella sidebar
dopo «Elimina». Il clic non dava errori visibili.

Causa: il telefono crea la chat senza `model`. Il primo turno lo salva solo nel
tree (`prepare_title_job` → `save_tree`); lo spegnimento ha impedito il
`save_conversation` finale, quindi il documento è rimasto senza modello.
All'apertura `load_conversation` sostituiva il riepilogo in cache con i metadati
del documento: baseline `model: None`, remoto `model: X`. Ogni eliminazione
finiva in `conversation_conflict` e `saveChatData` ripristinava la chat.

Correzione: `adopt_loaded` (`firestore.rs`) tiene dal tree anche `model`, oltre
a titolo, stato titolo e collegamento. Test di regressione
`opened_chat_with_interrupted_first_turn_can_still_be_deleted`; test Firestore
verdi. PROD 0.1.6 reinstallata su questo PC con la correzione.

## Guida modificabile finché non viene letta — 2 novembre 2026

Problema: dopo **Invia subito** durante un turno la guida spariva finché il
modello non la leggeva, quindi non si poteva correggere né ritirare.

Gateway: `Guidance` (`chat_runs.rs`) assegna a ogni guida un id
`guide-{ms}-{seq}` (`PendingGuidance`). `steer_chat` restituisce `{id}` ed emette
`__guidance_queued` sotto il lock della casella, quindi sempre prima del
`__steering` di lettura, che porta `guidance_id`. Nuovo comando
`withdraw_guidance`: toglie la guida in modo atomico rispetto a `take()` e la
restituisce, oppure fallisce con `guidance_consumed` se è già stata letta o il
turno è finito; emette `__guidance_withdrawn`. È anche un'azione remota.
Il documento `live_turns` aggiunge `guidance` (`[{id, content}]`, guide non
ancora lette) e `guidance_id` sui segmenti utente letti. Nessun cambio di
protocollo: i client usano queste funzioni solo se l'id è presente.

Desktop: la guida resta sopra il compositore come **Guida · in attesa**
(`pendingGuidanceEl`, `queue.js`) con menu **Modifica** e **Annulla invio**.
Modifica ritira e riporta il testo nel compositore; il nuovo invio, se il turno
è ancora attivo, riparte come guida (`state.guidanceDraft`). Letta, passa nella
cronologia senza modifica come prima. Funziona anche sulle chat di un altro
computer (`syncRemoteGuidance`).

Mobile: `PendingGuides` (`message_queue.dart`) unisce la ricevuta di `steer`
alla lista live, con le stesse azioni; il bubble nasconde Invia subito.
Gli ID letti nei segmenti live restano memorizzati per tutto il turno e sono
esclusi sia dalla lista in attesa sia dalle ricevute locali. Se la conferma di
lettura precede la ricevuta di invio, la guida non ricompare come modificabile;
lo stesso vale per un aggiornamento live arretrato.

Verifica: test Rust su id/ritiro e documento live, `tests/pending-guidance.cjs`
e test Flutter in `queued_bubble_test.dart`.

## Contesto oltre il limite del modello — 3 novembre 2026

Problema: dopo conversazioni lunghe il provider rispondeva `API 400 … maximum
context length is 1048576 tokens. However, you requested 1050906 tokens`. Il
gateway inviava l'intera cronologia salvata più tutti i risultati degli
strumenti del turno, senza alcun taglio.

Gateway (`llm.rs`): `context_overflow` riconosce l'errore di contesto di OpenAI,
Gemini, Anthropic, xAI, Mistral, llama.cpp e simili (anche come evento di
stream) ed estrae, se presenti, limite e token richiesti. In `Completion::run`
l'errore non viene mostrato: la cronologia **inviata** viene compattata e la
richiesta riparte (al massimo 4 tentativi). Con limite e richiesta noti si
impara il rapporto byte/token per `url + modello` (in memoria) e dalle richieste
successive la cronologia viene adattata prima dell'invio, con un margine per la
risposta. `fit_history` procede per gradi: nota di sistema che segnala il
taglio, accorcia gli output degli strumenti vecchi (16k, poi 2k, poi 1k
caratteri, tenendo inizio e fine), elimina i turni più vecchi, poi i giri di
strumenti del turno corrente tranne l'ultimo, infine accorcia i contenuti più
lunghi. Le coppie `tool_calls`/risultati restano sempre valide; il messaggio di
sistema e l'ultima richiesta dell'utente restano.

La conversazione salvata non cambia: si riduce solo ciò che arriva al modello.
Vale anche per sub-agenti e richieste dal telefono (stesso percorso). Dopo un
riavvio il primo invio di una chat lunga viene rifiutato una volta e ripetuto
compattato. Se non si riesce a rientrare: `context_too_large` (it/en sul
desktop, italiano sul mobile).

Verifica: test Rust su riconoscimento degli errori dei vari provider, taglio
della cronologia e ripetizione con server locale (400, poi richiesta compattata,
poi richiesta successiva già adattata). Suite nativa: 101 superati.

## Immagini in input e output — 3 novembre 2026

Richiesta: implementare input e output di immagini secondo la guida vision di
DeepSeek (https://api-docs.deepseek.com/guides/vision/), sia con il pulsante
allegati sia con Ctrl+V, con anteprima nel riquadro di scrittura come in
ChatGPT. "Output" è stato interpretato come visualizzazione delle immagini nei
messaggi e di quelle restituite dagli strumenti MCP: nessuna generazione.

Desktop (`desktop/ui/images.js`, `app.js`): + (`choose_chat_files`, filtri
testo/immagini, massimo 20 MiB per file) e Ctrl+V (se negli appunti c'è anche
testo vince il testo). Formato riconosciuto dai byte, lato massimo 2048 px e
1,7 MP; JPEG, file oltre 512 KiB e immagini fuori limite vengono ricodificati.
Fino a 8 immagini e 6 MiB per messaggio, oltre a 4 file di testo. Le miniature
del riquadro sono quadrati da 120 px (96 sotto i 600 px) con X sull'angolo e
uno scheletro durante la preparazione, che avviene in coda una alla volta e
torna sempre nella bozza della chat d'origine; Invia resta disabilitato finché
la preparazione non termina. Nei messaggi le miniature stanno sopra il fumetto;
il visualizzatore (`<dialog>`) ha frecce, ←/→, Esc, didascalia e restituisce il
focus. I messaggi di sola immagine non mostrano un fumetto vuoto né "Copia".

Gateway (`llm.rs`): `Attachment` ha `mime_type` e `data` (base64).
`validate_attachments` controlla tipo reale, lato massimo 4096 px, 3 MiB per
immagine e 6 MiB per messaggio; `chat_runs.rs` applica lo stesso totale al turno,
guida inclusa. `api_messages` produce parti `image_url` con data URL nei soli
messaggi utente, precedute da `[Attached image: nome]`. `cap_images` limita ogni
richiesta a 20 immagini e 12 MiB (prima il messaggio corrente, poi le più
recenti); nel contesto ogni immagine vale 6000 byte. Se il provider risponde che
il modello non legge immagini (`images_unsupported`), l'endpoint/modello viene
ricordato: con immagini nel messaggio corrente l'errore arriva all'utente,
altrimenti le immagini della cronologia diventano note e la richiesta riparte.

Modelli DeepSeek senza visione (`vision_bridge`): DeepSeek legge le immagini solo
con `deepseek-flash`; gli altri modelli, come `deepseek-v4-pro`, rispondono 200
ma vedono `[Unsupported Image]`, quindi l'errore sopra non scatta mai. Per loro
`read_images` chiede a `deepseek-flash`, sullo stesso endpoint e con la stessa
chiave, una descrizione con il testo trascritto alla lettera (non in streaming,
ragionamento disattivato, immagini in parallelo) e la mette al posto
dell'immagine. Il turno mostra lo step `read_image` («Lettura immagine») con la
descrizione. Cache in memoria per hash del contenuto, massimo 256 voci, persa al
riavvio. Se fallisce un'immagine del messaggio corrente l'errore è
`image_description_failed`; per le altre resta una nota. Con altri provider un
modello che ignora le immagini senza errore resta non riconoscibile.

Strumenti (`mcp.rs`): le parti `image` dei risultati MCP escono dal testo; oltre
3 MB o 4096 px diventano una nota che chiede uno screenshot più piccolo. Il
modello le riceve in un messaggio utente successivo marcato come output non
attendibile; la UI riceve `__tool_images` e le mostra nello step espanso,
in una cache LRU da 64 MiB solo in memoria (si perdono al riavvio).

Persistenza e remoto: le immagini dei messaggi sono salvate nella cronologia
Firestore, divisa in parti da ~700 KB, con il relativo costo di spazio e
traffico. `RELAY_PROTOCOL` sale a 8: il controllo remoto da desktop invia
immagini solo a gateway aggiornati (`remote_update_required` altrimenti). I
messaggi del turno live verso il telefono non includono le immagini, che
arrivano con la cronologia. Il telefono le visualizza ma non può allegarle.

Verifica: `desktop/tests/image-attachments.cjs` e test Rust su tipi, limiti,
conversione delle richieste, immagini degli strumenti, modelli senza visione e
lettura tramite `deepseek-flash`.

## Streaming e lettura ispirati a DeepSeek Harness

Il gateway conserva Chat Completions OpenAI-compatible, non adotta la Messages
API del riferimento. `StreamResponse` mantiene `finish_reason` anche nello SSE
e notifica il reasoning prima del testo quando entrambi arrivano nello stesso
delta. Il reasoning del turno continua a essere reinviato nei round degli
strumenti; le attivita storiche non diventano messaggi reasoning di nuovi turni.

`length` e `content_filter`, sia JSON sia SSE, interrompono il turno con
`response_truncated` o `response_filtered` prima di eseguire eventuali tool.
Il testo parziale viene conservato, non trasformato in una risposta riuscita.
Desktop IT/EN e companion localizzano entrambi gli errori.

La UI raggruppa gli aggiornamenti per frame e conserva i blocchi DOM Markdown
invariati; Marked continua a fare parsing completo del segmento e DOMPurify
resta il confine di sanitizzazione. Il Markdown del thinking chiuso e differito.
`chat-scroll.js` gestisce follow, anchor di lettura, dettagli annidati e memoria
limitata a 40 chat nella sessione. Nessuna nuova persistenza o migrazione,
nessuna modifica al protocollo relay o al bridge immagini.

Copertura mirata: `desktop/tests/chat-reading.cjs` e test Rust LLM con provider
HTTP simulato per ordine SSE, replay reasoning e risposte incomplete senza
esecuzione degli strumenti.

`restoreConversationHistory` mantiene errori e testo parziale dei turni falliti
nello stato locale anche dopo navigazione, refresh e aggiornamenti companion
di altre chat. La revisione iniziale e il contenuto del tentativo distinguono
un vecchio snapshot da una nuova cronologia remota: quest'ultima resta
autorevole e rimuove il vecchio Riprova. Nessun errore viene scritto nel tree
Firestore dai salvataggi della sidebar. I turni accodati in background includono
la domanda nello stato ottimistico; il rendering animato si arresta non appena
la conversazione non e piu attiva. Regressioni in `background-chats.cjs`,
`history-save.cjs` e `chat-reading.cjs`.
## Commenti sulle immagini e browser interno

Richiesta: poter indicare al modello punti precisi di un'immagine e di una pagina
web, con un browser accanto alla chat, senza perdere le funzioni esistenti.

Contratto (`llm.rs`): l'allegato immagine accetta `id` (`img-` + 12 esadecimali) e
`annotation` versione 1 con `source` `image` o `browser`, dimensioni uguali a
quelle dell'immagine, 1–20 commenti (`id`, `x`/`y` normalizzati 0–1, testo fino a
1000 caratteri) e, solo per le catture, `url` http(s) senza credenziali, query e
frammento, `title` e `captured_at`. Un contratto non valido produce
`invalid_annotation`. I marker non sono disegnati sui pixel: `api_messages`
aggiunge dopo l'immagine un testo `[Annotations on image nome]` con le posizioni
in percentuale; il bridge `deepseek-flash` lo usa per orientare la descrizione e lo
lascia dopo di essa. Le annotazioni vengono salvate nella cronologia con
l'immagine. `RELAY_PROTOCOL` sale a 9 e il controllo remoto le invia solo a gateway
aggiornati (`remote_update_required`); il companion le mostra in sola lettura.

UI: `image-annotations.js` è l'editor (dialog modale, clic o Invio per aggiungere,
trascinamento e frecce per spostare, Canc per rimuovere, Ctrl+Invio per salvare);
`images.js` aggiunge pulsante, badge e marker nel visualizzatore.

Browser (`browser.rs`, `browser.js`): una webview figlia per scheda della finestra `main`
(feature Tauri `unstable`; per questo le API usano `Window`/`get_window` invece di
`get_webview_window`). I comandi `browser_open/bounds/action/close/capture`
rifiutano chiamanti diversi da `main` e ricevono `tab_id` in snake_case, validato
per evitare collisioni con altre webview. Una mappa conserva lo stato di ogni
scheda; la pagina remota non riceve IPC perché la
capability è limitata alla webview locale. Solo http/https, mai `*.localhost`
(protocolli dell'app), testo libero come ricerca DuckDuckGo, pop-up della scheda
attiva trasformati in nuove schede dalla UI tramite `browser-new-tab`.
Lo stato arriva con `browser-state`/`browser-blocked`, identificato da `tab_id`. La webview nativa
copre il DOM, quindi la UI la nasconde sotto dialog, menu e overlay e la
riposiziona a ogni cambio di layout; solo la pagina attiva può essere visibile.
La coda JS serializza apertura, limiti, azioni, cattura e chiusura. Nascondere
conserva le pagine; chiudere aspetta il backend e mantiene la scheda in caso di
errore. Logout/cambio account chiude le schede; non si ripristinano al riavvio.
Il riepilogo è indipendente dal pannello multi-tab e riserva una colonna da
295 px nella griglia della chat, ridimensionando messaggi e composer. Si apre
al cambio conversazione; la chiusura manuale non viene annullata dai refresh.
Sotto 700 px disponibili si dispone sopra i messaggi con altezza limitata e
scroll proprio, senza sovrapporsi alla chat.
Git e dettagli attività riusano i renderer esistenti e seguono la chat/progetto
corrente; filtri, indirizzi in bozza e messaggio Git si conservano al cambio scheda.
La cattura usa WebView2 `CapturePreview` (PNG della parte visibile) e passa
dall'editor prima di diventare allegato; su macOS non è disponibile. Una
navigazione durante la cattura, o un cambio chat/progetto/account prima di
allegarla, viene rifiutato.

Verifica: `desktop/tests/image-annotations.cjs`, `desktop/tests/panel-tabs.cjs`,
`browser::tests` e test LLM su
validazione, testo per il modello e bridge.

### Mobbin MCP e profili browser

`mcp_oauth.rs` usa l'OAuth di `rmcp` (discovery, DCR, PKCE S256, refresh) per i
server HTTP con `oauth: true`. Mobbin è predisposto in **Impostazioni > MCP e
browser** (`mcp.js`), endpoint `https://api.mobbin.com/mcp`. Il collegamento
verifica `tools/list` prima di abilitare una nuova integrazione. Il callback è
loopback su porta casuale; state, Host e percorso sono verificati. La scheda
OAuth riusa il pannello esistente, è temporanea, senza cronologia AuraChat o
catture. ↗ riapre l'URL di autorizzazione iniziale nel browser di sistema (account
Chrome); il loopback completa da lì e il nativo riporta AuraChat in primo piano.
Fine login, annullamento, Stop e logout chiudono la scheda.

Lo store è locale per account/configurazione/server: DPAPI utente su Windows,
Keychain su macOS, senza fallback in chiaro. Il lock condiviso serializza login
e refresh dei token rotanti; una generazione invalida i client disconnessi.
`invalid_grant` elimina i token ma non gli errori transitori. Disconnessione
locale e revoca del consenso remoto sono distinte; cookie e password rimangono.

Le webview usano un profilo dati persistente per UID, separato dal browser di
sistema; logout/cambio account chiudono le pagine anche nel backend. Windows
espone il salvataggio password nativo WebView2 opt-in, con autofill generico
disabilitato. Nessuna lettura dei campi o importazione/sync di password.
Su macOS la separazione WebKit richiede macOS 14+ e blocca l'apertura su versioni
precedenti anziché usare lo store condiviso; password native non supportate.

Il limite trasporto MCP è 20 MiB per preview inline; restano 256 KiB di testo,
4 immagini per risultato, 3 MB/4096 px per immagine. Il modello riceve immagini
attribuite al tool call; errori di visione sulle preview correnti interrompono
il turno anziché ometterle. Le fixture OAuth/UI e i test Rust verificano
protocollo, storage Windows, refresh e richiesta multimodale. Login Mobbin reale,
cookie/password WebView2 e macOS restano da verificare. Gallery MCP Apps esclusa.

La dettatura locale funziona anche nei commenti delle annotazioni sulle immagini. `voice.js` espone la stessa pipeline di cattura con due destinazioni: il compositore e un campo (`startFieldVoice`/`stopFieldVoice`/`cancelFieldVoice`), fissato all'avvio sull'editor aperto e sull'id del commento. La coda FIFO e il modello restano condivisi. Il testo entra al cursore del commento, nel limite di 1000 caratteri. Esc annulla la registrazione senza chiudere l'editor. Chiudere l'editor scarta audio e risultato in arrivo. «Salva» è disabilitato durante la dettatura. Nessuna modifica al Rust. Test in `tests/image-annotations.cjs`.

Composer (`composer.js`): incolli con più di 20 righe logiche diventano nodi
atomici `contenteditable=false` con conteggio e anteprima modificabile. Il
testo letterale è serializzato in un attributo JSON, non interpretato come HTML.
Un unico attraversamento del DOM espande i blocchi per invio, copia/taglio e
offset delle skill; gli stessi blocchi si salvano nella bozza in memoria.
Le operazioni di editing native mantengono Annulla/Ripeti.
`ChatMessage.pastes` conserva gli intervalli UTF-16 dei blocchi nel testo completo:
`message-pastes.js` li mostra come chip anche nella bubble inviata, con dialog
centrato di sola lettura, Copia e X in alto, Esc e ritorno del focus al chip.
Coda, modifica, riprova, guida e companion conservano i metadati; i payload dei
provider contengono sempre solo il testo completo. Le chat precedenti restano
invariate; metadati invalidi fanno mostrare il testo senza comprimerlo.
Ctrl+V comprime oltre 20 righe; Ctrl+Shift+V incolla espanso con righe, tab e
indentazione intatti (non HTML). Shift+Invio e Ctrl+Invio inseriscono un a capo,
mostrano la riga vuota e fanno scorrere solo il composer per tenere visibile il
cursore. Il BR finale di appoggio non diventa una riga aggiuntiva nella bozza.
Cmd+Shift+V e riconosciuto ma non verificato su WKWebView/macOS.
`desktop/tests/composer-paste.cjs` copre soglia, posizione, CRLF, anteprima,
piu blocchi, skill, cambio chat, invio, dialog, copia, modifica e cursore.

## Utilizzo e costo stimato

Richiesta: token in forma compatta (`k`/`M`), costo stimato in base ai prezzi del
modello, prezzi impostabili e listino DeepSeek precaricato.

Dati (`llm.rs`, `lib.rs`): `Usage` somma l'oggetto `usage` di ogni richiesta del
turno (strumenti, sub-agenti, bridge `deepseek-flash`, revisione automatica e turni
fermati; esclusi i titoli automatici) in righe `models` per modello e fascia
`off_peak`, con token in cache (`prompt_cache_hit_tokens` o
`prompt_tokens_details.cached_tokens`) e di ragionamento. A fine turno i prezzi
correnti fissano `cost_usd`; il risultato si somma in `Conversation.usage`, salvato
nei metadati Firestore della chat. Cambiare i prezzi non ricalcola il passato.

Consumo in diretta (richiesta: vedere consumi e saldo anche al primo giro, senza
buchi nell'intestazione): dopo ogni richiesta registrata `Completion::record`
segnala `__usage`; `lib.rs` prezza il contatore cumulativo del turno ed emette
`chat-progress` con `kind: "__usage"` e l'`Usage` in JSON. `chat-progress.js` lo
salva in `run.liveUsage`; attività, Git e companion lo ignorano. Il pulsante resta
sempre visibile: `0 token` attenuato a riposo (popover con «Questa chat» a zero,
«Modifica prezzi» e saldo), punto pulsante e sezione «Risposta in corso» durante il
turno, con totale = salvato all'avvio + parziale (`addUsage`). `run.baseUsage`
conserva il totale di partenza anche se un refresh dei metadati include già il
turno in corso. A fine turno il parziale viene sostituito dall'utilizzo restituito
da `chat`, senza doppio conteggio.

L'anteprima delle chat nella sidebar usa `conversationUsage(id)` come
l'indicatore in intestazione. L'ultima riga mostra solo token e, quando noto,
costo stimato in USD. Prima del primo consumo mostra `0 token`; durante il
turno il punto live pulsa (resta fermo con movimento ridotto). `__usage`
aggiorna l'anteprima aperta anche per una chat in background, senza cambiare
chat né interrogare il saldo DeepSeek.

Prezzi (`config.rs`): USD per 1M token in tre voci (ingresso da cache, ingresso
nuovo, uscita). Listino DeepSeek solo per `api.deepseek.com`: Flash e nomi legacy
0,006 / 0,30 / 1,20, `deepseek-v4-pro` 0,044 / 1,32 / 3,96; sconto del 50% fuori
dalle ore di punta (lun–ven 01–04 e 06–10 UTC), deciso a ogni richiesta, festività
cinesi escluse. `ModelConfig.pricing` conserva solo i prezzi personalizzati (un
valore uguale al listino resta implicito); limiti 0–10.000 (`invalid_pricing`).
`PublicConfig` espone prezzi personalizzati e `known_pricing`.

UI: pulsante Utilizzo nell'intestazione con popover «Questa chat» / «Ultima
risposta» (`app.js`) e riquadro prezzi per modello nell'editor del provider
(`settings.js`). Le chat precedenti mostrano solo i token di contesto.

Saldo dell'account (richiesta: sapere il credito rimasto, non solo l'utilizzo della
chat): appartiene alla API key, quindi sta in un blocco separato in fondo al popover
e nell'editor del provider, sotto la API key (`ui/balance.js`, `ui/balance.css`).
Solo DeepSeek espone un endpoint con una key normale (`GET /user/balance`); gli
altri provider non vengono interrogati. `PublicProvider.balance` (`config.rs`) è
vero per i provider con almeno un modello su `api.deepseek.com` e la key va solo
verso quell'host. `provider_balance` (`balance.rs`, `lib.rs`) restituisce importi per
valuta (`total`, `topped_up`, `granted`), `is_available` e `top_up_url`; gli errori
sono codici stabili (`invalid_provider`, `balance_unsupported`, `no_api_key`,
`balance_unauthorized`, `balance_unavailable`), mai testo del provider. La UI legge
il saldo all'apertura, lo riusa per 60 s e lo rilegge dopo un turno del modello o
una modifica ai provider, mostrando intanto l'ultimo valore. DeepSeek non
documenta alcuna API di pagamento: «Ricarica su DeepSeek» apre
`https://platform.deepseek.com/top_up` nel browser con `open_external_url`, con
l'indirizzo scritto sotto il pulsante se l'apertura fallisce.

Verifica: `desktop/tests/usage-panel.cjs` (anche saldo, stati, ricarica, stato a
riposo e consumo in diretta al primo giro), `desktop/tests/settings-flow.cjs` e test
Rust su conteggio (eventi `__usage` per richiesta), sconto, prezzi, round trip
Firestore e lettura del saldo.

## Pannello laterale come centro operativo

Richiesta: il pannello a schede raccoglie tutto il lavoro della chat (browser,
Shell, Modifiche, Subagenti, Output e Fonti) con subagenti e nuova scheda in
stile ChatGPT/Codex.

Riepilogo (`activity.js`): la sezione **Subagenti** mostra fino a due agenti attivi
con orb animato, poi righe compatte con orb di stato («+N in esecuzione»,
«N completati», «N non riusciti», «N interrotti») che aprono la vista. Le immagini
nelle Fonti diventano miniature (massimo quattro e «+N»), gli altri elementi
restano righe. I titoli di gruppo non mostrano conteggi.

Vista Subagenti: **Attivi · N** (con stato vuoto esplicito) e **Conclusi · N**.
Le viste elenco non hanno intestazione propria; il dettaglio mostra orb, titolo,
modello e arresto, poi una disclosure `details.agent-work` chiusa («Al lavoro · 12s»
o «Durata lavoro: 1m 04s») con Incarico, cronologia e numero di strumenti, quindi
risultato Markdown con copia e lettura. Lo stato testuale resta per screen reader
quando l'orb basta; Escape torna all'elenco e poi chiude la scheda.

Nuova scheda (`browser.js`, `index.html`): griglia **Strumenti** con stato
sintetico (diff Git, esecuzioni attive, numero di file o fonti, «Ancora niente») e
scorciatoie Ctrl/Cmd+Shift+G/S/A/O/F, attive nella vista chat anche a pannello
chiuso e ignorate sotto dialog, impostazioni o app bloccata. Modifiche è disattivata
senza cartella di progetto locale, con nota esplicativa. **Suggeriti** unisce fino
a quattro link delle Fonti e pagine più visitate; **Recenti** legge la cronologia
locale per account `aurachat.browserHistory:<utente>` (60 voci, 5 per pagina,
cancellabile). Ogni navigazione http/https aggiorna titolo, visite e orario. I
favicon si chiedono solo per host già visitati, con iniziale finché non caricano.

Verifica: `desktop/tests/activity-panel.cjs`, `panel-tabs.cjs`,
`operations-flow.cjs` e `git-panel.cjs`.

## Allegati dal telefono — 13 novembre 2026

`RELAY_PROTOCOL` sale a 10 (`companion.rs:67`). Un allegato del telefono è un
documento `requests` con `status: "attachment"`, scritto prima della richiesta
che lo elenca in `attachment_parts`: ogni scrittura resta sotto 1 MiB anche con
più foto. Il poll prende in carico solo le richieste `pending`;
`request_attachments` (`companion.rs:1004`) unisce gli allegati inline dei
computer e le parti del telefono (al massimo `MAX_IMAGES + 4`, ID univoci, solo
`status: "attachment"`) e le cancella dopo la lettura. Se `execute` fallisce, le
parti rimaste vengono scartate (`companion.rs:827`). Test:
`phone_attachment_parts_are_bounded_unique_and_typed`.

## Citazioni con @ e allegati per percorso — 20 novembre 2026

Richiesta: citare un file del progetto scrivendo `@`, e allegare qualsiasi tipo di
file senza copiarlo nella chat.

**Citazioni.** Scrivendo `@nome` nel compositore (`mentions.js`) compare una lista
di suggerimenti (↑ ↓, Invio, Esc). La ricerca è `search_project_paths`
(`mentions.rs`): scorre solo le cartelle che il progetto può leggere
(`readable_roots`), salta cartelle di build e dipendenze (`.git`, `node_modules`,
`target`, …), si ferma a 30.000 voci scansionate e 30 risultati. La scelta inserisce
un chip evidenziato e atomico come i blocchi incollati, ma con `kind: "file"` in
`ChatMessage.pastes` (`PasteRange.kind`, retrocompatibile: un tipo sconosciuto diventa
un normale blocco incollato). Al modello arriva il percorso assoluto nel testo.
Il chip, anche nella bubble inviata, apre il file nel pannello laterale tramite
`preview_project_path`: sola lettura, solo dentro le cartelle del progetto, testo
fino a 256 KB, immagini fino a 5 MB; fuori dal progetto o per file binari mostra
un avviso e il percorso resta comunque inviato.

**Allegati per percorso.** `choose_chat_files` accetta ogni tipo: immagini e testi
UTF-8 entro i limiti (128 KB per file, 4 file, 256 KB in totale) restano allegati
copiati nella chat; tutto il resto, compresi i testi oltre i limiti, diventa
`Attachment { name, path }` senza contenuto
(`Attachment.path`, `is_linked`). `validate_attachments` ammette fino a
`MAX_LINKED_FILES` (16) allegati per percorso con percorso assoluto valido e nessun
contenuto/immagine/annotazione; altrimenti `invalid_attachments`. `api_messages`
aggiunge `[Files linked by path…]` con i percorsi: il modello li legge solo se
serve, con i suoi strumenti. Il relay del telefono rifiuta allegati con `path`
(il percorso è del computer, non del telefono).

Test: `desktop/tests/mentions.cjs` e unit test in `llm.rs`/`mentions.rs`.

## Chat create dal modello e handoff rapido — 20 novembre 2026

Richiesta: far creare al modello una chat nello stesso progetto, indipendente o
collegata, e passarle un handoff senza salvarlo su file.

Strumento `create_chat` (`chat_links.rs`), offerto solo ai turni principali con
`Runtime.spawn_chats` e solo su richiesta esplicita dell'utente (nuova chat, chat
collegata, handoff). Argomenti: `title` (1–80 caratteri), `message` (testo
autosufficiente, fino a 100.000 byte), `linked` opzionale. Al massimo tre chat per
turno. `create` prende `history_save_lock`, inserisce la chat nello stesso progetto
della chat madre (o tra le libere), con modello copiato e `title_state: "manual"`,
salva l'albero su Firestore, aggiorna `state.data` ed emette `companion-started`;
poi avvia `run_chat` con `message` come primo messaggio in un task in background
e restituisce `{chat_id, title, linked, status}`. Le chat create non offrono a
loro volta `create_chat` durante il primo turno (`AppState.spawned_chats`),
così non si formano catene automatiche.

`Conversation.linked_from` (opzionale, solo informativo) conserva l'id della chat
madre per le chat collegate; entra nel riepilogo dell'albero (`storage_tree`) e
sopravvive ai salvataggi della UI e a `load_conversation`. Il telefono ignora il
campo. UI: ramo rientrato e richiudibile sotto la madre sia in Progetti sia in
Recenti; la freccia non apre una conversazione. Passando sul titolo o dandogli
il focus si vedono progetto, stato, data e modello senza caricare la cronologia.
Il titolo lungo scorre fino alla fine (statico con movimento ridotto).
Lo stato nella scheda e l'indicatore prima del titolo usano la stessa derivazione
(`sidebar-chats.js`): **Done** verde e pallino blu per un risultato da leggere,
**Idle** neutro dopo la lettura. Restano distinti In corso, Caricamento,
In attesa, Errore e Interrotta. Il semplice hover non segna nulla come letto;
occorrono cronologia caricata, chat visibile, finestra a fuoco e nessuna schermata
impostazioni sopra di essa. Un caricamento fallito conserva il non letto.
La lettura è locale alla sessione desktop, non salvata su Firestore.
I completamenti companion e `create_chat` includono esito e interruzione:
aggiornamenti di soli metadati non riattivano Done; errori e Stop non sono successi.
Test degli stati e delle transizioni in `desktop/tests/background-chats.cjs`.
Restano il chip «Collegata a …» nell'intestazione,
la card compatta nella chat madre al posto del passo `create_chat` (icona, titolo,
stato e chevron a destra; spinner e «Sto pensando…» o descrizione dell'attività
mentre lavora, poi anteprima dell'ultima risposta; il clic apre la chat;
`renderChatCard`/`refreshChatCards` in `chat-progress.js`, aggiornata da
`renderSidebar`) e, nel menu opzioni
della chat, «Handoff in una nuova chat» / «Handoff in una chat collegata», che
inviano un prompt preimpostato localizzato (il modello scrive l'handoff, usa la
skill se disponibile, chiama `create_chat`). Test: `desktop/tests/chat-links.cjs` e
`chat_links::tests`.

Link ai file locali nelle risposte: link Markdown con `file:`/percorso assoluto
(`[report](<C:/percorso/report.md>)`) o codice inline con un percorso Windows
assoluto diventano `.file-link` (accento `--c-glow`, icona del tipo, solo nome o
etichetta). Hover/focus mostrano `#file-link-hint` col percorso completo; il clic
chiama `reveal_local_path` (`lib.rs`, opener `reveal_item_in_dir`; rifiuta UNC,
relativi e file inesistenti). DOMPurify ammette `file:` e lettere di unità via
`ALLOWED_URI_REGEXP`. Il prompt di progetto (`project_files.rs`) chiede questo
formato con `/`, perché marked interpreta `\` come escape. Test:
`desktop/tests/activity-panel.cjs` e `reveal_path_tests`.

Limiti attuali: i percorsi nel testo semplice e i percorsi Unix nel codice inline
non vengono convertiti; un href `/settings` e interpretato come percorso locale,
non come link relativo di un sito. Il suggerimento sul formato dei link e nel
prompt del progetto, non nelle chat libere. I link dei documenti Markdown aperti
nel pannello conservano invece la navigazione dell'anteprima file.

Sotto ogni messaggio utente «Modifica» permette di ripartire da quel punto:
solo «Invia modifica» invia `edit_index` e sostituisce il seguito; annullare
l'editor non modifica la cronologia.

## Permessi senza progetto, dettatura in Ask User e avvio della sidebar — 26 novembre 2026

Richieste: approvazione automatica anche nelle chat fuori da un progetto; microfono
nelle risposte personalizzate di Ask User; all'avvio tenere aperto solo il progetto
dell'ultima chat usata.

- **Permessi nelle chat libere.** Il selettore resta visibile con Richiedi
  approvazione e Approva per me; Accesso completo richiede un progetto. Chiave
  riservata `permissions::CHAT_KEY` (`__chats__`): `set(Full)` fallisce con
  `full_access_requires_project`, `get` degrada un `Full` già salvato ad Auto.
  Le chat libere usano quella modalità come `Execution.project`.
- **Dettatura in Ask User.** Microfono accanto a «Risposta personalizzata»
  (`questions.js`) sulla pipeline di campo di `voice.js`; la striscia X/onda/stop
  è `fieldVoiceStrip`, condivisa con le annotazioni. Inserimento al cursore (max
  16000 caratteri) o, se il passaggio non è a schermo, nella bozza di quel
  passaggio. Invio e Avanti sono bloccati finché la richiesta ha una dettatura
  attiva; Salta, Parliamone, chiusura, Indietro e cambio chat la annullano o la
  scartano senza perdere trascrizioni destinate ad altri passaggi.
- **Sidebar.** Alla prima apertura per account `renderSidebar()` apre solo il
  progetto della chat attiva (la più recente); dopo, conserva le scelte
  dell'utente. Navigare verso una chat di un progetto chiuso, o avviare lì una
  nuova chat, lo riapre.
- **Menu delle chat sorelle.** `showTreeMenu()` ricavava il `projectId` anche
  dalle righe chat e disabilitava tutte le chat di un progetto con un turno in
  corso (da Recenti invece funzionavano). Ora il controllo di progetto vale solo
  per l'intestazione del progetto: la chat in corso e il menu del progetto restano
  bloccati, le chat sorelle si rinominano ed eliminano. Il backend non aveva
  vincoli (`save_tree` + snapshot del turno). Test: `tests/project-menus.cjs`.

Test: `tests/permissions.cjs`, `question-dictation.cjs`, `sidebar-startup.cjs` e
`cargo test permissions`. Il motore di trascrizione è ora Whisper Large v3 su
GPU via Vulkan (vedi «Voce locale»).

## 1 dicembre 2026 — Commenti sul browser live

**Annota** non sostituisce più il sito con uno screenshot. Si può scorrere la pagina,
selezionare un elemento HTML anche dopo un aggiornamento del DOM e scrivere o dettare
accanto al punto scelto. I dettagli mostrano selettore, percorso HTML navigabile, colori
e font. I punti numerati seguono gli elementi; passarci sopra mostra la nota. La toolbar
flottante in basso alterna selezione e navigazione, mostra/nasconde i punti, cancella le
note della sessione o invia il messaggio. Esc interrompe la dettatura, annulla il commento
aperto o esce dal selettore, senza dialog di conferma. La spunta salva **nella bozza**:
la card «N annotazioni» permette di rileggere, modificare o rimuovere le note prima
dell'invio. Uscire non perde le note già salvate e non le sposta in un'altra chat.

Su Windows, `browser/annotate.js` si occupa solo del DOM e dei punti. Editor, microfono,
tooltip e toolbar restano nella webview principale; `browser/picker.rs` ritaglia le loro
aree nella finestra figlia WebView2. `CapturePreview` acquisisce la vista **al salvataggio**,
senza controlli sovrapposti. Viste identiche condividono l'allegato; dopo uno scroll o un
cambiamento visivo, una nuova immagine conserva il riferimento corretto di ciascun punto.
Il modello riceve coordinate, selettore e ruolo solo all'invio. Niente valori dei campi
nei metadati, niente query nell'URL allegato, niente annotazioni nelle schede OAuth.
Iframe e shadow DOM non sono ispezionati al loro interno. **⋮ → Fai uno screenshot** è
separato; per le foto della chat resta l'editor centrale.

Verifica isolata: quattro suite UI con Edge (selettore live, foto/dettatura, menu, schede)
e test Rust, incluso `live_webview_controls` su una WebView2 in incognito che controlla
la regione nativa e il colore dei pixel della pagina sotto il ritaglio. Nessuna chat reale.

## Elenco del 30 novembre 2026

Richiesta in blocco (quattordici punti) su browser interno, Git, piano della chat,
avvisi, colori e comunicazione tra chat. Sono funzioni del desktop; il telefono
cambia solo per le immagini e per le etichette dei nuovi strumenti nello storico
dei passi. Test UI in `desktop/tests/` (uno o più file per punto), test Rust per i
moduli nuovi, `flutter test`.

- **Commenti sul browser.** La prima versione di **Annota** usava uno screenshot con
  snapshot HTML e conferma **Allega**. Il selettore live del 1° dicembre, descritto
  sopra, sostituisce quel flusso. Le foto allegate si annotano nel dialog centrale
  (`image-annotations.js`, unità `cqw/cqh`, Chromium/WebView2 ≥ 105).
- **Immagini sul telefono.** Il documento live del turno (`companion.rs`
  `live_previews`) porta fino a 4 miniature JPEG (≤ 32 KiB) delle immagini
  dell'utente; sopra il limite Firestore sono la prima cosa che si toglie; le
  immagini degli strumenti non entrano nel documento live. Flutter mostra il
  fumetto dell'utente con le miniature (`liveUserBubble` in `companion.dart`) e,
  a messaggio salvato, le immagini dentro il passo dello storico
  (`turn_history.dart`, `message_images.dart`); lo storico ha anche le etichette
  dei nuovi strumenti. Non provato su un dispositivo reale.
- **Il modello usa il browser.** `browser/agent.rs` + `agent.js`, solo per l'agente
  principale: `list_browser_tabs`, `open_browser_tab` (approvazione per ogni apertura
  o navigazione, solo http/https), `read_browser_tab` (testo, elementi numerati —
  anche le righe che una SPA rende cliccabili da sé — ricerca per testo con
  `find`, screenshot opzionale), `interact_browser_tab` (clic, hover, scrittura,
  scroll, tasti, indietro/avanti/ricarica; non chiude schede),
  `inspect_browser_tab` (stato della pagina in sola lettura: elementi di un
  selettore, stato di un video, richieste di rete, GET di stessa origine) e
  `run_browser_steps` (fino a 12 passi in una chiamata). Vede **solo le schede condivise**: il
  pulsante verde **Condiviso** nella barra è il consenso (le schede aperte dal
  modello nascono condivise, quelle dell'utente no, quelle di login mai).
  Massimo 20 schede; niente iframe/shadow DOM; i pop-up JS aprono una scheda non
  condivisa; solo Windows (WebView2). Il contenuto delle pagine è dato non fidato.
- **Avvisi come snackbar.** `snackbar.js`: ogni messaggio informativo che prima
  restava in un punto della UI (allegato schermata, stop del modello, esiti di
  Git…) compare in una snackbar in basso al centro, 4–9 s, sospesa con hover/focus;
  `composerStatus()` la usa. Restano in linea gli errori legati a un campo
  (`#login-error`, `#project-error`, feedback provider/MCP, `.msg--error`…).
  La pagina nativa si nasconde se la snackbar la copre (`BROWSER_FLOATING`).
- **Colori e raggi.** Sidebar e contenuto della chat riprendono i colori dello
  screenshot di riferimento; la card della chat a destra non mostra più i raggi in
  alto e in basso.
- **Pannello Git come in VS Code** (`git.js`, `activity.css`, `git.rs`): barra del
  repository (branch, +N −N, **Push**, **Aggiorna**, riga `upstream · ↑N ↓M`),
  casella messaggio con
  **Genera con AI**, pulsante diviso **Commit** (menu: Commit / Commit e push,
  Ctrl/Cmd+Invio), sezioni **Staged** / **Non staged** comprimibili e nascoste se
  vuote, righe con lettera di stato (M, A, U, D, R) e azioni al passaggio o al
  focus (Apri file, Scarta, +/−), azioni sull'intestazione (Scarta tutti…, Stage/
  Unstage tutti). `git::commit` accetta la revisione di stato (o la vecchia
  `<indice>:<albero>` del telefono): niente anteprima né limite di 64 KB per il
  commit; la rilettura dopo una revisione cambiata rifiuta il commit e conserva il
  messaggio. Il limite di 64 KB resta per **Genera con AI** e per l'anteprima del
  telefono. Il push ha ancora la sua conferma; «Commit…» della sidebar continua a
  delegare al modello. Test: `git-panel.cjs`, `panel-tabs.cjs`, `cargo test git::`.
- **Piano della chat.** Strumento `update_plan` (`plan.rs`, solo agente principale
  con runtime desktop; subagenti esclusi): elementi con id kebab-case stabile,
  stati `pending/in_progress/done/blocked`, `depends_on`, `remove`, `reset`; al
  massimo 40 elementi. Il piano si ricostruisce dagli eventi di strumento nella
  trascrizione (`plan::current`) e rientra a ogni turno come contesto, così i
  messaggi inviati a lavoro in corso non si perdono (`GUIDANCE` in `plan.rs`).
  UI: scheda **Piano** nel pannello e riepilogo nella sidebar (`plan.js`). Solo
  desktop.
- **Menu del browser.** Pulsante **Estensioni** (segnaposto onesto «non supportate»)
  e menu «…» (`browser-menu.js`): Trova nella pagina (tutte le occorrenze, corrente
  evidenziata, «N di M»; `browser/find.js`), Stampa, Zoom, Barra del dispositivo
  (Reattivo/Telefono/Tablet/Portatile: solo dimensione della vista), Screenshot,
  «Proponi di salvare le password» (attiva o disattiva solo il salvataggio),
  Download (finestra di WebView2), Cronologia, Cancella dati di navigazione
  (le password salvate restano), Impostazioni browser.
  Manca l'importazione da Chrome (WebView2 non la offre).
- **Ricerca nella barra degli indirizzi.** Testo che non è un indirizzo = ricerca su
  Google. Mentre si scrive (`browser-suggest.js`, 150 ms) compaiono cronologia, file
  aperti del progetto e completamenti di Google: il testo digitato (non URL, non
  percorsi, ≤ 100 caratteri) va a `suggestqueries.google.com`; opzione
  «Suggerimenti di Google nella barra degli indirizzi» nelle impostazioni
  (`aurachat.browserSuggest`, attiva di default). Endpoint non ufficiale: gli errori
  sono silenziosi.
- **Chat collegate che si parlano** (`chat_links.rs`). Con almeno un collegamento
  l'agente principale ha `message_chat` (non attende risposta) e `ask_chat`
  (risposta dall'ultimo **snapshot salvato** della chat di destinazione, con una
  richiesta senza strumenti). Al massimo 6 chiamate di collegamento per turno e 3
  salti; un turno avviato da un messaggio non può creare chat. Il recapito è stato
  rivisto solo leggendo il codice.
- **Compattazione del contesto** (`llm/compaction.rs`). Prima di ogni richiesta
  dell'agente principale, se la cronologia stimata supera ~200k token (o il 70% del
  limite imparato, se minore), il gateway chiede al modello di riassumere la parte
  vecchia (`compact_context`, riassunto ≤ 24k caratteri, parti da 120 KB) e la
  cronologia **inviata** viene sostituita dal riassunto; il turno prosegue e la chat
  salvata conserva tutti i messaggi. La UI mostra «Compattazione conversazione in
  corso…» e poi «Conversazione compattata. Rimossi N messaggi, ~Nk token», in stile
  Copilot CLI. Le immagini diventano «[image]»; niente `/compact` manuale. Testata
  solo con un provider finto.
- **Rail ridimensionabile.** I due divisori (sidebar, pannello del browser) si
  illuminano in lavanda (`--c-rail-hover`, banda al 16% + linea da 2 px
  `--c-glow`) con mouse, focus e trascinamento; fallback per `forced-colors`; nessun
  alone.

Dettagli per utente e limiti in `desktop/README.md`.

## 1 dicembre 2026 — Computer, immagini e comandi per il modello

Confronto con gli strumenti di un agente di sviluppo (shell, file, ricerca, browser,
controllo del computer, sotto-agenti). Mancavano ad AuraChat: controllo del
computer, ricerca dei file per glob, visione delle immagini su disco ed elenco o
arresto delle shell avviate. Aggiunti:

- **`computer.rs`** (solo Windows; altrove `computer_unsupported`).
  `list_windows` (EnumWindows senza finestre nascoste, cloaked, tool o di
  AuraChat), `screenshot_computer` (BitBlt dello schermo virtuale o del frame DWM
  di una finestra, JPEG ≤ 1600 px in `IMAGES_KEY`; per una finestra fino a 150
  controlli UIA con coordinate in pixel dello screenshot) e `computer_action`
  (SendInput: clic, trascinamento, rotella, testo `KEYEVENTF_UNICODE` ≤ 2000
  caratteri, accordi ≤ 20 × 4 tasti, `focus_window`). L'osservazione ora è locale al
  turno: HWND/PID, focus, controlli con RuntimeId, geometria e firme delle zone
  dello screenshot. Una finestra spostata o un bersaglio cambiato invalida le
  coordinate; le finestre di AuraChat (radice `GA_ROOT`) sono escluse.
- **Accessibilità e avvio.** `inspect_window` non cattura immagini. Clic,
  `type`, `set_value` e `read_text` risolvono di nuovo il controllo UIA;
  ValuePattern non richiede la clipboard. I controlli password sono esclusi.
  `list_computer_apps` cerca in `Get-StartApps`; `open_app` accetta solo un ID
  del catalogo. Il risultato normale è strutturato, l'immagine è su richiesta.
- **Testo senza controlli (OCR).** Alcune app, come l'editor di Sublime Text, non
  espongono il testo tramite UIA: nel test dell'agente il contenuto si deduceva da
  titolo, barra di stato e screenshot. `read_text` senza `element` esegue ora
  `Windows.Media.Ocr` (lingua del profilo utente, ripiego `en-US`) sui pixel
  catturati della finestra in primo piano, in `native::ocr` (BGRA in una
  `SoftwareBitmap`, COM inizializzato come per UIA). Non invia immagini: il
  risultato ha `source:"ocr"` e `lines` con `{text, x, y}`, dove x e y sono il
  centro della riga, unione dei riquadri delle sue parole, negli stessi pixel dello
  screenshot, al massimo 200 righe o 8000 caratteri (`truncated:true`). Screenshot
  e firme delle zone vengono aggiornati come per `screenshot_computer`, quindi un
  clic successivo su quelle coordinate vale. `type` con `x`/`y` (senza `element`)
  valida il testo, clicca il punto, attende 150 ms, controlla che finestra e
  processo siano ancora quelli osservati, rilegge il campo a fuoco e digita;
  il rilevamento di un cambio di focus (`computer_focus_changed`) era già coperto
  e non è cambiato. Un errore di Windows diventa `computer_ocr_failed`.
  Limiti noti: sempre la finestra intera, nessuna regione o lingua scelta dal
  modello; la fascia di AuraChat non è esclusa dalla cattura e può comparire tra le
  righe se sovrappone la finestra; se il clic non cade su un campo il testo va in
  quello già a fuoco nella stessa finestra, quindi si verifica con `read_text`.
- **Frizioni del secondo test su Sublime Text.** L'agente aveva ricevuto più volte
  «Another turn is using the desktop», «Use list_computer_apps first» dopo
  `open_app`, una lettura OCR «cla» al posto di «ciao» e nessuna immagine con
  `read_text` e `screenshot:true`. Cause e correzioni:
  - `llm.rs` rilascia la sessione desktop prima di ogni strumento diverso dal
    computer; `destroy()` della fascia è asincrono e la label `computer-use`
    restava registrata finché l'event loop non elaborava l'evento Destroyed.
    `Banner::show` ora serializza le aperture con un mutex statico e attende che
    la label sparisca. `wait_for_desktop` usa `try_lock` e un solo timeout
    monotono di 30 s, iniziato prima di acquisire il mutex: ogni tentativo
    controlla la cancellazione del turno, anche con due turni in coda. Tra i
    tentativi attende al massimo 50 ms e mai oltre il budget residuo. Se scade
    restituisce «Another chat is using the desktop…»; **Ferma** del turno in
    attesa restituisce `agent_cancelled`, anche quando la fascia è già libera.
    Il mutex acquisito resta protetto fino al caricamento della nuova fascia.
    Gira sempre fuori dal thread principale, senza bloccare l'event loop.
  - La sessione ricreata aveva il catalogo delle app vuoto: `open_app` lo carica
    se manca. `GUIDANCE`, le descrizioni degli strumenti e il campo `next` di
    `open_app` indicano la sequenza `list_computer_apps` → `open_app` →
    `list_windows` → `focus_window` → azione, invece di farla scoprire dagli
    errori; il messaggio senza osservazione invita a usare `focus_window`.
  - `read_text` senza `element` ignorava `screenshot:true`: `Look::Text(bool)`
    codifica ora anche il JPEG quando richiesto.
  - `native::ocr` ingrandisce la cattura 3× con CatmullRom prima di
    `Windows.Media.Ocr` (2× o 1× se supera `OcrEngine::MaxImageDimension`) e
    riporta i centri delle righe ai pixel originali. Esperimento esplorativo
    precedente su 180 casi (12 testi
    × 3 temi × 5 font, ClearType): 1× 107 corretti, 2× CatmullRom 138, 3×
    Triangle 162, 3× CatmullRom 169, 4× Triangle 161. In release il
    ridimensionamento 3× costa circa 165 ms su 1600×1000 e 219 ms su 1920×1080;
    il solo percorso OCR su una finestra grande è stimato intorno a un secondo,
    esclusi cattura e accessibilità. Queste misure non sono una garanzia sulla
    latenza o sull'accuratezza delle app reali. Restano errori occasionali, per
    esempio su Segoe 11 chiaro su fondo scuro.
  - Le frizioni restanti (`type` che scrive nel campo a fuoco, editor di Sublime
    senza controllo UIA) restano coperte da `type` con `x`/`y` e da `read_text`.
  Test di regressione scritti prima delle correzioni e falliti come atteso: la
  fixture OCR con Consolas 10 «1    ciao» su fondo #303841 leggeva «c Iao»;
  `indicator_stops_its_turn_without_focusing_an_app`, che riapre la fascia subito
  dopo averla chiusa, falliva con «Another turn is using the desktop». Dopo le
  correzioni passano entrambi. Tre nuove regressioni hanno inoltre riprodotto
  il blocco non annullabile sul mutex, il riavvio del timeout dopo l'acquisizione
  e l'apertura nonostante una cancellazione già ricevuta. Con `try_lock` passano
  tutte: due turni attendono insieme mentre il mutex è occupato, uno viene
  annullato e l'altro scade senza aspettare il rilascio del proprietario.
  Passano le 20 verifiche selezionate dal filtro `computer` (fixture ignorate
  sicure incluse, prova con input reale esclusa). Non provato con un turno reale
  dell'agente né su Sublime in primo piano.
- **Guida contestuale dopo il terzo report.** La sequenza era già nel prompt
  `GUIDANCE`, ma il modello segnalava ancora poca assistenza preventiva.
  `computer::guide_result`, applicato dopo `run_when_idle`, aggiunge `next` alle
  risposte normali: catalogo → apertura, finestre → focus, osservazione → scelta
  del campo, scrittura → verifica. Se non è elencato un controllo edit/document
  con ID, propone di individuare il campo nell'immagine; non dichiara che l'app
  sia priva di accessibilità e non la modifica. Riutilizza l'immagine già presente.
  Dopo `type` distingue input inviato da contenuto verificato; per `set_value`
  usa il confronto reale `matches_requested_value`, senza confonderlo con un
  salvataggio. `read_text` via UIA marca il testo con
  `control.source:"accessibility"`; l'OCR resta `source:"ocr"` e invita a
  confrontare il contenuto, non soltanto titolo o barra di stato. Nessuna
  riscrittura su un semplice disaccordo OCR, nessuna visione aggiuntiva automatica.
  Errori, interruzioni e istruzioni `next` esistenti sono preservati; una
  cattura fallita dopo l'input richiede verifica, non ripetizione.
  Passano 23 verifiche con filtro `computer`, comprese le fixture sicure e tre
  nuove regressioni su sequenza, conferma delle scritture, immagini e recupero.
  Nessun input su app reali; l'efficacia della guida sul modello è da provare.
- **Precedenza all'utente.** La fascia non attivante `computer-use` mostra lo
  stato anche tra chiamate consecutive. Per la sola durata della sessione desktop,
  `computer/idle.rs` distingue i pacchetti `SendInput` contrassegnati da AuraChat
  dagli eventi esterni di mouse e tastiera. Conserva soltanto l'istante di attività
  e un contatore, non i tasti o le coordinate. La fascia e il worker usano lo stesso
  orologio monotono: ogni intervento rinnova la pausa di cinque secondi.
  Alla ripresa si ricontrollano finestra e destinazione. Un'azione non ancora
  inviata può riprovare; una parzialmente consegnata richiede verifica esplicita
  dell'esito. **Ferma** annulla il turno anche in pausa. A fine turno o passando
  a strumenti diversi vengono rilasciati fascia, monitor e osservazione. Il conto
  alla rovescia scrive i secondi per esteso («Ripresa automatica tra 5 secondi»,
  «tra 1 secondo»; in inglese «Resuming automatically in 5 seconds»); in pausa la
  fascia usa il colore di avviso del tema e nelle fasi normali aggiunge «Puoi
  intervenire».
- **Consenso** (`permissions.rs`, `approvals.rs`). Nuova azione `computer`, con
  ambito `chat_session` come `reference_access`: concessione in memoria nel set
  `computer` di `ReferenceAccess`, cancellata da logout, cambio account e uscita;
  il reviewer automatico non la concede; in Accesso completo è implicita.
  UI desktop (`permissions.js`) e Flutter (`app.dart`) mostrano «Consenti per
  questa chat».
- **`project_files.rs`**: `find_project_files` (glob case-insensitive, `**`,
  ≤ 200 risultati, salta `.git`/dipendenze/build), `view_project_image` (≤ 20 MiB,
  anteprima nell'array immagini del risultato), `list_project_commands` e
  `stop_project_command` (via `Execution::list_commands`/`stop_command`).
- **`llm.rs`**: la guida del computer entra nel prompt di sistema e le definizioni
  vengono offerte solo all'agente principale con runtime, su Windows. Le immagini
  degli strumenti passano dal `vision_bridge` per i modelli senza visione.
  Etichette e icone di avanzamento in `chat-progress.js`, `it.json`/`en.json` e
  `turn_history.dart`.

Verifiche del 1 dicembre 2026, sempre su fixture isolate: i 15 test Rust del modulo
`computer` (con quelli ignorati, esclusa la prova reale) coprono pausa e ripresa a
scadenza, annullamento dell'attesa, input contrassegnato da AuraChat, nessun nuovo
invio dopo un'azione già consegnata, nessun ciclo con la stessa finestra, controlli
Unicode e password su una finestra WinForms non attivante e pulsante **Ferma** della
fascia nativa. La suite Rust completa non ignorata passa (213 test, 0 falliti, 16
ignorati perché richiedono servizi reali o input fisico). Passano anche
`operations-flow.cjs`, `chat-progress.cjs`, `flutter analyze` e
`turn_history_test.dart` (11 test).

Non verificato: pausa e ripresa con un modello reale, app eseguite come
amministratore, schermo bloccato e app prive di UI Automation (solo pixel). La prova
reale `real_fixture_window_is_seen_clicked_and_typed` (ignorata,
`AURACHAT_DESKTOP_SMOKE=1`) nella prima versione trovò i controlli e digitò testo
Unicode, ma il campo conteneva anche tre caratteri della tastiera fisica usata durante
la prova; l'origine non è stata dimostrata e non è stata ripetuta con la seconda
versione.

## 1 dicembre 2026 — Cronologia v3: aurachat.db e sincronizzazione a delta

Prima parte di AuraChat v3 (piano «cambiamenti incompatibili», sezioni 1–2 e
Migrazione). Codice pronto e provato su fixture; **migrazione dei dati reali non
eseguita e regole non pubblicate** (vedi [[Firebase - trasporto e push]]).

- **Database locale** (`localdb.rs`, `store.rs`). Un file per account in
  `config_dir/accounts/{uid}/aurachat.db`, SQLite incluso nell'app (rusqlite),
  `journal_mode=WAL`, `synchronous=NORMAL`, `busy_timeout` 5 s. Tabelle comuni:
  `projects`, `conversations`, `messages` (una riga per `seq`, con `epoch` e `dirty`),
  `messages_fts` (FTS5 `unicode61 remove_diacritics 2`), `outbox`, `sync_state`,
  `sync_conflicts`, `permissions`, `meta`. I moduli che possiedono altre tabelle
  (Super agents, registro) aggiungono il proprio script in `localdb::schemas()`.
- **Lettura solo locale.** `get_data` scarica la cronologia solo al primo avvio su
  quel PC (`meta.sync_ready`); `get_conversation` legge `aurachat.db` e non chiama
  più Firestore. Il ramo `needsLoad` di `app.js` resta, ma rilegge il database
  locale. Sparito `preloadRecentConversations`.
- **Scrittura con outbox.** Ogni modifica è una transazione locale che aggiorna la
  riga `outbox` dell'entità (`project:{id}`, `conversation:{id}`) con `version+1`.
  Il task di sincronizzazione (`sync.rs`, ogni 20 s, subito dopo un accodamento o
  quando la finestra torna in primo piano con `sync_now`) invia lo stato corrente
  dell'entità con la precondizione `updateTime`, e cancella la riga solo se
  `version` non è cambiata nel frattempo. Gli errori ritentano con attesa crescente
  fino a 10 minuti.
- **Pull a delta.** Query `synced_at > cursor` su `projects` e `conversations`
  (pagine da 300), poi i messaggi da `remote_message_count` o, se `epoch` è
  cambiata, da `rewritten_from`. `synced_at` è l'ora del server (`REQUEST_TIME`).
  Una chat con un turno in corso non viene sovrascritta: l'`updateTime` saltato
  resta in `defer:conversation:{id}` e viene riletto ai pull successivi finché non
  è applicato o superato, anche se il turno finisce senza altre scritture.
- **Conflitti per chat.** Non esiste più un indice unico: due PC che scrivono la
  stessa chat si scontrano solo su quella. Il perdente conserva la propria copia in
  `sync_conflicts` e la UI mostra «cronologia unita» o «chat eliminata altrove»
  (`sync-conflict`). Una cancellazione (`deleted_at`) vince sempre.
- **Riscritture lunghe.** Una modifica che non sta in un commit (≤ 400 scritture,
  ≤ 2 MiB) scrive prima un lucchetto `writing = {device, epoch, from, count, at}` sui
  metadati, con la precondizione, insieme a ciascun gruppo di messaggi; il commit
  finale dei metadati lo rimuove. I lettori ignorano una chat con `writing.from <
  message_count`, scartano messaggi con `epoch` maggiore dei metadati e rileggono
  `updateTime` dopo il download. Un lucchetto più vecchio di 15 minuti viene preso
  in carico solo da un PC che possiede la versione su cui si basava; oltre 30 minuti
  qualunque PC lo ripara salvando entrambe le copie come conflitti. Le due
  regressioni segnalate in revisione (gruppi di messaggi senza precondizione e
  cursore avanzato oltre una chat saltata) sono state riprodotte con test falliti
  prima della correzione.
- **Cancellazioni come marcatori.** `deleted_at` invece della cancellazione: i
  messaggi della chat si eliminano subito, il documento con il marcatore una volta
  al giorno quando ha più di 30 giorni. Un PC che non
  sincronizza da più di 30 giorni rifà un pull completo e considera eliminate le
  chat che non trova più.
- **Marcatore e versioni vecchie.** `users/{uid}.tree = {"schema_version":3}`.
  Un account senza cronologia riceve il marcatore al primo avvio; uno con indice v2
  restituisce `history_migration_required` e la schermata iniziale offre
  «Migra la cronologia». Se un altro PC ripristina la v2, il task si ferma
  (`history-migration-required`) invece di scrivere documenti v3: il marcatore si
  rilegge all'avvio del task e poi, al massimo una volta ogni 20 s, solo quando ci
  sono modifiche da inviare. Un PC inattivo non legge nulla; uno che continua a
  scrivere si ferma entro un intervallo.
- **Migrazione** (`migration_v3.rs`, comandi `history_migration_status`,
  `history_migration_preflight`, `migrate_history_v3`, `rollback_history_preview`,
  `rollback_history_v3`). Rifiutata se una chat è in corso
  (`account_busy`). Passi: backup JSON verificato di tutto `users/{uid}` in
  `config_dir/migration-backups/`; `projects/{pid}`; patch dei metadati delle chat
  solo nei campi `project_id, title, title_state, model, linked_from, epoch,
  rewritten_from` (messaggi non toccati); rilettura e confronto; marcatore con
  precondizione sul documento utente (`migration_tree_changed` se è cambiato);
  eliminazione di `companion/state`. Il ripristino accetta solo backup scritti
  dall'app in quella cartella, rimette il vecchio `tree` e svuota lo stato locale di
  sincronizzazione; i messaggi scritti dopo la migrazione restano. Percorso
  operativo, script e limiti nella sezione «Migrazione v3: percorso operativo» più
  sotto.
- **Permessi nel database.** `action-permissions.json` viene importato una volta
  nella tabella `permissions` con ambiti `project:{id}`, `__chats__` e
  `agent:{id}` (`Permissions::load_account`).
- **Schede nei messaggi** (`agent-kit.js`, `chat-progress.js`). Gli eventi
  `{kind:"card", id, offset, card:{type, title, text, ...}}` di `__activity`
  compaiono nel testo della risposta alla loro posizione, non tra i passi.
  `agentCards.register(type, fn)` collega il disegno di ogni tipo; un tipo senza
  disegno mostra titolo e testo, e viene aggiornato se il disegno arriva dopo.
  Gli eventi `tool` e `card` sono deduplicati per tipo e id sia dal vivo sia nella
  cronologia salvata.

Verifiche del 1 dicembre 2026 su Firestore in memoria con più PC simulati: suite
Rust non ignorata 234 passati, 0 falliti, 15 ignorati (servizi reali o input
fisico); 13 test della revisione della sincronizzazione, di cui 4 falliti sul codice
precedente come atteso. Non verificato: migrazione su un account reale, più PC
reali, Firestore remoto.

## 2 dicembre 2026 — Migrazione v3: percorso operativo

Preparata in una sessione dedicata (ramo `lorenzofiorini-hype-preparazione-migrazione-v3`,
base `2d65af5`, modifiche **non ancora committate né integrate**). Non è una
migrazione Neon/Postgres: riguarda l'albero Firestore `users/{uid}` e la cache
locale `aurachat.db`. Stesso motore (`migration_v3.rs`, `migration_v3/inspect.rs`)
per i comandi dell'app e per lo script `desktop/scripts/migration-v3.ps1`, che
compila ed esegue il codice Rust senza duplicarlo; guida completa in
`desktop/README.md` («Migrazione della cronologia v2 → v3»). Lo script non
chiama mai `migrate-firestore-user.py`. **Nessun dato reale è stato letto,
esportato o migrato; nessuna regola né Function pubblicata.**

- **Percorso.** `status` → `preflight` (nessuna scrittura) → `migrate` (backup
  verificato, `projects/*`, patch dei metadati, rilettura e confronto completo,
  marcatore per ultimo con precondizione) → `verify-download` → `rollback-preview` →
  `rollback`. Il rollback ripristina dal backup, rilegge e confronta, e solo
  dopo rimette il tree v2; è rifiutato (`rollback_has_v3_writes`) se dopo la
  migrazione ci sono scritture v3, salvo `-AcceptLoss`. Ogni passo si può
  rilanciare dopo un errore o un'interruzione.
- **Confini del rollback.** Le raccolte `devices` (con `approvals`, `questions`,
  `live_turns`, `requests`, `preferences`), `notifications` (con `deliveries`),
  `phones` e `companion` esistono dalla v2: non contano come scritture v3. Solo
  `agents/{id}` è solo v3 e resta dopo il rollback, insieme ai messaggi scritti
  dopo la migrazione e alle chat create solo dalla v3 (marcate `deleted_at`).
  Cosa mostrerebbe allora l'app v2 non è dimostrato. Il marcatore viene riletto
  da `sync::tick` (`still_v3`, commit `17bc0ed`): un altro PC v3 può inviare
  ancora per al massimo ~20 s dopo il rollback e poi si ferma con
  `history-migration-required`. È un contenimento dopo il fatto, non una
  protezione durante `migrate` o `rollback`.
- **Prerequisito: AuraChat chiuso su tutti i dispositivi.** Per `migrate` e
  `rollback` l'app va chiusa su ogni PC dell'account prima dell'avvio e fino alla
  fine: non c'è atomicità tra dispositivi, un client v2 aperto può scrivere
  mentre la migrazione gira e la rilettura periodica del marcatore non protegge
  il passaggio. Lo script verifica solo questo computer (`app_running`;
  `app_check_failed` se `tasklist`/`pgrep` falliscono, e la scrittura è
  bloccata); gli altri PC vanno chiusi a mano e l'avviso «dispositivi attivi» del
  `preflight` è un indizio, non una prova. Vale per l'account reale: l'emulatore
  non ha client concorrenti da fermare.
- **Difetto trovato e corretto.** L'esportazione della migrazione originale
  (`f3ee4b7`) elencava le raccolte con `listCollectionIds`, che richiede
  credenziali di amministratore: sull'emulatore con un token utente risponde 403
  «Metadata operations require admin credentials». Con un account utente
  `migrate_history_v3` non poteva quindi funzionare; in produzione non è stato
  provato, solo l'emulatore dimostra il rifiuto. Ora l'esportazione percorre una
  tabella fissa delle raccolte che il prodotto scrive (`subcollections` in
  `migration_v3.rs`): una raccolta sconosciuta non è né salvata né segnalata.
- **Protezioni dello script.** Sull'account reale ogni modo richiede
  `-AllowReal`; le scritture anche `-Execute`, `-ConfirmUid` uguale all'UID e
  l'app chiusa su questo computer (`app_running` / `app_check_failed`); l'host
  dell'emulatore deve essere locale. I consensi valgono per la singola
  invocazione: `AURACHAT_MIGRATION_*` e `FIRESTORE_EMULATOR_HOST` già presenti
  nell'ambiente sono azzerati per la corsa e ripristinati (`finally`), tranne
  l'host che `firebase emulators:exec` imposta per `_rehearsal`. Un
  `verify-download` con differenze fallisce con `download_verification_failed`
  e i dettagli (uscita 1). Uscite: 0 fatto, 1 errore o rifiuto, 2 `rehearse`
  senza Firebase CLI.
- **Prove** (solo sintetiche, base `2d65af5` più le modifiche non committate):
  `migration_v3::` + `sync::` 43 passati, 0 falliti, 2 ignorati (uscita 0);
  suite lib completa 322 passati, 0 falliti, 18 ignorati (uscita 0);
  `scripts\migration-v3.ps1 rehearse` su emulatore Firestore con
  `firestore.rules` (amministratore e utente con regole, tre prove di due
  migrazioni simultanee con un solo vincitore e `migration_tree_changed` per
  l'altra, isolamento tra utenti, ciclo completo con rifiuto di un backup fuori
  cartella, `verify-download` con conto messaggi alterato che fallisce con
  `download_verification_failed`) uscita 0; `npm test` in `rules-tests` 7/7
  (eseguito prima di questa modifica, regole invariate). I 18 test su Firestore
  finto (`migration_v3/cycle_tests.rs`) coprono messaggi a blocchi e allegati,
  interruzioni di `commit_all` e rilancio, chat con messaggi mancanti o fuori
  indice, un client v2 che salva durante l'esecuzione, rollback dopo scritture v3,
  backup di un altro utente, download che non corrisponde all'account. Quattro
  test con processi finti (`migration_v3/rehearsal.rs`) provano che un controllo
  dell'app fallito (`tasklist`/`pgrep` con errore) blocca la scrittura. Il test
  `desktop/tests/migration-v3-script.ps1` (runner finto, ambiente contaminato)
  passa da 28 controlli falliti su 51 prima della correzione a 51 passati, 0
  falliti dopo.
- **Non verificato.** Il comportamento delle chiamate REST con un account reale
  (inclusa `list_documents` sulle raccolte della tabella fissa); il binario di
  rilascio e i comandi Tauri (lo script esegue la libreria: mancano
  `account_lock`, `running_chats` e `sync::stop`); nessuna atomicità tra PC; il
  backup contiene tutti i messaggi e gli allegati, è tenuto in memoria e lo
  spazio libero non è controllato; `aurachat.db` non viene eliminata dal
  rollback (si azzerano `sync_ready` e `sync_state`).
- **Decisione rimasta all'utente.** Eseguire la migrazione sull'account reale:
  prima `preflight`, poi `migrate` con le conferme e con l'app chiusa su tutti i
  PC. La prova su emulatore usa le regole v3 del repository (`firestore.rules`),
  non pubblicate: l'ordine di pubblicazione delle regole rispetto alla
  migrazione va deciso con [[Firebase - trasporto e push]].

## 2 dicembre 2026 — Super agents: servizi locali e notifiche

Seconda parte di AuraChat v3 (piano, sezioni 3, 6–7 e 9). Codice integrato e
provato con database in memoria e provider finto; nessun agente reale creato e
nessun provider reale chiamato nei test.

- **Dati** (`super_agents.rs`, script aggiunto a `localdb::schemas()`): `agents`,
  `agent_profile_versions`, `agent_memory` con `agent_memory_fts` (FTS5),
  `agent_examples`, `agent_messages`, `agent_tasks`, `agent_timers`,
  `agent_journal`, `agent_mandates`, `agent_follows`, `agent_usage`,
  `agent_idempotency`, `agent_packages` e `grill_nodes`. Tutto resta in
  `aurachat.db`; le chat degli agenti passano dallo store e dall'outbox come le
    altre. Dal 4 dicembre 2026 profili, memoria e configurazione arrivano anche
    agli altri PC (vedi «Super agents e anagrafica su più PC»).
- **Chat fisse.** `{agent_id}-direct` (titolo «{nome}») e `{agent_id}-training`
  («{nome} · Addestramento»); la squadra ha una chat `team_management`
  «Gestisci squadra» con id `team_<uuid>` salvato in `meta.team_chat_id`. Nella
  chat di addestramento risponde AuraChat, senza i permessi né il budget
  dell'agente; registra solo `profile_version`.
- **Identità e organigramma.** Nome, ruolo, sigla di al massimo 2 grafemi
  (predefinita: il primo carattere del nome in maiuscolo), colore `#RRGGBB`
  (predefinito `#8B3FE0`), un solo capo per agente, cicli rifiutati.
  Eliminazione sicura con anteprima: i diretti passano al capo, profilo e
  addestramento vengono rimossi, i permessi `agent:{id}` cancellati; la chat
  diretta resta ma perde `agent_id` (le chat non hanno un flag «archiviata»).
- **Profilo versionato** sempre nel contesto del turno, dopo le istruzioni
  dell'app; memorie ed esempi cercati con FTS5 (scaduti e superati esclusi)
  prima della richiesta. Proposta, applicazione, rifiuto, ripristino e diff.
- **Mandati.** Nascono da un messaggio reale dell'utente (`request_ref`), hanno
  ambito e scadenza (30 giorni se non indicata); i messaggi tra agenti non
  concedono permessi. Un capo non può cambiare regole scritte dall'utente e le
  modifiche al proprio addestramento tornano sempre all'utente. Un mandato di
  progetto vale solo nelle chat di quel progetto.
- **Messaggi e deleghe** con provenienza (`hop`, `chain`): al massimo 6 chiamate
  per turno e 3 passaggi; il quarto diventa la domanda «Vuoi inoltrarlo tu?».
  Un agente in pausa riceve i messaggi ma non avvia turni.
- **Budget, diario e timer.** Il blocco per budget ha motivo `budget`; un turno
  annullato viene conteggiato. I report giornalieri (`daily@HH:MM`) vanno al capo
  o all'utente. Permessi per agente `ask` / `auto` / `full` nell'ambito
  `agent:{id}`: sono un tetto. Finché l'utente non lo imposta vale `full`, cioè
  decide solo il permesso del progetto o delle chat senza progetto; impostato,
  nelle chat si applica il più restrittivo dei due.
- **Interfaccia e modello usano gli stessi servizi**: 32 comandi Tauri
  (`agent_*`, `agents_*`, `team_chat_open`, `set_agent_permission_mode`) e 5
  tool del modello (`manage_agents`, `train_agent`, `message_agent`,
  `ask_agent`, `delegate`). L'attività degli agenti esce con l'evento
  `super-agent-activity`; `agent-activity` resta dei subagenti.
- **Turno avviato da un messaggio di agente.** `hand_to_chat` salva il messaggio
  nella chat prima di avviare il turno, quindi `companion-started` porta
  `keep_count` = messaggi salvati − 1: la UI tiene la cronologia precedente e
  aggiunge il messaggio una sola volta. Senza `keep_count` la card compariva due
  volte finché il turno non finiva (test `desktop\tests\agent-message-start.cjs`).
- **Notifiche.** Un messaggio dell'agente nella sua chat (`post_to_direct_chat`)
  e la fine di un suo turno usano `companion::notify_agent` con nome, sigla e
  colore. Il tipo viene dalla prima scheda: `report`, `question` (domanda,
  mandato, pacchetto, proposta di profilo), `blocked` (dossier o turno fallito),
  altrimenti `message`. La chat di addestramento mantiene la notifica di
  AuraChat. I turni degli agenti passano da `run_chat` e quindi da `live-turn`,
  che aggiorna le finestre di osservazione del telefono (vedi
  [[Companion mobile - Flutter]]).

Verifiche del 2 dicembre 2026 sul ramo di integrazione: suite Rust non ignorata
262 passati, 0 falliti, 16 ignorati (servizi reali o input fisico). Non
verificato: comportamento nell'app avviata, provider reali, notifiche su
telefoni reali.

Correzione della sincronizzazione (stesso giorno): un messaggio diviso in parti
che una riscrittura abbandonata lascia incompleto o con parti di due versioni
rinvia la lettura di quella chat (`history_inconsistent`) invece di bloccare
tutto il pull; la riparazione del lucchetto conserva nella copia di conflitto
ogni messaggio successivo ancora leggibile.

### Domande, piano, addestramento e schede — 2 dicembre 2026

Grafica del prototipo approvato (piano, sezioni 8, 9 e 11).

- **Card di `ask_user`** (`questions.js`, `grill.css`): titolo, giro, passi
  «Q1 · titolo», motivo ridotto a tre righe con «Mostra altro», selettore
  «1 di 2» tra più richieste e tasti 1–9 quando il fuoco è nella card. La
  risposta consigliata parte già selezionata ma non conta come risposta
  finché l'utente non la conferma o la cambia. «Accetta tutte le consigliate»
  riempie le bozze senza inviare; per le scelte multiple le consigliate sono
  separate da ` | `. Il formato inviato al modello non cambia. Il motivo può
  citare la sua fonte con `why_ref`: «Vai al messaggio» apre la chat citata e
  scorre fino al messaggio, evidenziato per un attimo; «Apri tokens.css» apre
  il file del progetto nel pannello. Il backend completa la chat mancante con
  quella che chiede e scarta il riferimento se il messaggio non esiste più o la
  chat è eliminata; nel contesto dell'agente ogni memoria indica chat e indice
  del messaggio di origine, così il modello può citarli.
- **Nodi di decisione** (`grill.rs`): nelle chat di addestramento ogni domanda
  con la sua risposta diventa una riga di `grill_nodes` (stati `open`,
  `decided`, `skipped`, `deferred`, `changed`). Comandi `grill_nodes` e
  `grill_node_update`, evento `grill-changed`.
- **Piano** (`plan.js`): elenco piatto nelle chat normali, raggruppato per
  agente assegnatario nelle chat degli agenti e della squadra.
- **Addestramento** (`training.js`): la chat di addestramento è la vista chat
  comune con due card in più, proposta di profilo (diff, applica, rifiuta) ed
  esercitazione, e i comandi «Interrogami» ed «Esercitazione» nel composer.
- **Schede del pannello laterale** (`grill-panel.js`, dentro `browser.js`):
  «Super agents», «Contesto di X» e «Decisioni di X». La chat di un agente
  apre da sola solo «Contesto di X» (in addestramento prima «Decisioni di X»);
  «Super agents» si apre da solo solo nella chat della squadra. Una scheda
  aperta automaticamente e mai usata si chiude quando si passa a un'altra chat,
  e il pannello torna alla scheda e allo stato lasciati prima. Clic, tasti o
  scorrimento dentro la scheda, oppure sceglierla nella barra, la rendono
  dell'utente e la fanno restare. Le schede aperte dall'utente restano sempre.
  Chiuderne una in una chat impedisce che si riapra lì. Nessun duplicato;
  Ctrl+Shift+T riapre l'ultima chiusa. Le chat normali non aprono il pannello
  da sole. Nel contesto, «Apri chat» e «Addestramento» sono distanziati di 8 px.
  La barra di navigazione dei messaggi (`chat-rail.js`) non è stata toccata.

Scostamenti noti dal prototipo: la card delle domande sta sopra il composer e
non dentro il messaggio dell'agente. Il riquadro «Notifiche sul telefono» del contesto
usa `phone_watch` di `agent_get` (finestra, ora di apertura, chat seguite) e
sparisce alla scadenza.

Verifiche sul ramo di integrazione dopo l'unione: suite Rust 269 passati,
0 falliti, 16 ignorati; test dell'interfaccia 53 eseguiti, falliti solo
`mentions` e `skills`, che falliscono allo stesso modo sulla base.

### Barra laterale, Tutti, impostazioni e revisione grafica — 2 dicembre 2026

Interfaccia dei Super agents (piano, sezioni 3, 5 e 11), costruita sui comandi
`agent_*` e sull'evento `super-agent-activity`.

- **Barra laterale**: «Super agents» parte aperta e si può richiudere. Gli
  aggiornamenti degli agenti non la riaprono. Le tre righe sono trasparenti a
  riposo, con un fondo leggero al passaggio del mouse; la chat selezionata
  resta distinta. «Tutti» e «+» compaiono al passaggio sull'intestazione o
  con il focus da tastiera; su touch restano visibili. Come il «+» di
  «Recenti», che parte chiusa, queste azioni non espandono la sezione.
- **Pagina Tutti**: ricerca per nome o ruolo, filtri Tutti / Attivi / Ti
  aspettano / In pausa, vista elenco e organigramma, pulsante «Gestione
  squadra» per la chat `team_management`.
- **Gestione squadra**: la card mostra le modifiche proposte, con nomi, ruoli,
  responsabili e frequenza dei resoconti. «Applica» e «Rifiuta» agiscono sul
  pacchetto solo se risulta ancora proposto nel database. Dopo la decisione,
  anche riaprendo la chat, la card mostra «Proposta accettata» o «Proposta
  rifiutata» senza i due pulsanti. Se l'applicazione è parziale restano visibili
  gli errori delle singole modifiche. Il testo successivo del modello si può
  leggere aprendo «Commento del modello», senza prendere una decisione.
- **Impostazioni** (pannello a destra): sigla di al massimo 2 grafemi, campo
  hex con selettore colore dell'app e colori più usati, nome, ruolo e profilo;
  modello, capo, resoconti, budget e permessi stanno nel gruppo chiuso «Altre
  impostazioni» (in creazione restano tutti visibili). Pausa, stop, ripresa ed
  eliminazione con anteprima di chi passa a quale capo.
- **Organigramma**: in alto compaiono l'ultimo resoconto inviato a un
  responsabile attuale (incluso l'utente) e il totale delle deleghe in coda o
  in corso. Senza attività i valori sono «Nessuno» e `0`. Le frecce sui singoli
  collegamenti usano gli stessi dati. Nel tab laterale i rami collegano ogni
  responsabile ai suoi riporti e terminano all'ultimo; un filtro non crea
  collegamenti a un responsabile diverso. Il pannello «Posizione in squadra»
  mantiene capo, cadenza dei resoconti, collaboratori e contatti diretti.
- **Chat dell'agente**: la vista chat comune con pillole dei giorni, spunte,
  riga di lavoro «passo N di M» con timer, coda delle attività e riga di stato
  condivisa con la barra laterale e la scheda «Super agents» del pannello.
  Nessun dock del riepilogo nelle chat degli agenti.

Revisione grafica contro le 8 schermate del prototipo approvato, a parità di
viewport (1440×1100), dati e ora: confronti affiancati, misure di stile, stati
di caricamento, vuoto, errore, hover, focus, scorrimento e riduzione del
movimento. Corrette le differenze trovate; restano dichiarati gli scostamenti
della base (barra dei menu, intestazioni e azioni dei messaggi, composer,
pannello) elencati in [[Problemi noti]]. Le notifiche (schermata 8) sono del
sistema operativo: verificate sull'XML del toast e sulle immagini generate, non
fotografate.

### Registro delle sessioni esterne e agente PM — 2 dicembre 2026

Registro in sola lettura delle sessioni di Codex, Claude Code e Copilot CLI
trovate sul computer (`registry.rs`, `registry/`), nelle tabelle `ext_` di
`aurachat.db`. Le righe derivano dai file degli strumenti, che vengono solo
letti: il registro si può cancellare e ricostruire (`ext_registry_rebuild`).
Le trascrizioni si leggono in modo incrementale, solo i byte aggiunti dall'ultima
scansione; stato, errori e limiti d'uso vengono dal parsing, senza modello. Un
watcher guarda le cartelle e scansiona al massimo ogni 5 s dopo una modifica,
più una volta al minuto. Le quote di Copilot sono sempre «sconosciute»
(`verified:false`), mai stimate. `AURACHAT_EXT_REGISTRY=0` spegne tutto.

Comandi: `ext_sessions` (ricerca per testo, strumento, progetto e stato),
`ext_session_dossier`, `ext_quotas`, `ext_registry_rebuild`, `pm_continue`.
Il dossier di ripresa raccoglie richieste, decisioni, lavoro fatto, errori e
file toccati. `pm_continue` lo porta avanti in tre modi: nuova chat AuraChat
nel progetto della sessione, file di passaggio per Claude Code (il comando viene
restituito, non eseguito) oppure attesa fino al ripristino del limite.

Agente PM (`pm.rs`), collegato ai Super agents all'unione:

- un agente diventa PM seguendo `ext:registry` con il tool `follow_chat`,
  ammesso solo quando la richiesta in corso è dell'utente (non di un altro
  agente); segue e smette di seguire con una voce nel diario;
- solo gli agenti che seguono il registro, con il registro acceso, ricevono i
  tool `find_sessions`, `session_dossier`, `set_timer`, `search_chats` e
  `chat_dossier`;
- `search_chats` cerca in tutte le chat AuraChat dell'account (FTS5 di
  `aurachat.db`) e restituisce per ogni risultato il riferimento al messaggio
  (`conversation_id`, `message_index`), più le sessioni esterne; per queste la
  ricerca copre titolo, cartella e il testo recente della conversazione
  (richieste e risposte, gli ultimi 256 KB per sessione, tabella `ext_text`),
  con il passaggio trovato tra parentesi quadre. Le sessioni note solo dal
  database dello strumento e la parte centrale non letta delle trascrizioni
  oltre 8 MB restano cercabili solo per titolo, cartella e richieste;
- `chat_dossier` fa il percorso inverso: riassume ciò che è stato fatto in una
  chat AuraChat (dopo il dossier di partenza, se la chat era stata importata) in
  un file di passaggio per Codex o Claude Code. Lo strumento predefinito è
  quello da cui la chat proviene; il comando viene restituito, non eseguito,
  insieme allo stato verificato del suo limite d'uso;
- quando una sessione si blocca per un limite d'uso, la scansione scrive un
  avviso con la card del dossier nella chat diretta di ogni PM e lo notifica
  con nome e avatar dell'agente;
- quando un limite settimanale verificato (quello che Codex scrive a ogni
  turno) arriva al 90%, ogni PM riceve un solo avviso per finestra, con la
  data di ripristino; le quote sconosciute o scadute non avvisano mai;
- all'inizio di ogni turno in una chat di progetto, se Codex, Claude Code o
  Copilot hanno una sessione in corso sullo stesso progetto o in una sua
  cartella, il contesto del modello lo segnala e gli chiede di avvisarti prima
  di scrivere file, cambiare il repository o usare git;
- i timer di ripresa e attesa stanno in `agent_timers` e li esegue lo
  scheduler degli agenti: se l'agente è in pausa o fermo il timer aspetta, se è
  eliminato il timer viene scartato;
- nel dettaglio dell'agente la riga `ext:registry` diventa l'elenco delle
  sessioni esterne recenti (bloccate, interrotte o in corso negli ultimi 7
  giorni, massimo 5), con strumento e stato.

Quando una scansione cambia delle sessioni (`ext-sessions-changed`), le card
del dossier che le mostrano rileggono lo stato, mentre il contesto dell'agente
nel pannello e l'elenco degli agenti si aggiornano senza perdere quanto
mostrato. Verifiche: suite Rust 296 passati, 0 falliti,
16 ignorati.

### Menzioni @ dei Super agents e consenso per 10 minuti — 2 dicembre 2026

Piano, sezione 12. In ogni chat `@` propone, prima di file e cartelle, la
sezione «Super agents» (gli agenti in pausa sono segnati). Le menzioni restano
nel messaggio, nel campo `mentions` (`[{kind: "agent", agent_id}]`, al massimo
6, ripetizioni unite; una voce di tipo sconosciuto, scritta da una versione più
nuova, viene scartata senza perdere il messaggio) e nel testo diventano
pillole.

- Un messaggio con menzioni non va al modello della chat: ogni agente
  menzionato risponde una volta, nell'ordine, con il proprio profilo, modello e
  budget (`super_agents/mentions.rs`). Riceve gli ultimi 12 messaggi della chat
  (al massimo 6000 caratteri) e le risposte degli agenti precedenti come dati,
  non come istruzioni. In quella risposta non ha tool e non avvia lavoro.
- Ogni risposta è una card `agent_reply` (stato `running`, `answered`,
  `handed_off`, `paused`, `deleted`, `blocked` o `failed`) salvata
  nell'attività del messaggio dell'assistente, con il collegamento alla chat
  diretta dell'agente. I token vanno nei consumi della chat, non nel suo
  contesto.
- Se serve lavoro vero l'agente chiude con `[continua nella mia chat]`: la
  richiesta prosegue nella sua chat diretta come richiesta dell'utente, con i
  permessi dell'agente. Un agente in pausa riceve solo il messaggio, uno oltre
  il budget risulta bloccato. Essere menzionati non concede permessi.
- In coda un messaggio con menzioni non diventa mai guida di un turno in corso:
  «Invia ora» lo porta in testa alla coda.

Consenso a tempo. Per i riferimenti esterni in sola lettura e per l'uso del
computer la card dei permessi offre Rifiuta, Solo questa volta, Consenti per
questa chat e Consenti per 10 minuti (`scope` `once`, `chat_session`,
`ten_minutes`). «Per questa chat» vale finché l'app resta aperta con lo stesso
account; «10 minuti» scade da solo e non accorcia mai un consenso più lungo
già dato. Le altre azioni accettano solo `once`.

Il companion inoltra `mentions` con l'invio dal telefono e ha l'azione in sola
lettura `project_paths` (`{project_id?, query}`), che restituisce i percorsi
per `@` dentro le cartelle autorizzate del progetto.

### Chat di progetto seguite da un agente e revisione dei capi — 3 dicembre 2026

Due percorsi per far lavorare un Super agent su una chat di progetto
(`super_agents/assign.rs`, `review.rs`).

- **Dal progetto (A).** In una chat di un progetto, ancora senza agente, un
  messaggio che menziona un solo agente gli affida la chat da quel turno:
  `agent_id` viene scritto sulla chat e l'agente risponde lì, con il suo
  profilo, modello, budget e permessi. Più agenti diversi nello stesso
  messaggio restano risposte rapide `@` (sezione precedente). Le chat fuori dai
  progetti o già affidate non cambiano; un agente in pausa od oltre il budget
  non riceve la chat.
- **Dall'alto (B).** Si parte dalla chat diretta del capo (es. Rodrigo), che
  delega lungo l'organigramma. L'ultimo agente apre una chat nel progetto con
  `open_project_chat` e la segue; l'attività delegata si sposta su quella chat
  e si chiude alla fine del primo turno. `open_project_chat` non imposta
  `linked_from`.
- **Revisione.** Quando l'agente chiude il lavoro, ogni capo sopra di lui
  rilegge la chat in ordine, mostrato come «sta scrivendo». Approvato: un
  messaggio del capo con la card `review` «Approvato». Da rivedere (al massimo
  3 giri): un messaggio del capo con ruolo utente, «[Revisione di X · giro
  n/3] Da rivedere.» e le correzioni, che l'agente riprende. Esito non chiaro,
  errore o giri esauriti: card «bloccata» con il motivo e una notifica. Un capo
  in pausa od oltre il budget viene saltato e citato. Alla fine l'agente scrive
  la card «Revisione completata» con chi ha approvato e chi è stato saltato, e
  arriva una notifica. Lo stato della revisione è solo in memoria e si perde
  al riavvio dell'app.
- **Rilascio.** `agent_release_chat` toglie l'agente dalla chat, annulla le
  sue attività in corso lì e lo segnala ai capi; con una chat non seguita
  risponde `chat_not_followed`.
- **Interfaccia.** La chat seguita resta nel progetto e in Recenti, con il suo
  titolo, accanto a «Seguita da X · Rilascia». Le intestazioni dei messaggi
  mostrano l'agente e i capi (anche le richieste di correzione), non i
  messaggi dell'utente; dopo il rilascio restano sui messaggi già scritti.
  Il dock del riepilogo resta visibile, il piano non mostra l'intera coda
  dell'agente, e «Contesto di X» si apre come scheda automatica con «Apri
  chat» e «Addestramento». La riga dell'agente nella barra laterale non si
  evidenzia.
- **Contesto dell'agente.** «Chat che segue» e il conteggio dell'agente
  (`agents::detail`, `agent_json`) includono le chat di progetto a lui
  affidate (`conversations.agent_id`), una sola volta anche se le segue pure
  con `follow_chat`; dopo il rilascio spariscono. Dal 7 dicembre 2026 restano
  solo quelle vive: vedi «Dati vecchi dopo la chiusura delle chat».

Verifiche: suite Rust nativa 337 passati, 0 falliti, 18 ignorati; test
dell'interfaccia `agents-follow`, `agents-chat`, `agents-sidebar`,
`agents-cards`, `agents-org`, `agents-roster`, `agents-settings`,
`grill-panel`, `plan-grouping`, `plan`, `activity-panel`,
`sidebar-selection`, `chat-cards`, `mentions` e `usage-panel` passati.

### Tag `#progetto` e anagrafica clienti — 3 dicembre 2026

**Tag `#progetto`.** Nella chat diretta e nell'addestramento di un Super
agent `#` apre l'elenco dei progetti (`mentions.js`), filtrato per qualunque
parola del nome. La scelta diventa un chip `.project-mention`: il testo resta
«#Nome», mentre `mentions` riceve `{kind:"project", project_id}`, al massimo
`MAX_PROJECT_MENTIONS` (3) per messaggio. Il backend (`lib.rs`) scarta i
progetti inesistenti. Nelle chat di progetto e nella chat della squadra `#`
resta testo normale. `runtime::tagged_projects` raccoglie i tag dei messaggi
dell'utente, dal più recente, e `tagged_text` aggiunge al contesto dell'agente
nome, id e ultime 5 chat di ciascun progetto, con l'indicazione di lavorarci
tramite `open_project_chat`. Il primo progetto taggato orienta anche la
ricerca nelle memorie. Un messaggio con tag non viene inserito nel turno in
corso: va in coda.

**Anagrafica clienti** (`super_agents/clients.rs`, tabelle `clients`,
`client_projects`, `client_traits`, `client_watch` in `aurachat.db`). Registra
come si comportano e decidono i clienti, non le singole decisioni né i fatti
dei progetti. Gli aspetti sono quattro: come decide, come comunica, cosa lo
convince, cosa lo irrita. Dal 4 dicembre 2026 le schede passano agli altri PC
dello stesso account, nel Firestore dell'utente (vedi «Super agents e
anagrafica su più PC»); prima restavano solo sul PC che le aveva scritte.

- **Osservatore.** Alla fine di ogni turno operativo di un agente (non
  nell'addestramento) `clients::after_turn` attende 90 secondi di silenzio
  nella chat; un nuovo turno fa ripartire l'attesa. Poi lo stesso agente, con
  il suo modello e il suo budget e in parallelo al lavoro, legge i messaggi
  nuovi oltre il segnalibro `client_watch`. Se tra questi non c'è un
  messaggio dell'utente non fa niente. Ha il prompt `OBSERVER`, che esclude
  l'utente, i colleghi, gli agenti, i dati sensibili e le decisioni, e
  risponde in JSON. `apply` scrive al massimo 5 clienti e 6 osservazioni per
  passaggio e tiene 6 osservazioni attive per aspetto: la più nuova manda in
  pensione la più vecchia, `replaces` corregge una osservazione precisa.
  Collega i clienti solo a progetti esistenti. Un cliente eliminato
  dall'utente non viene ricreato; un collegamento o un testo rimosso non
  ritorna uguale. Alla fine emette `clients-changed`.
- **Contesto.** `clients::context_text` dà all'agente, nel blocco memorie,
  fino a 4 profili (12 osservazioni ciascuno). Prima vengono i clienti dei
  progetti in gioco (quello della chat, poi quelli taggati), poi quelli
  nominati nel messaggio (parole di almeno 4 lettere). Serve a impostare
  proposte e messaggi; l'agente non lo cita al cliente.
- **Comandi.** `clients_list`, `client_create` (nome e ruolo, aggiunta a
  mano; `created_by` vuoto), `client_update` (nome e ruolo), `client_delete`,
  `client_trait_delete`, `client_unlink`. Creazione e modifica rifiutano con
  `invalid_name` il nome vuoto e con `client_exists` quello di un altro
  cliente attivo (maiuscole ignorate); il nome di un cliente eliminato torna
  libero. Il cliente aggiunto a mano viene poi trovato per nome dagli agenti,
  che gli collegano progetti e osservazioni.
- **Interfaccia.** Pagina Super agents, terza vista «Clienti» (`agents.js`,
  icona `contact`). La barra mostra una nota al posto dei filtri; il pulsante
  principale diventa «Nuovo cliente» e apre il pannello di creazione (Nome,
  Ruolo, «Aggiungi cliente» o Invio, Esc chiude). Dopo la creazione si apre il
  profilo del nuovo cliente. I progetti non si collegano a mano. La ricerca
  trova nome, ruolo e nome del progetto. Ogni riga
  mostra iniziali, nome, ruolo, l'osservazione più recente, i progetti, il
  numero di osservazioni e l'ultimo aggiornamento. «N nuove» conta le
  osservazioni arrivate dopo l'ultima uscita dalla vista
  (`aurachat.clientsSeenAt`). Il pannello «Profilo cliente» permette di
  modificare nome e ruolo, salvati a ogni modifica o con Invio. Mostra le
  osservazioni per aspetto, con esempio, autore ed eliminazione singola, i
  progetti con «Scollega» e «Elimina cliente» con conferma. Esc chiude la
  conferma e poi il pannello. `clients-changed` aggiorna la lista senza
  chiudere il profilo aperto.

Verifiche: test Rust `super_agents` 35/35, suite nativa 339 passati; test
dell'interfaccia `agents-clients` (nuovo), `agents-project-tag` (nuovo),
`agents-cards`, `agents-chat`, `agents-follow`, `agents-org`, `agents-roster`,
`agents-settings`, `agents-sidebar`, `mentions`, `composer-paste`,
`grill-panel` e `ui-smoke` passati.

### Controlli programmati e immagine dell'avatar — 3 dicembre 2026

**Perché Rodrigo si fermava.** Il `set_timer` del PM (`pm_wait`) scatta una
volta sola e pubblica un promemoria fisso: non risveglia l'agente, quindi un
«aggiornami ogni 5 minuti» si fermava dopo il primo giro.

**Controlli programmati** (`super_agents/checks.rs`, tabella dei timer
esistente con `kind = "check"`). Ogni Super agent ha due tool:

- `schedule_check {instruction, in_minutes | every_minutes, times?,
  for_minutes?}`. Con solo `in_minutes` il controllo è unico («dimmi com'è tra
  mezz'ora»). Con `every_minutes` è periodico e si ferma dopo `times` giri
  (1–500) o dopo `for_minutes` (predefinito 240 minuti). Ogni valore in minuti
  va da 1 a 1440 e l'istruzione è lunga al massimo 2000 caratteri.
- `cancel_check {check_id?}` ferma il controllo indicato; senza id ferma
  tutti i controlli dell'agente in quella chat.

Solo una richiesta dell'utente può creare controlli: un messaggio di un altro
agente non ne crea. Dal 7 dicembre un controllo unico può programmare il
successivo (sezione «Super agents con accesso completo»). Ogni agente ne ha al massimo
5 attivi. Allo scatto (`timers::fire`) l'agente esegue davvero un turno con
l'istruzione e risponde nella sua chat. Se l'agente è occupato, in pausa o
fuori budget, un controllo unico riprova ogni minuto per al massimo 24 ore;
uno periodico salta al giro successivo. Lo scheduler gira ogni 30 secondi
anche con la finestra ridotta a icona. Manca un pulsante di stop: si chiede
all'agente di fermarlo o lo si mette in pausa.

**Immagine dell'avatar.** Il campo «Immagine (URL)» nelle impostazioni
dell'agente salva `avatar_url` (`agent_update` / `agent_create`).
`validate::avatar_url` accetta solo `http(s)://` con un host, al massimo 2048
byte, senza spazi né caratteri di controllo; altrimenti l'errore è
`invalid_avatar_url`. Un valore vuoto o null lo cancella. Nei database esistenti
la colonna viene aggiunta all'avvio da `localdb::ADDED_COLUMNS` (`ALTER TABLE
… ADD COLUMN` se manca). `agentAvatar` (`agent-kit.js`) disegna un `<img>`
sopra la sigla: se l'immagine non si carica viene rimosso e torna la sigla sul
colore. `identity_doc` porta `avatar_url` ai telefoni, dove `AgentAvatar`
(`mobile/lib/agent_avatar.dart`) fa lo stesso con `Image.network`. Restano con
la sigla le notifiche native, le icone PNG delle notifiche e le schede di
agenti eliminati.

Verifiche: test Rust `super_agents` 37/37, suite nativa 341 passati senza
warning; test dell'interfaccia `agents-settings` (URL non valido, immagine,
ripiego sulla sigla, cancellazione) e le altre suite agenti, `grill-panel` e
`ui-smoke` passati; mobile `flutter analyze` pulito e 151 test passati.

### Orario per i Super agent — 3 dicembre 2026

Un Super agent cercava l'ora con computer use e screenshot. Ora ogni turno con
runtime riceve accanto alla richiesta una nota di sistema (`llm::clock_note`)
con data, ora e fuso del PC all'inizio del turno, per esempio «Thursday 3
December 2026, 09:05 (UTC+01:00)», e l'indicazione di non leggere l'ora dallo
schermo. La nota sta vicino all'ultimo messaggio dell'utente e non in cima,
così il prefisso in cache del prompt resta uguale da un turno all'altro.
`schedule_check` accetta anche `at`: «HH:MM» (oggi, o domani se l'ora è già
passata) oppure «YYYY-MM-DD HH:MM», entro 24 ore, al posto di `in_minutes`.

### Sessioni giornaliere della chat diretta — 3 dicembre 2026

La chat diretta di un Super agent (`{agent}-direct`) resta una sola chat, ma
viene divisa in sessioni (`super_agents/sessions.rs`). Le chat di
addestramento, di team e di progetto seguite non vengono divise. Una sessione
nuova inizia:

- quando cambia il giorno locale, se il messaggio è dell'utente o arriva almeno
  30 minuti dopo il precedente (una risposta che supera la mezzanotte resta nel
  suo turno);
- dopo un messaggio che porta `{kind:"session", action:"close"}` in
  `activity`;
- quando la sessione è piena: dal 7 dicembre 2026 si chiude da sola a fine
  turno (`auto: true`, vedi la sezione del 7 dicembre).

**Chiudi sessione.** Il chip nell'intestazione chiama `agent_close_session`.
Dal telefono si usa l'azione companion `close_session`. Il comando aggiunge
l'evento di chiusura all'ultimo messaggio e rifiuta `chat_in_progress`.
Chiudere due volte non cambia nulla. Quando la colonna dell'agente è aperta e
l'intestazione è stretta, il chip mostra solo l'icona.

**Al modello.** Le sessioni precedenti arrivano come un unico riassunto
(`compaction::session_history`, `reason:"session"`), salvato come una
compattazione; seguono i messaggi della sessione corrente. Così la richiesta
non cresce con la chat. Il costo del riassunto è contato nel turno
(`summary_usage`).

**Consumo per sessione.** Ogni turno salva sull'ultimo messaggio l'evento
`{kind:"usage", at, prompt_tokens, completion_tokens, total_tokens, cost_usd,
requests}` (`sessions::usage_event`, senza le righe per modello). L'interfaccia
somma gli eventi della sessione mostrata. Durante un turno in corso salta gli
eventi successivi al suo inizio, perché li copre già il consumo live.

**Interfaccia desktop** (`agents.js`, `foldSessions`):

- **Card delle sessioni precedenti.** Ogni sessione precedente diventa una
  card nel testo, posta dove la sessione inizia, che scorre con i messaggi:
  per vedere i giorni prima si torna indietro con lo scroll.
- **Contenuto della card.** Titolo con il giorno («29 novembre»; «Oggi»), con
  « · 10:00–10:04» se nello stesso giorno ci sono più sessioni. Poi il numero di
  messaggi, il consumo e la prima frase dell'utente.
- **Apertura.** Un clic mostra solo quella sessione, dall'inizio, con una
  barra fissa in alto: «Torna alla chat», il titolo e il consumo.
- **Indicatore consumi.** In alto mostra sempre la sessione visibile («Questa
  sessione · titolo», poi «Questa chat»).
- **Chiusura della vista.** Un nuovo messaggio dell'utente chiude la vista
  della sessione aperta.
- **Cosa resta fuori dalla vista aperta.** Card di lavoro, coda e
  streaming della sessione corrente; il rail delle chat lunghe ignora i
  messaggi piegati.

Verifiche: test Rust `sessions` (divisione per giorno, fuso, chiusura, evento
consumo), nuova suite `agents-sessions.cjs` (card in linea, apertura, consumo,
ritorno, chiusura, nuovo messaggio, chat normale non divisa) e
`agents-chat.cjs` adattata. Regressione completa: suite Rust nativa 346
passati, 0 falliti, 18 ignorati; 62 suite UI su 62 passate (`terminal.cjs`
gira solo tramite `browser_terminal_fixture`).

### Profili, selettori e notifiche dei Super agents — 3 dicembre 2026

Il ruolo resta una descrizione; i nuovi tag indicano gli ambiti di lavoro
(massimo 12, di 40 caratteri ciascuno, senza duplicati). Si possono impostare
nel profilo o proporre durante la creazione e gestione della squadra.
`agents::known_projects` ricava fino a 6 progetti recenti da chat seguite,
compiti e memorie: sono esperienza pregressa, non assegnazioni. Il contesto
del modello include ruolo, tag e progetti dei colleghi contattabili
(capo, riporti diretti e pari), senza doverli interrogare uno per uno.

«Riporta a», «Resoconti», modello e permessi usano il selettore custom
`picker()` di `agents.js`: menu contenuto nella finestra, navigazione da
tastiera e stato selezionato. Nessun bordo viola all'apertura.

Un limite `agent:{id}` non ancora impostato non forza più Ask: vale il
permesso della chat o del progetto. Un limite esplicito dell'agente resta
applicato insieme a quello della chat, scegliendo il più restrittivo;
organigramma e deleghe non trasferiscono autorizzazioni.

Le notifiche di fine turno dei sottoposti sono soppresse quando rispondono
a una catena avviata da un altro agente; una richiesta diretta dell'utente
continua a notificare. Le notifiche desktop Windows usano l'immagine
`avatar_url` quando disponibile, con ripiego sulla sigla.

### Card compatte per i messaggi dei Super agents — 3 dicembre 2026

I messaggi utente scritti da un agente vengono mostrati come card compatte,
invece che come normali bubble: intestazione con avatar, nome, orario e
categoria; contenuto Markdown preservato. `agents.js` riconosce i messaggi
incorniciati da `messages.rs::framed` e i formati di revisione, compito aperto
e controllo programmato, rimuovendo la coda tecnica destinata al modello.
I report mostrano il titolo del compito separato dal testo. I contenuti lunghi
si aprono su richiesta con «Mostra tutto»; le conversazioni tra agenti usano
lo stesso trattamento.

Le risposte a messaggi, richieste, compiti delegati e permessi riportano a chi
sono destinate. Se lunghe restano piegate con «Risposta riportata a X» e
«Mostra tutta la risposta». Le risposte ai report, alle revisioni, ai controlli
programmati e ai compiti aperti restano invece rivolte all'utente; in
particolare la revisione in una chat di progetto seguita non viene attribuita
al capo come delega. I testi di interfaccia sono localizzati in italiano e
inglese; nessuna modifica a persistenza o schema.

Verifica: `agents-follow.cjs` copre richiesta delegata con lista Markdown,
report fallito, intestazioni tecniche nascoste, espansione della card e della
risposta; `agents-cards.cjs` copre il thread. Screenshot controllati. Dopo
l'ultimo aggiustamento CSS le due suite mirate passano; passano anche tutte le
15 suite UI di regressione eseguite (`agents-*.cjs`, `chat-reading.cjs`,
`chat-tools.cjs`, `ui-smoke.cjs`, `permissions.cjs`, `usage-panel.cjs`).

### Dashboard e consumi del desktop — 4 dicembre 2026

Dopo accesso e configurazione la Dashboard apre tre elenchi: attività in
corso, agenti attivi e chat in esecuzione su questo PC. Un collegamento a una
chat ha precedenza. Token e costo stimato hanno due grafici giornalieri e
una tabella, filtrabili per progetto, agente e periodo (7/30/90 giorni).
`desktop/src-tauri/src/usage.rs:9` definisce `daily_usage`: un aggregato
per giorno locale, endpoint, modello, progetto e agente, nel DB dell'account.
Si contano le risposte del provider, incluse le operazioni accessorie, senza
ricostruire il passato dai totali delle chat. Il registro conserva 90 giorni:
«non registrato», costo sconosciuto e zero sono tre casi distinti. Non è un
estratto conto del provider né un totale condiviso tra PC.

Il telefono legge la stessa Dashboard con l'azione companion `dashboard`
(`desktop/src-tauri/src/companion.rs:1187`) e `RELAY_PROTOCOL` sale a 12
(`companion.rs:69`). La risposta contiene `usage::dashboard`
(`usage.rs:118`: oggi, primo giorno registrato, righe del registro e chat in
esecuzione) e solo gli obiettivi attivi o con una delega attiva, ridotti a
id, titolo, stato, progetto, agente, conversazione e figlie
(`companion.rs:1404`). Progetti, chat e agenti non vengono ripetuti: il
telefono li ha già da Firestore. `dashboard_usage` e `agent_tasks_list`
condividono le stesse funzioni (`usage.rs:128`,
`super_agents/commands.rs:60`). Lato mobile: [[Companion mobile - Flutter]].

### Attività: obiettivi, deleghe e revisione umana

`super_agents/tasks.rs` estende gli `agent_tasks` esistenti, senza un secondo
database di attività. La migrazione additiva introduce `parent_id`, `source_ref`,
`review`, `revision`, `plan`, `activity`, `result` e `reviewed_at`, oltre alla
cronologia `agent_task_events`. La persistenza rimane nel SQLite dell'account;
non viene aggiunta una sincronizzazione cloud dei task.

L'obiettivo nasce da una richiesta reale quando l'agente pianifica, delega o
avvia il lavoro in un progetto. `messages.rs`, `runtime.rs`, `llm.rs` e il
dispatcher degli strumenti registrano avvio, checklist, attività, attese,
spostamenti nel progetto e consegna. Piani e azioni vengono associati solo a
un incarico univoco nella chat, mai copiati sugli altri task dell'agente.
Le deleghe sono figlie dell'obiettivo; la lista espone solo le radici e il
dettaglio contiene la famiglia e la cronologia.

Lo stato di esecuzione resta distinto dalla revisione: `done` significa
consegnato, non accettato. Solo `review=accepted` porta in **Completate**.
Checklist incomplete o deleghe ancora aperte impediscono la consegna;
fallimenti e annullamenti rimangono riconoscibili. **Apri chat** sulla consegna
seleziona l'obiettivo da correggere, anche se la diretta ne contiene più di
uno. Senza selezione, un nuovo turno umano riprende l'ultima consegna non
accettata se non c'è già lavoro attivo, ma solo nella sessione corrente della
chat diretta: dopo «Chiudi sessione» parte un obiettivo nuovo. `task_update` con `new_task:true`
distingue una nuova richiesta: non sostituisce il risultato precedente.

**Aggiungi attività** accetta titolo, descrizione, progetto e agente (solo il
titolo è obbligatorio). Senza agente resta in **Da fare**. Gli obiettivi
generati ricevono titolo fino a 60 caratteri e stima dal modello selezionato;
quelli manuali mantengono il titolo dell'utente e vengono stimati alla presa
in carico. Il tempo effettivo non include attese, intervalli a PC spento
o due volte lo stesso intervallo se due figlie lavorano in parallelo.

`agent_tasks_list` e `agent_task_get` leggono Board e dettaglio. Le azioni
utente sono `agent_task_add`, `agent_task_assign`, `agent_task_anchor`,
`agent_task_resume`, `agent_task_complete` e `agent_task_delete`. Solo
**Completato** accetta la revisione mostrata. Gli interrotti attendono
**Riprendi**. Dopo sette giorni dall'accettazione si applica la stessa
cancellazione del pulsante **Elimina**: famiglia ed eventi del task e chat
di lavoro nascoste collegate, mai chat di origine, personali o rilasciate.
Vedi `desktop/src-tauri/src/super_agents/tasks.rs:206`, `:522`, `:662` e `:728`.
`agent-tasks-changed`, `agents-changed` e `companion-updated` aggiornano la UI.
Richieste asincrone e bozze sono isolate per account.

`agent-tasks.js` / `agent-tasks.css` implementano sidebar, Board, elenco,
ricerca e filtri. Le quattro colonne non accettano trascinamento. Un'attività
che richiede una risposta può comparire in **Da verificare** ma non può essere
accettata come se fosse già consegnata.
`agentAvatar` conserva gradienti, sigle e foto reali; anello e indicatore di
attesa dipendono dall'attività dell'incarico, non dall'attività globale.
Il drawer modale si sovrappone da destra, preservando scroll, bozza, focus e tab.
I conflitti di revisione richiedono una rilettura esplicita prima di inviare.

### Pulizia proposta dagli agenti

È un flusso distinto dalla rimozione di un'attività completata. Le chat
aperte con `open_project_chat` vengono salvate con `origin='agent'`, `task_id`
e la propria esecuzione nella stessa transazione
(`desktop/src-tauri/src/super_agents/tools.rs:346`). Spariscono da Progetti e
Recenti; mentre sono attive compaiono sotto l'agente e dopo la consegna restano
apribili dalla card in chat e dal dettaglio dell'attività. Le chat dell'utente
affidate con `@` restano al loro posto.

`super_agents/project_chats.rs` aggiunge `list_project_chats` (pagine di 50,
con indicazione dei task e dello stato occupato) e `delete_project_chats`.
Non esiste un archivio ripristinabile: la risposta di discovery espone
`archive_supported:false` e il consenso parla di cancellazione.

La proposta contiene 1–20 ID dello stesso progetto. Sono rifiutate chat
correnti, speciali o con turni/task ancora attivi. `Selection` fissa progetto,
titoli, revisioni, timestamp e agente delle chat. Il consenso è sempre umano e
singolo, anche in Full; non può essere sostituito dal reviewer automatico o
da una concessione per tutta la sessione.

Dopo l'approvazione vengono ricontrollati esecuzione, account, selezione e
attività sotto i lock di salvataggio e dei turni. La transazione fallisce
integralmente se un bersaglio è cambiato. Si riusa
`store::tombstone_conversation`, con rimozione dei messaggi/FTS e outbox;
i seguiti vengono fermati, i timer relativi rimossi e cache/riferimenti
aggiornati. Nessun file del progetto viene cancellato. `permissions.js` e
`mobile/lib/consent_card.dart` mostrano l'elenco esatto e l'avviso irreversibile.

Le verifiche usano DB temporanei e fixture: test Rust `super_agents`,
`localdb`, `approvals`; UI `agents-tasks.cjs` per flussi live, revisione,
isolamento, avatar, hover/tastiera, errori e scroll reale; widget Flutter
`mentions_test.dart` per il consenso mobile. Non è una prova con provider
reale né una nuova installazione PROD.

## 4 dicembre 2026 — Super agents e anagrafica su più PC

Su un secondo PC con lo stesso account comparivano progetti e chat, ma non i
Super agents né l'anagrafica clienti: la sincronizzazione v3 copiava solo
`projects` e `conversations`, e l'identità in `users/{uid}/agents/{id}` serve
solo ai telefoni.

- **Cosa passa** (`sync/rows.rs`): `agents` (senza `activity`, `unread`,
  `last_used_at`, `remote_update_time`), `agent_profile_versions`,
  `agent_examples`, `agent_memory` (senza `fts_rowid`), `agent_mandates`,
  `agent_follows`, `agent_packages`, `grill_nodes`, `clients`,
  `client_projects`, `client_traits`, `client_watch`.
- **Cosa resta su ogni PC:** Board (`agent_tasks` ed eventi), timer e report,
  `agent_messages`, journal, consumo del budget, idempotenza e registro. Così
  niente di programmato parte due volte.
- **Invio.** Trigger `TEMP` installati a ogni apertura di `aurachat.db` (lo
  schema del file non cambia) accodano `row:{tabella}:{pk JSON}` nell'`outbox`
  a ogni inserimento, modifica di una colonna sincronizzata o cancellazione.
  Il task di sync scrive `users/{uid}/rows/{tabella}-{sha256(pk)[..32]}` con
  `{table, pk, row, deleted}` e `synced_at` all'ora del server; una riga
  cancellata diventa un marcatore che resta. Le righe sopra 900 KB non partono.
  Alla prima apertura della nuova versione (`meta.rows_sync_v1`) tutte le righe
  esistenti vengono accodate una volta.
- **Ricezione.** Pull a delta con il cursore `cursor:rows`, con i trigger
  spenti (`sync_applying`). Una modifica locale non ancora inviata vince; un
  documento invalido viene saltato senza fermare gli altri. La memoria
  aggiorna anche `agent_memory_fts`. Poi la UI riceve `agents-changed` o
  `clients-changed`.
- **Privacy.** Le schede clienti ora stanno nel Firestore dell'utente; le
  regole esistenti (`users/{uid}/{collection}/**` solo al proprietario) le
  coprono senza modifiche.
- **Limiti accettati.** Due PC che creano lo stesso cliente con lo stesso nome
  producono due schede; una versione di profilo con lo stesso numero già
  presente viene saltata. Servono la nuova versione su entrambi i PC.

Test Rust `sync::tests::agents_and_clients_reach_the_other_computer` e
`rows_written_before_the_upgrade_are_sent_once` sul Firestore finto; suite lib
378 passati, 0 falliti. Non provato con due PC reali.

## 7 dicembre 2026 — Super agents con accesso completo, controlli in secondi e Chrome

**Accesso completo.** Un Super agent non riusciva a creare una cartella sul
Desktop e un progetto legato a essa, e le chat che apriva chiedevano permessi.

- `permissions::Execution::mode`: per un Super agent vale solo il suo modo
  `agent:{id}`, Full finché l'utente non lo limita, in ogni chat in cui lavora e
  qualunque sia il modo del progetto. Prima valeva il più restrittivo tra agente
  e progetto. La scheda dell'agente (`agent_get`) mostra lo stesso valore.
- In Full, senza cartelle autorizzate, i tool sui file partono dalla home
  dell'utente (`USERPROFILE` o `HOME`), anche nella chat diretta senza progetto,
  e `project_files::validate_root` non chiede il consenso per le cartelle. La
  home non conta come lavoro concorrente in `pm::concurrent_note`.
- Nuovo tool `create_project {name, folder}` (`super_agents/tools.rs`): crea la
  cartella se manca (percorso assoluto), la lega a un nuovo progetto con il
  consenso cartella di questo PC e restituisce l'id; poi l'agente ci lavora con
  `open_project_chat`. Il nome è unico e lungo al massimo 80 caratteri. Passa
  prima dal modo dell'agente: in Full non chiede nulla.
- `chat_links::place`: la chat che una chat di progetto di un Super agent apre
  resta dello stesso agente (`agent_id`), con il suo accesso.

**Controlli in secondi e a catena** (`super_agents/checks.rs`).
`schedule_check` accetta `in_seconds` (1–86400), sommato a `in_minutes`: 1 e 30
fanno un minuto e mezzo; il totale resta entro 24 ore. Lo scheduler gira ogni
30 secondi, quindi lo scatto arriva entro circa 30 secondi dall'ora prevista.
Un controllo unico può ora programmare il successivo (`from_agent` uguale
all'agente stesso): il caso «video da 37 minuti, poi uno da 9» diventa una
catena di controlli unici invece di un periodico fisso. I messaggi di altri
agenti continuano a non poterne creare. L'ora del primo scatto riporta anche i
secondi.

**Chrome dell'utente** (`chrome.rs`, `desktop/chrome-extension`). Il computer
use si bloccava sulle pagine di Chrome; ora l'agente usa direttamente le schede.

- Estensione MV3 con id fisso `enndhaigbgoimlppaglachogggccefeh` (dalla chiave
  nel manifest), anche per Edge e Brave. Si collega a `ws://127.0.0.1:47621`;
  il bridge accetta solo quell'Origin, quindi le pagine web non possono
  collegarsi. Un collegamento per profilo del browser.
- Tool `list_chrome_tabs`, `open_chrome_tab`, `read_chrome_tab`,
  `interact_chrome_tab` (click, type, scroll, press, back, forward, reload,
  activate, close), nelle chat con runtime accanto ai tool del browser interno.
  Lavorano in background con `chrome.debugger` solo sulle schede indicate, anche
  più di una: l'utente continua a usare il PC e l'agente usa i siti dove
  l'utente ha già fatto l'accesso. Gli elementi sono numerati dall'ultima
  lettura. `computer::GUIDANCE` dice di non pilotare il browser con il computer
  use.
- Nessuna domanda: installare l'estensione è il consenso. Restano i controlli
  di turno annullato e di account (`active`). Per fermare l'agente: «Annulla»
  sulla barra di debug di Chrome, che mette in pausa fino a «Riprendi» nel
  popup, oppure rimuovere l'estensione. Browser interno e computer use sulle
  altre app non cambiano: in Ask e Auto chiedono, in Full no.
- Installazione da Impostazioni → MCP, «Installa in Chrome» (`chrome_install`):
  all'avvio AuraChat scrive i file in `chrome-extension` nella cartella dati
  locale dell'app; il pulsante apre una nuova finestra di Chrome (o Edge,
  Brave), copia `chrome://extensions` negli appunti e mostra la cartella.
  L'utente incolla l'indirizzo, attiva Modalità sviluppatore e trascina la
  cartella. Chrome ignora gli indirizzi `chrome://` passati da riga di comando
  e dalla versione 137 anche `--load-extension`; l'installazione in un clic
  richiede il Chrome Web Store. Lo stato si aggiorna ogni 2 secondi fino a
  «Collegato».
- Aggiornamento: al collegamento l'estensione manda la sua versione; se è
  diversa da quella del manifest incorporato, AuraChat manda `update` e
  l'estensione si ricarica una sola volta dalla cartella
  (`chrome.runtime.reload`, guardia in `storage.local`). **Quando cambia
  l'estensione va alzata la `version` del manifest.**

All'avvio il titolo della Dashboard riceve il focus per i lettori di schermo
e mostrava l'anello di focus finché non si cliccava altrove: i titoli `h1` e
`h2` con `tabindex="-1"` ora non hanno contorno (`styles.css`).

Verifiche: suite nativa 382 passati, 18 ignorati, inclusi i test `chrome::`
(Origin, collegamento, messaggio di aggiornamento) e quelli dei controlli con
secondi. Prove dal vivo su Chromium di Playwright: tool sulle schede,
ricaricamento dell'estensione alla nuova versione, nuova finestra; anello di
focus riprodotto e corretto in Chromium headless. Non provati Chrome, Edge e
Brave ufficiali, il trascinamento della cartella e il Mac.

### Sessioni che si chiudono da sole, terminali impilati e dati vecchi — 7 dicembre 2026

**Chiusura automatica della sessione.** Una chat diretta da circa 80 milioni di
token aveva cominciato ad allucinare dopo 50–60 milioni; una da circa 40
milioni no. A fine turno (`lib.rs`, `chat_inner`)
`sessions::close_if_full` chiude la sessione della chat diretta quando i suoi
messaggi salvati superano `FULL_TOKENS = 40_000` token stimati
(`llm::history_tokens`, 3,5 byte per token, come la stima di `run`). L'evento
è quello di «Chiudi sessione» con `auto: true`; il turno successivo parte dal
riassunto delle sessioni precedenti. La compattazione delle chat normali non
cambia. Nell'interfaccia (`agents.js`, `agent_sessions.dart`) la chiusura
automatica lascia in vista l'ultima risposta fino al messaggio successivo; la
chiusura a mano piega subito.

**Terminali impilati** (`chat-progress.js`, `activity.css`). I comandi finiti
tra due pezzi di testo dello stesso turno, se sono almeno due, diventano una
sola card `.turn-shells` con i bordi delle card dietro (fino a due),
«N comandi», l'ultimo comando e «N con errore». Aperta, elenca i terminali,
ciascuno chiuso e apribile da solo. La lista `.turn-shells__list` è una griglia
a una colonna `minmax(0,1fr)`: senza, un comando lungo la allargava oltre la
colonna della chat invece di troncarsi con «…». I comandi in corso restano fuori con
l'output live; un comando fallito non resta più aperto da solo.

**Dati vecchi dopo la chiusura delle chat.** Con tutte le chat chiuse, la chat
diretta di Rodrigo mostrava ancora una card «Docx Pegaso · passo 2 di 12» in
caricamento e «segue 5 chat».

- `tasks::in_review` riprende una consegna non accettata solo se aggiornata
  dopo l'inizio della sessione corrente (`session_start`: primo messaggio dopo
  l'ultima chiusura per `seq`, ora se non ce ne sono ancora, 0 per una chat mai
  chiusa). Prima il primo messaggio dopo «Chiudi sessione» riapriva
  l'obiettivo della sessione precedente e il nuovo lavoro finiva lì. «Apri
  chat» su una consegna resta valido anche tra sessioni.
- `plan.js` `planItems()` legge il piano salvato solo dalla sessione corrente
  (`saAgents.sessionStart()`): dopo una chiusura a mano piano e card spariscono.
- «Chat che segue» e il conteggio (`agents.rs`, `FOLLOWED`) elencano le chat con
  un'attività in coda o in corso, più quelle seguite con `follow_chat` o
  affidate con `@`, purché toccate oggi (dalla mezzanotte locale,
  `local_midnight`). Le chat aperte dall'agente stesso restano solo finché ci
  lavora.

Non coperto: una sessione nata dal cambio di giorno non blocca la ripresa
della consegna precedente. Il conteggio nella nota di eliminazione
dell'agente usa la stessa regola. Verifiche: test nativi `super_agents` 63
passati (ripresa dopo la chiusura, chat seguite, chiusura automatica);
`agents-sessions`, `plan`, `plan-grouping`, `agents-follow`,
`agents-sidebar`, `agents-chat`, `chat-progress`, `grill-panel` e il test
Flutter `agent_sessions_test` passati; query provate su una copia del
database reale.

### Puntatore virtuale nel browser interno — 7 dicembre 2026

Il modello non trovava o non riusciva a cliccare i controlli fatti con un `div`
(per esempio i radio dei quiz di Pegaso): il `click()` sintetico di `agent.js`
ha `isTrusted` falso e molti siti lo ignorano. Ora agisce come un mouse vero,
ma solo dentro la scheda e senza computer use.

- `interact_browser_tab` accetta `x` e `y` (pixel della pagina, gli stessi
  dello screenshot) per `click`, `scroll` e la nuova azione `move` (hover).
  L'input passa dal protocollo DevTools di WebView2 (`Input.dispatchMouseEvent`
  con `CallDevToolsProtocolMethod`, `cdp` in `browser.rs`): gli eventi sono
  attendibili e arrivano solo a quella pagina; cursore e tastiera del PC non si
  muovono. `point` in `agent.js` limita le coordinate alla pagina. Con
  `element` clic e scroll restano quelli di prima.
- `read_browser_tab` con `screenshot` funziona anche con la scheda in
  background e non apre più il pannello. Restituisce `viewport` (misure CSS) e
  l'immagine è ridotta a quella misura, così i suoi pixel sono le `x`/`y` da
  passare (oltre 1600 px resta ridotta e va scalata). La `GUIDANCE` dice di
  usare screenshot e coordinate quando un controllo manca dall'elenco o ignora
  il clic.
- Background: con un WebView2 nascosto `mouseMoved`, la rotella e ogni cattura
  (CDP e CapturePreview) non rispondono, mentre una pagina mostrata fuori dalla
  finestra funziona. `wake` mostra la scheda a x = −larghezza −100, invisibile,
  per il tempo dell'azione; `rest` la nasconde di nuovo se intanto l'utente non
  l'ha portata in vista. Il mutex asincrono `Browser.placing` serializza questi
  passaggi con `browser_bounds`, così un risveglio non sposta la scheda che
  l'utente sta guardando.
- Puntatore disegnato: `<aurachat-cursor>` con shadow root chiuso e
  `pointer-events:none`, freccia che scivola sul punto in 0,3 s e anello viola
  al clic; rispetta la riduzione del movimento, sparisce prima di uno
  screenshot e dopo 30 s di inattività. Compare anche sui clic per numero di
  elemento. Prima dell'input il backend aspetta 320 ms, perché l'utente veda
  dove il modello clicca. Etichetta di avanzamento «Movimento del puntatore».

Limiti: niente bridge Chrome, digitazione per coordinate, tasti come input
reale, tasto destro o doppio clic. Un clic vero su un link `target=_blank` apre
una scheda dell'utente non condivisa. Se l'utente cambia scheda proprio durante
l'azione, la scheda risvegliata torna nascosta e il comando può scadere dopo
15 s. Verifiche: test dal vivo `browser::agent::native_test`
(`pointer_fixture.rs`, `--ignored`) su una scheda nascosta, con un radio `div`
che si seleziona solo con un clic attendibile, coordinate limitate, scroll,
scheda rimasta nascosta e screenshot 600×400 con il radio verde; test
`browser::` 17 passati; `browser-agent-script.cjs`, `chat-progress` e
`ui-smoke` passati. Non provati il sito Pegaso reale e la finestra ridotta a
icona.

### Catena di controlli che non si spezza — 8 dicembre 2026

**Il bug.** Una notte Rodrigo stava guardando 42 video di un corso con una
catena di controlli unici: ogni controllo, allo scatto, programmava il
successivo. Il quarto controllo (~02:47) non è mai arrivato e la catena si è
fermata fino al mattino. La causa sta in `timers::fire`: la riga del controllo
veniva cancellata da `checks::take` *prima* della consegna, e la consegna
(`messages::hand_to_chat`) girava in un task asincrono il cui errore finiva
solo in `eprintln!`. Se la consegna non riusciva — `login_required`, chat non
più dell'agente, chat occupata per un'ora — il controllo era già perso e
nessuno riprovava: un punto di fallimento silenzioso per ogni anello della
catena.

**Consegna confermata** (`super_agents/checks.rs`, `super_agents/timers.rs`).
La riga del controllo resta nel database finché il turno è davvero nella chat:

- `take` non cancella più il controllo che non ha un giro successivo (unico, o
  ultimo giro di un periodico): lo marca `awaiting` e sposta `next_run_at` di
  un minuto.
- `checks::done` cancella la riga quando `hand_to_chat` è riuscito;
  `checks::failed` lascia la riga al prossimo giro e scrive il motivo in
  `last_error`. Quindi una consegna fallita riprova ogni minuto, entro le 24
  ore di tolleranza già previste.
- Il giro di ripresa non raddoppia il turno: mentre la chat lavora il controllo
  salta il giro (`busy`), e la riga sparisce appena la consegna è confermata.

**Controlli in ritardo.** Se lo scatto arriva più di due minuti dopo l'ora
prevista (PC sospeso, chat occupata), l'intestazione del turno dice «in ritardo
di N min» e il testo chiede all'agente di guardare l'ora e dirlo all'utente.
Lo scheduler già recuperava i timer scaduti (`next_run_at<=adesso`), ma
l'agente non sapeva di essere in ritardo.

**Nuovo tool `list_checks`** (senza parametri): id, istruzione, prossimo scatto
(anche in ora locale), `every_minutes`, giri fatti, se il controllo è in questa
chat, se una consegna è in attesa e l'eventuale `last_error`. Serve all'agente
per verificare che il controllo promesso esista davvero e al debug. I tool dei
Super agent diventano 15 (`tools::NAMES`).

**Quota ripulita.** Il limite di 5 controlli attivi per agente contava anche le
righe di chat in cui l'agente non siede più: quelle non scatteranno mai
(`take` le scarta) e ora vengono eliminate prima del conteggio da
`checks::prune`, usata da `schedule` e da `list_checks`.

**Nessun punto di fallimento singolo.** Oltre alla consegna confermata:

- *Lo scheduler non muore più.* Ogni giro passa da `timers::guarded`
  (`catch_unwind`): un panico in un timer o in `board::kick` — per esempio un
  lock avvelenato da un altro panico — veniva propagato e uccideva il task dello
  scheduler, cioè *tutti* i timer fino al riavvio dell'app. Ora viene registrato
  e il giro dopo riprova. Il rilevamento «chat occupata» in `fire` legge i lock
  con `unwrap_or_else(|e| e.into_inner())`: un lock avvelenato non ferma i
  controlli, l'insieme dietro è comunque valido.
- *Niente turni doppi.* `hand_to_chat` può aspettare la chat fino a un'ora,
  mentre la ripresa del controllo è ogni minuto: finché la consegna è in volo
  (`awaiting`) il giro viene saltato (`IN_FLIGHT_MS`, 70 minuti come tetto, non
  come attesa). `checks::resume`, alla prima tornata dopo l'accesso, pulisce i
  marchi `awaiting` rimasti da un'uscita brusca dell'app, così quelle consegne
  ripartono subito invece di aspettare il tetto.
- *Una chat che manca per un momento non perde il controllo.* `take` scartava la
  riga appena `runtime::seat` non dava l'agente; adesso conta i tentativi
  (`misses`, 3 giri) e il contatore si azzera al primo giro riuscito. Un agente
  eliminato resta un'eliminazione immediata.
- *Gli scarti sono tracciati.* Ogni volta che un controllo viene eliminato
  (agente eliminato, chat non più sua, fine della tolleranza di 24 ore) finisce
  una riga in log, e `list_checks` lo rende ispezionabile prima.

**Watchdog dei controlli** (`checks::take_guard`, timer `kind = "check_guard"`,
uno per agente e chat). Il guard non è un controllo: il suo giro è una
`count(*)`, **non un turno del modello**. Ogni 10 minuti guarda se l'agente ha
ancora un `check` in attesa in quella chat; se c'è, finisce lì e non costa
nulla. Sveglia il modello una volta sola, e solo se valgono tutte le condizioni:
nessun controllo in attesa, chat che non sta lavorando, nessuna consegna in
volo, agente attivo e in budget, e almeno 5 minuti di quiete dall'ultima
consegna (`GUARD_GRACE_MS` — fra un giro e il controllo successivo che l'agente
programma è normale che non ci sia nulla in attesa). Poi la riga si consuma: una
catena che resta ferma perché il lavoro era finito non diventa un ciclo.

Viene armato solo quando qualcosa *deve* seguire:

- un controllo che l'agente ha programmato dentro il proprio giro
  (`from_agent` uguale a sé, `chained` nel payload): è un anello di catena, e
  nessun altro programmerà il prossimo;
- un controllo periodico, finché vive: se la riga sparisce in modo inatteso
  l'agente viene svegliato.

Un controllo unico chiesto dall'utente («tra mezz'ora dimmi com'è») **non** arma
niente: quando è stato eseguito non c'è nulla da riprendere, e svegliare
l'agente per dirglielo sarebbe esattamente lo spreco che un watchdog deve
evitare. Allo stesso modo un periodico che arriva alla fine prevista disarma il
guard (`watch: false`), che al giro dopo se ne va in silenzio; una catena ancora
in corso nella stessa chat lo riarma al proprio giro. `cancel_check` cancella
anche il guard della chat quando non resta nessun controllo, quindi «basta» —
dell'utente o dell'agente a lavoro finito — significa silenzio. `list_checks`
riporta `watchdog_armed` e `watchdog_next_at`.

Costo: zero turni finché la catena regge, un turno quando si è rotta davvero.

Verifiche: `cargo check --tests` pulito (nessun warning nuovo) e suite nativa
**384 passati, 0 falliti** (19 ignorati), con le dipendenze reali nel target
corto. Il test `checks_run_once_or_periodically_and_stop` copre
ora: riga che resta fino a `done`, nessuna seconda consegna mentre una è in
volo, `resume` dopo un riavvio, ripresa dopo `failed`, nota di ritardo, chat
che manca per un giro, quota ripulita. Il nuovo
`the_watchdog_wakes_the_agent_only_when_no_check_is_left` copre: nessun guard
per un controllo unico dell'utente, guard per un anello di catena, silenzio con
un controllo in attesa, silenzio nella quiete dopo un giro e con la chat che
lavora, un solo risveglio a catena rotta, periodico che disarma il guard alla
fine prevista, `cancel_check` che lo spegne.

**Come far girare la suite su questo PC.** `cargo check` e `cargo test` vogliono
lo stesso ambiente della build: `vcvars64` e `CARGO_TARGET_DIR=C:\act`. Con il
target dentro il repo la sotto-build Vulkan di `whisper.cpp` non compila, perché
i percorsi passano i 260 caratteri e `cl.exe` non è long-path aware (`C1041` sul
`.pdb`, o «No CMAKE_C_COMPILER» dal generatore Visual Studio). In più i binari di
test non partono (`STATUS_ENTRYPOINT_NOT_FOUND`): importano `TaskDialogIndirect`,
che esiste solo nel comctl32 v6, e non hanno il manifest dell'app. Va incorporato
nel binario appena compilato, e rifatto dopo ogni ricompilazione:

```
mt.exe -manifest tests.manifest -outputresource:"C:/act/debug/deps/aurachat_lib-<hash>.exe;#1"
```

**Installazione di questa versione.** Costruita e installata con
`node desktop/scripts/release.cjs` dentro `install-prod.ps1`, ambiente
`vcvars64`, `CARGO_TARGET_DIR=C:\act`: `AuraChat_0.3.0_x64-setup.exe`
(50,57 MiB) installato in `%LOCALAPPDATA%\AuraChat` e app riavviata. Solo
preparazione e installazione locale: nessun incremento di versione, nessun upload,
nessuna release pubblicata.

### Il browser interno si usa per elementi, non per pixel — 8 dicembre 2026

**Il problema.** Due agenti hanno fatto lo stesso lavoro sullo stesso LMS (Pegaso,
SPA React): aprire i paragrafi video di un accordion e verificare che partissero.
Quello di Claude Code ci ha messo un turno per paragrafo, l'agente di AuraChat
sei. Non era il modello: era il tool. L'elenco degli elementi di
`read_browser_tab` prendeva solo i controlli nativi e i ruoli ARIA, quindi le
voci della sidebar — `div` resi cliccabili da React — non c'erano, e l'unica
strada era screenshot → stima della `y` → clic → rilettura. Mancavano poi una
ricerca per testo, una lettura dello stato della pagina e un modo di mandare più
azioni insieme.

**Elementi anche quando la pagina se li inventa** (`browser/agent.js`). Al
selettore dei controlli si aggiunge una seconda passata: ogni elemento visibile
il cui stile calcolato ha `cursor: pointer` mentre il genitore no — cioè
l'elemento più esterno che porta la mano — con del testo fino a 300 caratteri.
Il `cursor` è ereditato, quindi la regola «il genitore non ce l'ha» prende la
riga vera e non i suoi `span`. Scansione fino a 5000 nodi, 600 candidati, elenco
ordinato in ordine di documento, `max_elements` 10–400 (150 di default), e la
regola di prima resta: un elemento che ne contiene un altro candidato non si
elenca. Ora i ruoli `treeitem`, `gridcell`, `aria-expanded`, `aria-controls` e
`tabindex` sono nel selettore, e lo stato `expanded`/`collapsed`/`current`
compare accanto al nome.

**Trovare invece di guardare.** `read_browser_tab` accetta `find`: elenca e
numera **solo** i controlli il cui testo, etichetta o indirizzo contengono quel
testo, e lascia fuori il testo della pagina. I numeri contano le corrispondenze,
quindi «clicca il PSC» diventa una lettura filtrata (poche centinaia di token) e
un clic per numero, senza immagini.

**Leggere lo stato, non la foto.** `inspect_browser_tab` (nuovo, sola lettura):
con `selector` descrive gli elementi di un selettore CSS — testo, riquadro,
valore (mascherato se è un segreto), `disabled`, `checked`, attributi `aria-*`,
scroll, fino a 12 proprietà semplici richieste — e per `video`/`audio` aggiunge
`paused`, `currentTime`, `duration`, `readyState`, `networkState`, `buffered` ed
`error`. Con `network: true` elenca gli indirizzi che la pagina stessa ha
chiesto (`performance` resource timing, XHR e fetch, senza corpi); con
`fetch_url` fa un GET di uno di essi **dalla pagina** (stessa origine, sessione
della pagina, corpo fino a 20 000 caratteri). La parte asincrona passa da
`window.__aurachatFetch` e il backend la raccoglie con un polling di 200 ms fino
a 15 s, perché `ExecuteScript` non aspetta le promesse. Una schermata non
distingue un fotogramma fermo da un video in riproduzione; `paused: false`,
`readyState: 4`, `currentTime` che avanza sì.

**Più passi, un turno.** `run_browser_steps` (nuovo) esegue fino a 12 passi su
una scheda in una sola chiamata — `click`, `hover`, `type`, `scroll`, `press`,
`wait` (100–10 000 ms), `read`, `inspect`, `back`/`forward`/`reload` — e si ferma
al primo errore, restituendo l'esito di ciascuno. La condivisione della scheda è
ricontrollata **prima di ogni passo**, quindi togliere la condivisione ferma la
sequenza; i numeri degli elementi valgono anche tra un passo `read` e quelli
dopo. Clic + attesa + verifica costa un turno invece di tre.
`interact_browser_tab` guadagna `hover` per numero di elemento e `screenshot`
dopo l'azione.

**Il puntatore resta e dice cosa sta facendo** (`agent.js`, `browser_cursor`,
`browser.js`). `<aurachat-cursor>` porta una pastiglia lavanda (Electric Violet →
Orchid Glow) con un punto che pulsa mentre il modello ragiona, e un alone attorno
alla freccia mentre agisce. Il puntatore non sparisce più dopo 30 s mentre il
turno lavora (5 minuti di sicurezza), e l'etichetta arriva dalla finestra —
`syncBrowserCursor` manda `thinking`/`acting`/`idle` e le stesse parole della
riga di avanzamento («Sto ragionando…», «Clic nella pagina») a ogni cambio e a
ogni secondo del timer, solo alle schede condivise — perché solo l'app conosce la
lingua dell'utente. Gli strumenti nativi cambiano solo lo stato, mai l'etichetta.

**Schede trascinabili** (`browser.js`, `browser.css`). Le schede del pannello —
browser, file, terminale, viste strumenti — si riordinano trascinandole lungo la
barra, senza maniglia né bersaglio: oltre 4 px parte il trascinamento, la scheda
segue il puntatore e le altre scivolano al loro posto (FLIP di 180 ms). Gli
slot si leggono dal layout (`offsetLeft`), non dai riquadri sullo schermo, che
durante l'animazione non sono dove la scheda appartiene. La cattura del
puntatore sta sulla **barra** e parte solo quando il trascinamento è reale: presa
alla pressione si mangerebbe il clic che seleziona una scheda, e messa sulla
scheda la perderebbe appena questa cambia posto nella lista.

Limiti: niente iframe o shadow DOM nell'elenco; `fetch_url` solo di stessa
origine; `inspect` legge, non modifica; l'ordine delle schede non si salva tra
un riavvio e l'altro. Verifiche: `browser-agent-script.cjs` (righe fatte a mano,
`find`, hover, `inspect` di un video, segreti mascherati, pastiglia del
puntatore), `panel-tabs.cjs` (trascinamento nei due versi, ordine del DOM,
selezione), `browser-share`, `browser-menu` e `chat-progress` passati. Il Rust
compila senza avvisi nuovi dentro `vcvars64` con `CARGO_TARGET_DIR=C:\act`:
fuori da quell'ambiente `cargo` si ferma prima, su `whisper-rs-sys`, ed è il
problema di percorsi già noto, non un errore di queste modifiche. Build di
release installata su questo PC (`install-prod.ps1`, `AuraChat_0.3.0_x64-setup.exe`,
50,69 MiB): niente upload, nessun incremento di versione.

### L'indirizzo lo dice la pagina, non la memoria — 8 dicembre 2026

**La segnalazione.** Rodrigo, in un task vero sull'LMS Pegaso dopo l'aggiornamento
di stamattina, ha riportato tre cose. (1) `list_browser_tabs` e
`interact_browser_tab` davano l'URL della pagina di accesso
(`accedi?redirect=%2F`) mentre `read_browser_tab`, nella stessa scheda, dava
quello vero (`videolezioni/MA1780/95`): un agente può così credersi sloggato
quando non lo è. (2) Dopo un clic non riceveva nulla su cui giudicare l'esito,
quindi doveva sempre rileggere la pagina. (3) Diceva di non poter leggere
`video.paused`/`readyState`/`currentTime`. Conferma invece che l'elenco degli
elementi ora espone le voci della sidebar.

**L'indirizzo.** `on_page_load` scatta solo per un documento caricato: una SPA
che cambia rotta con la history API non lo fa scattare mai, quindi `PageState.url`
può restare quello di partenza — tipicamente la pagina di accesso da cui si è
entrati. `read_browser_tab` non ne soffriva perché lo script legge
`location.href` dalla pagina stessa. Ora `sync_url` (`browser.rs`) chiede
l'indirizzo alla pagina (`Webview::url()`), e se è diverso e ammesso
(`fresher`: niente `about:blank`, `data:`, `file:`) lo pubblica in `PageState`:
quindi lo adottano insieme la lista delle schede, il risultato di
`interact_browser_tab` e `run_browser_steps`, **e** la barra degli indirizzi e la
scheda nel pannello, che soffrivano dello stesso ritardo. `read_browser_tab`
continua a riportare `location.href` e chiama `sync_url` per il solo effetto di
allineare la finestra. La lista rilascia il lock delle pagine prima di chiedere
gli indirizzi, perché `sync_url` lo riprende.

**L'esito del clic.** `interact_browser_tab` accetta `read: true` (con `find`
facoltativo): dopo l'azione legge la pagina e restituisce testo ed elenco degli
elementi rinumerato nella stessa chiamata, quindi clic e verifica costano un
turno invece di due. Quando non si chiede né `read` né `screenshot` il risultato
porta un `hint` di una riga che dice che esistono: l'indizio sparisce da solo
appena il modello li usa.

**Il terzo punto non era un difetto.** `inspect_browser_tab` c'era già nel
binario installato alle 12:06 (verificato cercando i nomi degli strumenti dentro
`aurachat.exe`: `inspect_browser_tab` e `run_browser_steps` ci sono) e la lista
degli strumenti non viene mai tagliata (`llm.rs` la compone e basta). Quindi o il
task girava ancora nel processo vecchio, o lo strumento non è stato notato. Per
farlo trovare, la `GUIDANCE` ora dice anche che `interact` sa rileggere la
pagina, e l'`hint` del risultato punta a `inspect_browser_tab` per lo stato che
una foto non mostra.

Non riprodotto dal vivo sul sito reale: la correzione toglie la divergenza per
costruzione, facendo venire l'indirizzo da un'unica fonte. Verifiche: test nativi
`browser::` 16 passati (compreso il nuovo
`a_page_that_routed_itself_reports_where_it_really_is`),
`browser-agent-script.cjs` passato, build di release installata
(`AuraChat_0.3.0_x64-setup.exe`, 50,64 MiB) e app riavviata; nessun upload,
nessun incremento di versione.

### Il turno che racconta un controllo che non ha fatto — 8 dicembre 2026

**La segnalazione.** Poche ore dopo l'installazione della catena di controlli che
non si spezza, Rodrigo ha segnalato lo stesso sintomo in produzione:
«`schedule_check` non persiste, `list_checks` è vuoto, nessun turno scatta», due
volte (la notte verso le 02:47 e alle 13:47), in modo intermittente — poco dopo
un controllo identico si era registrato regolarmente.

**Cos'è successo davvero.** La diagnosi dell'agente era sbagliata, e il database
locale lo dice con precisione. Nel log di attività di ogni turno c'è il conto
delle richieste al modello e l'elenco dei tool chiamati. I due turni incriminati
— quello delle 02:18:58 e quello delle 13:47:10, entrambi avviati da un controllo
programmato — hanno **una sola richiesta al modello, 222 e 249 token di risposta,
e zero chiamate a tool**, mentre il testo racconta di aver letto il tab, cliccato
il video successivo, verificato il timer «02:11 in calo» e impostato il controllo
seguente. Niente di tutto questo è avvenuto: alle 13:56 il video dichiarato
avviato era ancora allo 0% e il player fermo a 00:00. Lo stesso turno «a vuoto»
si ritrova in altri sei risvegli della giornata (`req 1`, nessun tool), tre dei
quali l'utente ha colto sul fatto.

Quindi la catena non si è rotta nello scheduler: si è rotta nel turno. La consegna
è arrivata (il suo `done` ha armato il watchdog, che è la prova che il controllo
precedente è scattato), il modello ha risposto in prosa dichiarando un
`schedule_check` che non ha mai chiamato, e la catena è finita lì. Il watchdog
del mattino ha fatto il suo lavoro — ha risvegliato Rodrigo alle 11:15 e alle
12:25 — ma aspettava dieci minuti: alle 13:47 era previsto per le 13:57 e
l'utente si è accorto del silenzio alle 13:55.

**Il watchdog guarda presto, e guarda la sua chat.** Il primo giro ora arriva
`GUARD_GRACE_MS` (due minuti) dopo la consegna, non dieci: un turno in corso
tiene comunque fermo il giro (`busy`, riprova ogni minuto), quindi due minuti
bastano a coprire solo l'attimo tra la consegna e l'inizio del turno. Una catena
non ripresa si recupera in due o tre minuti. Il conteggio dei controlli in attesa
è legato alla chat del guard (`json_extract(payload,'$.conversation_id')`): un
controllo che l'agente ha in un'altra chat non è questa catena che continua.

**Telemetria, perché la diagnosi non sia un'ipotesi.** Ogni evento dei controlli
di un agente finisce in `meta`, chiave `check_events:<agente>`, ultimi venti:
`scheduled` (con `check_id`, primo scatto, `chained`), `ran` (numero del giro,
ritardo, se era l'ultimo), `dropped` (`agent_gone`, `chat_unavailable`,
`span_over`), `not_delivered` (con l'errore della consegna) e `chain_broken`
(quando il watchdog è dovuto intervenire). `list_checks` li restituisce in
`recent_events` con l'ora locale e una riga che spiega come leggerli: un controllo
che l'agente crede di aver programmato e che non ha un evento `scheduled` **non è
mai stato programmato**, qualunque cosa dica il turno precedente. È così che un
agente distingue un controllo mai nato da uno nato e poi scartato, senza
attribuire al tool un turno a vuoto.

**`list_checks` non cancella più niente.** Prima ogni chiamata passava da `prune`,
che eliminava i controlli la cui chat non risultava, in quel preciso istante,
dell'agente: un `seat` mancante per un attimo (una sincronizzazione in corso, i
primi tick dopo l'avvio) bastava a distruggere insieme il controllo e la prova,
e proprio durante la diagnosi. Ora la lettura è una lettura: i controlli con la
chat non disponibile si elencano con `chat_unavailable: true`, e solo lo
scheduler li scarta, dopo `MAX_MISSES` giri, liberando comunque la quota in pochi
minuti. Anche `schedule_check` rilegge la riga appena inserita nella stessa
transazione e risponde `check_not_stored` invece di un falso successo.

**Testi che chiedono i tool, non il racconto.** Il risveglio di un controllo unico
dice di fare il controllo «adesso con i tool, in questo turno» e che il prossimo
è programmato solo quando la chiamata risponde con un `check_id`. Il risveglio del
watchdog aggiunge che la catena si rompe anche quando il turno precedente ha
dichiarato un `schedule_check` senza chiamarlo, e chiede di verificare con i tool
lo stato reale prima di riprendere. Resta un limite del modello, non del gateway:
il gateway non può costringere un turno a usare un tool, può solo accorgersene in
fretta e rimettere in piedi la catena.

Verifiche: `cargo check --lib` pulito (gli stessi 11 warning preesistenti) e
suite nativa **385 passati, 0 falliti** (19 ignorati). `the_watchdog_wakes_the_
agent_only_when_no_check_is_left` copre ora anche il primo giro a due minuti, la
chat propria del guard e gli eventi `ran`/`chain_broken`;
`checks_run_once_or_periodically_and_stop` copre la lettura che non cancella
(`chat_unavailable`), la quota liberata dallo scheduler e gli eventi
`scheduled`/`dropped`.


### Un controllo periodico invece di una catena, e la catena resa visibile — 8 dicembre 2026

Il log degli eventi introdotto poche ore prima ha risposto da solo. In
`meta.check_events:a_03a55da2…` di Rodrigo, nel pomeriggio del loop Pegaso, ci
sono sei `scheduled` tutti con `every_minutes: null` e `chained: true`, sei `ran`
e **cinque `chain_broken`**, ognuno dopo `quiet_ms` di circa 149.700, cioè due
minuti e mezzo. Due letture, entrambe utili: il watchdog stretto a due minuti
funziona e recupera ogni volta in meno di tre minuti; e l'agente continuava a
incatenare controlli singoli, che si spezzano ogni volta che un turno non chiama
davvero `schedule_check`.

La catena di one-shot era quello che i testi del gateway consigliavano
(«prefer a chain of one-shot checks»). Adesso consigliano il contrario: per un
lavoro che si segue fino alla fine — un video che deve finire prima del
successivo — **un solo controllo periodico**, con `every_minutes` abbastanza
corto da cogliere il momento, `for_minutes` lungo quanto il lavoro, e
un'istruzione autosufficiente che dica anche cosa fare quando non c'è niente da
fare («se non è finito, non fare nulla e aspetta il prossimo giro»). Il
periodico si riarma da solo: nessun turno lo può perdere. La catena di controlli
singoli resta solo per le attese troppo lunghe o troppo irregolari per essere
sondate. Lo stesso passaggio è nella coda del risveglio di un controllo unico e
nel testo del watchdog, che a chain rotta propone il periodico invece di un
altro anello. Un periodico scartato perché la sua finestra è finita mentre la
chat era occupata ora lascia anche lui un evento `dropped`/`span_over`: prima
spariva in silenzio.

**La card dei controlli in chat.** In fondo a una chat con un Super agent
compare una card per ogni controllo programmato lì: «Controllo ogni 2 min ·
prossimo oggi alle 11:54 · fino a domani alle 11:54», o «Controllo programmato ·
prossimo oggi alle 18:30», con sotto l'istruzione del risveglio. L'utente vede
che in quella chat succederà qualcosa senza chiederlo all'agente, e vede la card
sparire quando il controllo è andato o è stato annullato. La card legge lo
scheduler, non il racconto del modello: il comando `agent_checks(conversation_id)`
(`checks::pending`) elenca le righe `check` di `agent_timers` di quella chat, e
l'interfaccia la rilegge alla fine di ogni turno e poi ogni trenta secondi
mentre la chat è aperta. È una lettura: non sposta e non cancella niente.

**Coda del composer, due cose in meno.** La snackbar «Messaggio in coda» spariva
da sola dopo qualche secondo e ripeteva quello che la chat mostra già: tolta,
con la chiave `chat.queued`. E un messaggio scritto mentre il modello è fermo
parte subito: ora si vede già come inviato, senza l'etichetta «Preparazione
invio…» che lo faceva sembrare in attesa per una frazione di secondo. Resta
marcato «In coda», con il bordo tratteggiato, solo un messaggio che aspetta
davvero: dietro un turno in corso, dietro il resto della coda, o fermato da un
errore di preparazione. Anche `queue.preparing` è stata tolta.

**La pastiglia del puntatore è piatta.** Nel browser interno l'etichetta accanto
al puntatore aveva un bordo chiaro e un anello da 1px sotto l'ombra: tolti
entrambi, resta il gradiente con la sola ombra.

Verifiche: suite nativa **385 passati, 0 falliti** (19 ignorati).
`tests/agents-chat.cjs` copre la card dei controlli (periodico con «fino a», e
niente conteggio corse su un controllo unico); `tests/composer-stop.cjs` che la
snackbar non compare piu e che il balloon in attesa resta marcato;
`tests/background-chats.cjs` che un invio a modello fermo si vede gia inviato
(`.msg--sending`, nessuna etichetta); `tests/browser-agent-script.cjs` la
pastiglia del puntatore. Passano anche pending-guidance, plan-grouping,
snackbar, agents-sessions, agents-cards, agents-sidebar, agents-follow,
agents-roster, agents-tasks, chat-progress e lazy-history.


### Un tentativo fallito non era eliminabile — 9 dicembre 2026

Dopo una giornata di lavoro reale la board aveva quindici card ferme in «Da
verificare», tutte con «Esecuzione non riuscita», più una in «Da fare» lasciata a
metà. Né l'utente né l'agente riuscivano a toglierle, e il motivo era nel codice:
`tasks::complete` accetta solo uno stato `done` («solo il clic dell'utente
conferma la consegna», giusto così), mentre `tasks::remove` chiedeva
`state == "done" && review == "accepted"`. Un obiettivo `failed` non soddisfa né
l'uno né l'altro: non si può completare, perché non è stato completato, e non si
poteva eliminare. Restava sulla board per sempre. Nel dettaglio non compariva
nessuna azione: `at-accept` nascosto perché lo stato non è `done`, `at-resume`
perché la colonna non è «Da fare», `at-delete` perché lo stadio non è
«Completate».

Ora la regola è una sola, in `tasks::closable`: si elimina tutto ciò che non è in
corso. Il lavoro consegnato continua a richiedere prima la conferma dell'utente,
così una consegna non si butta per sbaglio (`task_not_completed`); il lavoro che
sta girando non si elimina affatto (`task_running`, si ferma dalla chat); tutto
il resto — non riuscito, annullato, rimasto in coda — si elimina com'è, perché
buttare via un tentativo non è dichiararlo riuscito. `remove` controlla anche che
nessun discendente stia girando (`task_children_running`) oltre ai controlli che
già c'erano sulle chat vive. La stessa regola viaggia verso l'interfaccia come
`deletable`, calcolato in `objective` sulla famiglia già in memoria: nessuna
query in più per card.

Nell'intestazione della board c'è **Elimina le non riuscite**: una sola conferma
con il numero, poi le elimina una per una con lo stesso comando del dettaglio,
limitandosi a quelle visibili con i filtri attuali. Con sedici card appese non ha
senso chiedere sedici conferme.

Verifiche: suite nativa **386 passati, 0 falliti**.
`work_that_failed_leaves_the_board_only_by_being_deleted` (un
obiettivo in corso rifiuta `task_running`, quello fallito rifiuta `complete`,
espone `deletable: true` e sparisce con `remove`); `tests/agents-tasks.cjs` copre
il pulsante nel dettaglio di una card non riuscita e la pulizia in blocco con
annulla e conferma.


### La chat di Rodrigo si apriva in quattro secondi — 9 dicembre 2026

La chat diretta di Rodrigo, nel database reale, ha 1166 messaggi e 78 MB di
`activity`: 24 MB di screenshot in base64, 27 MB di output degli strumenti, 20 MB
di ragionamento. Il contenuto scritto è 1,4 MB. Le sessioni passate erano già
piegate in card, ma solo per *stile*: `renderMessages` costruiva il fumetto di
tutti i 1166 messaggi — Markdown, righe di attività, 465 `<img>` — e poi li
nascondeva con `sa-folded`. All'apertura la pagina si ritrovava con 50 MB di HTML
di cui zero visibile, perché l'ultima sessione era chiusa e vuota.

Misurato con Playwright sulla copia reale della chat: 4,29 s per aprirla, di cui
3,36 s dentro `renderMessages`; 453 ms per ogni render successivo (ogni cambio di
stato della UI). Il trasferimento e il parsing dei dati erano 450 ms in tutto:
non era il caricamento pigro a mancare, era il render.

La correzione è che il render ha un intervallo. `agents.js` espone `renderRange()`
— inizio e fine della sessione mostrata, `null` fuori dalle chat dirette — e
`renderMessages` costruisce soltanto quei messaggi, lasciando cadere le voci di
`renderedMessages` fuori intervallo invece di tenersene il DOM. Le card si
impilano in ordine sopra la sessione mostrata, perché i messaggi a cui prima si
agganciavano non esistono più; aprire o chiudere una card rifà il render. La
cronologia intera resta in `state.messages`, quindi una sessione vecchia si apre
senza rileggere la chat.

Accanto, `activityItems` rifaceva il parsing Markdown di *ogni* messaggio utente
a ogni render per raccoglierne i link: da solo valeva 70 ms dei 77 del render di
regime. Ora i link sono memorizzati in una `WeakMap` sul messaggio.

Risultato sulla stessa chat: apertura **4,29 s → 0,87 s**, render **3,36 s →
0,21 s**, render successivo **453 ms → 17 ms**, HTML di `#messages` **50 MB →
11 KB**, immagini **465 → 0**.

Resta aperto il lato nativo: `get_conversation` legge e serializza comunque tutti
gli 80 MB a ogni apertura (e `*cached = conversation.clone()` ne fa una seconda
copia in memoria). Alleggerire i messaggi delle sessioni passate è possibile ma
tocca `save_index`, che confronta i messaggi salvati con quelli ricevuti: andrebbe
fatto con una rappresentazione «ridotta» esplicita, non di nascosto.

Il mobile non ha lo stesso difetto: `app.dart` costruisce già solo i
`MessageView` della sessione mostrata. La sua lentezza viene dal trasporto; il
riuso fra istantanee e la lettura in parallelo delle `parts` sono stati corretti
subito dopo, vedi [[Companion mobile - Flutter]] del 9 dicembre 2026.

Verifiche: `tests/agents-session-render.cjs` (480 messaggi in 12 sessioni),
`tests/agents-sessions.cjs` e `tests/agents-chat.cjs` aggiornati alle nuove
asserzioni sul DOM, suite nativa invariata.

## Dettatura ovunque e modalità nell'area di notifica — 30 dicembre 2026

Obiettivo: replicare Superwhisper dentro AuraChat, senza un secondo programma.
**Ctrl+Spazio** in qualsiasi applicazione avvia la registrazione, una pillola
in basso al centro mostra che sta ascoltando, Whisper trascrive in locale e il
testo viene incollato nel campo attivo e lasciato negli appunti. Un tocco avvia
e ferma; tenendo premuto si parla finché si rilascia (push to talk); Esc annulla.

**Architettura (solo Windows).** `dictation.rs` contiene preferenze, cronologia
e comandi; `dictation/native.rs` è un thread nativo con il proprio message loop
che possiede `RegisterHotKey`, il microfono (`dictation/audio.rs`, cpal) e la
pillola (`dictation/overlay.rs`, finestra layered disegnata in software, mai
attivata e trasparente ai clic, così il campo di testo resta a fuoco). Non
dipende dalla webview: funziona anche con la finestra chiusa. L'incolla
(`dictation/insert.rs`) scrive negli appunti e invia Ctrl+V con `SendInput`; una
finestra in esecuzione come amministratore rifiuta l'input simulato, quindi il
testo resta solo negli appunti e una notifica lo spiega. Il caricamento dei pesi
parte insieme alla registrazione. Un segnale breve (`dictation/sound.rs`, tono
sintetizzato in memoria, volume regolabile) segna inizio e fine; la musica e i
video in riproduzione vengono messi in pausa e ripresi con `media.rs`, lo stesso
meccanismo della dettatura in chat. I suoni di Superwhisper (`Start.m4a`,
`Stop.m4a`, incorporati nel suo eseguibile) non sono stati copiati: sono asset
proprietari.

**Superwhisper e la scorciatoia.** Superwhisper intercetta Ctrl+Spazio con un
hook di tastiera di basso livello: `RegisterHotKey` riesce comunque, ma il tasto
non arriva ad AuraChat. Va chiuso o va cambiata la sua scorciatoia; AuraChat non
può rilevare il conflitto.

**Impostazioni → Voce.** Scelta del modello Whisper (catalogo in `speech.rs`),
scorciatoia (Ctrl+Spazio, Ctrl+Maiusc+Spazio, Ctrl+Alt+Spazio, F9), lingua,
incolla automatico, testo lasciato negli appunti, segnale e volume, pausa della
musica, cronologia con limite (ultime 10/25/50/100, predefinito 10: oltre il
limite la più vecchia viene eliminata, abbassarlo taglia subito anche il file
`dictation-history.json`). Le preferenze stanno in `dictation.json` nella
cartella dati.

**Chiusura nell'area di notifica (`tray_mode.rs`).** Chiudere la finestra
(opzione predefinita, disattivabile in Impostazioni → Generali) lascia AuraChat
nell'area di notifica come sola dettatura: la webview viene distrutta, i modelli
voce e Kokoro scaricati, sincronizzazione, companion, timer dei Super agents e
registro delle sessioni si fermano finché la finestra non viene riaperta (icona,
seconda istanza, notifica). Il modello Whisper caricato da una dettatura viene
liberato dopo 5 minuti di inattività. Misurato sul PC di sviluppo: da circa
586 MB di working set più 4 GB privati con il modello caricato a 118 MB / 66 MB
con la finestra chiusa, 0 processi WebView2. Se ci sono chat in risposta,
terminali, download o un outbox di sincronizzazione, un dialogo chiede se
interromperli, aspettare che finiscano o annullare; i controlli programmati
degli agenti sono elencati ma non bloccano. Il dialogo si può disattivare
(predefinito: attivo) ricordando la scelta.

**Consumo in background della 0.3.2 installata** (30 dicembre 2026, solo area
di notifica, 0 processi WebView2):

| Stato | Memoria privata nel working set | Working set | Memoria impegnata | Memoria video dedicata |
|---|---|---|---|---|
| Subito dopo una dettatura, modello caricato | 87,6 MB | 160,3 MB | 4.363 MB | 3.920 MB |
| Dopo lo scarico per inattività (5 minuti) | 42,4 MB | 115,5 MB | 66,2 MB | 75,2 MB |

La colonna «Memoria» di Gestione attività è la memoria privata nel working set;
l'utente vi ha letto circa 70 MB. Superwhisper in background, misurato lo stesso
giorno, occupava 941 MB di working set in 9 processi (7 WebView2): AuraChat a
riposo ne usa circa un ottavo. Il costo vero di AuraChat è la memoria video del
modello Whisper per 5 minuti dopo ogni dettatura; la dettatura successiva allo
scarico ricarica i pesi ed è più lenta. Misure e analisi in
[[Superwhisper - Analisi locale]].

**Avvio con il sistema** (Impostazioni → Generali): non avviare, avvia ridotto
nell'area di notifica (solo dettatura, circa 45 MB), avvia con la finestra
aperta. Usa `tauri-plugin-autostart` (chiave Run su Windows, Launch Agent su
macOS) con l'argomento `--autostart`. Su macOS area di notifica, chiusura e
avvio automatico sono implementati ma non ancora compilati né provati; la
dettatura ovunque è solo Windows e la sua scheda resta nascosta.

**Correzione collegata.** Riaprendo la finestra dall'area di notifica
`check_app_update` mostrava «Controllo aggiornamenti non riuscito»: ora, se il
gate degli aggiornamenti è già superato in questo processo, risponde subito.

Verifiche: test Rust completi (395), `ui-smoke`, `voice-flow`,
`settings-flow`, `window-state`, `question-dictation`, `sidebar-startup`,
`background-chats`; prova reale con la build installata (registrazione,
trascrizione, incolla, pausa di Spotify, cronologia, avvio ridotto, riapertura).
