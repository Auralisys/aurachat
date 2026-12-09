# Companion mobile — Flutter

Implementazione in `mobile/`, accanto al desktop. Decisione utente 17 ottobre 2026:
login email/password con lo stesso account del PC, sostituisce il pairing senza
account del piano iniziale. Il telefono sceglie il gateway riconoscendolo dal
nome utente Windows e dal nome computer.

Chat, progetti, scelta del modello, invio remoto, stop e approvazioni usano
Firestore. Le chiavi dei modelli restano nella configurazione usata dal desktop,
non vengono copiate nel client mobile. Il client non chiama mai il modello.
La cronologia usa le sottocollezioni esistenti, comprese le parti dei messaggi grandi.

Per un riferimento esterno richiesto dal gateway in Ask/Auto, il telefono
mostra **Consenti per questa chat**, percorso e limiti: sola lettura fino al
logout o all'uscita completa di AuraChat sul computer, senza aggiungere
cartelle al progetto. Il consenso resta sul gateway e non vale per altre chat.
Accesso completo non richiede questa conferma aggiuntiva.

Il gateway prende in carico una richiesta con precondizione di revisione; non
riesegue una richiesta interrotta da un riavvio. Le richieste scadono dopo cinque
minuti. La presenza è aggiornata ogni 15 secondi e scade sul telefono dopo 45.

Notifiche selettive: un solo esito per turno di chat (risposta pronta, errore o
interruzione), richieste di approvazione e operazioni esplicite dell'utente
(download del modello vocale). La dettatura non genera notifiche di fine
trascrizione: testo ed errori sono già nel compositore. Tool, sub-agenti e comandi intermedi
non generano push. La funzione `functions/completionPush` inoltra gli eventi a
FCM anche in background; il tap apre la conversazione. Il focus desktop sopprime solo il toast Windows; la push viene comunque
pubblicata. Sul telefono il banner foreground viene evitato solo se quella chat
è aperta sul telefono stesso.

## Routing delle notifiche — 21 ottobre 2026

Il tap conserva UID, PC e chat sia per FCM (avvio a freddo/rientro dal background)
sia per le notifiche locali mostrate in primo piano. La destinazione resta in
attesa del login e dei dati del workspace; il caricamento dell'indice può
richiedere fino a 20 secondi. Menu e impostazioni vengono chiusi, viene selezionato
il PC corretto e aperta la conversazione con il proprio progetto. Account diverso
o destinazione non più disponibile producono un avviso senza aprire altre chat.
Le vecchie notifiche locali con il solo ID conversazione non sono link sicuri:
per provare il routing utilizzare notifiche nuove.

Quando il telefono mostra un'altra chat, la notifica arriva comunque sul canale
nativo ad alta priorità, senza banner custom. Si sopprime solo la fine risposta
della stessa chat sullo stesso PC attualmente aperti; le approvazioni restano
sempre notificate. Su iOS il banner automatico foreground di FCM è disabilitato
per non duplicare quello locale. Permessi OS/Non disturbare restano prevalenti.

La funzione Cloud è stata aggiornata per scartare anche i vecchi eventi
`transcription` ancora inviati dalle installazioni precedenti. Regressioni
account/destinazioni e selezione foreground in `mobile/test/notifications_test.dart`;
filtro del mittente in `functions/payload.test.js`. La nuova navigazione
va ancora provata dal tap reale su telefono/iPhone.

Durante un turno il telefono segue `live_turns`: mostra il testo assistant in
streaming, **Ragionamento** e **Attività** espansi con etichette italiane,
path degli strumenti e comando eseguito, oltre al passo corrente nel loader. La
lista chat mostra un indicatore sulle conversazioni in corso, anche per i turni
avviati dal desktop, e lo stop dal telefono interrompe lo stesso turno registrato
in `chat_runs`. A turno concluso contano i messaggi salvati nella cronologia.

**Live Activity iOS (16.2+).** Solo la chat vista in primo piano sull’iPhone può
avviare la scheda di un turno in corso. Il server può aggiornare o chiudere quella
scheda a schermo bloccato, non avviarla per chi lavora solo dal PC. Nel blocco
schermo e nella Dynamic Island il timer indica il lavoro; un segnale scaduto
indica attesa, non successo. Gli esiti reali sono Completata, Interrotta ed Errore,
senza anteprima. Il tap usa lo stesso controllo account/PC/chat delle notifiche.
Il server usa `turnActivityPush` e `turnActivityRegistration` per inviare solo
`update` o `end` al token di quella scheda: niente avvio remoto e nessun cambio
alla finestra di 30 minuti delle notifiche ordinarie. I due trigger non sono
stati distribuiti con l’installer Windows 0.1.7. Restano da verificare firma
del target WidgetKit e consegna APNs su iPhone reale; vedi `mobile/README.md`.

**Composer e navigazione.** A tastiera chiusa il composer resta su una riga;
il **+** conserva accesso ad allegati, menzioni e opzioni di scrittura anche
con tastiera fisica. A tastiera aperta compaiono modello, permessi e, nelle
nuove chat, progetto. L’onda della dettatura segue il livello del microfono;
**×** scarta e **✓** trascrive nella bozza senza inviarla. La barra laterale
riunisce chat, progetti, Skill e recenti. La ricerca a schermo intero filtra
l’indice per Tutti, Chat, Progetti o Super agents, non il testo dei messaggi.

La matita **Modifica messaggio** su un prompt a cui il modello ha già risposto
apre una copia del testo. **Annulla** lascia intatte cronologia e bozza;
**Invia modifica** fa ripartire la chat da quel prompt, sostituendo i messaggi
successivi. Il telefono usa `chat` con `edit_index` (protocollo 6 o superiore),
mai la coda o la guida. Reinvia gli allegati originali con `attachment_parts`
dal protocollo 10; per link a file locali o allegati troppo grandi serve il PC.
Prima di pubblicare la richiesta ricontrolla online PC, turno e cronologia.

Stato verificato: APK Android compilato/installato, analisi e test locali passati;
trasporto Firestore reale verificato per query, claim atomico e duplicato
rifiutato. Login reale e giro completo Android → PC → modello → Android riusciti.
Regole proprietario pubblicate e controllo remoto attivo; Blaze abilitato e
`completionPush` distribuita in europe-west3.

Dettagli operativi, schema e comandi: `mobile/README.md`. iOS: app Firebase
registrata con bundle ID `com.ridney.aurachat` e `GoogleService-Info.plist` nel
target Runner; restano da caricare la chiave APNs, abilitare Push Notifications
e verificare la build su macOS con un dispositivo reale. Interfaccia mobile
italiana; la persistenza offline non è implementata.


Prove successive riuscite: login reale e ripristino sessione Android, presenza del
PC selezionato, lettura della cronologia e apertura della chat dal tap su push.
FCM diretto ha consegnato notifiche con app in background e dopo terminazione del
processo; registrazione FID attiva nel manifest. Verificata anche la notifica
Windows nella cronologia di sistema. Corretto l'installer DirectML (risoluzione
NSIS nel macro dopo le definizioni), verificata DLL installata e avvio reale.
Queste prove non equivalgono al deploy della funzione automatica, ancora pendente.

## Aggiornamento — 18 ottobre 2026

Regole proprietario pubblicate e verificate, controllo remoto attivo. Giro reale
Android/Firestore/PC/modello/Android riuscito. Blaze abilitato e completionPush
pubblicata in europe-west3; invio automatico verificato in background e con
processo Android assente prima del completamento. Notifiche Windows presenti
nella cronologia di sistema. Nome chat nel titolo e anteprima di 200 caratteri
della risposta, con ellissi quando tagliata, condivisi tra desktop e telefono.

## Skill, ordine dei passaggi e polish — 18 ottobre 2026

Ragionamento, tool, approvazioni e agenti sono intercalati al testo tramite offset
UTF-16. Ogni passo espande i dati effettivi; i sotto-agenti includono reasoning,
attività e risultato, con stop sul singolo agente/comando quando attivo. I
comandi running non vengono più segnati come completati. Fermare il padre
cancella figli e shell della stessa chat.

Il compositore supporta `/` con catalogo del progetto pubblicato dal PC
(protocollo 3), discovery/load reali e invocazione `/nome`. Nessuna skill
globale importata automaticamente. Posizioni e limiti in `mobile/README.md`.

Secondo polish: liste/header compatti, meno azioni ripetute, icone SVG condivise
con desktop anziché le matite generiche, composer piatto. Riferimenti studiati:
Impeccable, UI UX Pro Max, Apple Design e i componenti RD Core/Nuifit locali
([[RD Core e Nuifit - Riferimenti riusati]]).

Android aggiornato senza disinstallazione: push foreground/background e
caricamento di una skill temporanea provati realmente. La correzione del flag
FID iOS e dell’inoltro APNs richiede ancora nuova build/verifica su iPhone.

## Dettatura via PC, menu composer e coda — 18 ottobre 2026

Il riconoscimento vocale locale (`speech_to_text`) è stato rimosso: non era
affidabile. Il telefono registra ora un WAV **16 kHz mono 16-bit** con `record`.
Al tap sul microfono consulta `speech` nell'heartbeat del PC: se manca chiede di
aggiornare AuraChat, se `ready` è falso chiede di scaricare il modello vocale da
Impostazioni → Voce, se `busy`/`loading` invita a riprovare. Il composer mostra
stop durante la registrazione e uno spinner durante la trascrizione.

L'audio viene diviso in parti da 500 KB e scritto in
`users/{uid}/devices/{id}/requests` con `status: audio`; una richiesta
`action: transcribe` contiene `audio_parts` e `language`. Il PC ricompone il WAV,
trascrive con Whisper e riscrive `result.text` nella richiesta. Il telefono unisce
il testo alla bozza già presente. Stop trascrive soltanto; invio durante la
registrazione trascrive e invia subito, come sul desktop. Su timeout le parti non
vengono cancellate, perché il PC potrebbe doverle ancora leggere.

I menu di modello e permessi sono centrati con 20 px per lato (massimo 480 px),
non più ancorati all'icona che li apre.

La coda dei messaggi mostra la bolla utente con **In coda** e un menu a tre
puntini: **Manda subito** (steering se un turno è in corso, altrimenti promozione
e invio immediato), **Modifica** (riporta il testo nel composer) e **Cancella**.
Se resta in coda parte in FIFO alla fine del turno, anche dopo uno stop. Sono
stati corretti il blocco dell'operazione dopo errori di invio, la coda creata
mentre girava un'altra chat e i messaggi che scavalcavano la coda esistente.

## Riepilogo chat e Git — 22 ottobre 2026

Nel dettaglio chat il pulsante nuova chat è stato sostituito da un menu a tre
puntini (`fa971a3`). La voce **Attività e cambiamenti** apre `ChatRecapPage`
(`lib/chat_recap.dart:98`) con lo stesso riepilogo della sidebar desktop:
attività del turno e cambiamenti Git del progetto. In un progetto multi-repo
viene mostrato per primo il repository con più modifiche, come sul desktop. Da
qui si può fare stage, commit e commit + push, ciascuno con conferma
(`lib/git_changes.dart:11`). Il telefono usa le azioni companion `chat_recap` e
`project_git` (`companion.rs:546`, `companion.rs:533`). Le skill globali e gli
strumenti MCP sono gli stessi delle chat desktop.

## Push opt-in — 30 ottobre 2026

Con desktop a protocollo 7 il telefono invia `watch` per la chat aperta:
all'apertura, al ritorno in primo piano e al tick di 10 secondi, al massimo ogni
4 minuti per PC/chat (`signalWatch`, `lib/app.dart:432`; `watchDue`,
`lib/companion.dart:99`). Il PC abilita le push di quella chat per 30 minuti.
Senza chat aperta il segnale porta `notify:false` e serve solo a rendere il relay
reattivo. Gli errori di invio non vengono mostrati e il segnale verrà ritentato.
I mobile precedenti ricevono push solo per le chat in cui inviano messaggi.
Serve una nuova build mobile.

## Immagini nei messaggi — 3 novembre 2026

`lib/message_images.dart` decodifica una sola volta le immagini base64 degli
allegati (PNG, JPEG, GIF, WebP) e le mostra sopra il fumetto: 200 dp se
singola, 104 dp in griglia, bordi da 14. Il tocco apre `ImageViewerPage` a
schermo intero (scorrimento, zoom fino a 5× che blocca lo scorrimento,
contatore "n di m"). Il riepilogo usa lo stesso visualizzatore per le fonti
immagine (`lib/chat_recap.dart`). Le immagini arrivano dalla cronologia
Firestore, non dal turno live; fino al 13 novembre dal telefono non si potevano allegare. Nuovi
messaggi per gli errori remoti `images_unsupported`, `image_too_large`,
`image_unreadable` e `invalid_message_size` (`lib/app.dart`). Test:
`test/message_images_test.dart`.

## Allegati dal telefono e UI più morbida — 13 novembre 2026

Il **+** del composer apre `AttachmentSheet` (`lib/attachment_views.dart`) con
Fotocamera, Foto (selezione multipla, `image_picker`) e File (`file_picker`);
prima apriva l'elenco dei PC. PC e progetto di una nuova chat si scelgono
dall'etichetta in alto (`ChatContextLabel`, `lib/ui.dart`); **Opzioni chat**
resta invariato. `lib/composer_attachments.dart` valida e normalizza come il
desktop: 8 immagini (HEIC in JPEG, lato ≤ 2048 px, ~1,7 MP, ≤ 512 KB, ~6 MB
base64 per messaggio) e 4 testi UTF-8 da 128 KB (256 KB totali). Con le immagini
al limite Fotocamera e Foto si disattivano e resta File.

Gli allegati sono una striscia animata sopra il campo; si può inviare senza
testo, non durante la preparazione delle immagini. Messaggi, coda e guide
mostrano immagini, testo e chip dei file; il chip apre il testo con copia.
`Companion.send` scrive un documento per allegato e poi la richiesta con
`attachment_parts` (`lib/companion.dart:159`); con PC sotto protocollo 10
l'invio si ferma con un invito ad aggiornare (`lib/app.dart:847`). Le parti di
una richiesta annullata le scarta il telefono (`lib/app.dart:1253`).

Tema: dialog 28, menu a tendina 16, checkbox 5, progress arrotondati con traccia
`0xff45404d`. `outline` e `outlineVariant` sono espliciti: in
`ColorScheme.dark()` ricadono su `onSurface` e rendevano quasi bianchi divider e
bordi dei pulsanti outline. Test: `test/composer_attachments_test.dart`,
`test/composer_controls_test.dart`, `test/queued_bubble_test.dart`.

## Ragionamenti chiusi e apertura della chat — 20 novembre 2026

**Ragionamenti.** `_HistoryStep` (`lib/turn_history.dart`) non apre più il
ragionamento in corso: ogni blocco è chiuso di base, nei turni live e in quelli
salvati. Lo stato aperto è dell'`ExpansionTile` e non viene salvato da nessuna
parte, quindi rientrando nella chat (la lista viene ricostruita) è tutto chiuso.
Un aggiornamento live non richiude un blocco aperto dall'utente. Il gruppo
**Attività** in coda al turno in corso (`_HistoryGroup`, `initiallyExpanded:
live`) resta aperto finché il turno gira.

**Posizione alla riapertura.** `selectChat` azzera `landingAnchor`; alla prima
snapshot (`wasLoading`) lo imposta con `lastPromptIndex(messaggi)` (ultimo
messaggio `role == 'user'`) solo se la chat è a riposo: nessun turno in corso
(`busy` su questa chat, `liveRunning`), nessuna coda, nessuna guida. La lista è
`ConversationList` (`lib/chat_scroll.dart`), che atterra una sola volta mentre è
a opacità 0:

1. scende in fondo finché l'estensione si stabilizza (lista pigra, al massimo 8
   salti), con `scrollCacheExtent` di 30000 px perché l'ultimo scambio sia
   costruito;
2. misura il messaggio ancorato (`GlobalKey` + `getOffsetToReveal`) e calcola
   `landingOffset`: inizio del prompt, o inizio della risposta se il prompt è più
   alto del 40% dello schermo, meno 12 px, limitato a `[0, max]`; uno scambio che
   sta nello schermo finisce quindi in fondo;
3. salta lì e mostra la lista; senza ancora o con ancora non costruita (scambio
   oltre ~30000 px) resta in fondo.

Dopo l'atterraggio `ConversationList` non muove più lo scroll. Se la lista cresce,
`ChatScrollController.followAfterLayout` segue le snapshot della cronologia a
`extentAfter < 100` e quelle live della chat aperta a `< 120`, solo a lista ferma
sia prima sia dopo il layout. Con la vecchia logica, uno snapshot nei primi
120 px di un trascinamento chiamava `jumpTo`: annullava il gesto Flutter e
riportava al fondo anche il dito ancora premuto. La fixture di `chat_scroll_test`
riproduce il caso senza gateway; tocco, trascinamento e inerzia ora hanno la
precedenza. `send()` porta in fondo dopo l'invio, diretto o in coda. Non c'è paginazione della
cronologia sul telefono (`Companion.messages` legge tutto), quindi nessun
caricamento di messaggi vecchi può far saltare la vista.

Limiti noti: una guida a metà turno conta come ultimo prompt (il messaggio
salvato non porta il flag `guidance`); all'avvio da notifica i turni live
possono arrivare dopo la prima snapshot e una chat già in corso atterrare
sull'ultimo prompt invece che in fondo (nessuno scatto successivo); un blocco
aperto e poi portato molto fuori dalla cache della lista torna chiuso.

Test: `test/chat_scroll_test.dart` (`lastPromptIndex`, `landingOffset`, risposta
lunga, prompt alto, scambio corto, nessuna ancora, lista da 300 elementi non
uniformi, scambio da 40000 px, nessun movimento dopo l'apertura) e
`test/turn_history_test.dart` (ragionamenti chiusi, aperti a richiesta, chiusi
di nuovo alla rientrata).

Verifica: `flutter analyze` pulito e 82 test (72 + 10 nuovi). Prova su emulatore
con la build release e le chat esistenti dell'account di prova, in sola lettura:
ragionamenti e gruppo Attività chiusi, apertura a mano e di nuovo chiusi dopo
uscita e rientro; una chat con risposta lunga si apre sull'inizio dell'ultimo
prompt, una con scambio breve in fondo. Non provati su emulatore (coperti dai
test): turno in corso e invio di un messaggio.

Durante la prova la build release restava sullo spinner: `pubspec.lock` fissava
`shared_preferences_android` 2.5.0, che nelle release lancia `NoSuchMethodError`
su `SharedPreferences.getInstance()` (corretto dalla 2.5.2); senza dispositivi né
`loading=false` l'app mostrava «Nessun PC». Il lock ora usa la 2.5.4 (con lo SDK
installato si sono riallineati anche `matcher`, `meta`, `test_api`,
`vector_math`). Serve una nuova build mobile.

## v3, Super agents e notifiche come conversazioni — 2 dicembre 2026

**Navigazione e materiale (3 dicembre).** Il drawer usa la stessa `ChatLibrary`
della home, non più una lista separata di otto chat. Le sezioni Super agents,
Progetti e Recenti hanno comandi accessibili indipendenti. Il drawer apre
Super agents e Progetti, non Recenti; conserva le scelte e i progetti aperti
durante la sessione. Recenti mostra le ultime 12 chat non riservate agli agenti,
comprese quelle di progetto seguite dopo una menzione. Le chiusure della home
e del drawer non filtrano i risultati della ricerca. Restano sul desktop la
creazione dei progetti, la gestione degli agenti e l'albero delle chat collegate.

`GlassSurface` sfoca il contenuto retrostante (sigma 24), ne attenua la luminanza
preservando il colore, poi applica una tinta #F0F0F2 al 10%.
Il bordo speculare da 1 dp si vede appena
ed è più chiaro in alto; non ci sono gradienti di riempimento né ombre. Il vetro prende
il colore di ciò che scorre sotto. Nella chat l'intestazione è trasparente;
`ScrollEdges` sfoca e attenua i messaggi solo sotto intestazione e composer.
Il composer a riposo è una capsula a una riga.
Il composer può
sovrapporsi ai messaggi; l'altezza effettiva del composer diventa spazio
di fondo della lista. Tastiera, domande e consensi mantengono aree separate;
contrasto elevato e navigazione assistita disattivano trasparenza e blur.
Aprire o chiudere la tastiera non ricrea la lista (`ScrollEdges` costruisce
sempre lo stesso `Stack`): chi leggeva la fine la tiene in vista, un messaggio
più vecchio resta dov'era. **Vai in fondo** compare oltre mezzo schermo sopra
la fine (`chat_scroll.dart`, test in `chat_scroll_test.dart`).
È un materiale Flutter, non il renderer Liquid Glass di UIKit.

**Riferimenti iOS e interazioni RD.** `glass_menu.dart` sostituisce i popup
Material con un pannello glass alla quota della pillola Opzioni chat, nascosta
durante l'apertura. Il menu contiene titolo, icone, azioni e stati disabilitati.
`library_reveal.dart` tiene la sidebar sotto la chat: il piano superiore si
sposta dell'82% (massimo 390 dp) con una molla interrompibile, angoli arrotondati
e attenuazione. Striscia visibile, gesto dal bordo e Indietro conservano la
conversazione e lo scroll; a chiusura la molla viene riportata esattamente a
zero per non lasciare il contenuto bloccato ai tocchi.

Il detector RD fornito dall'utente è in `rd_gesture_detector.dart`, senza
analytics: fade a 0,6 finché il dito resta premuto, rilascio in 200 ms,
feedback aptico dopo l'accettazione del tap. Lo scroll annulla il tap.
`rd_controls.dart` applica questo comportamento ai controlli dell'app senza
splash, conservando tastiera, semantica e disabled. I widget standard restano
solo per layout e stile. Le disclosure usano `SizeTransition`, evitando
mutazioni di layout durante le animazioni a durata zero.

**Foto degli agenti.** Gli URL sono visibili anche nell'header della chat
diretta. Notifiche e shortcut Android ricevono foto scaricate e ridotte con
limiti di tempo/dimensione e cache in memoria; la decodifica non blocca
l'isolate UI. Se il push non contiene l'URL, si legge l'agente sincronizzato.
L'account è ricontrollato prima della visualizzazione. ActivityKit riceve una
miniatura negli attributi del turno e usa il vero marchio Auralisys, non il
fumetto generico. La foto compare su lock screen e Dynamic Island espansa;
compact/minimal mantengono il marchio. Il bridge limita la miniatura a 1400
byte e controlla il budget JSON. Cambi di foto valgono dal prossimo turno.
Su iOS foreground la foto può essere un allegato; il ritratto di comunicazione
in background richiede ancora NSE/Intents. Codice Swift e resa/aptica iPhone
non sono verificabili in questo ambiente Windows.

Le nuove preview provengono dal vero `Workspace` con soli trasporto e notifiche
fittizi (`workspace_glass_test.dart`, `integration_test/glass_controls_test.dart`),
non da una ricostruzione della schermata. I test coprono menu, underlay, ritorno,
collasso, scroll, pressioni, URL delle notifiche e annullamento di un download
avatar quando la Live Activity viene chiusa.

Parte mobile di AuraChat v3 (piano, sezioni 1, 5 e 9). Provata con
`flutter test` e su emulatore Android; **iOS e telefoni fisici non verificati**.

- **Indice v3** (`lib/history_v3.dart`). L'elenco delle chat si costruisce da
  `users/{uid}/projects` e `conversations` con le regole di lettura del piano
  (marcatori `deleted_at`, lucchetto `writing`, `epoch` / `rewritten_from`);
  `companion/state` non viene più letto. `metadataVersion` usa `synced_at`.
- **Protocollo 11.** Un PC con `RELAY_PROTOCOL` minore di 11 non è selezionabile
  e mostra l'invito ad aggiornare AuraChat sul PC.
- **Messaggi degli agenti** (`lib/agent_avatar.dart`). Nelle chat di un agente
  ogni messaggio mostra sigla, colore e nome dell'autore; un messaggio senza
  `author` è attribuito all'agente della chat. La scheda `ask_user`
  (`lib/question_card.dart`) mostra `title`, `recommended`, `why` e `round`; le
  schede in linea sconosciute mostrano titolo e testo.
- **Finestra di 30 minuti.** Aprire la chat di un agente sul telefono scrive
  l'osservazione `agent:{id}` per 30 minuti, oltre a quella della chat. Un push
  parte solo se la chat o uno dei suoi agenti è osservato; un turno iniziato
  dentro la finestra notifica ancora la propria fine (fino a 2 minuti dopo) e,
  mentre gira oltre la finestra, solo domande e blocchi. Desktop
  (`PushWatches::proof`) e Function (`watchAllows`) eseguono gli stessi casi di
  `functions/watch-window.cases.json`.
- **Notifiche Android come conversazioni** (`lib/agent_push.dart`, plugin locale
  `packages/agent_shortcuts`). Le notifiche degli agenti arrivano solo come
  dati: l'app disegna una `MessagingStyle` con l'agente come `Person`, avatar
  grande, risposta in linea e una scorciatoia di lunga durata per chat (apre la
  chat esatta). Da Android 7.1 a 10 più chat dello stesso agente possono
  comparire come scorciatoie omonime. Le sigle non ASCII non vengono disegnate
  nell'immagine della notifica.
- **iOS**: raggruppamento per agente (`thread-id`), categoria di risposta e
  callback di registrazione pronti; il ritratto di comunicazione nelle push
  in background richiede una Notification Service
  Extension con `INSendMessageIntent`, da costruire su un Mac.

Test: `test/history_v3_test.dart`, `test/agent_push_test.dart`,
`test/agent_ui_test.dart`, `test/prompt_edit_test.dart` e
`integration_test/agent_notifications_test.dart` (emulatore: MessagingStyle,
raggruppamento, risposta in linea, scorciatoia valida).

Verifica del 2 dicembre 2026: `flutter analyze` senza problemi, `flutter test`
127 passati, test su emulatore Android 1 passato. Non verificati: iOS, consegna
FCM/APNs reale, dispositivo Android fisico, avvio da scorciatoia o da notifica
su dispositivo, rimozione delle scorciatoie all'uscita dall'account. Serve una
nuova build mobile, che va distribuita solo insieme all'attivazione della v3.

## Menzioni @ e consenso a tempo — 2 dicembre 2026

Piano, sezione 12, come sul PC (`lib/mentions.dart`, `lib/consent_card.dart`).

- `@` nel composer apre l'elenco «Super agents» e poi i file del progetto,
  chiesti al PC con l'azione `project_paths`. Un agente scelto diventa un chip
  sopra il composer (segnato se in pausa); l'invio porta `mentions`, al
  massimo 6.
- Nel messaggio le menzioni sono pillole; ogni risposta arriva come card
  `agent_reply` con avatar, nome, stato e collegamento alla chat dell'agente.
- In coda un messaggio con menzioni non diventa mai guida: «Invia ora» durante
  un turno lo porta in testa alla coda (`ConversationQueue.promote`).
- La card di consenso ha le quattro scelte del PC, con la principale
  («Consenti per 10 minuti») in alto e Rifiuta in fondo, come nella proposta
  mobile.

Limiti noti: gli intervalli `pastes` non sono disegnati; una bolla con menzioni
è testo semplice con pillole (senza markdown e selezione); misure di chip ed
elenco approssimate rispetto alla proposta. Verifica: `flutter analyze` senza
problemi, `flutter test` 137 passati. Non verificati iOS e telefoni fisici.

## Sessioni della chat diretta di un Super agent — 3 dicembre 2026

Porta sul telefono le sessioni già presenti su PC e backend
(`lib/agent_sessions.dart`).

- **Ambito.** Solo la chat diretta: `agent_id` presente e id
  `{agent_id}-direct`. Training, team e chat di progetto seguite restano intere.
- **Divisione.** Le regole di `super_agents/sessions.rs` (`starts_in`) si
  applicano nel fuso del telefono. Una nuova sessione inizia:
  - dopo un messaggio con l'evento `session`/`close`;
  - al cambio di giorno, se il messaggio è dell'utente o se sono passati
    almeno 30 minuti.

  Se l'ultimo messaggio chiude la sessione, si apre una sessione vuota. La chat
  si divide solo da due sessioni in su.
- **Una sola chat.** Si vede solo la sessione corrente. Le precedenti sono card
  inline che scorrono con il testo. Ogni card mostra:
  - «Oggi» o la data, con l'anno se è diverso;
  - l'orario, se lo stesso giorno ha più sessioni;
  - messaggi, token, costo e prima richiesta dell'utente.

  Toccare la card mostra solo quella sessione, dall'inizio, con la barra fissa
  «Torna alla chat», titolo e consumo. Il ritorno riporta la card in vista; un
  nuovo messaggio dell'utente chiude la vista. Guide, coda e risposte live non
  compaiono nello storico aperto. Il ritorno conserva il punto di lettura anche
  quando la card è lontana dalla prima schermata di cronologia.
- **Consumo.** È la somma degli eventi `usage` della sessione; durante un turno
  si ignorano quelli con data uguale o successiva al suo inizio. Il chip
  dell'intestazione è presente anche con una sola sessione, prima di qualsiasi
  divisione, e apre un foglio con ingresso, uscita, richieste e costo.
- **Chiudi sessione.** È nel menu ⋯ e invia l'azione companion `close_session`.
  Dopo la conferma del PC il telefono aggiunge l'evento di chiusura, finché la
  cronologia non si aggiorna. Rifiuti ed errori non chiudono la sessione; una
  conferma tardiva non aggiunge la chiusura a un messaggio più recente.
  L'azione si vede solo nella chat diretta, a chat ferma, con messaggi e
  nessuna sessione aperta; durante il turno o con una coda è nascosta, non
  disabilitata. Un PC vecchio risponde
  `unsupported_remote_action`: il telefono chiede di aggiornare AuraChat.
- **Chiusura automatica (7 dicembre 2026).** Una sessione chiusa dal PC
  perché piena (evento con `auto: true`, vedi [[Desktop gateway - Tauri]])
  lascia in vista l'ultima risposta come sessione corrente fino al messaggio
  successivo; solo la chiusura a mano la piega subito (`_closedByHand` in
  `agent_sessions.dart`).
- **Lingua.** Testi delle sessioni e formattazione dei numeri in inglese se la
  lingua del telefono è `en`, altrimenti in italiano. Le stringhe corrispondono
  a quelle del desktop.

Test: `test/agent_sessions_test.dart`, `test/chat_actions_test.dart`,
`test/workspace_sessions_test.dart` e `integration_test/agent_sessions_test.dart`.
Widget e integration test eseguono la schermata `Workspace` reale, sostituendo
solo companion e notifiche con fixture (`test/support/session_workspace.dart`),
senza Firebase o gateway. Coprono consumo della prima sessione, raggruppamento,
storico isolato, ritorno alla card, IT/EN, azione close e rifiuto del PC.
Verifica del 3 dicembre 2026: `flutter analyze --no-pub` pulito,
`flutter test --no-pub` 171 test superati; 8 scenari della schermata reale
superati anche sull'emulatore Android, con nove screenshot di fixture.
Non verificati: `close_session` contro un PC reale, iOS e telefoni fisici.

## Chat di lavoro e badge tra dispositivi — 4 dicembre 2026

Progetti e Recenti non mostrano le chat di progetto create e ancora gestite
da un agente. Restano visibili le chat personali affidate con `@` e quelle
restituite all'utente. Le figlie attive sono accessibili sotto l'agente;
la card `agent_project_chat` nella diretta riapre la conversazione anche dopo
la consegna (`mobile/lib/app.dart:2657`, `mobile/lib/turn_history.dart:456`).

Il badge della diretta non si azzera solo perché è arrivata una notifica.
Il companion in primo piano invia `agent_mark_read` per i messaggi mostrati
al gateway selezionato (`mobile/lib/app.dart:717`). Il desktop confronta
lunghezza e ultimo timestamp prima di aggiornare la ricevuta
(`desktop/src-tauri/src/super_agents/agents.rs:287`): un messaggio arrivato
nel frattempo rimane non letto. Board e registro dei consumi restano sul
desktop; la Dashboard arriva sul telefono nella sezione successiva. La 0.1.13
non è una nuova distribuzione Flutter.

## Dashboard sul telefono — 4 dicembre 2026

La **Dashboard** è la home del companion: l'app si apre lì, sul PC
selezionato. Il menu laterale ha tre sezioni (`HomeSection` in
`lib/library_drawer.dart:9`: Dashboard, Chat e progetti, Skill) e, come sul
desktop, toccarne una cambia il contenuto principale invece di aprire una
pagina sopra (`openSection`/`sectionView`, `lib/app.dart:1825`). Indietro
(`PopScope`, `lib/app.dart:2745`) va da chat a sezione, da sezione a Dashboard
e poi esce. Il compositore è nascosto sulla pagina Skill. Gli
elenchi Attività in corso, Super agents attivi e Chat attive usano una card
per riga, con avatar per gli agenti e chevron a destra; mostrano tre righe e
poi «Mostra tutti». I filtri Periodo (7/30/90 giorni), Progetto e Super agent
sono chip compatti in una riga scorrevole in orizzontale: `RDSelect(chip:
true)` (`lib/glass_menu.dart:193`, `lib/dashboard_page.dart:488`) apre il menu
glass ancorato al chip, non dropdown nativi. Token e costo hanno due grafici
giornalieri da toccare o scorrere col dito (vibrazione leggera a ogni giorno)
e la tabella «Dati giornalieri».

Progetti, chat e agenti arrivano già da Firestore (`ChatIndex`). Consumi,
chat in esecuzione e attività arrivano dall'azione companion `dashboard`
(`desktop/src-tauri/src/companion.rs:1187`), richiesta all'apertura,
trascinando in basso, con **Aggiorna** e ogni 30 secondi solo con l'app in
primo piano (`lib/dashboard_page.dart:297`). Ogni aggiornamento è una
richiesta di controllo Firestore. Le regole di giorni non registrati, costo
sconosciuto e zero sono quelle del desktop (`lib/dashboard_page.dart:76`).

Una riga apre la sua chat: la diretta dell'agente, la chat in esecuzione o
la conversazione dell'attività (o della prima delega attiva,
`lib/dashboard_page.dart:215`). Sul telefono non c'è la Board. Serve un PC con
`RELAY_PROTOCOL` 12, cioè AuraChat desktop 0.3.0 o successiva
(`lib/dashboard_page.dart:12`); un PC con protocollo 11
resta selezionabile e mostra «Aggiorna AuraChat sul PC per vedere la
Dashboard.»

![Dashboard come home del telefono: chip dei filtri sopra le card di attività, agenti e chat](../../Design/Riferimenti/dashboard-mobile.png)

Verifica del 4 dicembre 2026: `flutter analyze` pulito, `flutter test` 189
passati dopo Dashboard come home e filtri a chip (prima 187), test Rust nativi
90 passati;
schermate di fixture a 390 e 768 px. Non verificati: giro completo con un PC
reale via Firestore, iOS e telefoni fisici. Serve una nuova build mobile.

## Tabelle nei messaggi — 3 dicembre 2026

- Le tabelle markdown delle risposte e della cronologia dei turni diventano una
  card per riga (`lib/markdown_table.dart`): la sintassi `_RowCardsSyntax`
  avvolge la `table` in un tag `aura-table` che il pacchetto lascia al builder.
- Stesse regole del desktop (`tableMessage`): indice unito al titolo, tabelle
  chiave–valore brevi su una riga, una colonna come elenco, celle vuote omesse.
- Copia come messaggio con la sintassi di WhatsApp (`*titolo*`,
  `_etichetta:_ valore`, link `testo (url)`).

Test: `test/markdown_table_test.dart`. Non verificato l'incolla in WhatsApp
reale.

## La chat lunga si rileggeva a ogni messaggio — 9 dicembre 2026

Il render era già a posto: `app.dart` costruisce solo i `MessageView` della
sessione mostrata, come ora fa anche il desktop. Il costo stava nel trasporto.

Firestore manda una nuova istantanea di `messages` ogni volta che arriva un
messaggio, e le regole §1 (`planRead`) decodificano la versione intera: ogni
istantanea rifaceva da capo la ricomposizione dei messaggi spezzati. Nella chat
diretta di Rodrigo — 1166 messaggi, 25 oltre i 900 KB, 70 documenti `parts` —
`decodeMessages` faceva 25 `get()` in fila sulle sottoraccolte `parts` e poi
`jsonDecode` di ~70 MB sull'isolate dell'interfaccia. A ogni aggiornamento.

Ora la parte pura sta in `assembleMessages` (`history_v3.dart`): le `parts` di
tutti i messaggi ancora da leggere si chiedono insieme con una sola `Future.wait`;
una cache viva quanto la chat aperta, con chiave `sequenza/epoch`, conserva ciò a
cui ogni messaggio spezzato si è ricomposto, così l'istantanea successiva non
rilegge e non riparsa niente di già fatto; un messaggio riscritto porta un epoch
nuovo, quindi viene riletto e la voce vecchia cade. Il `jsonDecode` dei pezzi
passa per `Isolate.run`, fuori dall'isolate dell'interfaccia.

Le regole §1 non sono state toccate: parti mancanti restano `StateError`, il
lettore aspetta, e nulla entra in cache finché il messaggio non è intero.

Resta che la **prima** apertura legge comunque tutta la cronologia. Per mostrare
solo l'ultima sessione servirebbe una lettura a finestra, e la regola di
completezza oggi vale sull'intera chat; inoltre le card delle sessioni passate
mostrano titolo, conteggio e costo, che oggi si calcolano solo avendo tutti i
messaggi. Sarebbe un riassunto per sessione pubblicato dal desktop, cioè un
cambio di contratto su tre componenti: non aperto qui.

Test: gruppo `assembleMessages` in `test/history_v3_test.dart` (lettura unica,
riuso fra istantanee, riscrittura, parti mancanti, parte di un altro messaggio,
`part_count` non valido). Suite mobile 198 test verdi, `flutter analyze` pulito.
Non verificato su un telefono reale con un PC che scrive.
