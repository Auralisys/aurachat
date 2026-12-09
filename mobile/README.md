# AuraChat mobile

Client Flutter Android e iOS del gateway Windows, nella stessa root del desktop.
L'app usa Firebase Auth (stessa email/password), Firestore e notifiche FCM.
Android package: `dev.aurachat.mobile`. Il progetto Firebase è `auralisys-chat`.
Il file google-services.json e FirebaseOptions contengono identificativi pubblici,
non chiavi dei provider. Le chiavi LLM non sono lette dal telefono.

## Avvio

Dal progetto mobile:

```powershell
flutter pub get
flutter run -d emulator-5554
```

Avvia anche il desktop aggiornato. Scegli il PC nell'intestazione: il nome è
`utente Windows · computer`. Il segnale di presenza scade dopo 45 secondi.
Il desktop resta attivo nel tray quando la finestra viene chiusa.

La cronologia mostra chat libere e progetti del desktop. Una nuova chat può
appartenere a un progetto esistente; cartelle e permessi rimangono sul PC.
Il selettore del composer sceglie il modello. Le operazioni che richiedono consenso
si autorizzano dal telefono con la stessa anteprima usata dal desktop.
Le richieste in corso si ritrovano riaprendo l'app. Stop annulla una richiesta
ancora in coda oppure interrompe il turno del desktop, conservando il testo parziale.
Durante un turno il telefono segue `live_turns`: mostra testo parziale, reasoning
richiudibile, tool e sub-agenti, e un indicatore nelle chat che stanno lavorando,
anche per i turni avviati dal desktop. A fine turno il testo definitivo arriva
dai messaggi salvati. Le domande interattive (`ask_user`) compaiono come schede
nella chat aperta e si rispondono dal telefono con le stesse azioni del desktop
(risposta, scelta multipla, testo libero, discuti, salta o chiudi); generano
anch'esse una notifica quando il turno resta in attesa.
Un messaggio in coda mandato con **Invia subito** durante un turno resta visibile
come **Guida · in attesa** finché il modello non lo legge (lista `guidance` del
documento live, anche per le guide inviate dal desktop): **Modifica** lo ritira
(`withdraw_guidance`) e lo riporta nel composer, e il nuovo invio torna guida;
**Annulla invio** lo ritira. Se il modello l'ha già letto resta nella cronologia.
Gli ID letti restano memorizzati per tutto il turno: una ricevuta di invio tardiva
o un aggiornamento live arretrato non rendono nuovamente modificabile la guida.

## Configurazione esterna ancora necessaria

1. Regole Firestore pubblicate e verificate il 17 ottobre 2026: rimossa la regola globale permissiva; consentito
   accesso soltanto al proprietario di `users/{uid}` e di tutte le sottocollezioni:
   `request.auth != null && request.auth.uid == uid`.
   La prova diagnostica del gateway richiede che leggere un documento di un altro
   UID dia 403; non sostituisce le regole. Il controllo remoto resta disabilitato
   finché questa verifica non passa. La pubblicazione automatica delle regole
   è stata rifiutata dalla revisione automatica; la pubblicazione è stata eseguita dall'utente in console.
2. Mittente scelto: Cloud Function `completionPush` in `europe-west3`, con Blaze
   abilitato dall'utente. Nessuna credenziale amministrativa da configurare sui PC.
3. Dalla root, distribuire il mittente:

```powershell
firebase deploy --only functions:aurachat:completionPush --project auralisys-chat --force
firebase functions:artifacts:setpolicy --location europe-west3 --days 1 --project auralisys-chat --force
```

FCM viene registrato dopo l'accesso; Android chiede il permesso notifiche.
Dal protocollo desktop 7 le push sono **opt-in per chat**: arrivano solo per le
chat aperte o usate dal telefono negli ultimi 30 minuti (o durante il turno che
termina). Aprire una chat, tornare in primo piano o restarci invia un `watch` al
PC al massimo ogni 4 minuti; scrivere nella stessa chat dal PC smette di seguirla.
Senza chat aperta il telefono invia solo un segnale di presenza (`notify:false`)
che rende il relay più reattivo senza abilitare push.
La funzione invia una notifica per risposta completa (compresi gli strumenti e
sub-agenti del turno), anche per esito fallito/interrotto.
La dettatura non invia notifiche di trascrizione completata o fallita: testo ed
errori sono già nel compositore. Il mittente scarta anche gli eventi
`transcription` rimasti nelle code dei desktop precedenti.
Le richieste di approvazione generano anch'esse una notifica. Android visualizza
le push di sistema in background e dopo normale chiusura del processo; in primo
piano il client usa lo stesso canale locale nativo ad alta priorità, non un banner
custom. Le altre chat notificano anche con l'app aperta; solo la risposta della
chat effettivamente aperta sullo stesso PC viene soppressa, mentre le approvazioni
notificano sempre. iOS disabilita la presentazione automatica foreground di FCM
per non duplicare il banner locale.
Il tap di una push di sistema o locale conserva account, PC e conversazione:
funziona da avvio a freddo, background o app aperta su un'altra chat. La destinazione
attende login, dispositivi e indice aggiornato (fino a 20 secondi), chiude
menu/impostazioni e apre la chat nel suo progetto e sul PC della notifica.
Una notifica di un altro account non apre chat nell'account corrente; destinazioni
rimosse/non sincronizzate mostrano un avviso, senza aprire una chat diversa.
Le vecchie notifiche locali con il solo ID chat non sono riutilizzate come link
perché non identificano il proprietario: usare una nuova notifica.
Le impostazioni del sistema (permesso negato, Non disturbare o arresto forzato)
possono impedire la visualizzazione. Il logout rimuove la registrazione push.

### Live Activity su iPhone (iOS 16.2+)

La scheda nasce **solo sull’iPhone che apre AuraChat e visualizza la chat mentre il PC lavora**.
Un turno avviato soltanto sul PC, la libreria aperta o lo sblocco del telefono non bastano.
Le normali notifiche mantengono la loro finestra di 30 minuti; non autorizzano
l’avvio remoto di una Live Activity. Una scheda già avviata segue solo quel turno,
anche a telefono bloccato. Il tap riapre la chat verificando account e PC.

In corso: titolo, tempo trascorso e anteprima della risposta pubblica. Se il
segnale scade, appare **In attesa di aggiornamenti**. Solo l’esito esplicito del
PC dà **Completata**, **Interrotta** o **Terminata con errore**: sul blocco schermo
restano titolo ed esito, senza timer né anteprima. La rimozione è richiesta dopo
cinque minuti; iOS governa visibilità e permanenza, anche sulla Dynamic Island.

Il target WidgetKit `TurnActivity` va firmato insieme a Runner. In background le
Functions `turnActivityPush` e `turnActivityRegistration` mandano ad APNs via FCM
solo `update`/`end` per il token ActivityKit del telefono, PC, chat e turno
corrispondenti. Non usano token *push-to-start*. Gli aggiornamenti intermedi sono
raggruppati per minuto; la fine non viene ritardata. I token rimangono nel documento
privato `users/{uid}/phones/{installation}`. Prima del rilascio, distribuire i due
trigger e verificare su un iPhone firmato il passaggio da app aperta a schermo
bloccato e i tre esiti del turno; i test sintetici non verificano la consegna Apple.

## Interfaccia mobile — 18 ottobre 2026

### Controlli glass e navigazione — 3 dicembre 2026

`GlassSurface` e `RoundButton` in `lib/ui.dart` seguono i riferimenti ChatGPT
per iPhone forniti dall'utente: sfondo sfocato (sigma 24), luminanza attenuata
senza perdere il colore (`ColorFilter`, saturazione ×5,5 e scala 0,18),
sotto una tinta neutra #F0F0F2 al 10%. Una bolla sotto il menu ne colora
visibilmente il materiale, invece di restare coperta da un pannello grigio.
Il bordo speculare da 1 dp è appena visibile e un po' più chiaro in alto. Nessun
gradiente di riempimento né ombre, che il blur catturerebbe. A tastiera chiusa il
composer è una capsula a una riga
(+, campo, microfono) e si espande quando c'è testo. Nella chat l'intestazione è
trasparente: `ScrollEdges` (in `ConversationList`) sfoca e attenua progressivamente
i messaggi solo nelle fasce dell'intestazione e del composer, come lo scroll edge
effect di iOS; sotto la barra il testo torna nitido. Con errori, caricamento o
tastiera l'intestazione torna opaca. Nella conversazione i messaggi scorrono dietro il composer a tastiera chiusa;
in fondo alla lista rimane lo spazio per leggere l'ultima riga. Con tastiera,
domande o richieste di consenso il composer occupa il proprio spazio.
Aprire o chiudere la tastiera non riporta la chat in cima: chi leggeva la fine
la tiene in vista e un messaggio più vecchio resta dov'era. Risalendo di oltre
mezzo schermo compare **Vai in fondo** (`lib/chat_scroll.dart`, test
`test/chat_scroll_test.dart`).
Il materiale e riservato ai controlli flottanti (menu/sidebar, ricerca, Nuova
chat, opzioni chat) e al contenitore del composer, non a ogni sua icona.
Allega, modello, permessi e dettatura tornano semplici, senza cerchi o bordi,
con glifo chiaro #F5F0FF come l'occhio della password nel login. Invio, stop e
conferma della dettatura sono un disco bianco #F5F0FF con glifo #1B191F (invio
disabilitato: #3A3542 con glifo #9D97A6). Mentre
si detta, testo e strumenti sono sostituiti da un’onda chiara che segue il
livello reale del microfono (statica con movimento ridotto), X e ✓: X
(`cancelDictation`) annulla la registrazione senza trascriverla né inviarla,
✓ (`finishDictation`) trascrive e aggiunge il testo alla bozza senza inviare;
anche il timeout di 60 s finisce nella bozza. Il login
mostra il logo ufficiale (`assets/logo.svg` = `desktop/ui/assets/logo-auralisys.svg`).
I medaglioni degli allegati e i badge dei commenti usano il glass. Pannelli e
bolle restano opachi. Nel menu laterale **Super agents**, **Progetti** e
**Recenti** si aprono e chiudono separatamente. Recenti parte chiusa e include
le ultime 12 chat libere o di progetto. Una chat di progetto seguita da un
agente resta nel progetto; una chat creata dall'agente compare sotto il suo
nome solo mentre è attiva e rimane raggiungibile dalla card nella diretta.
Dirette, training e team hanno una sezione propria. Il badge della diretta si
aggiorna anche sul PC quando la cronologia è visibile sul telefono in primo piano.
Anche la home ha sezioni richiudibili: home e menu ricordano le proprie scelte
durante la sessione. La ricerca è indipendente dalle sezioni chiuse:
filtra l’indice per Tutti, Chat,
Progetti o Super agents, senza cercare nel contenuto dei messaggi.

**Opzioni chat** apre un pannello glass arrotondato alla quota del pulsante,
con titolo e azioni leggibili; la pillola sottostante resta nascosta finché
il pannello è aperto. Menu della coda e selettori usano lo stesso componente
(`lib/glass_menu.dart`), non il popup Material.
`LibraryReveal` tiene la sidebar dietro al contenuto: la chat si sposta
dell'82% della larghezza (massimo 390 dp), senza cambiare posizione di lettura.
Il bordo sinistro consente il trascinamento; striscia della chat e Indietro
richiudono il menu. La molla è interrompibile e termina su una posizione
esatta, per riabilitare sempre i tocchi nella chat dopo la chiusura.

I controlli dell'app usano `RDGestureDetector`, adattato dal file fornito
dall'utente **senza analytics**: opacità 0,6 mantenuta durante la pressione,
rilascio in 200 ms e feedback aptico alla conferma. Un trascinamento annulla
il tap, non lo esegue. Restano focus, Invio/Spazio, semantica e stati disabilitati.
`rd_controls.dart` riusa i widget standard solo per layout e stile; i tocchi
sono gestiti da RD, senza splash InkWell. Checkbox, radio, switch, disclosure,
chip, immagini e azioni delle schede seguono lo stesso criterio.

Durante un aggiornamento live o della cronologia, la chat segue il fondo solo
se il contenuto cresce e la lista era vicina al fondo e ferma. Un dito sullo
schermo, un trascinamento o lo scorrimento per inerzia hanno la precedenza.

La chat diretta di un Super agent (`agent_id`, id `{agent_id}-direct`) resta
una sola chat divisa in sessioni (`lib/agent_sessions.dart`), con le stesse
regole di `desktop/src-tauri/src/super_agents/sessions.rs` nel fuso del
telefono. Una sessione nuova inizia dopo «Chiudi sessione», oppure al cambio
di giorno se scrive l'utente o se sono passati almeno 30 minuti. Si vede solo
la sessione corrente. Ogni sessione precedente è una card nel flusso dei
messaggi, non fissata in alto. La card mostra «Oggi» o la data, con l'orario
se il giorno ha più sessioni, messaggi, token, costo e la prima richiesta.
Toccando la card si vede solo quella sessione, con la barra «Torna alla chat»
e il suo consumo, senza risposte live, guide o messaggi in coda della sessione
corrente. Il ritorno ripristina la card anche nelle cronologie lunghe.
Il chip dell'intestazione mostra il consumo anche prima della prima divisione
in giorni: è la somma degli eventi `usage` della sessione mostrata. Un nuovo
messaggio dell'utente chiude la vista. «Chiudi sessione» (menu ⋯, azione
`close_session`) compare solo a chat ferma, non come voce disabilitata durante
un turno o con messaggi in coda. La chiusura locale segue la conferma del PC;
un errore non chiude nulla e una conferma tardiva non chiude messaggi più recenti.
Le etichette delle sessioni e i numeri seguono la lingua del telefono
(inglese per `en`, italiano altrimenti). Un PC non aggiornato risponde
`unsupported_remote_action` e il telefono invita ad aggiornare AuraChat.

### Apertura di una chat lunga: cosa si rilegge e cosa no

Firestore consegna una nuova istantanea della sottoraccolta `messages` ogni
volta che arriva un messaggio, e le regole di lettura dei contratti §1
(`planRead`) decodificano **la versione intera**: prima, a ogni istantanea, i
messaggi grandi venivano riletti dalla rete e riparsati da capo. Nella chat
diretta di Rodrigo sono 1166 messaggi, di cui 25 oltre i 900 KB (quindi spezzati
in 70 documenti `parts`): ogni aggiornamento valeva 25 letture Firestore in fila
più il parsing di ~70 MB di JSON sull'isolate dell'interfaccia.

`assembleMessages` (`lib/history_v3.dart`, puro e testato) ora:

- chiede **insieme** le `parts` di tutti i messaggi ancora da leggere, invece di
  una `get()` per messaggio in sequenza;
- tiene in una cache, viva quanto la chat aperta, ciò a cui ogni messaggio
  spezzato si è ricomposto, con chiave `sequenza/epoch`: l'istantanea successiva
  non rilegge e non riparsa nulla di già fatto, e un messaggio riscritto (epoch
  nuovo) viene riletto e quello vecchio buttato;
- affida il `jsonDecode` dei pezzi a `Isolate.run`, fuori dall'isolate
  dell'interfaccia (`Companion._parseInBackground`).

Le regole §1 non cambiano: parti mancanti restano `StateError` e il lettore
continua ad aspettare, e nulla entra in cache finché il messaggio non si è
ricomposto per intero. La **prima** apertura legge ancora tutta la cronologia:
mostrare solo l'ultima sessione richiede una lettura a finestra, cioè cambiare
la regola di completezza (oggi vale sull'intera chat) e far pubblicare al
desktop un riassunto per sessione — non è stato fatto qui.

Verifica: gruppo `assembleMessages` in `test/history_v3_test.dart`.

La distinzione tra superficie e strumenti segue il confronto diretto con le
[immagini ufficiali ChatGPT per iPhone](https://apps.apple.com/us/app/chatgpt/id6448311069),
in particolare "Create new worlds" e "Get quick answers": campo a capsula
traslucido con icone interne semplici, menu rotondo e azioni dell'intestazione
raggruppate. Non si aggiungono azioni o si cambia la navigazione per copiarle;
le immagini statiche non permettono di verificare rifrazione o animazioni.

I dischi compatti sono da 40 dp con target da 48 dp; le icone semplici mantengono
gli stessi target invisibili senza aggiungere spazio decorativo. Su telefoni stretti stop
e invio in coda mandano la barra su due righe senza nascondere azioni. Restano
tooltip, focus da tastiera, stati disabilitati e annullamento della pressione.
Contrasto elevato e navigazione assistita rendono il materiale opaco senza blur.
Le transizioni del composer rispettano Reduce Motion.
Flutter non espone Reduce Transparency in `MediaQuery` su questo SDK: non si
promette il collegamento automatico a quell'impostazione iOS.

Toolchain mantenuto: **Flutter 3.44.4 / Dart 3.12.2**, vincolo Dart `^3.12.2`,
`cupertino_icons` risolto a **1.0.9**. Nessuna nuova dipendenza.
Alla verifica del 2 dicembre lo stable disponibile e **Flutter 3.50.1 /
Dart 3.14.0**. [`cupertino_ui` 1.1.7](https://pub.dev/packages/cupertino_ui)
richiede Flutter `>=3.47.0` e Dart `^3.13.0`: e la libreria Cupertino estratta
dal framework, non un motivo per migrare i controlli Material esistenti.
[`cupertino_native` 0.1.1](https://pub.dev/packages/cupertino_native) ospita
controlli UIKit/AppKit e richiede Xcode 26 per Liquid Glass; su Android usa
fallback. [`liquid_glass_renderer` 1.0.0-dev.3](https://pub.dev/packages/liquid_glass_renderer)
richiede Flutter `>=3.47.0`, Dart `>=3.13.0 <4.0.0` e, per la rifrazione completa,
Impeller/Flutter GPU in anteprima. Qui si usa il `BackdropFilter` stabile del
framework: vetro satinato multipiattaforma, non rifrazione nativa Apple.
La build Android attuale riesce, ma segnala che `firebase_auth`/`firebase_core`
usano ancora Kotlin Gradle Plugin: un futuro upgrade Flutter richiedera anche
di verificare la migrazione di questi plugin al Kotlin integrato.

Anteprime e interazioni Android senza Firebase, gateway o chiamate al modello:

```powershell
$env:AURACHAT_TEST_SHOTS = 'C:\temp\aurachat-glass'
flutter drive --driver=test_driver\skills_ui.dart --target=integration_test\glass_controls_test.dart -d emulator-5554
```

Il driver usa il vero `Workspace` con trasporto fittizio e salva le preview
di chat, menu glass e sidebar sotto il contenuto, oltre alle sessioni descritte
qui sotto. Verifica apertura/chiusura, sezioni, gesto dal bordo, Indietro e
scorrimento verticale senza cambiare chat o dati reali.
Le prove widget coprono anche 320 dp, testo al 200%, tastiera, coda/stop,
accessibilita e contrasto su sfondi bianchi/neri. L'emulatore non certifica
fluidita o consumo GPU su telefono reale; build e resa iOS richiedono macOS/device.

Le sessioni della chat diretta hanno un percorso proprio, con una chat fittizia
di quattro sessioni in ora locale:

```powershell
flutter drive --driver=test_driver\skills_ui.dart --target=integration_test\agent_sessions_test.dart -d emulator-5554
```

Salva nove PNG: prima sessione, sessione corrente, card, sessione aperta, consumo,
ritorno, menu, chiusura e storico isolato da guida/coda live.
I test usano il vero `Workspace`, con trasporto companion e notifiche fittizi:
nessun collegamento Firebase o gateway. Gli stessi percorsi si eseguono come
widget test in `test/workspace_sessions_test.dart`, includendo errori di chiusura,
ritorno a card lontane e testi IT/EN.

### Avatar URL, notifiche e Live Activity

Gli avatar URL dei Super agent compaiono in sidebar, menzioni, autori dei
messaggi e intestazione della chat diretta. Sigla e colore restano il fallback.
Le notifiche Android e le scorciatoie conversazione usano la foto dell'agente.
Per i payload precedenti senza `avatar_url`, il telefono legge l'agente
sincronizzato; ricontrolla l'account dopo le operazioni asincrone.
La chiave Person mantiene URL e identità anche nello storico della notifica:
una foto aggiornata non trasforma lo stesso agente in un gruppo.

`agent_photo.dart` limita download e decodifica (HTTP(S), 3 s, 2 MiB, 16 MP);
il resize avviene fuori dall'isolate UI e la cache è solo in memoria.
ActivityKit riceve una piccola miniatura JPEG negli attributi del turno;
il bridge applica il limite di 1400 byte e il budget JSON prima dell'avvio.
Lock screen e Dynamic Island espansa mostrano la foto; il logo ufficiale
Auralisys sostituisce l'icona generica dei messaggi, anche in compact/minimal.
Gli attributi sono immutabili: un nuovo avatar compare al prossimo avvio.

Su iOS foreground la notifica può includere la foto come allegato, non come
ritratto di comunicazione nativo. In background resta l'alert APNs esistente:
per il ritratto servono Notification Service Extension e `INSendMessageIntent`,
non aggiunti qui. Firma, build Swift, APNs, Live Activity e feedback aptico
fisico richiedono ancora verifica su un iPhone; l'emulatore Android non li certifica.

Le chat avviate da Android usano gli stessi tool MCP del PC: discovery delle
configurazioni globali di altri client, importazione della singola integrazione
e connessione previa approvazione. Configurazioni e login CLI restano sul PC;
il telefono non importa credenziali. Una lista AuraChat vuota non esclude
integrazioni installate in altri client; il modello deve verificarle prima di
richiedere stack trace copiati o un browser.

Aggiornamento 22 ottobre: nella chat aperta il pulsante in alto a destra e
**Opzioni chat** (`...`): attività e cambiamenti, rinomina, copia conversazione
ed elimina con conferma.
Nuova chat è disponibile anche accanto a Opzioni chat, oltre che dalla home e dal menu laterale.
Rinomina/eliminazione richiedono PC online e fermo per quella chat; la coda
locale di messaggi deve essere vuota. Il PC ricontrolla titolo e timestamp:
una chat modificata nel frattempo non viene cancellata. La copia usa il testo
caricato sul telefono, senza inviarlo a servizi esterni.

**Attività e cambiamenti** raccoglie output finali pubblicati (non file
temporanei), fonti e allegati, agenti e attività sincronizzate, anche offline.
I link HTTP(S) si aprono direttamente nel browser del telefono; per i file
prodotti sul PC viene copiato il percorso, non simulato un download.
Il riepilogo segue i nuovi messaggi e il turno live. Le shell vengono richieste
all'apertura, a fine turno e con Aggiorna: solo processi attivi o durati almeno
15 secondi, fino a 20, con anteprima limitata dell'output.

Con desktop **protocollo 5 o successivo** e PC online, le chat di progetto mostrano anche
Git: scoperta dei repository autorizzati, selezione iniziale del più modificato
(righe aggiunte/rimosse, poi numero di file), scelta manuale e stage/unstage
per file o gruppo. **Commit…** e **Commit e push…** richiedono uno stage non
vuoto, mostrano il diff e il messaggio modificabile (generabile con AI), e
non salvano senza **Conferma commit**. Il push ha una conferma separata con
remoto, branch e HEAD, anche dopo un commit riuscito. Il commit include tutto
lo stage del repository selezionato, inclusi file preparati sul PC. Non cambia
repository tra commit e push. Lo stato si aggiorna all'apertura, dopo le
azioni, a fine turno e con Aggiorna; non esegue polling Git continuo.
Le operazioni usano gli stessi controlli del desktop su account, consensi
locali, chat/progetto e revisioni. Durante le conversazioni attive restano
disponibili solo le letture. Errori o esiti incerti non provocano retry delle
mutazioni: controllare il PC prima di riprovare. Nessun reset, scarto o
force-push remoto viene esposto. I desktop precedenti mostrano l'invito ad
aggiornare senza impedire la consultazione delle attività.

**Menu > Skill** gestisce le skill del PC selezionato: globali, oppure globali
e del progetto scelto. Le skill sono attive di base; gli interruttori persistono
sul PC per account AuraChat e non modificano gli altri editor. `/nome` mostra
anche le globali nelle chat libere. Il progetto ha precedenza per nomi omonimi;
le disattivate non compaiono nel picker e non sono caricabili dal modello.
Le istruzioni gia presenti in una conversazione non vengono eliminate.
La ricerca filtra la lista; **Cerca su skills.sh** cerca nel catalogo pubblico
tramite il PC. **Installa** mostra repository, PC e ambito globale e richiede
conferma prima di scaricare/eseguire npx sul desktop (Node.js 22.20+ e Git).
Non installa codice Android o software sul telefono. Richiede desktop con
protocollo 4; desktop vecchi mostrano un invito ad aggiornare.
Timeout/esiti incerti non vengono ritentati automaticamente: controllare il PC.

Home con progetti espandibili e recenti, ricerca e campo compatto in basso,
ispirata ai riferimenti iOS forniti dall'utente. Palette del desktop e bolle
utente viola. Menu laterale per navigazione e account; controlli circolari da
48 dp, PC/progetto allineati a sinistra. A tastiera chiusa il composer resta su
una riga; il **+** dà accesso anche alle opzioni con tastiera fisica. A tastiera
aperta appaiono progetto (nelle nuove chat), modello e permessi; testo fino a
quattro righe, poi scorrimento interno.
Le transizioni rispettano l'impostazione di riduzione delle animazioni.

Protocollo desktop 2: il dispositivo pubblica `project_permissions` per i progetti
dell'account. La nuova azione `permission` usa lo stesso comando del desktop,
verifica appartenenza e blocco durante i turni attivi; il passaggio a `full`
richiede conferma esplicita nell'app e `confirm_full_access: true` nel backend.
I permessi rimangono locali al PC selezionato. Le chat libere spiegano il legame
con i progetti. L'interfaccia desktop si aggiorna anche dopo una modifica remota.

Verifica: analisi Flutter senza problemi, sei test widget/unitari, test Rust del
vincolo di conferma accesso completo e test desktop di chat in background.
Build Android e installer Windows aggiornati e installati. Controllo visivo su
emulatore Android di home, chat, ricerca, composer e selettori; prova widget
su larghezza 320 con testo al 130% e tastiera simulata. Nessuna build iOS
verificata da Windows; le configurazioni iOS recuperate da origin sono conservate.

Il servizio push usa Firebase Admin 14 e le registrazioni FID di FlutterFire 17.
Non contiene credenziali amministrative: usa l'identità della Cloud Function.
Gli eventi hanno una ricevuta per dispositivo e un tag Android stabile sui retry.
La funzione usa 256 MiB, CPU `gcf_gen1`, zero istanze minime, al massimo tre
istanze, una richiesta per istanza e timeout di 60 secondi. Gli eventi non validi
non vengono ritentati; quelli in errore scadono dopo 24 ore. Le vecchie immagini
di distribuzione vengono eliminate dopo un giorno quando la policy è applicata.

## Protocollo

- `users/{uid}/devices/{id}`: nome del PC, presenza, modelli pubblici e stato remoto.
- `users/{uid}/companion/state`: proiezione dell'albero senza configurazione provider.
- `users/{uid}/devices/{id}/requests/{request}`: azione, chat, testo, timestamp,
  stato pending/running/completed/failed/cancelled. Presa in carico con precondizione
  sulla revisione Firestore, senza esecuzioni automatiche duplicate. L'azione
  `watch` (protocollo 7) non viene presa in carico: il desktop la legge, abilita le
  push di quella chat per 30 minuti e la elimina.
- Dashboard (protocollo 12): l'azione `dashboard` restituisce consumi, chat in
  esecuzione e attività attive del PC; progetti, chat e agenti arrivano dall'indice.
- Allegati dal telefono (protocollo 10): un documento `requests` per allegato con
  `status: attachment`, ciascuno sotto il limite Firestore di 1 MiB, poi la
  richiesta `pending` con `attachment_parts`. Il desktop legge e cancella le
  parti; il telefono le scarta se la richiesta non viene scritta o è annullata.
- `users/{uid}/devices/{id}/approvals/{id}`: richieste di consenso con revisione.
- `users/{uid}/devices/{id}/questions/{id}`: domande interattive `ask_user` in
  attesa (scelta singola/multipla, risposta libera, batch fino a dodici); il
  telefono risponde con l'azione `answer_question` e il desktop pubblica il
  documento finché è pendente, poi lo rimuove alla risoluzione o all'annullamento.
- `users/{uid}/devices/{id}/live_turns/{conversation_id}`: stato transitorio del
  turno in corso (`running/completed/failed/cancelled`, testo parziale,
  reasoning, activity). Con relay attivo il desktop lo aggiorna al massimo una
  volta al secondo con heartbeat ogni 5 secondi, altrimenti ogni 10 secondi; il
  telefono lo ignora se `updated_at` è più
  vecchio di 20 secondi e lo elimina dal desktop 60 secondi dopo la fine.
- `users/{uid}/phones/{installation}`: registrazione FID del telefono.
- `users/{uid}/notifications/{event}`: completamento che attiva la Cloud Function.
- Conversazioni e messaggi usano lo schema desktop esistente, inclusi i messaggi
  suddivisi in parti per il limite Firestore.

Il gateway controlla la coda ogni 2 secondi per 10 minuti dopo una richiesta o un
`watch`, poi ogni 8; pubblica la presenza ogni 15 e l'albero chat solo quando cambia.
Una sola istanza desktop per utente evita gateway concorrenti sullo stesso PC.
Gli eventi di notifica non ancora pubblicati restano in una coda locale per
account e vengono ritentati alla riconnessione, anche dopo il riavvio del desktop.
Richieste più vecchie di cinque minuti vengono rifiutate; i turni interrotti da
un riavvio diventano failed e non vengono rieseguiti. I documenti di richieste e
notifiche sono conservati: pulizia/retention non ancora configurata.

## Verifiche

```powershell
flutter analyze
flutter test
flutter test integration_test/companion_test.dart -d emulator-5554
```

Il test di integrazione usa cloud, PC e modello reali: prima accedere nell'app
Android e predisporre le regole proprietario. Crea una chat riconoscibile
`[Test connessione Android]`, conservata come evidenza. Non contiene password
né bypass di autenticazione. Il login reale è stato verificato. La prova automatica
si è fermata all'accesso dopo la reinstallazione; il giro completo è stato poi
verificato tramite l'interfaccia dell'app normale sull'emulatore, come descritto sotto.

Da root il test di trasporto reale e isolato, con la sessione desktop già presente:

```powershell
$env:AURACHAT_REMOTE_SMOKE='1'
./desktop/tests/run-native.ps1 -TestArguments @('real_companion_claim','--ignored','--nocapture')
```

Questo test controlla la coda, la presa in carico atomica e il rifiuto del duplicato,
poi elimina soltanto il proprio documento temporaneo. Non chiama il modello.

## Limiti della consegna

Android è stato compilato e installato sull'emulatore API 37. L'APK è di debug.
Firma di distribuzione Android non configurata. La cartella iOS è lo scaffold
Flutter e richiede configurazione Firebase/APNs, firma e verifica su macOS:
non è una build iOS pronta. Interfaccia mobile attuale in italiano.
Push automatiche operative tramite Cloud Function su Blaze; nessuna credenziale
FCM amministrativa viene distribuita nei client.
La visualizzazione delle notifiche Windows va verificata con l'app installata;
Tauri non la garantisce con il solo eseguibile di sviluppo.

## iOS — configurazione necessaria

`androidFirebaseOptions` vale solo per Android. Su iOS Firebase si inizializza
dal file `ios/Runner/GoogleService-Info.plist`; senza quel file l'app mostra un
errore di configurazione all'avvio. Un appId Android su iOS provoca invece la
chiusura immediata dell'app (`Configuration fails ... invalid GOOGLE_APP_ID`).

L'app iOS Firebase (`com.ridney.aurachat`) è stata creata via CLI il 18 ottobre
2026 e `ios/Runner/GoogleService-Info.plist` è nel target Runner. Restano da
fare una volta, dalla console e da macOS:

1. In Cloud Messaging caricare la chiave APNs e abilitare Push Notifications per
   l'App ID: l'entitlement `aps-environment` è già in `Runner.entitlements`.
2. Su macOS: `flutter clean`, `flutter pub get`, `pod install` in `ios/`, poi
   `flutter run` su un dispositivo reale. Il simulatore non fornisce un token
   APNs, quindi le push FCM non sono verificabili lì.

## Esito delle prove reali del 17 ottobre 2026

- Accesso email/password Android riuscito; ripristino della sessione verificato.
- Nome PC effettivo rilevato anche senza la variabile COMPUTERNAME.
- Lettura della cronologia reale, inclusa apertura della chat tramite tap su push.
- Registrazione FID Firebase riuscita con il flag Android
  `firebase_messaging_installation_id_enabled`.
- FCM ha accettato e Android ha visualizzato notifiche sia in background sia
  dopo terminazione normale del processo dell'app. Invii di prova diretti con
  l'identità amministrativa locale, non con la Cloud Function ancora da distribuire.
- Notifica Windows reale presente nella cronologia di sistema dell'app installata.
- Corretto un errore preesistente nell'installer: il percorso DirectML veniva
  risolto prima delle definizioni NSIS e copiava l'eseguibile al posto della DLL.
  Hash della DLL installata verificato contro la sorgente; app installata avviata.
- Trasporto Firestore reale: claim atomico, duplicato rifiutato e snapshot di
  approvazione vecchi che non possono riattivare una decisione già conclusa.
- CRUD della cronologia reale con preservazione di config/window/albero originale
  e conservazione delle cronologie già caricate durante il refresh del gateway.

Le regole proprietario sono state pubblicate dall'utente e verificate con risposta
403 su un percorso di un altro account. Corretto il controllo desktop, che usava
un ID riservato da Firestore e riceveva 400 invece di verificare le autorizzazioni.
Il test reale ora richiede esplicitamente isolamento attivo e passa; desktop
ricompilato, installato e avviato. Dopo il nuovo accesso nell'emulatore, inviata
dall'interfaccia Android una nuova chat `[Test connessione Android]` richiedendo
`ANDROID_REMOTE_OK_20261017_2348`: il PC ha eseguito il turno e la risposta del
modello con quel testo è comparsa sul telefono. Giro Android/Firestore/Windows/
modello/Android verificato realmente.

## Cloud Function attiva — 18 ottobre 2026

`completionPush` distribuita e verificata ACTIVE in `europe-west3`, Node.js 22.
Trigger sulla creazione di `users/{uid}/notifications/{eventId}`. La prima
attivazione ha richiesto la propagazione dei permessi Eventarc; il deploy
successivo è riuscito. Policy immagini di build: eliminazione dopo un giorno.
Invii automatici conseguenti a richieste reali dall'emulatore verificati con
risposte HTTP 204 della funzione e notifiche pubblicate sul canale Android.
Notifiche Windows `Risposta pronta` presenti nella cronologia del sistema.

Le notifiche di fine risposta usano il titolo della chat (massimo 100 caratteri)
e l'inizio della risposta (200 caratteri, spazi normalizzati e puntini se tagliata).
Windows e FCM ricevono lo stesso titolo e testo. Per risposte vuote, errori e
interruzioni senza testo viene conservato il messaggio di stato.

Verifica finale: notifica automatica ricevuta anche dopo aver confermato assente
il processo Android e generato dal desktop un evento di completamento. Il test
successivo con risposta di 100 parole ha mostrato su Android e nella cronologia
Windows il nome della chat e la stessa anteprima `ANTEPRIMA_NOTIFICA_OK...`,
troncata con ellissi. Invocazioni Cloud Run terminate con HTTP 204.
Test mirato Rust dell'anteprima e due test Node della funzione superati.

## Push, skill e cronologia — verifica del 18 ottobre 2026

Il focus di Windows sopprime il toast locale della chat aperta, ma non elimina
l’evento push destinato ai telefoni. In foreground il telefono evita il banner
solo per la chat che sta mostrando; approvazioni sempre notificate. FCM
`message_id` nelle ricevute attesta accettazione, non visualizzazione.

La registrazione aspetta il salvataggio del FID, conserva gli eventi arrivati
prima del login, distingue `ios` da `android` e riprova al resume. iOS usa anche
`FirebaseMessagingInstallationIdEnabled = true` e inoltro APNs esplicito nel
runner, come Nuifit. Il warning `invalid-request` va riprovato su nuova build
iOS; nessun test iPhone può essere certificato dall’ambiente Windows.

La chat mobile ricostruisce testo e passaggi secondo offset UTF-16, con
ragionamenti, argomenti/output dei tool, approvazioni e sotto-agenti espandibili.
Le anteprime live sono limitate e dichiarano il taglio; la cronologia salvata
resta il riferimento completo. I controlli di stop live operano sugli ID
registrati e verificano account/conversazione sul PC.

Digitare `/` nel progetto apre le skill note del PC selezionato. Discovery
nelle cartelle `.agents/skills`, `.codex/skills`, `.aurachat/skills` delle sole
root di progetto già autorizzate; `SKILL.md` UTF-8 fino a 32 KiB. `/nome` carica
la skill; il modello dispone anche di `list_project_skills`/`load_project_skill`.
I nomi duplicati richiedono selezione esplicita di root/path via tool. Il
catalogo mobile è aggiornato col heartbeat (protocollo 3). Nessuna importazione
automatica delle skill del profilo utente o delle integrazioni MCP.

Polish: gerarchia compatta, composer piatto, menu coerenti, target 48 dp,
Reduce Motion e testo ingrandito. Gli SVG selezionati coincidono con desktop:
provenienza in `assets/icons/provenance.json`; nessun bundle JS ChatGPT incluso.

Test reali: push Android foreground/background via Cloud Function, turno con
sotto-agente (437) e caricamento skill temporanea (SKILL_RUNTIME_OK). App
aggiornata in-place, senza logout/disinstallazione.

## Immagini nei messaggi — 3 novembre 2026

Le immagini allegate dal desktop arrivano con la cronologia: sopra il fumetto
compaiono miniature arrotondate (200 dp se singola, 104 dp in griglia) e il
tocco apre un visualizzatore a schermo intero con scorrimento tra le immagini,
zoom fino a 5× e contatore. Nel riepilogo le immagini tra le fonti hanno
un'icona dedicata e aprono lo stesso visualizzatore (`lib/message_images.dart`).
Il turno live non le include: compaiono quando il turno viene salvato. Fino
al 13 novembre dal telefono non si allegavano immagini (vedi sotto); gli errori remoti `images_unsupported`,
`image_too_large`, `image_unreadable` e `invalid_message_size` hanno messaggi
in italiano. Serve una nuova build mobile.

## Allegati dal telefono e UI più morbida — 13 novembre 2026

Il tasto **+** del composer apre il foglio **Allega** con Fotocamera, Foto
(selezione multipla) e File; non apre più l'elenco dei PC. PC e progetto di una
nuova chat si scelgono toccando l'etichetta in alto; **Opzioni chat** (`...`)
resta invariato.

Limiti allineati al desktop: fino a 8 immagini PNG, JPEG, GIF, WebP o HEIC
(convertite in JPEG), ridotte entro 2048 px e circa 1,7 MP, compresse sotto
512 KB e al massimo circa 6 MB in base64 per messaggio; fino a 4 file di testo
UTF-8 da 128 KB, 256 KB in totale. Con le immagini al limite Fotocamera e Foto
si disattivano e resta File. Gli allegati compaiono sopra il campo di testo come
miniature e chip rimovibili; si può inviare anche senza testo. Nel messaggio
l'ordine è immagini, testo, chip dei file: il tocco su un chip apre il testo
completo con copia. Messaggi in coda e guide mantengono gli allegati
(`lib/composer_attachments.dart`, `lib/attachment_views.dart`).

Serve il desktop con **protocollo 10**: con un PC più vecchio l'invio si ferma
con "Aggiorna AuraChat sul PC per inviare allegati dal telefono.".

UI più morbida sullo stesso tema viola scuro: menu 16, tooltip 10, snackbar
flottanti 16, dialog e fogli 28, menu a tendina 16, checkbox 5, barre di
avanzamento arrotondate con traccia tenue. Divider e bordi dei pulsanti outline
usano il colore linea del tema invece del bianco di ripiego di Material 3.

Verifica: `flutter analyze` pulito, 72 test widget/unitari, 137 test Rust
(9 ignorati) e screenshot di widget a 412×892 di chat, foglio Allega, limite
immagini, visualizzatore file e dialog. Nessuna prova su emulatore, occupato da
un'altra sessione. Serve una nuova build mobile e desktop.

## Ragionamenti chiusi e apertura della chat — 20 novembre 2026

**Ragionamenti.** Ogni blocco di ragionamento è chiuso di base, anche quello in
corso e quelli dei turni già salvati; si apre con un tocco. Lo stato aperto non
si conserva: uscendo e rientrando nella chat (o cambiandola) sono di nuovo tutti
chiusi, mentre un aggiornamento live non richiude quello che hai aperto. Il
gruppo **Attività** in coda al turno in corso resta aperto finché il turno gira
(`lib/turn_history.dart`).

**Dove si apre una chat.** Una sola regola, applicata una volta quando la lista
viene costruita (`ConversationList`, `lib/chat_scroll.dart`):

- chat a riposo, cioè senza turno in corso, in attesa o in coda: si apre
  sull'inizio dell'ultimo scambio (l'ultimo messaggio dell'utente); se quel
  prompt occupa più del 40% dello schermo si apre invece sull'inizio della
  risposta;
- scambio che sta nello schermo, turno in corso/in attesa/in coda, oppure
  scambio più alto di circa 30000 px: si apre in fondo, come prima;
- dopo l'atterraggio non ci sono movimenti automatici: snapshot e turni live
  seguono il fondo solo se sei già in fondo; inviare un messaggio (anche in
  coda) porta in fondo.

La lista resta trasparente per i pochi fotogrammi che servono a misurare e
posizionarsi, così non si vede il salto. Il telefono legge tutti i messaggi in un
solo flusso, senza paginazione: non esiste un caricamento di messaggi più vecchi
che possa spostare lo scroll. Un messaggio inviato come guida a metà turno vale
come ultimo prompt: il messaggio salvato non porta il flag `guidance`.

Test: `test/chat_scroll_test.dart` (regola, risposta lunga, prompt alto,
scambio corto, lista pigra da 300 elementi, scambio enorme, nessun movimento
dopo l'apertura) e `test/turn_history_test.dart` (ragionamenti chiusi, aperti a
richiesta, di nuovo chiusi alla rientrata).

Verifica: `flutter analyze` pulito e 82 test widget/unitari (72 + 10 nuovi).
Prova sull'emulatore con la build release e le chat esistenti dell'account di
prova, solo in lettura: ragionamenti e gruppo Attività chiusi, apertura a mano e
di nuovo chiusi dopo essere usciti e rientrati; una chat con risposta lunga si
apre sull'inizio dell'ultimo prompt, una con scambio breve in fondo. Non provati
sull'emulatore (coperti dai test): turno in corso, invio di un messaggio.

Durante la prova la build release non andava oltre lo spinner: `pubspec.lock`
fissava `shared_preferences_android` 2.5.0, che nelle release lancia
`NoSuchMethodError` su `SharedPreferences.getInstance()` (corretto dalla 2.5.2).
Il lock ora usa la 2.5.4, e con lo SDK installato si sono riallineati anche
`matcher`, `meta`, `test_api` e `vector_math`. Serve una nuova build mobile.

## Tabelle nei messaggi — 3 dicembre 2026

Una tabella markdown della risposta diventa una card per riga
(`lib/markdown_table.dart`), perché una griglia non sta nello schermo del
telefono. Le regole sono quelle del desktop (`tableMessage` in
`desktop/ui/app.js`): colonna indice (`1`, `#2`, `3.`) unita al titolo, tabelle
chiave–valore brevi su una riga, tabelle a una colonna come elenco, celle vuote
omesse. Il pulsante copia mette negli appunti un testo con la sintassi di
WhatsApp (`*titolo*`, `_etichetta:_ valore`, link come `testo (url)`), perché
le app di chat non incollano HTML o griglie. Vale per le risposte e per la
cronologia dei turni (`turn_history.dart`); aggiunta la dipendenza diretta
`markdown`.

Test: `test/markdown_table_test.dart`. Non verificato l'incolla in WhatsApp
reale.

## Dashboard — 4 dicembre 2026

![Dashboard sul telefono con dati di prova](<../AuraChat's vault/Content/Design/Riferimenti/dashboard-mobile.png>)

La **Dashboard** è la home: l'app si apre lì, sul PC selezionato
(`lib/dashboard_page.dart`), con attività in corso, Super agents attivi e chat
in esecuzione come card con avatar e chevron, tre per elenco e poi «Mostra
tutti». Toccare una riga apre la chat dell'agente, della chat o dell'attività;
la Board resta sul desktop. Come sul desktop, le voci del menu laterale
(Dashboard, Chat e progetti, Skill) cambiano il contenuto principale senza
aprire pagine sopra; Indietro va da chat a sezione, da sezione a Dashboard e
poi esce. Periodo 7/30/90 giorni, Progetto e Super agent sono chip in una riga
scorrevole in orizzontale; il tocco apre il menu dell'app ancorato al chip
(`RDSelect(chip: true)`). I grafici di token e costo si leggono toccando o
scorrendo il dito; la tabella «Dati giornalieri» dà i valori esatti.

I consumi vengono dal registro del PC con l'azione `dashboard`, richiesta
all'apertura, trascinando in basso, con Aggiorna e ogni 30 secondi solo con
l'app in primo piano. Serve il desktop 0.3.0 o successivo (**protocollo 12**); un PC più vecchio
mostra l'invito ad aggiornare AuraChat. Test: `test/dashboard_page_test.dart`.
Non verificato il giro con un PC reale. Serve una nuova build mobile.
