# AuraChat — Gateway desktop (Tauri 2)

App desktop in **Tauri 2 (Rust)** che fa da gateway locale per un LLM
OpenAI-compatible (DeepSeek di default). Possiede la API key, chiama il modello
e sta nel system tray. È lo **scope 0 + 1** della roadmap (vedi il vault).

Vedi `../AuraChat's vault/` per le decisioni: `Overview.md`,
`Content/Architettura/Client/Desktop gateway - Tauri.md`,
`Content/Design/UIUX - Overview.md`, `Content/Architettura/DevOps/Roadmap.md`.

## Cosa fa (implementato)

### Aggiornamenti desktop

La versione 0.1.1 introduce l'updater firmato Windows/macOS: controllo all'avvio,
download e installazione obbligatori quando viene trovata una nuova versione,
riavvio automatico e nessuna ricreazione dei collegamenti durante l'update.
Il gateway resta sospeso durante il controllo; offline/errori del servizio
vengono segnalati esplicitamente. Il monorepo mobile resta indipendente.
Preparazione, versionamento, chiavi e pubblicazione sul repository pubblico
sono descritti nel [runbook delle release](RELEASING.md), da seguire per
ogni nuova versione. La prima installazione e la pubblicazione remota sono
prerequisiti: il solo push dei sorgenti non distribuisce un aggiornamento.

Il flusso operativo e **Windows prima, Mac dopo**: dopo la pubblicazione Windows,
sul Mac fare pull e lanciare `bash desktop/scripts/release-macos.command`.
Lo script prepara gli strumenti mancanti con conferma, verifica login e chiave,
compila il commit della release Windows e aggiunge il pacchetto Mac e il DMG alla
stessa release. I prerequisiti iniziali e il trasferimento sicuro una tantum della
chiave sono descritti nel runbook; nessun segreto va inserito nel repository.

- **Tray** con menu (Apri AuraChat / Esci) e processo in background: chiudere la
  finestra nasconde nel tray, non termina. Si esce dal menu del tray.
- **Onboarding dell'inferenza a preset**: *DeepSeek* (basta la key, endpoint e
  modello precompilati) o *Avanzato* (base_url + modello + key custom).
- **Impostazioni** con navigazione laterale e ricerca: Generali, Account, Provider di modelli e Voce. Account mostra identità e disconnessione, senza parametri Firebase. I provider hanno una API key dedicata e uno o più modelli con URL base indipendenti. La key non torna mai nella UI: il backend espone solo `api_key_set: true/false`. Ogni modello può avere un prezzo per 1M token; i modelli DeepSeek ufficiali usano il listino incluso.
- **Utilizzo e costo stimato**: il pulsante nell'intestazione della chat mostra token (in `k`/`M`) e costo stimato in USD della conversazione, con dettaglio per cache, uscita, ragionamento e modello; è sempre visibile (`0 token` a riposo) e si aggiorna in diretta durante il turno, anche al primo messaggio. In fondo al popover e nell'editor del provider c'è anche il saldo dell'account DeepSeek con il pulsante di ricarica (vedi «Utilizzo e costo stimato»).
- **Chat**: invia la cronologia della conversazione attiva a `<base_url>/v1/chat/completions`
  (formato OpenAI-compatible, streaming SSE) e mostra la risposta.
  Se il provider termina per limite di output (`length`) o filtro (`content_filter`),
  il testo parziale resta visibile con un errore esplicito, non come risposta
  conclusa; eventuali chiamate a strumenti incomplete non vengono eseguite.
- **Invio immediato**: il fumetto compare prima dei salvataggi e dei controlli
  remoti/cartelle. Con il modello fermo il messaggio parte comunque subito, quindi
  si vede gia come inviato e non come bozza in attesa: nessuna etichetta e nessuna
  snackbar «in coda», che ripeterebbero quello che la chat mostra gia. Solo un
  messaggio che aspetta davvero (dietro un turno in corso, dietro la coda, o
  fermato da un errore) resta un balloon tratteggiato **In coda**. La preparazione e separata
  per chat: navigazione, altre conversazioni e scrittura del prossimo messaggio
  restano disponibili. Anche una chat nuova appare prima del salvataggio.
  Il modello parte solo dopo i controlli; in caso di errore il messaggio e gli
  allegati restano nella coda originale, con errore esplicito e **Riprendi coda**.
  I messaggi già mostrati e invariati mantengono il proprio DOM: inviare in una
  chat lunga non ricostruisce Markdown, attività e icone della cronologia; si
  ripristinano solo i dettagli aperti.
- **Turno in corso**: il nome della chat nasce dal primo messaggio, subito, senza
  aspettare la risposta, come titolo provvisorio. All'avvio del primo turno una
  richiesta separata in background propone un titolo breve nella lingua
  dell'utente, in parallelo alla risposta: stesso modello, nessuno strumento,
  massimo 2.000 caratteri del primo messaggio con una richiesta, inclusi i commenti sulle immagini,
  timeout 25 secondi. Anche un'immagine annotata senza testo nella chat usa i
  commenti per il titolo provvisorio e quello generato, senza inviare i pixel
  alla richiesta del titolo. Il titolo descrive azione e oggetto della richiesta:
  i nomi dei file non vengono usati come titolo o inviati come contesto al generatore.
  Se arrivano solo allegati senza richiesta o commenti, resta `Chat` fino al
  primo messaggio che indica il compito. Non aspetta
  ragionamento, strumenti o conclusione del turno. Sul provider DeepSeek ufficiale
  il thinking e disabilitato.
  `title_state` distingue pending/generating/generated/manual/failed; una
  prenotazione atomica evita chiamate duplicate e un titolo manuale non viene
  sovrascritto. Titolo provvisorio, stato e modello vengono salvati prima del
  tentativo AI, sotto il lock dei salvataggi. Eventi del titolo ricevuti durante
  il turno non vengono annullati da risposte tardive del turno o della sidebar.
  Stop o errori del turno non fermano ne rilanciano il titolo in background.
  Nessun rinnovo automatico dei vecchi titoli o retry AI dopo errori:
  il titolo provvisorio resta visibile e viene segnalato il fallimento.
  Il titolo e condiviso con Mac e mobile, anche quando il turno nasce da remoto.
  Un messaggio appena inviato entra con una breve salita e dissolvenza (260 ms);
  ricostruire la cronologia non rianima le bubble già presenti.
  Mentre il modello pensa il composer resta utilizzabile: con il
  campo vuoto compare solo **Stop**, che chiude il turno conservando la parte di risposta
  gia mostrata; con testo o allegati compaiono **Stop** e **Invia** e l'invio accoda il
  messaggio, che parte appena il turno corrente si chiude. Il messaggio accodato
  compare subito come balloon con bordo tratteggiato, etichetta **In coda** e azioni
  nel menu **…** accanto all'etichetta: **Invia subito**, **Modifica**, **Cancella**,
  come su mobile. Invia subito lo passa come
  guida al turno attivo. La guida resta nello stesso punto, sopra il compositore,
  con etichetta **Guida · in attesa** finche il modello non la legge: dal menu **…**
  si puo **Modificare** (la ritira e la riporta nel compositore; il nuovo invio
  riparte come guida) o **Annulla invio**. Il ritiro e atomico rispetto alla
  lettura del modello: se e gia stata letta compare nella cronologia senza modifica.
  Durante l'apertura del menu, l'aggiornamento visivo dello
  stream resta sospeso per mantenere ferme le azioni; il testo ricevuto viene
  mostrato alla chiusura senza interrompere il modello.
  Modifica lo riporta nel compositore. Anche la dettatura resta
  disponibile (`stop_chat` ferma il turno solo per il proprietario della conversazione).
- **Errori e chat in background**: un turno fallito conserva testo parziale,
  errore e Riprova anche cambiando chat o ricaricando la cronologia nella stessa
  sessione. L'errore è una scheda leggibile: titolo e suggerimento per rete, chiave
  API rifiutata, limite di richieste o provider in errore, con il testo tecnico
  in «Dettagli tecnici». Riprova compare solo sull'ultimo errore e rimanda lo stesso
  messaggio (allegati inclusi) o rigenera la risposta. Prima di arrivare
  all'utente, una connessione caduta prima della risposta viene ritentata due volte
  (0,8 s e 1,6 s). Non vengono inseriti errori locali nei salvataggi della sidebar.
  Una cronologia realmente piu recente, ricevuta da un altro dispositivo,
  sostituisce il tentativo fallito; un nuovo invio non riparte automaticamente.
  Le code avviate in background mostrano subito la domanda corretta quando si
  riapre la chat. Lo scorrimento animato del testo si ferma uscendo dalla chat,
  anche se era gia stato pianificato un frame.
- **Barra delle applicazioni Windows**: indicatore nativo indeterminato durante
  l'elaborazione AI, anche con finestra minimizzata. Rimane attivo mentre almeno
  una chat sta lavorando e si spegne al termine, in caso di errore o dopo Stop.
- **Logo Auralisys** come icona della finestra e del tray.
- **Controlli finestra nativi** di Windows/macOS: minimizza, massimizza/ripristina
  e chiudi sono gestiti dal sistema, senza pulsanti HTML duplicati. La chiusura
  continua a nascondere nel tray; il ridimensionamento si abilita dopo lo splash.

La persistenza Firestore usa `users/{uid}`: `config` e `tree` sono mappe native,
mentre la geometria finestra e separata per computer in
`users/{uid}/devices/{device}/preferences/window`.
con aggiornamenti separati che preservano gli altri campi. Il vecchio `config`
JSON stringificato resta leggibile; il database di sviluppo e stato migrato
il 17 ottobre 2026, con backup locale e rimozione di `data/tree`. Le regole remote
vanno limitate al proprietario UID dalla console (vedi vault).

## Companion e servizi esterni

Il companion usa ora lo stesso account email/password, senza pairing codice/QR.
Relay e notifiche sono implementati; l'attivazione remota richiede le regole
Firestore limitate al proprietario e il deploy della funzione FCM su Blaze.
Vedi la sezione finale e `../mobile/README.md` per lo stato delle verifiche.

Il desktop segue anche il turno della chat aperta su un altro computer dello
stesso account: usa i documenti `devices/{device}/live_turns/{chat}` gia pubblicati
per il companion. Un'icona computer a sinistra del titolo (sidebar e intestazione)
indica il dispositivo remoto nel tooltip; l'indicatore di stato precede il titolo.
Messaggi, coda, **Invia subito**, **Stop**, domande interattive e approvazioni
usano le richieste `devices/{device}/requests` del companion: l'esecuzione e i
permessi restano sul computer di origine. La destinazione resta associata alla
chat anche dopo la fine del turno, per poter continuare la conversazione da remoto.
Allegati testuali, modifica e rigenerazione richiedono protocollo 6 sul gateway,
le immagini protocollo 8, i commenti sulle immagini protocollo 9; i vecchi
gateway vengono segnalati prima di inviare operazioni non supportate.
Nessun errore remoto fa ripartire il messaggio in locale e gli esiti incerti non
sono reinviati automaticamente.
Il controllo avviene all'apertura, poi ogni 3 secondi durante il turno (15 quando
inattivo). Con pagina nascosta si seguono solo i turni remoti gia attivi, anche
per far proseguire le code. Alla fine viene caricata la conversazione salvata; se il
computer non risponde rimane visibile l'ultimo avanzamento ricevuto. Il relay
mantiene i suoi limiti di dimensione e puo troncare i dettagli intermedi.
Aggiornare entrambe le installazioni per i collegamenti per dispositivo; non
sono necessarie nuove regole Firestore rispetto al relay esistente.

## Struttura

### Riepilogo e pannello a schede

L'intestazione separa **menu · riepilogo · divisore · pannello laterale**:
nessun globo per aprire il pannello. Il riepilogo riserva una colonna da 295 px
a destra della conversazione, ridimensionando messaggi e composer senza coprirli.
Si apre entrando in una conversazione gia avviata; chiuderlo manualmente lo
mantiene nascosto durante gli aggiornamenti della stessa chat.
Mostra **Modifiche**, **Output**, **Fonti** e, quando presenti, **Subagenti** e **Shell**.
Il nome del progetto identifica il contesto; il menu offre le viste complete
e Nascondi. I pulsanti **+** aggiungono una fonte o preparano una richiesta di
output senza inviarla né sovrascrivere una bozza.

Il pannello laterale è il centro operativo della chat: schede browser e viste
Modifiche (Git), Shell, Subagenti, Output e Fonti. **+** apre una **Nuova scheda**
con barra indirizzi e tre sezioni:
- **Strumenti**: una scheda per vista con stato sintetico (per esempio «+3 −1»,
  «2 in esecuzione», «3 file», «Ancora niente») e scorciatoia
  **Ctrl+Shift+G/S/A/O/F** (anche Cmd+Shift), attiva nella vista chat anche a
  pannello chiuso. Modifiche richiede una chat di progetto con cartella locale:
  altrimenti è disattivata e una nota spiega perché;
- **Suggeriti**: fino a quattro pagine, prima i link delle Fonti della chat e poi
  le più visitate;
- **Recenti**: cronologia locale per account (`aurachat.browserHistory:<utente>`,
  massimo 60 pagine, 5 per pagina con frecce e cancellazione). Il favicon è
  richiesto solo per gli host già visitati; fino al caricamento resta l'iniziale.

Le schede si riordinano trascinandole lungo la barra, come in un browser: niente
maniglia e niente bersaglio, si prende la scheda e la si porta dove serve (oltre
4 px parte il trascinamento, le altre scivolano al loro posto, la scheda
trascinata diventa quella attiva). Vale per tutte: pagine, file, terminali e viste
strumenti. L'ordine resta per la sessione, non viene salvato.

Le viste elenco non mostrano intestazione propria: il titolo è nella scheda. Ogni vista strumenti
riutilizza la propria scheda e segue la conversazione corrente; i browser
rimangono aperti passando tra chat. Espandi usa tutto lo spazio di lavoro,
Nascondi torna alla chat senza chiudere le schede. Sotto i 1000 px chat e pannello
si alternano a tutta larghezza. Quando alla chat restano al massimo 760 px,
il riepilogo si dispone sopra i messaggi con altezza limitata e scroll proprio,
mai in overlay, anche con il pannello a schede aperto.
**Progetti e Recenti** si trovano sullo sfondo della finestra, fuori dal pannello
più scuro della conversazione. Al suo interno, il riepilogo attività ha uno sfondo
più chiaro con angoli arrotondati. In fondo alla sidebar
il nome dell'account apre il suo menu; l'ingranaggio accanto apre le impostazioni.
Non c'è una barra Home separata. A sidebar chiusa, File e le scorciatoie `Ctrl+N`
e `Ctrl+,` danno accesso a Nuova chat e Impostazioni.
La colonna parte da 248 px. Trascinando il bordo destro
si allarga fino a 480 px, o meno se serve spazio alla conversazione. Sul bordo,
le frecce regolano la larghezza e Home/Fine portano al minimo/massimo; il bordo si
evidenzia con una banda lavanda e una linea da 2 px al passaggio del mouse, con il
focus e durante il trascinamento (come il divisore del pannello laterale). La scelta
è salvata su questo dispositivo e si ritrova anche dopo aver richiuso la colonna.
Fino a 850 px la sidebar parte chiusa e si apre sopra il contenuto, con chiusura tramite
Escape, sfondo o selezione della chat. Con `prefers-reduced-motion` gli
spostamenti sono immediati.

Gli **Output** sono i file finali che il modello pubblica esplicitamente con
`publish_project_output`, dopo averli completati. Scritture, modifiche al codice,
script temporanei e appunti intermedi non vengono elencati automaticamente.
Non esiste una blacklist di estensioni: un report Markdown o uno script richiesto
come risultato finale è un output valido. La pubblicazione verifica file e
consenso locale e si ricostruisce dalle attività salvate, anche dei sub-agenti.
Le vecchie scritture senza pubblicazione esplicita non vengono più elencate.
Ogni riga mostra tipo, dimensione e agente; il pannello conserva i filtri per tipo.
Per le integrazioni native `artifact-created` richiede `final_output: true`,
oltre a un percorso/link o un documento/immagine valido.

Un clic su un file locale in **Output** o **Fonti** apre una scheda dedicata,
anche mentre il modello lavora. Le righe di Git, Output, Fonti, Subagenti e Shell
restano montate durante gli aggiornamenti, anche nelle liste complete delle attività.
Le pagine HTML mostrano il documento e le immagini raster e i fogli di stile locali
della sua cartella, senza script né caricamenti dalla rete. I link ad altri file
apribili restano nell'app. Le immagini si possono ingrandire; JSON e XML hanno
sintassi evidenziata e numeri di riga, gli altri testi anche senza estensione
sono mostrati come sorgente. Ogni scheda identifica il formato con un'icona.
Per Markdown si passa dall'occhio (**Anteprima**) a `<>` (**Sorgente**):
**Salva** (o `Ctrl+S` nell'editor) aggiorna il file solo se non è cambiato sul disco.
Le letture usano le cartelle autorizzate sul dispositivo, non inviano il contenuto
alla chat e non modificano la cronologia del browser. I testi oltre 256 KB hanno
un'anteprima troncata e non sono modificabili; i binari non supportati mostrano
un avviso.

**Modifiche +N −N** mostra branch, upstream e conteggi locali (senza fetch).
Nel riepilogo è una riga di testo sopra Output, con conteggi verde/rosso:
il clic apre direttamente la scheda Git. Il pulsante ellissi separato conserva
**Commit…**, **Commit e push…** e **Apri dettaglio completo**.
Il menu resta fermo anche durante gli aggiornamenti.
Il recap si aggiorna dopo le scritture del modello/sub-agenti e la fine dei comandi;
un controllo ogni 2 secondi rileva anche le modifiche esterne, durante i turni attivi.
Gli aggiornamenti invariati non ricreano il modulo o chiudono il menu.

Il dettaglio segue il pannello Source Control di Visual Studio Code: in alto la
barra del repository (branch, +N −N, **Push**, **Aggiorna**) e l'upstream, poi la
casella del messaggio con **Genera con AI** (scintille) e il pulsante diviso
**Commit** (la freccia apre **Commit** e **Commit e push**; Ctrl/Cmd+Invio nel
messaggio fa il commit). Seguono **Staged** e **Non staged** con il numero di file:
le sezioni si comprimono e, se vuote, non compaiono. Ogni riga mostra nome, cartella,
righe +N −N e lettera di stato (M, A, U per i file nuovi, D, R); con mouse o tastiera
compaiono **Apri file**, **Scarta** (solo non staged) e **+** / **−**, sull'intestazione
**Scarta tutti…** e **Stage tutti** / **Unstage tutti**. Non usa checkbox: **+** aggiunge un file allo stage reale di Git,
**−** lo rimuove dallo stage, **Stage tutti** e **Unstage tutti** operano sui rispettivi
gruppi senza cancellare i file. Lo stesso file parzialmente staged appare in entrambi.
Il clic aggiorna immediatamente il gruppo con **In corso…**, senza bloccare chat o
gli altri file: i clic successivi sono accodati e applicati in ordine. Git conferma
solo la revisione dell'indice, senza ripetere tutte le scansioni/statistiche; una
sola riconciliazione finale ripristina conteggi e modifiche parzialmente staged.
In caso di errore la coda si ferma, lo stato reale viene riletto e il problema
rimane visibile. **Commit** e **Push** restano disattivati finché le operazioni pendenti non sono confermate.
Nel gruppo **Non staged**, **Scarta** su ogni file (cestino per i file nuovi) e **Scarta tutti…** aprono una
conferma con l'elenco esatto: i file tracciati vengono ripristinati dall'indice
corrente, non da HEAD; i file nuovi non tracciati vengono eliminati definitivamente
senza Cestino. Lo stage resta intatto, anche per file parzialmente staged o su un
branch senza commit. Annulla non modifica nulla. Se contenuti, indice, HEAD o
branch cambiano dopo l'anteprima, la conferma viene rifiutata e lo stato riletto.
La selezione è limitata ai file non staged visualizzati; file ignorati e cartelle
non vengono eliminati ricorsivamente. Link, junction, submodule e file oltre 2 MiB
vanno gestiti esternamente. L'operazione non è annullabile e non è una transazione
atomica contro programmi esterni: evitare modifiche concorrenti; un errore può
lasciare un ripristino parziale, segnalato esplicitamente e riconciliato nella UI.
Il commit usa solo l'indice: modifiche non staged, anche negli stessi file, restano
nel working tree. **Commit** non aggiunge nulla da solo: richiede almeno un file
staged e un messaggio non vuoto (un suggerimento spiega come prepararlo) e salva
subito, senza anteprima né conferma e senza il limite di 64 KB.
**Genera con AI** invia al modello configurato nella conversazione il diff staged
(fino a 64 KB) e un breve contesto della chat, senza strumenti; il messaggio
rimane modificabile. **Push** ha una conferma separata della destinazione.
**Commit e push** (menu della freccia) fa prima il commit: se il push fallisce o
viene annullato il commit resta locale.
Non vengono eseguiti force push, pull, reset o configurazioni automatiche del remoto.
Un upstream esistente è necessario per il push. Le credenziali usano Git già
configurato; i prompt interattivi sono disabilitati e gli errori sono mostrati.

Git cerca le root di repository nelle cartelle collegate e autorizzate, anche
nelle sottocartelle dei contenitori multi-repository. Il dettaglio offre un
selettore quando ne trova più di una; senza repository mostra uno stato vuoto,
non l'errore Git «not a git repository». Sidebar e dettaglio selezionano
automaticamente il repository con più righe aggiunte/rimosse, poi più file
modificati; a parità mantengono quello corrente. Gli aggiornamenti seguono
le modifiche negli altri repository, senza cambiare una scelta manuale o
spostare il messaggio di commit in preparazione. La selezione manuale
si azzera cambiando progetto o quando il repository non è più disponibile.
La ricerca si esegue all'apertura e con
**Aggiorna**, non a ogni polling dello stato. Si ferma quando trova un repository,
riconosce anche i worktree (`.git` come file), non segue link/junction e salta
`.git`, `node_modules`, `target`, `.venv`, `build` e `dist`. Oltre 20.000 elementi
segnala esplicitamente la ricerca incompleta: collegare una sottocartella per
restringerla. Errori reali di accesso o di Git restano visibili.
Non usa mai il repository antenato di una sottocartella autorizzata e ricontrolla
che ogni repository selezionato sia dentro un consenso locale valido. Dal menu **Modifiche**,
«Commit…» e «Commit e push…» chiedono al modello di includere solo il lavoro di
questa chat e di fermarsi se non riesce a isolarlo. Nel **dettaglio Git manuale**, tutti i file già
staged fanno parte del commit: controllare l'intero gruppo Staged, non solo le
ultime aggiunte. Cambiamenti esterni dello stage o di HEAD fanno rifiutare il commit:
il messaggio scritto resta, la lista si rilegge e si può riprovare; modifiche solo
al working tree non lo invalidano.
Conflitti, merge/rebase in corso e HEAD scollegato bloccano le mutazioni; stage,
unstage, scarta, commit e push attendono che le conversazioni siano ferme. Controllare il gruppo Staged
prima del commit: cambiamenti di programmi esterni e hook Git restano responsabilità
del repository. Limiti espliciti: 1000 file modificati, diff per Genera con AI fino a 64 KB,
output Git/file non tracciati fino a 2 MiB; submodule da gestire esternamente.
Questa sezione è nel desktop, anche nella disposizione compatta. Il companion
Flutter con protocollo 5 offre lo stesso flusso di lettura, stage/unstage,
anteprima, commit e push da **Opzioni chat > Attività e cambiamenti**.
Riusa i controlli Git nativi, vincola il progetto alla conversazione e
l'account al richiedente; commit e push richiedono conferme esplicite distinte.
Non espone scarto/reset remoto e non cambia repository tra commit e push.
Verifiche dedicate: `tests/git-panel.cjs` per UI, commit diretto e conferme simulate; test Rust
`git::tests` su repository temporanei e remoto bare locale, mai sul repository
di lavoro; `llm::tests::commit_message_sends_only_the_selected_diff_without_tools_and_reports_errors`
usa un provider HTTP locale simulato.

### Integrazioni MCP generali dalla chat

La chat dispone di `list_mcp_servers`, `configure_mcp_server`,
`import_mcp_server`, `remove_mcp_server`, `list_mcp_tools` e `call_mcp_tool`. Non sono strumenti
specifici di Firebase: qualunque server compatibile può fornire ricerca web,
browser, accesso HTTP, API e altre funzioni. Il modello deve prima scoprire il
catalogo reale e usare nomi e schemi restituiti dal server, senza inventare
accessi o risultati.

Le integrazioni **globali** si configurano dalla chat, anche senza progetto,
e sono salvate solo sul PC, separate per account, in
`<app_config_dir>\mcp\<SHA-256 UID>\.mcp.json`. Configurazione, connessione e
chiamate globali richiedono approvazione esplicita. Quelle **di progetto** usano
`.mcp.json`, oppure `.cursor\mcp.json` se il primo manca, nella root autorizzata;
seguono i permessi Richiedi/Auto/Full del progetto. Una configurazione da cloud,
un link o una cartella nominata in chat non concedono accesso locale.

Sono supportati **stdio** (`command`, `args`, `env`) e **Streamable HTTP**
(`url`, `headers`, HTTPS oppure HTTP su loopback). Esempio di configurazione:

```json
{
  "mcpServers": {
    "locale": {
      "command": "C:\\percorso\\server-mcp.exe",
      "args": []
    },
    "remoto": {
      "url": "https://servizio.example/mcp",
      "headers": { "Authorization": "Bearer ${MCP_SERVICE_TOKEN}" }
    }
  }
}
```

Su Windows, per pacchetti Node lanciati con `npx`, configurare `command` come
`cmd.exe` e `args` come `["/c", "npx", "-y", "<pacchetto@versione>", ...]`,
usando le istruzioni ufficiali del server. Configurare un eseguibile non lo
installa magicamente: il pacchetto viene acquisito dal launcher dichiarato, se
previsto, dopo l'approvazione della connessione. Un comando mancante, un login
assente o una discovery fallita producono errori, non una falsa conferma.
Rimuovere un'integrazione elimina la sua configurazione, non il software.

Usare `${NOME_VARIABILE}` in `env` e `headers` per credenziali già presenti
nell'ambiente del desktop; non incollare token nella chat o negli argomenti
del comando. `list_mcp_servers` e `list_mcp_tools` riportano anche `discovered`
e `discovery_errors`: configurazioni globali trovate in Cursor
(`~/.cursor/mcp.json`), Claude Code (`~/.claude.json`, solo `mcpServers`
globali), Claude Desktop, Copilot CLI (`~/.copilot/mcp-config.json`) e Codex
(`~/.codex/config.toml`). La discovery non avvia programmi e non restituisce
argomenti, URL, valori di ambiente/header o altri dati del file al modello.
Un catalogo AuraChat vuoto non significa che il servizio non abbia un MCP.
`import_mcp_server` copia solo il server scelto nella configurazione globale
AuraChat, dopo approvazione, senza modificare l'originale o sovrascrivere nomi
esistenti. Le impostazioni di auto-approvazione del client non vengono importate;
filtri di tool non supportati e formati incompatibili producono errori espliciti.
I file sorgente sono limitati a 1 MiB e 64 server; le configurazioni AuraChat
mantengono i limiti sotto. Per Codex sono supportati anche `http_headers`,
`bearer_token_env_var` e `enabled`; i timeout restano quelli di AuraChat.
Su Windows i launcher importati npx/npm vengono adattati a cmd.exe.

Le sessioni browser/OAuth di altri client non vengono copiate. Un server stdio
puo invece riusare il proprio login CLI gia presente sul PC (per esempio Firebase).
I login CLI mancanti restano esterni. Per Streamable HTTP è disponibile OAuth
con `oauth: true`, senza header `Authorization` manuale. Il vecchio trasporto
SSE non è supportato.
I server MCP eseguono codice locale e/o operazioni esterne con i propri accessi,
senza sandbox; le loro descrizioni e risposte restano dati non affidabili.
Le sessioni sono limitate al turno (anche per i sub-agenti), con timeout, chiusura
alla fine/Stop e ricontrollo di account, consensi e configurazione prima delle
chiamate. Limiti: 16 server per configurazione, 64 KiB per config, 256 strumenti
per server e 256 KiB per risultato testuale dopo l'estrazione delle immagini.
Il trasporto HTTP ammette messaggi fino a 20 MiB per le preview base64.
Un timeout non annulla eventuali operazioni
già ricevute dal servizio esterno.

Non è una promessa di parità completa con ChatGPT: ricerca, browser e altri
servizi diventano disponibili quando il relativo MCP è configurato e autenticato.
Le verifiche native usano `tests\mcp-server.cjs`, un server stdio/HTTP locale
senza account o traffico verso servizi reali.

### Mobbin OAuth nel browser interno

In **Impostazioni > MCP e browser**, **Collega** su Mobbin registra AuraChat,
apre una scheda temporanea del browser interno e verifica il catalogo reale.
Occorre un account Mobbin con piano Pro, Team o Enterprise; non una API key.
La configurazione equivalente è:

```json
{
  "mcpServers": {
    "mobbin": { "url": "https://api.mobbin.com/mcp", "oauth": true }
  }
}
```

`rmcp` gestisce discovery, Dynamic Client Registration, PKCE S256, scope `openid`
e `offline_access` quando pubblicato dal servizio. Il callback ascolta soltanto
su `127.0.0.1` con porta casuale e controlla percorso, Host e state; il login scade
dopo tre minuti dall'apertura della scheda. Token e verificatore PKCE non sono
inviati al modello. La scheda non entra nella cronologia AuraChat, non permette
catture e viene chiusa anche dal nativo al termine o su Stop. Il pulsante ↗
riapre l'URL di autorizzazione iniziale (mai la pagina corrente) nel browser di
sistema, per usare gli account già presenti in Chrome: il callback loopback
completa l'accesso da qualsiasi browser, AuraChat torna in primo piano e la
scheda interna resta come annullamento finché il login non termina.

I token restano locali, separati per account, configurazione e server: DPAPI
utente su Windows, Keychain su macOS; nessun ripiego in chiaro né sincronizzazione
cloud. Il refresh automatico è serializzato anche tra connessioni concorrenti;
un errore temporaneo conserva le credenziali, `invalid_grant` richiede un nuovo
accesso. Un primo collegamento annullato non abilita il server.
**Verifica strumenti** legge di nuovo il catalogo. **Disconnetti** disabilita
il server, cancella i token locali e invalida le connessioni precedenti: non revoca
il consenso sul sito e non cancella cookie/password. Per la revoca remota usare
le impostazioni dell'account Mobbin; i suoi metadati non pubblicano un endpoint
di revoca. I nomi dei tool dipendono dal catalogo restituito, non da una lista
simulata nell'app.

Il browser normale e le schede OAuth condividono un profilo persistente per
account AuraChat, distinto dal browser di sistema e dal precedente profilo
dell'app. I cookie persistenti sopravvivono al riavvio secondo le scadenze del sito;
non si importano sessioni esistenti. Logout/cambio account chiudono le webview
anche lato nativo. Su macOS la separazione usa i data store di WebKit (macOS 14+);
su versioni precedenti l'apertura fallisce esplicitamente, senza profilo condiviso.

**Proponi di salvare le password** è disattivato per default e disponibile su
Windows: abilita il prompt nativo WebView2, con scelta per sito e protezione del
sistema operativo. AuraChat e gli agenti non leggono i campi password; nessun
autofill generico, importazione o sincronizzazione. Disattivare la preferenza
non elimina password già salvate. Non è un gestore password completo con editor
o cancellazione selettiva.

Le fixture `tests\mcp-oauth-server.cjs` e `tests\mcp-oauth.cjs` coprono il protocollo
OAuth e il percorso UI senza account reali. I test Rust coprono persistenza
protetta, refresh concorrente, revoca, callback invalidi e preview HTTP oltre
256 KiB, fino alla richiesta multimodale al provider simulato. Restano da
verificare con un account reale il login Mobbin, la lettura semantica delle sue
preview e il prompt password/cookie nel WebView2 installato; macOS non verificato.
La gallery MCP Apps opzionale non è implementata: si riusano le schede esistenti.

Per un servizio autenticato il modello deve verificare il suo MCP ufficiale,
non dedurre l'assenza di API dal link della console o dall'help di una vecchia
CLI. Per esempio il server Firebase corrente espone strumenti Crashlytics
per issue ed eventi: non richiede di automatizzare la console web per questo.

Per leggere le istruzioni ufficiali prima di configurare il primo MCP esiste
anche **`fetch_web_page`**, disponibile nelle chat senza progetto. Richiede
approvazione dell'URL esatto e legge solo testo/HTML/JSON/XML UTF-8, senza
cookie, login, JavaScript o reindirizzamenti automatici. Restituisce al massimo
64.000 caratteri da una risposta limitata a 256 KiB, con troncamento esplicito.
Non sostituisce un browser autenticato o un motore di ricerca.

Le **Fonti** contengono gli allegati dell'utente e i link HTTP(S) nei suoi messaggi;
le letture del progetto e i link citati dal modello non sono fonti. `user-source`
permette a un'integrazione nativa di aggiungere screenshot o altre risorse
effettivamente fornite dall'utente.

I due eventi usano `{conversation_id, id, title, kind, summary?, content?, url?, path?}`.
`kind: image` abilita l'anteprima; `document` abilita Markdown sanificato; gli altri
contenuti sono testo inerte. Le immagini accettano URL HTTP(S) o data URL raster
PNG/JPEG/WebP/GIF. I percorsi locali aprono la scheda file del progetto; non vengono eseguiti.
Gli artefatti e le fonti ricevuti tramite eventi durano per la sessione. Allegati e
link nei messaggi si ricostruiscono dalla cronologia salvata. Le immagini allegate
compaiono tra le fonti con anteprima (vedi «Immagini in input e output»); non
esiste una pipeline di generazione immagini/file.

La sezione **Shell** è la console di debug della sessione: elenca tutti i comandi
della conversazione, non solo quelli attivi. Ogni riga mostra il comando leggibile
(ricostruito da `{program, arguments}`), un indicatore di stato e la durata; il
dettaglio aggiunge directory, codice di uscita, sub-agente, log in tempo reale con
scorrimento automatico e lo stop dei processi attivi. Anche i comandi in attesa di
approvazione compaiono nella stessa lista, con stato «In attesa di approvazione» o
«Revisione automatica»: si decidono dal compositore e non sono interrompibili. I log
conclusi restano consultabili per tutta la sessione.

Nella chat ogni `execute_project_command` diventa una **card terminale** nel
punto del turno in cui è partito (`chat-progress.js`): comando, stato, durata e
output in tempo reale che scorre da solo finché non lo si scorre a mano. Mentre
gira la card è aperta con Interrompi; al termine si richiude da sola, in caso
di errore resta aperta in rosso con «Errore · uscita N». Copia output e
cartella stanno nel piè. La card si aggancia allo snapshot `shell-activity` per
ID, o per comando e orario finché l'ID non arriva; un comando senza processo
registrato (app chiusa) appare come Interrotto. Test: `tests/chat-progress.cjs`.

`managed_shells::Shells` registra processi già avviati da un runner nativo tramite
`track(uid, conversation_id, command, cwd, child, notify)`. Il runner passa stdout e
stderr piped e inoltra gli snapshot con `app.emit("shell-activity", snapshot)` nella
callback. Ogni snapshot espone `started_at` e `finished_at` in millisecondi epoch: la
UI calcola la durata reale senza inventare stati. `list_shells` recupera gli snapshot
al cambio conversazione; `stop_shell` accetta soltanto un ID registrato che appartiene
all'utente e alla conversazione. Su Windows termina anche i discendenti; lo stop non
richiede rete. Le revisioni degli snapshot impediscono che aggiornamenti tardivi
ripristinino stati vecchi. Il registro conserva al massimo gli ultimi 128 KiB di log
per processo e chiude le esecuzioni all'uscita dell'app.

Il runner nativo avvia i comandi autorizzati e li registra nel pannello Shell.
Le esecuzioni di un sub-agente sono associate al suo ID e vengono fermate quando
l’utente interrompe l’agente.

La UI degli Agenti ascolta l'evento Tauri `agent-activity`, con payload:

```json
{
  "conversation_id": "id della conversazione",
  "id": "id stabile dell'agente",
  "status": "running",
  "title": "Analisi conversazioni",
  "summary": "Breve aggiornamento corrente",
  "task": "Incarico assegnato",
  "content": "Dettaglio aggiornato in Markdown",
  "model": "nome del modello",
  "reasoning": "livello di ragionamento"
}
```

`conversation_id`, `id` e `status` sono obbligatori. Gli stati supportati sono
`running`, `waiting`, `completed`, `failed`, `cancelled`; gli aggiornamenti parziali
preservano gli altri campi. `content` sostituisce il dettaglio precedente, non è
un delta. Gli agenti sono separati per conversazione e restano in memoria durante
la sessione. Il backend crea realmente i sub-agenti tramite il modello configurato,
condivide il contesto e le root autorizzate e inoltra risultato, reasoning e
strumenti eseguiti. `inherit_context:false` avvia invece un agente nuovo senza
cronologia, allegati o report della chat madre: riceve soltanto istruzioni di
sistema/progetto e incarico autosufficiente, con gli stessi permessi.
Le chiamate `create_subagent` consecutive nella stessa risposta sono eseguite
in parallelo, fino a quattro alla volta; il modello riceve tutti i risultati
nell'ordine delle chiamate. Gli altri strumenti restano ordinati: una lettura o
scrittura interposta separa i gruppi. Il prompt di sistema chiede esplicitamente
di raggruppare le deleghe indipendenti, assegnando file distinti agli editor.
Se il provider emette una sola delega per risposta non esistono altri incarichi
da avviare contemporaneamente. I giri successivi possono creare nuovi revisori:
non c'è un limite cumulativo di quattro per turno. I figli non delegano.

Nella chat ogni subagente ha anche una **card compatta** nella posizione in cui
è stato avviato: nome, stato, tempo e loader durante l'esecuzione. Il chevron a
destra apre direttamente il dettaglio nel pannello laterale, anche da tastiera.
È una scorciatoia aggiuntiva: riepilogo e vista Subagenti rimangono invariati.
Gli aggiornamenti conservano nodo, focus e posizione; le card restano nella
cronologia dopo completamento, errore o arresto e non compaiono in altre chat.
La riduzione del movimento ferma il loader senza nascondere lo stato.

Nel riepilogo la sezione **Subagenti** mostra fino a due agenti attivi
(orb animato e titolo), poi righe compatte con orb di stato: «+N in esecuzione»,
«N completati», «N non riusciti», «N interrotti»; un clic apre la vista.
Un clic sulla riga di un subagente apre il suo dettaglio anche mentre sta lavorando:
gli aggiornamenti in streaming non interrompono il clic né spostano il focus.
La vista **Subagenti** divide **Attivi · N** (con «Nessun subagente al lavoro.»
se vuota) e **Conclusi · N**; ogni riga combina orb, titolo, ultima attività,
stato e tempo trascorso. Il dettaglio ha un'intestazione con orb, titolo, modello
e pulsante di arresto; sotto, una disclosure chiusa «Al lavoro · 12s» (o «Durata
lavoro: 1m 04s» a fine lavoro) contiene Incarico, cronologia di ragionamento e
attività e numero di strumenti, seguita dal risultato in Markdown con copia e
lettura ad alta voce. Escape torna all'elenco, poi chiude la scheda.

Verifica: `node tests/activity-panel.cjs` con Playwright in `NODE_PATH` (servizi
nativi simulati) copre artefatti con filtri e scarto della prosa, trail shell con
comandi in attesa e agenti. Le immagini di verifica sono in `../.artifact/activity/`.
`node tests/operations-flow.cjs` copre anche le card inline, apertura diretta,
focus durante lo streaming, navigazione in background e ripristino da cronologia.
Il test Rust `subagents_overlap_and_new_rounds_can_start_without_parent_context`
trattiene le risposte del provider simulato finché tutti e quattro i figli sono
connessi, verifica isolamento, risultati fuori ordine, errori e un secondo giro.

### Skill globale `/agent-loop`

La skill personale installata in `~/.agents/skills/agent-loop/SKILL.md` funziona
con `/agent-loop <prompt>` oppure `/agent-loop` sulle modifiche correnti. Non è
inclusa nell'installer dell'app. Su questo PC le directory globali di Copilot,
Cursor e Claude puntano alla stessa copia; i client che leggono `.agents/skills`
(incluso Codex) la scoprono direttamente.
Ogni giro usa uno o più revisori nuovi in sola lettura e senza cronologia madre.
**ROSSO** riporta problemi concreti; la chat principale corregge, verifica e
aggiorna le note pertinenti del vault Obsidian se presente, poi avvia nuovi
revisori. **VERDE** richiede un nuovo giro senza problemi e verifiche riuscite.
Un blocco, l'assenza di subagenti isolati o un ciclo senza progresso restano ROSSO.
La skill non autorizza commit, push o installazioni. L'isolamento in AuraChat
richiede una build con `inherit_context`; le versioni precedenti ereditano la chat.

```
desktop/
├── assets/logo-auralisys.svg      # copia canonica del logo (sorgente delle icone)
├── ui/                            # frontend statico (nessun bundler)
│   ├── index.html
│   ├── styles.css                 # design token (palette/spazio/tipo) definiti qui
│   ├── app.js
│   └── assets/logo-auralisys.svg  # copia servita (il webview serve solo ui/)
└── src-tauri/                     # backend Rust
    ├── src/{main,lib,config,llm}.rs
    ├── icons/                     # PNG/ICO derivate dal logo
    ├── capabilities/default.json
    └── tauri.conf.json
```

Il logo esiste in due copie per necessità: `assets/` è la copia canonica (usata
per rigenerare le icone), `ui/assets/` è quella servita al webview, che può
leggere solo file dentro `ui/`.

## Prerequisiti

- Rust (rustup) con target `stable`.
- Visual Studio Build Tools con il carico "Desktop development with C++"
  (richiesto da Tauri su Windows; anche da `reqwest`/rustls).
- `cargo install tauri-cli --version "^2"` (una tantum).

## Avvio

```bash
cd desktop
cargo tauri dev
```

`cargo tauri dev` serve i file statici di `ui/` (nessun server esterno, nessun
`npm install`). Per un binario di produzione:

```bash
cd desktop
cargo tauri build   # produce l'installer NSIS in src-tauri/target/release/bundle/
```

Per compilare, installare e riavviare la build di prod con un solo comando
(dalla root del repo):

```powershell
# Windows: chiude solo la copia installata, installa in silenzio e verifica l'exe
powershell -ExecutionPolicy Bypass -File desktop\scripts\install-prod.ps1 [-SkipBuild] [-NoLaunch]
```

```bash
# macOS: installa in /Applications/AuraChat.app
bash desktop/scripts/install-prod.sh [--skip-build] [--no-launch]
```

Per generare un installer da distribuire e copiarlo sul Desktop dell'utente
(percorso risolto dal sistema, anche se reindirizzato su OneDrive):

```powershell
# Windows: AuraChat_<versione>_x64-setup.exe
powershell -ExecutionPolicy Bypass -File desktop\scripts\package-installer.ps1 [-SkipBuild]
```

```bash
# macOS: AuraChat_<versione>_<arch>.dmg
bash desktop/scripts/package-installer.sh [--skip-build]
```

Gli installer non sono firmati: Windows può mostrare SmartScreen ("Ulteriori
informazioni → Esegui comunque"), macOS richiede tasto destro → Apri al primo avvio.

Su macOS servono Rust e gli strumenti da riga di comando di Xcode. La configurazione
`src-tauri/tauri.macos.conf.json` genera invece `AuraChat.app`, con icona macOS e
descrizione/entitlement per il microfono. Per compilare e installare localmente:

```bash
cd desktop
npm exec --yes --package @tauri-apps/cli@2 -- tauri build --bundles app
ditto src-tauri/target/release/bundle/macos/AuraChat.app /Applications/AuraChat.app
open /Applications/AuraChat.app
```

È una build release per il Mac corrente. La distribuzione ad altri utenti richiede
separatamente firma Developer ID e notarizzazione Apple.

## Avvio da VS Code

Apri la cartella `desktop/` in VS Code:

- **`Terminal → Run Task → AuraChat: dev`** — avvia `cargo tauri dev` (come da
  terminale). È il modo più semplice e non richiede estensioni.
- **`F5`** — debug nativo del backend Rust con breakpoint, tramite
  `.vscode/launch.json`. Richiede l'estensione **CodeLLDB** (Vadimcn); per
  l'autocompletamento conviene anche rust-analyzer.

## Configurazione e key

La configurazione (`base_url`, `model`, `api_key`) è salvata in JSON nella
cartella config dell'app (`app_config_dir`, su Windows
`%APPDATA%\dev.aurachat.desktop\config.json`). **La key non è mai nel
repository né nel vault.** Il backend non la logga mai: gli errori contengono
solo la risposta dell'API, mai la richiesta (che porta l'header di
autorizzazione).

## Preset DeepSeek

Verificato su `api-docs.deepseek.com` (ottobre 2026):

- `base_url` = `https://api.deepseek.com` (l'app aggiunge `/v1/chat/completions`)
- `model` = `deepseek-flash` (default attuale; `deepseek-chat` è stato ritirato
  a luglio 2026). L'alternativa è `deepseek-v4-pro`.

I valori iniziali sono definiti in `src-tauri/src/config.rs`; il preset dell’editor in `ui/settings.js` usa gli stessi valori. Endpoint e modelli diventano modificabili nella configurazione del provider.

## Icone

`src-tauri/icons/windows/` contiene il logo lavanda originale con sfondo
trasparente, usato per eseguibile, installer, finestra e taskbar Windows.
`src-tauri/icons/` mantiene PNG/ICNS derivate da `../mobile/assets/app-icon.svg`,
con lo stesso logo lavanda e sfondo scuro del mobile per macOS. Per rigenerarle da `desktop/`:
`cargo tauri icon ../mobile/assets/app-icon.svg --output /tmp/aurachat-icons`, poi
copiare i PNG e ICNS desktop in `src-tauri/icons/`, senza sovrascrivere
`windows/`. Il runtime sceglie il PNG secondo la piattaforma; la configurazione
macOS usa l'ICNS con sfondo. `tray.png` rimane separata
e trasparente per la barra di sistema.

La finestra usa la cornice nativa del sistema: semafori a sinistra su macOS,
riduzione/ingrandimento/chiusura a destra su Windows. La chiusura continua a
nascondere l'app nel tray. Il companion pubblica la piattaforma effettiva e il
nome del computer; su macOS legge il nome configurato in Impostazioni di Sistema.
Gli identificatori Windows esistenti restano invariati.

## Localizzazione

L'interfaccia è localizzata in **italiano** e **inglese**. Le stringhe stanno in
`ui/locales/it.json` e `ui/locales/en.json` (JSON piatti, facili da modificare),
caricate a runtime da `app.js`.

La lingua è **rilevata automaticamente** dal sistema (`navigator.language`, che
nel WebView2 rispecchia la lingua del computer): italiano se il sistema è
italiano, altrimenti inglese. Non c'è un selettore manuale (non richiesto).

Gli errori del backend sono chiavi stabili (`no_api_key`, `empty_fields`)
tradotte nei JSON; gli errori tecnici (HTTP/API) vengono mostrati col prefisso
localizzato ("Errore:" / "Error:"). **Da confermare:** la lingua di fallback
quando il sistema non è né italiano né inglese (per ora inglese).

## Dipendenze

Solo Tauri 2 e un client HTTP (`reqwest` con TLS nativo: schannel su Windows,
OpenSSL su Linux); `serde`/`serde_json` sono la plumbatura standard dei comandi
Tauri e della configurazione. Nessuna dipendenza lato frontend (niente npm).

## Decisioni da confermare (non decise nel vault)

- `identifier` dell'app: usato `dev.aurachat.desktop` come segnaposto.
- Font: lo stack è `Plus Jakarta Sans → Inter → sans-serif` ma il font **non è
  bundlelato** (nessun caricamento da Google Fonts): la decisione "bundlelare o
  meno il font per l'uso offline" è aperta.
- Chiusura finestra → nasconde nel tray (non termina): coerente con "gira in
  background", ma non esplicitamente deciso.
- Il contesto di progetto viene fornito al modello per gli strumenti di lettura; nessuna personalità o istruzione generale inventata.

## Debug da Visual Studio Code

Apri la cartella `AuraChat` oppure `desktop` e installa l'estensione consigliata
CodeLLDB (`vadimcn.vscode-lldb`). In Esegui e debug seleziona **AuraChat: debug**:
`F5` compila e avvia l'app, `Shift+F5` (Stop) termina il processo anche se nel tray.
I breakpoint Rust funzionano sui sorgenti in `src-tauri/src`.
Per il frontend usa gli strumenti del WebView. Il frontend statico non richiede
un server separato.

## Disposizione finestra

Dimensioni, posizione e stato massimizzato sono salvati nella mappa Firestore
`users/{uid}/devices/{device}/preferences/window` dopo una pausa di 1 secondo dai
cambiamenti, senza influenzare gli altri computer dello stesso account. Il vecchio
campo condiviso `users/{uid}.window` non viene importato per evitare di riprendere
la disposizione dell'altro computer. La splash parte
centrata a 480x320; prima di mostrare la chat viene ripristinata la finestra
salvata. Senza dati precedenti la finestra e 1080x880, adattata al monitor.
Spostamenti e ridimensionamenti della splash non sovrascrivono i dati utente.

## Progetti e cartelle di lavoro

Un progetto contiene un nome, cartelle di origine reali e chat dirette.
La creazione apre il selettore del computer e chiede il consenso alla lettura;
Modifica progetto permette di cambiare nome e collegamenti. Rimuovere un
collegamento non elimina i file o le chat. I consensi restano locali, per utente
e progetto; i percorsi su Firestore non autorizzano altri dispositivi.
I collegamenti sono salvati in `source_folders_by_device`, usando l'identita
del computer (non soltanto Windows/macOS): scegliere la cartella sul Mac non
sostituisce quella del PC. I vecchi percorsi vengono proposti solo sul sistema
operativo compatibile; un progetto senza collegamenti locali chiede una cartella
di questo computer prima del primo invio.
Il modello può esplorare le root autorizzate e leggere file UTF-8 pertinenti alla richiesta con strumenti nativi. Scrittura ed esecuzione dipendono dalla modalità locale del progetto.
I vecchi gruppi virtuali vengono appiattiti in chat dirette senza perderle.

Progetti e Recenti sono comprimibili. All’avvio la sezione Recenti è chiusa.
Come in Progetti, il `+` compare passando il puntatore sull’intestazione o
raggiungendola da tastiera. Sui dispositivi senza hover il `+` resta visibile
anche a sezione chiusa. Nuova chat apre una bozza:
il salvataggio avviene dal primo messaggio. Test dedicato:
`node tests/project-menus.cjs` (Playwright disponibile nel runtime di sviluppo).

**Avvio sulla Dashboard.** Dopo autenticazione e ripristino dati si apre la
Dashboard, senza selezionare una chat; i progetti e Recenti partono chiusi.
Un collegamento a una conversazione ricevuto durante l'avvio ha la precedenza.
Dopo l'avvio `renderSidebar()` conserva ciò che
l'utente apre o chiude e un progetto nuovo si apre. Aprire una chat dalla
cronologia o con Indietro/Avanti, o iniziare una nuova chat in un progetto, lo
riapre se era chiuso. Test: `node tests/sidebar-startup.cjs`.

Durante un turno il menu della chat in corso e quello del suo progetto restano
bloccati (niente Elimina progetto), ma le altre chat dello stesso progetto si
possono rinominare ed eliminare anche da Progetti, come già da Recenti. Test:
`node tests/project-menus.cjs`.

## Chat, file e dettatura locale (17 ottobre 2026)

La conversazione usa una colonna di lettura da 760 px, carattere di sistema,
Markdown sanificato, blocchi di codice copiabili e azioni sui messaggi:
copia, modifica, rigenera, feedback e lettura (voce locale Kokoro se installata,
altrimenti le voci del sistema).
I file locali citati dal modello come link Markdown (`[report](<C:/percorso/report.md>)`,
`file:///…`) o come codice inline con un percorso Windows assoluto diventano link
viola con icona e solo il nome (o l'etichetta scelta dal modello); al passaggio
del mouse o con il focus un riquadro mostra il percorso completo, il clic apre
Esplora file/Finder con il file selezionato (`reveal_local_path`: solo percorsi
assoluti locali esistenti, niente UNC). Il prompt del progetto chiede al modello
questo formato, con barre `/` perché marked tratta `\` come escape.
Verifica: `desktop/tests/activity-panel.cjs` e `reveal_path_tests`.
Il titolo apre le azioni della conversazione e i token stanno nel dettaglio
contesto. Il pulsante + sceglie fino a quattro file di testo (128 KiB ciascuno,
256 KiB complessivi) e fino a otto immagini, che si possono anche incollare con
Ctrl+V; i contenuti partono solo insieme al messaggio inviato. Qualsiasi altro
file (PDF, archivi, binari, anche fuori dal progetto) e i testi oltre i limiti si
allegano **per percorso**: fino a 16 per messaggio, senza copiarli nella chat. Il
riquadro mostra un chip «solo percorso» e al modello arriva il percorso assoluto,
che legge con i suoi strumenti solo se serve. Il telefono non può inviarli.

Il placeholder del compositore è «Scrivi un messaggio…» a riposo e «Guida la
conversazione…» durante il turno della chat corrente, anche remoto. Il grigio
dedicato `--c-placeholder` resta più spento del testo secondario, con contrasto
4,54:1 sul campo. L'indicazione è fuori dal flusso del contenteditable: il caret
rimane all'inizio quando il campo è vuoto, anche dopo aver cancellato il testo o
annullato la dettatura. Invio, coda e azione «Invia subito» non cambiano.

Impostazioni → Voce gestisce Whisper Large v3 (ggml f16, ~3,1 GB): download da una
revisione immutabile, controllo SHA-256, interruzione/ripresa e rimozione locale.
Il modello gira con whisper.cpp su GPU tramite Vulkan (CPU se non c'è una GPU
compatibile), senza Python, chiavi o servizi di trascrizione. All'avvio l'app
elimina in background la vecchia cartella di Cohere Transcribe. La build richiede
il Vulkan SDK (`VULKAN_SDK`) e un `CARGO_TARGET_DIR` corto su Windows: i percorsi
lunghi del sottoprogetto `vulkan-shaders-gen` fanno fallire MSBuild (FTK1011).
Con il modello installato la verifica SHA-256 e il caricamento dei pesi partono da soli all'apertura dell'app: il microfono mostra un loader sull'icona, resta disabilitato finché il modello non è in memoria e diventa utilizzabile subito dopo. Impostazioni → Voce espone lo stesso stato (“Preparazione del modello locale…”), quindi non serve più cliccare il microfono per scoprirlo; su CPU i tempi dipendono dall'hardware.
La stessa sezione gestisce Kokoro-82M per la lettura delle risposte: modello ONNX
e voci italiane (~337 MiB), download riprendibile, verifica SHA-256, caricamento
alla prima lettura e rimozione. Il modello gira localmente su CPU; con `if_sara`
o `im_nicola` la sintesi resta sul dispositivo. Se Kokoro non è installato, la
lettura continua a usare la voce di sistema. Modello, voci e libreria sono Apache 2.0.
La lettura si avvia dal pulsante altoparlante «Leggi ad alta voce» sotto la risposta,
non da una richiesta scritta in chat; viene letto il testo senza i marcatori Markdown.
Durante caricamento e sintesi il pulsante mostra un loader con lo stato del lavoro
e permette di annullare la lettura; un risultato arrivato dopo l'annullamento non viene riprodotto.
Titoli, paragrafi, liste e righe delle tabelle mantengono le pause anche senza
punteggiatura finale. La velocita di sintesi compensa il fattore 0,65 di
`kokoro-micro` 1.3.0 per usare il ritmo standard del modello, senza accelerare
la riproduzione o alterare il tono. La fonemizzazione italiana della libreria
resta basata su regole approssimate: accenti e pronunce non equivalgono alla
pipeline di riferimento Kokoro con eSpeak NG.
Il test reale `tts::tests::real_download_and_synthesis` accetta
`AURACHAT_TTS_TEST_CONFIG_DIR` per riusare i pesi gia installati in sola lettura
e confrontare la durata con il vecchio ritmo, senza riscaricarli.
Il registratore AudioWorklet cattura mono, ricampiona a 16 kHz e conserva l'audio
solo in memoria. Limite due minuti. La dettatura desktop è **sempre live** in tutti
i campi con microfono: compositore, risposte Ask User e commenti sulle immagini,
senza opzione per disattivarla e senza correzione LLM. `preview_audio` parte dopo
1,5 s e riparte con almeno 750 ms di nuovo audio dopo ogni risposta. Le parole
compaiono quando due letture consecutive concordano; in pausa è possibile una
lettura di conferma. La latenza dipende dall'inferenza. Le finestre arrivano al massimo
a 30 s: dai 12 s si conservano i segmenti completi di Whisper, lasciando almeno
l'ultimo secondo da rivedere. Mentre parli, le parole già visibili non vengono
riscritte. Le nuove parole confermate entrano una alla volta, a un ritmo che segue
quante ne restano da mostrare (50–220 ms ciascuna): ognuna si scopre da sinistra a
destra con una maschera morbida e nasce in viola AuraChat (`--c-glow`) prima di
prendere il colore del testo. Il testo già scritto non viene mai animato.
Stop mostra subito le parole ancora in attesa, ferma la forma d'onda attenuandola
e mette uno spinner al posto di Stop mentre Whisper rilegge l'intera registrazione;
le correzioni finali sostituiscono il testo direttamente, senza una seconda animazione.
I textarea usano uno specchio visivo temporaneo non interattivo e nascosto alle
tecnologie assistive; la preferenza di sistema per movimento ridotto elimina
l'effetto, non la trascrizione live.
La lingua segue italiano/inglese dell'interfaccia. Registrazione con forma
d'onda: X scarta audio e testo provvisorio ancora posseduto dalla dettatura;
Stop finalizza senza inviare; Invio finalizza e invia
insieme al testo già scritto e agli allegati. Durante quell'ultima passata il
compositore resta visibile ma bloccato, con uno spinner sul pulsante Invia: né il
testo scritto prima né quello dettato scompaiono. Modificare a mano le parole dettate
le conserva e fa continuare la dettatura dall'audio non ancora mostrato.
La destinazione viene fissata
all'avvio, prima della preparazione del modello: cambiare chat non sposta il
risultato. Le anteprime e Stop aggiornano la bozza della chat originale; Invio conserva
testo/allegati e invia nella chat originale anche se nel frattempo ne apri un'altra.
Puoi registrare in un'altra chat mentre la prima viene trascritta: le inferenze
finali sono FIFO, una alla volta, con massimo 8 trascrizioni in attesa, audio in memoria
e lingua/destinazione proprie. La chat interessata mostra il loader o
“Trascrizione in coda”; le altre restano utilizzabili. Una sola anteprima può essere
in corso, non si accodano anteprime obsolete e i lavori finali hanno precedenza.
Annullare una trascrizione non annulla quelle delle altre chat; logout e chiusura
nel tray invalidano tutte le operazioni. Un errore nell'Invio lascia nel compositore
la bozza, il testo dettato e gli allegati così come erano, lo sblocca e non invia altrove.
Un errore lascia il testo live disponibile e
mostra l'avviso; una risposta nativa già in corso può terminare ma viene ignorata
dopo l'annullamento.

Su Windows, all'avvio effettivo della cattura vengono messe in pausa soltanto le
sessioni multimediali già in riproduzione che espongono i controlli di sistema
(per esempio Spotify). Non viene inviato un tasto play/pausa globale: un lettore
già fermo non viene mai avviato. Alla fine della registrazione la musica riparte
prima dell'inferenza finale, anche dopo annullamento,
cambio chat, chiusura nel tray o logout. Riprendono soltanto le sessioni sospese
da questa registrazione, ancora presenti, in pausa e sullo stesso brano; un
lettore chiuso, fermato, già riavviato o passato ad altro brano non viene forzato.
L'uscita normale ripristina la riproduzione anche dal nativo; un arresto forzato
del processo non può eseguire questa pulizia. Lettori senza integrazione Windows
non sono controllabili; gli errori dei controlli sono segnalati senza impedire
la dettatura. Sul companion mobile non viene aggiunto controllo musicale remoto.

Le chat di progetto espongono al modello `list_project_files`,
`search_project_files` (ricerca testuale ricorsiva, max 100 risultati, salta
`.git`/dipendenze/build e i link) e `read_project_file` (per intervalli di righe,
file fino a 1 MiB), con ID root, percorsi relativi, controllo canonico anche
su link/junction, limiti di dimensione per singolo file. `edit_project_file`
gestisce automaticamente file CRLF e prefissi di riga copiati dalla lettura. L’esplorazione prosegue fino alla risposta del modello, senza soglie arbitrarie sul numero di passaggi o sul totale letto. Vengono consultati
per il progetto solo i consensi locali dell'utente/progetto e le cartelle ancora collegate.
I file letti per la richiesta vengono inviati al provider LLM configurato;
non avviene scansione o caricamento automatico dell'intera root. Le modifiche verificano la revisione del file e i comandi passano dal controllo
permessi. Gli strumenti accettano anche percorsi assoluti, senza indice root.
**Accesso completo** legge e opera anche fuori dal progetto senza ulteriori
conferme, entro i permessi dell'account di sistema. In **Richiedi approvazione**
e **Approva per me**, leggere, elencare o cercare un riferimento esterno apre
**Consenti per questa chat**: sola lettura del percorso richiesto (e dei
discendenti, per una cartella), solo per quella chat su quel computer, fino al
logout o all'uscita completa dall'app, non quando la finestra viene nascosta.
Il consenso resta in memoria: non aggiunge cartelle al progetto, non viene
sincronizzato e non passa a nuove chat, neppure collegate. I subagenti della
stessa chat lo condividono. Le scritture e le directory di lavoro esterne dei
comandi continuano a richiedere Accesso completo; il reviewer automatico non
può concedere questo accesso di lettura al posto dell'utente.
I percorsi vengono risolti canonicamente e ricontrollati dopo il consenso.
I client meno recenti che inviano ancora **Consenti una volta** autorizzano
solo quella operazione: il consenso di sessione richiede una scelta esplicita.
Il provider
deve supportare tool calling.

Se il modello non vede strumenti file, la chat non appartiene a un progetto
con cartelle autorizzate su questo dispositivo. I consensi sono locali e non
arrivano dalla sincronizzazione cloud: aprire **Modifica progetto**, aggiungere
o riselezionare la cartella, consentire la lettura e salvare; usare poi una chat
di quel progetto. Le modalita Ask/Auto/Full non sostituiscono il consenso iniziale.
Il contesto del modello distingue questo caso dalla chat senza progetto e indica
il percorso di ripristino, anche quando delegare non puo fornire accesso ai file.

### Domande interattive

Il tool `ask_user` è disponibile anche nelle chat senza progetto e nei sub-agenti:
pone una domanda alla volta, fino a otto opzioni, con scelta singola o multipla.
La scheda sopra il compositore aggiunge sempre **Risposta personalizzata** e
**Parliamone**. Il turno attende la risposta effettiva; Parliamone restituisce una
richiesta di discussione senza autorizzare nessuna scelta. Ask/Auto/Full non
rispondono automaticamente alle domande.

Per una sequenza di domande già note il modello passa un'unica chiamata:
`{"questions":[{"question":"Prima?","choices":["A","B"]},{"question":"Seconda?","multi_select":true,"choices":["C","D"]}]}`.
Sono ammesse fino a 12 domande, ognuna con al massimo 8 opzioni.
**Avanti**, **Indietro** e **Salta** funzionano localmente: nessuna richiesta al
modello tra i passaggi. Le risposte si possono correggere prima dell'invio finale.
Il tool restituisce `responses`, con domanda e risposta (`action`, `selected`,
`custom`), solo al termine; il riepilogo diventa un messaggio utente salvato nella
conversazione principale. **Parliamone** interrompe la sequenza e restituisce le
risposte precedenti più la richiesta di discussione; la X chiude inviando soltanto
i passaggi precedenti (non la bozza corrente). Domande saltate o non compilate
non autorizzano alcuna scelta. Nei riepiloghi `[skip]`, `[discuss]` e `[cancel]`
distinguono le azioni dalle risposte. Nei sub-agenti il riepilogo resta nel risultato
del tool, senza inserire messaggi nel turno del coordinatore.

Solo quando una domanda richiede di ragionare sulle risposte precedenti, il modello
usa una chiamata separata con `step: {current: 1, total: 3}`.
**Parliamone** o un chiarimento mantengono lo stesso passaggio.
Domande singole e sequenze con totale ancora sconosciuto non mostrano un
conteggio inventato. Il backend verifica `1 <= current <= total`; numerazione
e totale sono dichiarati dal modello, non ricavati dal numero di tool chiamati.

Le richieste sono isolate per account, conversazione e ID e si possono risolvere
una sola volta. Cambiare chat conserva la risposta in bozza; tornando alla chat
si recuperano anche le richieste native ancora aperte. Stop ritira le domande del
turno o del sub-agente fermato. Le risposte compaiono nell'output dello strumento
nella cronologia delle operazioni, non attribuiscono nuovi permessi. Le domande
in attesa non sopravvivono alla chiusura dell'app: il turno va rilanciato.

## Cronologia Firestore v2

`users/{uid}` conserva config, window e tree. Il tree contiene mappe di progetti
e riepiloghi chat con riferimenti agli ID, senza testi o allegati.
I documenti `users/{uid}/conversations/{id}` contengono metadati e versione;
i messaggi stanno in `messages/m000000000000`, con ordine esplicito e mappe
native. All'avvio si legge il tree; la singola cronologia viene letta quando si
apre la chat. I turni aggiornano solo i messaggi cambiati, con commit atomico e
precondizioni sulle versioni. I conflitti richiedono di riaprire la chat.
All'apertura, titolo, stato titolo, collegamento e modello restano quelli del
tree: il primo turno li scrive solo lì e, se si interrompe (es. spegnimento),
il documento resterebbe senza modello e l'eliminazione andrebbe in conflitto.

I salvataggi della sidebar (`save_data`) cambiano struttura, nomi e feedback;
i testi dei messaggi li scrive solo il turno, a fine risposta. Per questo la UI
non condivide mai gli array dei messaggi tra chat aperta, turno in corso e dati
da salvare (`.slice()`/`structuredClone`): un messaggio ancora in corso finito
nel salvataggio viene rifiutato con `use_save_conversation`. Regressione:
`tests/history-save.cjs`.

La migrazione crea un backup privato completo in `migration-backups/` dentro
la cartella configurazione, copia e rilegge i documenti preservando ID, ordine,
allegati e feedback, quindi sostituisce il vecchio tree con la proiezione v2.
È ripetibile. Il 17 ottobre 2026 il database di sviluppo è stato migrato e
verificato: un progetto, zero conversazioni presenti al momento del passaggio.
Il test CRUD remoto usa una chat temporanea e verifica pulizia e conservazione
di config/window/albero originale. Le regole remote vanno amministrate in console.
Le operazioni oltre 450 scritture o 9 MiB vengono rifiutate prima del commit;
il tree leggero resta soggetto al limite Firestore di 1 MiB.

Verifiche: test Rust, test UI in `tests/` (inclusi `chat-tools.cjs`,
`voice-flow.cjs`, `lazy-history.cjs`), trascrizione CPU reale di campione pubblico,
provider reale con file fixture, migrazione e CRUD remoti. I test browser usano
un microfono simulato ma AudioContext/AudioWorklet reali; il dispositivo fisico
e il dialogo permessi nel WebView Windows richiedono prova manuale.

## Migrazione della cronologia v2 → v3 (preparata, non eseguita su dati reali)

Un solo motore, `src-tauri/src/migration_v3.rs` (con `migration_v3/inspect.rs`),
usato dai comandi dell'app e dallo script `scripts/migration-v3.ps1`: lo script
compila ed esegue lo stesso codice Rust, non lo duplica. **Non** è
`scripts/migrate-firestore-user.py` (migrazione di ottobre 2026: legge
credenziali reali e `gcloud`; non va eseguita per la v3).

**Prerequisito di `migrate` e `rollback`: AuraChat chiuso su tutti i
dispositivi dell'account** (questo PC e ogni altro PC con AuraChat), prima
dell'avvio e fino alla fine. Non è un
consiglio: la procedura non ha atomicità tra dispositivi. Un client v2 ancora
aperto può scrivere sull'albero mentre la migrazione gira, e la rilettura
periodica del marcatore (~20 s, vedi i limiti) ferma solo un PC già v3 dopo un
rollback; non protegge il passaggio. Lo script controlla soltanto questo
computer (`app_running`; se il controllo stesso fallisce, `app_check_failed`, e
la scrittura è bloccata): gli altri vanno chiusi a mano. L'avviso «dispositivi
attivi nell'ultimo minuto» del `preflight` è un indizio, non una prova.
Questo vale per l'account reale; l'emulatore non ha client concorrenti da
fermare.

Percorso, ogni passo con il proprio modo dello script:

1. `status` — `v2`, `v3`, `empty` o `unsupported`.
2. `preflight` — non scrive nulla (nemmeno la cartella dei backup): conta
   documenti, messaggi, parti, scritture e commit previsti, la dimensione del
   backup, i dispositivi attivi nell'ultimo minuto, e distingue i **blocchi**
   (`backup_dir_unusable`, `unsupported_tree`, `already_migrated`,
   `nothing_to_migrate`) dagli **avvisi** (altri dispositivi attivi nell'ultimo
   minuto, chat nell'indice senza documento o con messaggi mancanti, documenti
   fuori indice, residui di una prova precedente, backup già presenti).
3. `migrate` — backup completo verificato di `users/{uid}` (`history-v2-{uid}-{ms}.json`
   in `migration-backups/`); poi `projects/{pid}` e patch dei soli metadati delle
   chat, a gruppi da 400 scritture; rilettura e confronto completo; il marcatore
   `schema_version:3` si scrive **per ultimo**, con la precondizione `updateTime`
   del documento utente (`migration_tree_changed` se un altro client è
   intervenuto). Un errore o un'interruzione prima del marcatore lascia
   l'account v2 e la migrazione si può rilanciare; i campi v3 già scritti
   sono gli stessi, quindi il rilancio converge.
4. `verify-download` — confronta con l'account ciò che scaricherebbe un nuovo PC v3.
5. `rollback-preview` poi `rollback` — ripristina dal backup i documenti delle chat
   e `companion/state`, elimina `projects/*` e le chat vuote create dalla
   migrazione, rilegge e confronta, e **solo allora** rimette il tree v2
   (di nuovo con precondizione). Se dopo la migrazione l'account ha scritture v3
   (chat o messaggi nuovi o modificati) il rollback è rifiutato con
   `rollback_has_v3_writes` salvo `-AcceptLoss`; il `rollback-preview` mostra
   quante e quali. Un errore prima dell'ultimo passo lascia il marcatore v3 e il
   rollback si può rilanciare.
6. `list-backups` e `verify-backup` — solo file: integrità, conteggi, backup
   «pristine» (stato v2 originale) o no.

Comandi dell'app: `history_migration_status`, `history_migration_preflight`,
`migrate_history_v3`, `rollback_history_preview`, `rollback_history_v3(backup?,
accept_loss?)`. La UI espone solo «Migra la cronologia»; stato e rollback si
usano dallo script.

```powershell
.\scripts\migration-v3.ps1 test        # test sintetici sul Firestore finto: migration_v3:: e sync::
.\scripts\migration-v3.ps1 rehearse    # ciclo completo sull'emulatore, con firestore.rules (Firebase CLI + Java)
# sull'account reale (app chiusa su TUTTI i dispositivi, login Firebase in %APPDATA%\dev.aurachat.desktop\config.json):
.\scripts\migration-v3.ps1 preflight -AllowReal
.\scripts\migration-v3.ps1 migrate -AllowReal -Execute -ConfirmUid <uid mostrato da status/preflight>
.\scripts\migration-v3.ps1 rollback-preview -AllowReal
.\scripts\migration-v3.ps1 rollback -AllowReal -Execute -ConfirmUid <uid> [-Backup <file>] [-AcceptLoss]
```

Protezioni dello script: ogni modo sull'account reale richiede `-AllowReal`; le
scritture anche `-Execute` e `-ConfirmUid` uguale all'UID dell'account, e
l'app chiusa su questo computer (`app_running`; `app_check_failed` se
`tasklist`/`pgrep` falliscono, che blocca invece di lasciar passare); con
`-Emulator host:porta` il motore rifiuta host che non siano questo computer. I
consensi valgono per la singola invocazione: le variabili `AURACHAT_MIGRATION_*`
e `FIRESTORE_EMULATOR_HOST` già presenti nell'ambiente vengono azzerate per la
corsa e ripristinate alla fine, quindi contano solo i flag passati al comando.
`verify-download` che trova differenze fallisce con
`download_verification_failed: {…mismatches…}` e uscita 1, non con un risultato
positivo. Uscita 0 fatto, 1 errore o rifiuto (il codice è stampato), 2
`rehearse` senza Firebase CLI. L'esecuzione sui dati reali **non è stata fatta
né autorizzata**: è una decisione successiva dell'utente.

Limiti dichiarati:

- Il rollback senza `-AcceptLoss` è senza perdita solo se l'account non ha
  scritture v3 dopo la migrazione. Con `-AcceptLoss` i messaggi scritti dopo
  restano sul server e le chat create solo dalla v3 vengono marcate eliminate
  (`deleted_at`); `agents/*` resta. Non è dimostrato cosa mostrerebbe allora
  l'app v2.
- Un altro PC v3 continua a inviare modifiche per al massimo ~20 s dopo il
  rollback (`sync::tick` rilegge il marcatore ogni `LOOP_SECS`, solo con
  modifiche in coda), poi si ferma con `history-migration-required`
  (`sync::tests::a_rollback_made_elsewhere_stops_the_next_push`). È un
  contenimento dopo il fatto, non una protezione durante `migrate` o
  `rollback`: per quelli l'app deve essere chiusa su tutti i dispositivi
  (prerequisito sopra).
- Nessuna atomicità tra dispositivi: tra il controllo finale e il marcatore la
  sola protezione è la precondizione sul documento utente, che intercetta una
  modifica del solo documento `users/{uid}`, non le scritture di un client
  aperto su chat, messaggi o altri documenti.
- Il backup comprende tutte le raccolte che il prodotto scrive (`conversations`,
  `messages`, `parts`, `projects`, `agents`, `devices` e sottoraccolte,
  `notifications`, `phones`, `companion`), elencate con una tabella fissa:
  `listCollectionIds` richiede credenziali di amministratore (l'emulatore con un
  token utente risponde 403) e la versione precedente del codice lo usava, quindi
  `migrate_history_v3` non poteva funzionare con un account utente. Una raccolta
  sconosciuta non è né salvata né segnalata.
- `devices`, `notifications`, `phones` e `companion` esistono dalla v2 (relay e
  push): il rollback non le tratta come scritture v3 e non le verifica.
  `companion/state` viene eliminato dalla migrazione e ripristinato dal rollback.
- Il database locale `aurachat.db` non viene eliminato dal rollback: si azzerano
  solo `sync_ready` e `sync_state` (il PC rifà il primo scaricamento).
- Il backup contiene tutti i messaggi e gli allegati: può essere grande, l'export
  è tenuto in memoria e non c'è un controllo dello spazio libero. Un backup non
  «pristine» (preso dopo una prova interrotta) ripristina comunque lo stesso
  stato richiesto, ma non l'originale. Un tree salvato come stringa JSON
  ritorna come mappa.
- Chat con documento ma fuori indice non sono migrate (avviso) e
  `verify-download` le ignora.
- Lo script esegue il codice della libreria, non il binario di rilascio né i
  comandi Tauri: mancano `account_lock`, `running_chats` e `sync::stop`. L'emulatore non
  è la produzione e il Firestore finto non è l'emulatore: il comportamento delle
  chiamate REST con un account reale non è dimostrato.

Prove del 2 dicembre 2026, base `2d65af5` (ramo di integrazione) più le modifiche
non ancora committate di questo lavoro, solo dati sintetici: `migration_v3::` e
`sync::` 43 passati, 0 falliti, 2 ignorati; suite lib completa 322 passati, 0 falliti,
18 ignorati; `scripts\migration-v3.ps1 rehearse` (emulatore Firestore con
`firestore.rules`: amministratore e utente con regole, tre prove di due
migrazioni simultanee con un solo vincitore, isolamento tra utenti, ciclo completo
`status → preflight → migrate → verify-download → rollback-preview → rollback`
con rifiuto di un percorso fuori dalla cartella e rilancio, e un
`verify-download` che fallisce con `download_verification_failed` quando il
conto dei messaggi di una chat viene alterato) uscita 0; regole `npm test` in
`rules-tests` 7 passati (eseguito prima di questa modifica; le regole non sono
cambiate). Casi sintetici coperti: messaggi a blocchi e allegati, interruzioni di
`commit_all` e rilancio, chat con messaggi mancanti o fuori indice, marcatore
cambiato da un altro client, rollback dopo scritture v3, backup alterato o di un
altro utente, download che non corrisponde all'account (errore con i dettagli),
controllo dell'app aperta che fallisce (`tasklist`/`pgrep` con errore: la
scrittura è bloccata, non consentita).

Isolamento dei consensi dello script: `desktop\tests\migration-v3-script.ps1`
(runner finto, nessuna configurazione o credenziale reale) con ambiente
contaminato da `AURACHAT_MIGRATION_*` e `FIRESTORE_EMULATOR_HOST`. Prima della
correzione 28 controlli falliti su 51 (uscita 1), dopo 51 passati, 0 falliti
(uscita 0):
`powershell -NoProfile -ExecutionPolicy Bypass -File desktop\tests\migration-v3-script.ps1`.

## Permessi, sub-agenti e feedback operativo (17 ottobre 2026)

Il selettore accanto al + degli allegati salva la modalità localmente per utente
e progetto. Richiedi approvazione è il default: ogni scrittura e comando richiede
Consenti una volta / Rifiuta nella chat, con percorso e anteprima di testo o argv.
Le richieste sono associate ad account, conversazione, turno e agente, hanno
revisioni monotone e scadono dopo dieci minuti. Una decisione non è riutilizzabile;
un diniego non può essere ritentato identico nello stesso turno. Le chat in
background mostrano lo stato di attesa nella sidebar.

Approva per me consente le scritture nelle root autorizzate e pochi comandi Git
verificati senza prompt. Gli altri comandi passano a una chiamata separata del
modello configurato: solo una risposta JSON valida con decisione allow e rischio
low consente l'azione. Azioni rischiose, ambigue o errori del reviewer richiedono
consenso umano. I token della revisione vengono inclusi nel totale del turno.
Accesso completo richiede una conferma iniziale e consente file e comandi senza
prompt, anche fuori dal progetto. Il cambio modalità attende che le chat del
progetto siano ferme. Le tre scelte sono effettive, ma **i comandi usano l'account
Windows senza sandbox OS**: cwd non limita file e rete e il reviewer non sostituisce
l'isolamento. Le descrizioni UI rendono esplicito questo limite.

**Chat senza progetto.** Il selettore è visibile anche fuori da un progetto, con
due sole scelte: Richiedi approvazione e Approva per me. Accesso completo non è
disponibile (nessuna root da cui partire): `permissions.rs` salva la modalità
sotto la chiave riservata `__chats__` (`CHAT_KEY`), rifiuta `Full` con
`full_access_requires_project` e un eventuale valore `Full` già salvato si legge
come Approva per me. Le chat libere condividono quella modalità; il cambio
attende che nessuna di esse sia in esecuzione. Test: `tests/permissions.cjs` e
`cargo test permissions` (`run-native.ps1`).
Gli strumenti write_project_file ed edit_project_file richiedono la revisione
SHA-256 restituita dall'ultima lettura (oppure previous_content per compatibilità).
Le sostituzioni puntuali devono corrispondere una sola volta. Il backend verifica
nuovamente percorso e contenuto dopo l'approvazione e serializza le scritture
interne, scrivendo le sostituzioni su un file temporaneo prima della rinomina.
Le scritture non popolano Output: solo `publish_project_output` pubblica un file
finale e lo rende ricostruibile dalle attività salvate.

I sub-agenti usano il modello e i permessi del progetto, senza nuove autorizzazioni.
Il pannello conserva il testo progressivo, il reasoning effettivamente restituito
dal provider, le operazioni e il loro esito. Interrompi agente annulla le richieste
HTTP in attesa, impedisce nuove operazioni e arresta le sue shell registrate.
Le attività terminali non vengono riattivate da eventi tardivi.

**Chat create dal modello.** Su richiesta esplicita («apri una nuova chat», «crea
una chat collegata», «fai un handoff») il modello dispone dello strumento
`create_chat`: crea nello stesso progetto una chat con titolo e primo messaggio
suoi e la avvia subito, in parallelo alla chat corrente. Al massimo tre per turno;
una chat appena creata non ne crea altre nel suo primo turno. Se `linked` è vero la
nuova chat è **collegata**: in Progetti e Recenti appare rientrata sotto la
madre. La freccia richiude il ramo senza cambiare chat; il titolo apre la chat.
Al passaggio del mouse o con il focus compare una scheda con titolo, stato,
data di creazione, progetto e modello, se disponibili. I titoli troncati
scorrono una volta, a meno che sia attiva la riduzione del movimento.
La scheda mostra **Done** in verde quando il turno è concluso ma non letto
(pallino blu nella sidebar), **Idle** in grigio dopo la lettura. Il semplice
hover non cambia lo stato: la chat deve essere aperta, caricata e visibile in una
finestra a fuoco. Un risultato arrivato mentre la finestra è in background o
le impostazioni sono aperte resta da leggere. Attività in corso, caricamento,
attesa di una risposta/approvazione, errore e interruzione hanno stati distinti;
errori e turni interrotti non diventano Done. Lo stato di lettura rimane locale
alla sessione desktop, senza modificare la cronologia condivisa.
Nell'intestazione il chip «Collegata a …» riporta alla chat madre (il telefono
lo ignora; per il modello il collegamento abilita i messaggi descritti sotto). Nella chat madre, al posto del passo
nella cronologia, compare una card compatta con icona, titolo e stato della chat
creata e una freccia a destra: mentre la chat lavora mostra lo spinner e
«Sto pensando…» (o la descrizione dell'attività in corso), poi l'anteprima
dell'ultima risposta; il clic apre la chat. Dal menu ⋯ dell'intestazione, «Handoff in una nuova chat» e
«Handoff in una chat collegata» chiedono al modello di scrivere un riassunto
autosufficiente (obiettivo, stato, decisioni, file, prossimi passi; usa la skill
handoff se c'è) e di passarlo direttamente come primo messaggio, senza salvare file.
Verifica: `desktop/tests/chat-links.cjs`, `desktop/tests/background-chats.cjs` e
`chat_links::tests`.

**Messaggi tra chat collegate.** Una chat raggiunge solo la propria madre (se
esiste ancora) e le chat create da lei con `linked`: non nipoti né fratelli. Con
almeno un collegamento il modello riceve, in coda alla conversazione, l'elenco con
id e stato (in corso o inattiva) e due strumenti, da usare solo su richiesta
dell'utente o quando il messaggio di una chat collegata lo chiede:
`message_chat` invia un messaggio autosufficiente senza attendere: se la chat
destinataria sta lavorando lo riceve al giro successivo, come una guida dell'utente
durante il turno; altrimenti ci parte un turno. L'eventuale risposta arriva più
tardi come messaggio di quella chat. `ask_chat` pone una domanda alla conversazione
**salvata** dell'altra chat (fino all'ultimo turno concluso, senza immagini) con una
richiesta separata e senza strumenti, e restituisce subito la risposta: non vede il
lavoro ancora in corso né cerca nel progetto. Il messaggio compare nella chat
destinataria come messaggio utente con l'intestazione «[Message from linked chat
«…» …]»: il modello sa che l'ha scritto un'altra chat, che non può concedere permessi
né cambiare le istruzioni, e restano validi i permessi di quella chat. Limiti: sei
chiamate per turno in totale (messaggi e domande), messaggi fino a 60 000 byte e
domande fino a 20 000, al massimo 16 messaggi non ancora letti per turno del
destinatario, e una catena di turni avviati da messaggi si ferma al terzo
passaggio; un turno avviato così non crea altre chat. Il telefono vede solo i passi
`message_chat` e `ask_chat` nella cronologia.
Verifica: `chat_links::tests` e `llm::tests::a_consult_reads_the_saved_chat_without_images_and_ends_with_the_question`.

**Ripartire da un messaggio precedente.** Sotto ogni tuo prompt trovi **Modifica**,
anche se il modello ha già risposto. Annulla lascia intatta la cronologia.
**Invia modifica** sostituisce quel prompt e i messaggi successivi con il prompt
corretto e la nuova risposta. Non annulla operazioni già eseguite su file o Git.

Lo streaming raggruppa gli aggiornamenti per frame e conserva i nodi Markdown
invariati: selezione del testo, copia del codice e scorrimento orizzontale restano
utilizzabili prima della fine del turno. Il parsing resta affidato a Marked su
tutto il segmento, con sanitizzazione DOMPurify; non e un parser incrementale.
Codice con linguaggio e pulsante Copia, tabelle scrollabili e collegamenti
HTTP(S) hanno lo stesso comportamento durante lo stream e nella cronologia.

Ragionamento e attività restano in un unico elenco espandibile dentro la chat:
anteprima dell'ultima riga completa del thinking, dettagli Markdown renderizzati
all'apertura e scorrimento indipendente dal testo principale. Il cervello viola
pulsa durante il turno e il tempo trascorso appare nella stessa intestazione;
nessuna seconda riga di reasoning sopra il composer e nessuno shimmer sul testo.
I messaggi usano 15 px, con titoli proporzionati e input/codice invariati.
Le animazioni rispettano movimento ridotto e si fermano quando la finestra e
nascosta; il completamento mostra subito il testo gia ricevuto, senza attese
artificiali. Sidebar, agenti e strumenti condividono icone e palette AuraChat.

`ui/chat-scroll.js` separa l'intenzione di seguire il turno dalla distanza dal
fondo: risalire interrompe il follow anche di pochi pixel. **Vai in fondo**,
un nuovo invio o il ritorno manuale al fondo lo riattivano. Espandere dettagli
non trascina la cronologia; per massimo 40 conversazioni si conservano posizione
di lettura, aperture e scroll dei dettagli, solo in memoria fino al riavvio.
Le soluzioni sono adattate dal confronto con
[DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness), non un port
della sua UI React o della Messages API: API OpenAI-compatible, allegati,
bridge visione, coda/guida, permessi, MCP e companion restano quelli di AuraChat.
Il companion riceve solo le traduzioni dei nuovi errori di risposta incompleta
o filtrata, non questa revisione dell'interfaccia.

`ui/chat-rail.js` sostituisce l'indicatore di scorrimento nativo con una rail di
navigazione per le chat lunghe: un tick per ogni messaggio utente, centrato in
verticale sulla finestra (senza sovrapporsi a intestazione e composer) e posto dove
stava il thumb, cioe a destra dell'area messaggi e a sinistra del pannello attivita
quando questo e aperto, con 6 px di respiro dal bordo (4 px sotto 850 px).
Con il mouse sui tick, con la rotella o con il focus da tastiera si apre una card
con il testo del messaggio, fino a tre miniature degli allegati e una riga con la
data e l'ora a sinistra e la posizione contratta ("23/40", oppure "23-26/40" quando
un tick raggruppa piu messaggi) all'estrema destra, sulla stessa linea di base.
La card si apre con un effetto genie e i tick vicini al puntatore si ingrandiscono
come nel Dock; con movimento ridotto restano solo dissolvenze. Clic e trascinamento
portano al messaggio; frecce, Home, End, Invio ed Esc funzionano da tastiera. Se i
messaggi sono troppi per lo spazio disponibile, ogni tick ne raggruppa piu di uno e
la card mostra l'ora del primo. Nelle chat brevi o con un solo scambio la rail resta
nascosta e rimane il thumb nativo. Per le date i messaggi nuovi portano il campo
opzionale `created_at` (millisecondi Unix), che viaggia con la chat anche nella
sincronizzazione cloud; le versioni precedenti lo ignorano. I messaggi gia presenti
non hanno una data esatta: la card usa come approssimazione l'ora del primo evento
registrato nella risposta (di norma pochi secondi dopo l'invio) e, se la risposta non
ne ha, mostra solo la posizione. Il testo parlato dagli screen reader resta la forma
estesa ("Messaggio 23 di 40").

Verifiche: tests/chat-reading.cjs copre follow, memoria di lettura, dettagli
annidati, stabilita del Markdown e layout compatto; tests/chat-rail.cjs copre
posizione, card, navigazione da mouse e tastiera e raggruppamento dei tick. Altri test:
tests/operations-flow.cjs, permissions.cjs, chat-progress.cjs,
activity-panel.cjs e suite di regressione UI. Questi test usano Edge reale e
servizi nativi simulati. tests/run-native.ps1 compila ed esegue i test Rust,
inserendo il manifest Common Controls v6 nel solo runner dei test (SDK Windows
richiesto), risolvendo TaskDialogIndirect mancante nel runner non attivato.
I test HTTP dei sub-agenti usano un provider locale simulato e file temporanei
reali; quelli shell avviano e fermano processi reali. I test di account, provider
esterno, migrazione e download del modello vocale rimangono esplicitamente opt-in.

## Materiale locale di verifica

La baseline di 206 icone SVG è in `ui/assets/icons/`, con nomi senza hash e
provenienza in `provenance.json`. `new_chat_os_windows` è rinominata `new_chat.svg`.
`ui/icons.js` incorpora i soli dieci simboli usati nell'interfaccia (Home, Nuova
chat, indietro, avanti, invio, chevron, spunta, agenti e cartella chiusa/aperta); gli altri SVG restano
disponibili come asset. Le icone monocromatiche seguono il colore del tema. I progetti usano
`folder_closed` da chiusi e `folder_open` da aperti. Le righe chat di Progetti
e Recenti non hanno icona a sinistra; le chat di progetto restano rientrate.

Screenshot, sessioni REA e output generati sono conservati nella cartella
`../.artifact/`, ignorata da Git. I test creano direttamente le proprie sottocartelle
in quella posizione; il vecchio percorso `../artifacts/` è ignorato per
compatibilità con script precedenti. Le sole catture di fixture selezionate per
la documentazione sono copiate nei [riferimenti grafici del vault](<../AuraChat's vault/Content/Design/Riferimenti/>).

## Impostazioni e provider (17 ottobre 2026)

L’ingresso nella rail usa un ingranaggio Lucide. Il pannello ha una seconda
sidebar con profilo, ricerca per sezione/parola chiave e quattro sezioni. Account
mostra email, stato di accesso e disconnessione locale; non espone configurazioni
Firebase. La disconnessione elimina la sessione salvata e la cache in memoria,
conserva i dati remoti ed è bloccata durante le richieste in corso.

Provider di modelli permette di aggiungere DeepSeek, OpenAI, OpenRouter o un
provider personalizzato compatibile con OpenAI Chat Completions in streaming.
DeepSeek precompila i modelli esistenti; per gli altri si inseriscono gli ID dei
modelli disponibili sul proprio account. Ogni provider ha una chiave condivisa
dai suoi modelli, ognuno con il proprio URL base. Gli URL ammettono HTTPS e HTTP
su localhost; il percorso `/v1` non viene duplicato. I preset seguono le
[API DeepSeek](https://api-docs.deepseek.com/en/),
[OpenAI](https://developers.openai.com/api/reference/overview) e
[OpenRouter](https://openrouter.ai/docs/api/api-reference/models/get-models).

La configurazione resta in `users/{uid}.config`: `providers` contiene nome,
tipo e chiave; `models` associa ID, modello, URL e provider. La configurazione
precedente viene convertita in memoria conservando chiavi, ID e modello attivo,
e salvata nel nuovo formato alla prima modifica. Le chiavi non sono restituite
al frontend e lasciarle vuote nell’editor conserva quelle esistenti. Rimangono
archiviate nella configurazione Firestore dell’account, come nella versione
precedente: questo intervento non aggiunge un vault crittografico dedicato.
Rimuovere un provider conserva le chat e seleziona un modello rimanente;
se non ne rimangono, il menu modelli permette di aprire la configurazione.
Chat, sub-agenti e revisione automatica usano la chiave del modello selezionato.

Verifiche: `tests/settings-flow.cjs`, suite UI esistente e `tests/run-native.ps1`.
I test browser simulano i servizi nativi e non chiamano provider reali.
Le catture desktop e compatte sono in `../.artifact/settings/`.

### Correzioni dettatura e selettore modelli

Il modello occupato produce un messaggio nella chat e non apre le impostazioni:
la sezione Voce si apre solo se il modello non è pronto. La preparazione nativa
precede la cattura del microfono e riusa il modello caricato. Dopo un annullamento,
la UI attende il completamento dell’operazione nativa prima di consentirne un’altra;
il risultato annullato non viene inserito in alcuna bozza. Non si interrompe
forzatamente un’inferenza ONNX già in corso. SHA-256 è compilato con ottimizzazioni
anche nel profilo di sviluppo, mantenendo la verifica completa dei file.
Il test reale locale esegue preparazione e due trascrizioni consecutive. Con il modello installato il caricamento parte all’avvio: il microfono resta disabilitato, con un loader sull’icona e senza click prematuri, finché i pesi non sono in memoria; `voice-flow.cjs` copre avvio, loader, click inerte e sblocco.

Il selettore mostra il logo bianco del provider prima del modello quando disponibile
(DeepSeek); altrimenti usa “Provider · modello”. Le etichette accessibili includono
sempre il nome del provider.

## Companion e notifiche (17 ottobre 2026)

`../mobile/` contiene il client Flutter Android con accesso allo stesso account,
nome Windows del PC, chat/progetti, modelli, stop e approvazioni. Il gateway
pubblica presenza e albero pubblico senza credenziali provider, prende in carico
richieste tramite revisione Firestore e non riesegue i turni dopo un riavvio.
Le richieste scadono dopo cinque minuti. I turni avviati dal telefono vengono
mostrati anche nella UI desktop; la cronologia caricata di altre chat viene
preservata durante l'aggiornamento dell'albero remoto.

Le notifiche di completamento nascono nel backend Rust: funzionano anche se il
webview è nascosto, senza dipendere dal rendering della chat. Coprono un solo
esito per turno (risposta pronta, errore o interruzione), le approvazioni in
attesa e le operazioni esplicite dell'utente (trascrizione, download voce). I
completamenti intermedi di agenti, shell e strumenti restano nell'app e non
generano push. Il solo toast Windows di fine turno viene omesso quando la chat è quella
aperta nella finestra principale **e** la finestra è a fuoco: l'utente sta già
vedendo la risposta. In tray, minimizzata o su un'altra chat la notifica arriva
normalmente. Gli eventi Firestore sono inoltrati a FCM da
`../functions/completionPush`. Le approvazioni in attesa producono una notifica
con apertura della conversazione sul telefono.

Durante il turno `run_chat` emette `live-turn` (running/terminal) e il gateway
pubblica `users/{uid}/devices/{id}/live_turns/{conversation_id}`: testo parziale,
reasoning e activity aggiornati al massimo una volta al secondo mentre qualcuno
segue il relay (heartbeat ogni 5 secondi), altrimenti ogni 10 secondi (vedi
«Notifiche opt-in e costi Firestore»). I documenti terminati vengono eliminati dopo 60 secondi. Il
telefono ignora gli stati più vecchi di 20 secondi, così un arresto del desktop
non lascia loader permanenti. La scrittura è troncata per restare sotto il limite
Firestore e non tocca `conversations/{id}`, che conserva le precondizioni di
versione del salvataggio cronologia.

Stato esterno: regole limitate al proprietario pubblicate dall'utente e isolamento
verificato con 403 su un percorso valido di un altro UID. Il gateway disabilita
il controllo remoto se manca l'isolamento. Blaze è stato abilitato dall'utente
per distribuire la Cloud Function. Dettagli in
`../mobile/README.md`; nessuna regola o indice viene distribuito dal repository.

Verifiche: 37 test Rust locali; test UI auth/chat/background; CRUD reale della
cronologia con conservazione di config/window/albero originale, inclusa la
preservazione della cronologia durante refresh; trasporto reale Firestore con
claim atomico e duplicato rifiutato. Il login Android è stato poi verificato, insieme a push reali in background e dopo
chiusura del processo, apertura della chat da push e notifica Windows nella
cronologia di sistema. Il giro completo Android/Firestore/Windows/modello/Android
è riuscito con la risposta di verifica `ANDROID_REMOTE_OK_20261017_2348`.

Le notifiche Windows richiedono l'app installata (limite del plugin Tauri), non
il solo eseguibile di sviluppo. Con una build debug installata, il test reale
opt-in `AURACHAT_NOTIFICATION_SMOKE=1` invia una notifica di prova dopo cinque
secondi e pubblica il corrispondente evento Firestore. Il hook non è compilato
nelle build release.


Verifica installer Windows: spostata la risoluzione di MAINBINARYSRCPATH dentro
NSIS_HOOK_POSTINSTALL, dopo le definizioni di Tauri. Prima veniva incorporato
l'eseguibile come DirectML.dll e l'app installata falliva con 0xc000007b.
DLL installata verificata per hash e avvio reale riuscito. Il gateway usa una
sola istanza e conserva su disco le notifiche ancora da pubblicare per ogni UID.

Cloud Function `completionPush` attiva dal 18 ottobre 2026 in europe-west3.
Invio automatico verificato con HTTP 204 e pubblicazione su Android. Nessuna
istanza sempre accesa; 256 MiB/CPU frazionaria, max 3 istanze e build eliminate
dopo un giorno. Le notifiche di fine risposta mostrano titolo della chat e primi
200 caratteri della risposta conclusiva, escludendo ragionamento e anticipazioni
prima degli strumenti, uguali su Windows e telefono. La notifica usa il titolo
disponibile al completamento, senza attendere la richiesta AI parallela:
se e ancora in corso o fallisce resta quello provvisorio. Stop ed errori usano
un messaggio esplicito, non l'incipit del turno incompleto.

## Skill e stato dei processi — 18 ottobre 2026

Il compositore mostra un catalogo `/` di skill globali e del progetto corrente,
con frecce/Invio/Escape, caricamento, duplicati, errori e riprova.
Le globali sono disponibili anche nelle chat libere: per esempio `/impeccable`
carica l'Impeccable presente nella home dell'utente. `project_skills` resta
autenticato; le skill di progetto richiedono root gia concesse.
Discovery in `.agents/skills`, `.codex/skills`, `.aurachat/skills`,
`.claude/skills`, `.cursor/skills`, `.github/skills` e `.copilot/skills`,
sia nella home sia nelle root autorizzate:
200 entry per ambito, SKILL.md UTF-8 fino a 32 KiB. Alias dello stesso file
canonico non sono duplicati; per `/nome` il progetto precede la globale.
Duplicati distinti nello stesso ambito richiedono una scelta esplicita per id.
`list_project_skills`, `load_project_skill` e `read_skill_resource` sono tool
reali, disponibili anche ai subagenti. `/nome` carica la skill prima
dell'inferenza e registra l'attivita. I riferimenti UTF-8 fino a 128 KiB sono
leggibili solo dentro la directory della skill, senza traversal/link esterni.
I permessi su file e comandi non cambiano: leggere una skill globale non
autorizza comandi, script o altre cartelle nelle chat libere.

**Impostazioni > Skill** elenca globali e progetto selezionato, con ricerca
locale e interruttori attivi per impostazione predefinita. Le disattivazioni
sono salvate su questo PC, separate per account in
`<app_config_dir>\skills\<SHA-256 UID>.json`; non toccano altri editor e bloccano
catalogo, caricamento slash/tool e riferimenti nei richiami successivi.
Non cancellano istruzioni gia caricate nella conversazione o nei turni avviati.
Una skill di progetto disattivata non ripiega silenziosamente su un'omonima globale.

Il pulsante **Cerca su skills.sh** invia solo la query al catalogo pubblico,
senza lanciare npx a ogni ricerca. Ogni risultato mostra nome e repository;
**Installa** chiede conferma prima di eseguire
`npx --yes skills add owner/repo --skill nome --global --agent codex --yes`.
Sono necessari Node.js 22.20+ e Git; la skill e globale per l'utente del PC,
quindi disponibile anche negli editor compatibili, non isolata per account AuraChat.
Il CLI viene scaricato da npm, la sorgente da GitHub; installare solo repository
affidabili. Telemetria del CLI disabilitata. Argomenti validati, niente sorgenti
shell arbitrarie, una sola installazione per volta, timeout 180 secondi e
verifica del catalogo dopo l'uscita: gli errori non diventano successi.
Un timeout puo lasciare file parziali: aggiornare prima di riprovare.
L'app non aggiorna/sovrascrive automaticamente skill gia presenti e non le disinstalla.

Il companion Android usa lo stesso catalogo e le stesse preferenze del PC scelto.
Protocollo 4: `global_skills` serve le chat libere; `skills_catalog`,
`skill_enabled`, `skills_search` e `skill_install` usano richieste autenticate
al desktop. Il telefono non esegue npx e non legge la propria home.
L'installazione richiede conferma esplicita anche nel protocollo remoto.
Il menu `...` del dettaglio chat mobile offre rinomina, copia ed eliminazione,
non Nuova chat. Le mutazioni sono bloccate durante i turni; eliminazione con
conferma e controllo di titolo/timestamp per non cancellare una chat cambiata
dopo l'anteprima. Salvano lo stesso albero Firestore del desktop.

Un tool shell che restituisce un processo running rimane running; gli eventi
shell aggiornano stato/output e non rilanciano comandi. Fermare il turno
cancella agenti figli e shell della stessa conversazione e conserva gli stati
terminali nella cronologia. Il telefono può fermare singoli agenti o comandi.

Il filtro di visibilità riguarda il solo toast Windows: l’evento push è
comunque pubblicato. La precedente soppressione comune impediva le push
mentre il desktop mostrava la chat; corretta in questa sessione.

## Notifiche opt-in e costi Firestore (30 ottobre 2026)

Le push al telefono non arrivano più per ogni fine turno. Sono **opt-in per chat**:
il desktop invia la push solo se quella chat è stata aperta o usata dal telefono
negli ultimi 30 minuti, oppure in un momento qualsiasi del turno che sta
terminando (un turno lungo seguito dal telefono notifica comunque alla fine).
Scrivere nella chat dal PC (UI locale o controllo remoto da un altro computer)
smette subito di seguirla. Il toast locale del PC resta invariato; la Cloud
Function non cambia. Le notifiche senza chat (download del modello vocale) non
vanno più al telefono; la smoke opt-in sì.

Protocollo 7 aggiunge l'azione `watch`: il telefono la scrive quando apre una chat,
torna in primo piano o ogni 4 minuti mentre la chat resta aperta. Il desktop la
legge senza claim, segue la chat (salvo `notify:false`, origine desktop o
richiesta più vecchia di 5 minuti) e la elimina; se l'eliminazione fallisce la
chiude come `completed`. Qualsiasi richiesta presa in carico dal telefono segue
la chat anche con mobile precedenti. Lo stato è in memoria: un riavvio del PC
azzera le chat seguite.

Riduzione costi, misurata su `auralisys-chat` (30 giorni: ~237k query, ~146k
update, ~134k probe di isolamento negati; 29–30 ottobre oltre la quota gratuita
di 20k scritture/giorno; le push pesano meno dell'1%):

- poll adattivo: 2 s per 10 minuti dopo una richiesta o un `watch`, poi 8 s;
- recupero delle richieste `running` interrotte una sola volta per account, non a
  ogni poll;
- probe di isolamento in cache 10 minuti per progetto (403/200/404; gli altri
  esiti non vengono memorizzati) e azzerata al logout;
- `live_turns`: corretto l'heartbeat che non aggiornava `updated_at` e riscriveva
  lo stesso documento ogni secondo durante le pause; ora 1 s/heartbeat 5 s solo
  quando il relay è attivo, altrimenti una scrittura ogni 10 s. L'inizio e la fine
  del turno sono sempre immediati;
- `companion/state` riscritto solo quando l'albero cambia (digest SHA-256) o ogni
  10 minuti; la presenza del dispositivo resta ogni 15 secondi.

Un computer che guarda una chat remota in esecuzione invia un `watch` con
`notify:false` ogni 4 minuti, così il PC remoto aggiorna il turno a 1 s.
Stima per desktop acceso: ~10k letture e 6–8k scritture al giorno.

Test Rust su Windows: l'eseguibile di test richiede il manifest Common-Controls
v6 (altrimenti `0xC0000139`). Copiare l'exe di `cargo test --lib --no-run` in una
cartella temporanea con una `DirectML.dll` reale, incorporare il manifest con
`mt.exe -manifest t.exe.manifest -outputresource:t.exe;#1` ed eseguirlo da
`desktop/src-tauri`.

## Contesto oltre il limite del modello (3 novembre 2026)

Se il provider rifiuta la richiesta perché supera la finestra di contesto
(OpenAI, Gemini, Anthropic, xAI, Mistral, llama.cpp e formati simili, anche come
errore di stream), `llm.rs` non mostra l'errore: compatta la cronologia
**inviata** e ripete la richiesta (massimo 4 tentativi). Quando l'errore riporta
limite e token richiesti, il limite e il rapporto byte/token vengono ricordati in
memoria per `url + modello` e le richieste successive vengono adattate prima
dell'invio. La compattazione aggiunge una nota di sistema, accorcia gli output
degli strumenti più vecchi, elimina i turni più vecchi e, se serve, i giri di
strumenti del turno corrente tranne l'ultimo, mantenendo valide le coppie
`tool_calls`/risultati. La conversazione salvata non viene modificata. Se non si
rientra nel limite l'errore è `context_too_large`.

## Immagini in input e output (3 novembre 2026)

Le immagini PNG, JPEG, GIF e WebP si allegano con il pulsante + oppure con
Ctrl+V nel campo di scrittura; se gli appunti contengono anche testo viene
incollato solo il testo. Nel riquadro compaiono come miniature quadrate sopra il
testo, con una X per rimuoverle e uno scheletro durante la preparazione; Invia
resta disabilitato finché la preparazione non termina. Cambiare chat nel
frattempo non sposta l'immagine: finisce nella bozza della chat d'origine (una
chat nuova non ancora salvata la perde).

`images.js` riconosce il formato dai byte, rifiuta file oltre 20 MiB e riduce
le immagini a 2048 px per lato e 1,7 MP; JPEG, file oltre 512 KiB e immagini
fuori limite vengono ricodificati. Massimo 8 immagini e 6 MiB complessivi per
messaggio. Il gateway ricontrolla tipo reale, lato massimo 4096 px, 3 MiB per
immagine e 6 MiB per messaggio o turno, guida inclusa. Errori:
`image_unreadable`, `image_too_large`, `invalid_attachments`.

Verso il modello (`llm.rs`) ogni immagine è una parte `image_url` con data URL
base64, preceduta dal nome del file, nel messaggio utente (guida vision di
DeepSeek). Ogni richiesta porta al massimo 20 immagini e 12 MiB: prima quelle
del messaggio corrente, poi le più recenti; le altre diventano una nota. Nel
calcolo del contesto un'immagine vale 6000 byte. Se il modello rifiuta le
immagini, la coppia endpoint/modello viene ricordata in memoria: con immagini
nel messaggio corrente l'errore è `images_unsupported`, altrimenti la richiesta
riparte con le immagini della cronologia sostituite da note.

DeepSeek legge le immagini solo con `deepseek-flash`: gli altri modelli DeepSeek
(per esempio `deepseek-v4-pro`) rispondono senza errore ma vedono
`[Unsupported Image]`. Per questi modelli `llm.rs` fa leggere ogni immagine a
`deepseek-flash` sullo stesso endpoint e con la stessa chiave (richiesta non in
streaming, ragionamento disattivato, immagini in parallelo). La descrizione, con
il testo trascritto alla lettera, sostituisce l'immagine nella richiesta al
modello scelto; il turno mostra lo step «Lettura immagine» con la descrizione.
Le descrizioni restano in memoria per contenuto (fino a 256, perse al riavvio),
quindi ogni immagine costa una chiamata Flash per sessione. Se non si riesce a
leggere un'immagine del messaggio corrente l'errore è
`image_description_failed`; anche le preview MCP del turno corrente richiedono
una lettura riuscita. Solo le immagini dei turni precedenti possono diventare
una nota. Un provider che rifiuta immagini correnti produce `images_unsupported`,
senza proseguire fingendo di averle lette. Con altri provider, un modello senza visione che ignora le
immagini senza restituire errori non è riconoscibile.

Output: i messaggi mostrano le immagini sopra il testo (miniature da 128 px;
un'immagine singola mantiene le proporzioni fino a 260 px) e il clic apre il
visualizzatore con frecce, tasti ←/→, Esc e didascalia. Le immagini restituite
dagli strumenti MCP (`content` di tipo `image`) escono dal risultato testuale:
lo step mostra l'anteprima e il modello le riceve in un messaggio utente
successivo, marcato come output non attendibile dello strumento. Immagini MCP
oltre 3 MB o 4096 px diventano una nota che suggerisce uno screenshot più
piccolo. Le immagini degli strumenti restano a piena risoluzione in memoria
(cache LRU da 64 MiB) finché l'app è aperta; con il passaggio viene salvata anche
un'anteprima JPEG (lato ≤ 640 px, ≤ 64 KB ciascuna, ≤ 512 KB per turno), che il
telefono mostra a fine turno e il desktop usa dopo il riavvio. Le immagini dei
messaggi vengono salvate nella cronologia Firestore (divisa in parti da ~700 KB),
con il relativo costo di spazio e traffico. Mentre un turno nato sul desktop è in
corso, il telefono vede fino a quattro miniature JPEG (lato ≤ 400 px, ≤ 32 KB)
delle immagini dell'utente; senza annotazioni né poster dei video, che arrivano
con il messaggio salvato. Il controllo remoto invia immagini solo a gateway con
protocollo 8. Non sono previsti generazione di immagini né trascinamento dei file.

Verifica: `desktop/tests/image-attachments.cjs` (incolla, +, rimozione, nomi
duplicati, argomenti `chat`, visualizzatore da tastiera, immagini degli
strumenti, chat d'origine, limiti, file illeggibili) e test Rust su tipi,
limiti, conversione delle richieste, modelli senza visione e lettura tramite
`deepseek-flash`. Il test reale `real_provider_reads_image` (ignorato, richiede
`AURACHAT_LLM_SMOKE=1`, `AURACHAT_IMAGE` e `AURACHAT_IMAGE_TEXT`) usa il modello
attivo dell'account.

## Video locali: anteprima, player e frame automatici

Il selettore **Allega** riconosce MP4/M4V, MOV, WebM, MKV, AVI e OGV. La
decodifica usa il browser del desktop, senza FFmpeg o chiamate al modello:
MP4 H.264 e WebM VP8/VP9 sono i formati consigliati; gli altri dipendono dai
codec installati. Un codec non leggibile produce un errore, non un semplice
percorso che il modello dovrebbe fingere di aver visto. Limite: 128 MiB di
originali per selezione, fino a quattro video per messaggio.

`video.js` campiona normalmente ogni 0,5 secondi, come il precedente script
locale usato per il riferimento Codex. Crea tavole JPEG con otto frame
(due colonne, quattro righe), indice e timestamp, e un catalogo JSON con
durata, dimensioni, intervallo, posizione di ogni frame e limiti dell'analisi.
Il massimo è 64 frame: per video lunghi o messaggi con altri allegati
l'intervallo aumenta, dichiarandolo nel catalogo. Le tavole usano gli otto
slot immagini e il catalogo uno dei quattro slot testo già disponibili;
poster e tavole condividono il limite complessivo di 6 MiB.

La preparazione è locale e non usa token. Solo dopo **Invia** il provider
analizza le immagini: `deepseek-v4-pro` riceve le descrizioni delle tavole
tramite il bridge `deepseek-flash` esistente, non un MP4 nativo. Questa lettura
e la risposta consumano token. L'audio non entra nell'analisi; i campioni non
garantiscono di vedere ogni evento né di stabilire tagli frame-accurate.

Il video compare con miniatura, durata e Play nel composer, nella cronologia,
nel riepilogo fonti e nell'anteprima della rail. Il clic apre il player
a tutto schermo con controlli nativi, audio e seek; un pulsante lo apre
nella scheda laterale, mantenendo la posizione. La scheda può riaprire il
fullscreen e va in pausa quando viene nascosta; chiudere libera i Blob URL.
Rimuovere il video dalla bozza rimuove anche il suo catalogo e le sue tavole,
senza toccare il testo o gli altri allegati.

`videos.rs` conserva una copia dell'originale nella directory `videos` della
configurazione locale, deduplicata per SHA-256 e verificata in lettura.
L'IPC accetta solo l'identificatore, mai un percorso arbitrario. Poster e
metadati sono salvati insieme alla chat, ma i byte originali **non** sono
inviati a Firestore o al modello: su un altro PC occorre riallegare il file
per riprodurlo; tavole e catalogo restano nella cronologia. Le copie locali
non vengono eliminate quando si rimuove una bozza o una chat.

Verifiche isolate: `desktop/tests/video-attachments.cjs` usa veri MP4 H.264
e WebM generati nel browser, controllando colori decodificati, timestamp,
assenza di chiamate AI durante l'estrazione, bozze, errori e player.
I test Rust coprono cache persistente, validazione e separazione tra poster,
originale e immagini inviate al provider.

## Commenti sulle immagini e browser interno

**Annotazioni.** Ogni immagine nella bozza ha il pulsante «Annota immagine»
(`image-annotations.js`): si apre un editor che occupa la finestra (margine di
12 px, pannello dei commenti largo 22% tra 280 e 360 px; sotto gli 820 px il
pannello passa sotto l'immagine) e l'immagine prende il riquadro più grande che
le sta con le sue proporzioni, senza un tetto fisso in pixel (`annotations.css`:
lo stage è un size container e il canvas usa `cqw`/`cqh`), dove un clic
sull'immagine (o Invio sul canvas) aggiunge un commento numerato. I marker si
trascinano o si spostano con le frecce (1%, Maiusc 5%) e si eliminano con Canc;
massimo 20 commenti da 1000 caratteri. I commenti senza testo vengono scartati,
Esc/Annulla non modifica quelli salvati. Il badge sulla miniatura indica il numero
di commenti; nel visualizzatore i marker compaiono sopra l'immagine con le note
sotto. I marker **non** vengono disegnati sui pixel: l'allegato porta un `id`
(`img-` + 12 esadecimali) e `annotation` (`version: 1`, `source` `image` o
`browser`, `width`/`height` dell'immagine, `comments` con `id`, `x`/`y` in 0–1 e
`text`; per le catture anche `url` senza credenziali, query e frammento, `title`
e `captured_at` in ms). `llm.rs` valida il contratto (`invalid_annotation`) e,
dopo l'immagine, aggiunge al messaggio utente un testo
`[Annotations on image nome]` con la posizione in percentuale di ogni commento;
con il bridge `deepseek-flash` la nota orienta anche la lettura dell'immagine e
resta dopo la descrizione. Il
telefono mostra marker e note in sola lettura; il relay passa al protocollo 9 e il
controllo remoto invia annotazioni solo a gateway aggiornati
(`remote_update_required`).

**Dettatura nei commenti.** Ogni commento ha un microfono accanto al cestino
(`image-annotations.js`): usa la stessa dettatura locale del compositore
(Whisper Large v3, `prepare_speech_model`/`preview_audio`/`transcribe_audio`, pausa e ripresa
dei media di sistema, limite di 2 minuti, stessi messaggi e stato «Caricamento del
modello…»). `voice.js` espone la pipeline di cattura (`captureVoice`) con due
destinazioni: il compositore e un *campo* (`startFieldVoice`/`stopFieldVoice`/
`cancelFieldVoice`), che occupa lo slot `voice.field` e non tocca `voice.recording`
né `voice.pending`. Il campo è fissato all'avvio (sessione dell'editor + id del
commento) e la coda `voice.jobs` resta FIFO e condivisa. Durante la registrazione
compaiono X (scarta), onda e stop; il testo appare live al cursore del commento,
separato da spazi e nel limite di 1000 caratteri (se tagliato, avviso nel piede).
Un solo commento detta alla volta e non in parallelo al microfono del compositore
(mic disabilitato con tooltip). Esc durante la registrazione o la trascrizione la
annulla senza chiudere l'editor; chiudere l'editor, eliminare il commento o
riaprirlo scarta l'audio e il risultato in arrivo non viene scritto da nessuna
parte. «Salva» resta disabilitato finché la dettatura è attiva, così nessuna
trascrizione si perde in silenzio.

**Dettatura nelle risposte personalizzate di Ask User.** Ogni passaggio ha un
microfono accanto a «Risposta personalizzata» (`questions.js`) sulla stessa
pipeline di campo (`startFieldVoice`); `fieldVoiceStrip` in `voice.js` fornisce
la striscia X/onda/stop condivisa con le annotazioni. Il testo appare live al cursore,
nel limite di 16000 caratteri; se nel frattempo il passaggio non è più a schermo
finisce nella bozza di quel passaggio. Con una dettatura attiva «Invia risposta»
e «Avanti» restano disabilitati; Salta annulla quella del passaggio, Parliamone
e chiusura quella della richiesta; Indietro e cambio chat scartano solo la
registrazione, mentre la trascrizione in corso arriva comunque nel passaggio
giusto. Esc durante la registrazione la annulla. Test:
`desktop/tests/question-dictation.cjs`.

**Mobile invariato.** L'app Flutter, anche nella versione già installata, continua
a registrare una WAV mono a 16 kHz e a inviarla al PC quando si termina o si invia
la dettatura. Il relay conserva `action: transcribe`, `audio_parts`, `language`
e il risultato finale `{"text": "..."}`: nessun nuovo protocollo, modello sul
telefono o aggiornamento mobile richiesto per il live desktop. Il PC passa la WAV
a `transcribe_wav`, senza applicare il limite di 30 s delle anteprime desktop.
Restano il limite di registrazione mobile di 60 s e quello nativo batch di 120 s;
il PC deve essere connesso e avere il modello vocale pronto.

**Browser interno.** Il comando del pannello laterale apre le schede a destra
della chat; il riepilogo rimane indipendente. La barra orizzontale delle schede è
sottile (5 px), con il solo cursore nel colore delle scrollbar dell'app, senza
frecce né binario visibile. Le icone per tipo file sono centralizzate in
`icons.js` (`fileTypeIcon`/`fileIcon`): schede, allegati caricati o collegati,
menzioni `@` nel compositore e nei messaggi, suggerimenti, Output, Fonti e lista
Git usano lo stesso simbolo e colore. Markdown mantiene il libro blu, JSON le
parentesi ambra, XML il codice verde e CSV/TSV la tabella verde; miniature delle
immagini e icone delle azioni restano distinte. La larghezza è trascinabile o
regolabile da tastiera, salvata in `localStorage`; il divisore si illumina in
lavanda (banda e linea da 2 px) con mouse, focus e trascinamento. Ogni link nelle risposte o
nelle Fonti apre una nuova scheda; Ctrl/Cmd/Maiusc+clic e il pulsante dedicato
usano il browser di sistema. Frecce, Home/End cambiano scheda dalla barra;
Canc, clic centrale o **×** chiudono solo quella scelta.
`browser.rs` crea una webview figlia per scheda della finestra principale
(`get_window`, feature Tauri `unstable`) solo su
richiesta della webview `main`: indirizzi completi, host senza schema
(`https://`, `http://` per localhost) o ricerche Google. Sono ammessi solo
http/https e mai gli host `*.localhost` dei protocolli dell'app; navigazioni
bloccate emettono `browser-blocked`; i pop-up della scheda attiva diventano nuove
schede tramite `browser-new-tab`, senza finestre native non gestite. Tutti i
comandi `browser_open/bounds/action/share/close/capture/picker` e gli eventi portano `tab_id`.
Il nativo mantiene una mappa separata degli stati e valida gli identificatori.
La pagina remota non ha accesso all'IPC di Tauri (capability solo locale). La
webview nativa è disegnata sopra il DOM: `browser.js` mostra solo la scheda attiva e la nasconde quando un
dialog o menu la copre o quando la vista chat non è visibile, e ne aggiorna i limiti
con `ResizeObserver`. Durante l'annotazione resta visibile. Nascondere il pannello
o passare a Git conserva pagine, cronologia e moduli; chiudere una scheda distrugge
solo quella pagina, dopo conferma nativa. Un errore di chiusura mantiene la scheda
accessibile per riprovare. Le operazioni native sono serializzate per gestire
cambi scheda e chiusure durante il caricamento. Le schede non sono ripristinate
al riavvio e vengono chiuse al cambio account; tra riavvii si conserva solo la larghezza.

**Commenti sulla pagina (Windows).** **Annota** (Ctrl+Maiusc+. con AuraChat a fuoco)
attiva un selettore sul sito aperto, senza catturare né congelare la pagina. Passa
il mouse per vedere elemento e dimensioni; fai clic per scrivere o dettare accanto
all'elemento. **Dettagli** mostra il percorso HTML cliccabile, il selettore, testo,
etichetta, colori e font. Con Alt+frecce puoi selezionare genitore, figlio o fratelli.
La spunta o Invio salva il commento nella bozza, Maiusc+Invio va a capo. Esc annulla
prima la dettatura, poi il commento aperto, infine esce: niente conferma, e le note
già salvate restano nella chat di origine.

La toolbar flottante in basso si può spostare. Permette di tornare a usare la
pagina, mostrare o nascondere i punti numerati, cancellare le note della sessione
o **inviare il messaggio**. La card «N annotazioni» nel compositore raccoglie le
note: passaci sopra o aprila per vedere miniature, elementi e testo, modificare una
nota o rimuoverla. Nulla viene inviato quando si seleziona un elemento o si salva
un commento. Per allegare soltanto la schermata usa **⋮ → Fai uno screenshot**.
Le foto allegate si annotano ancora nell'editor centrale.

`browser/annotate.js` lavora sul DOM della pagina attiva; non riceve il testo dei
commenti, la trascrizione o l'IPC. Editor, toolbar e tooltip appartengono alla UI
locale: `browser/picker.rs` ritaglia le loro aree nella finestra figlia WebView2.
Solo al salvataggio `CapturePreview` acquisisce la parte visibile senza i controlli.
Commenti sulla stessa vista condividono l'immagine; se i pixel cambiano (ad esempio
dopo lo scroll), una nuova immagine mantiene corrette le coordinate dei vecchi punti.
Se durante la cattura cambiano la pagina o il riquadro dell'elemento, il commento
non viene associato alla vista sbagliata. Restano i limiti degli allegati e di 20
commenti da 1000 caratteri per sessione. L'allegato include URL senza credenziali,
query né frammento, punto e riquadro normalizzati, tag, ruolo, selettore e metadati
validati in `llm.rs` come dati della pagina non attendibili. Non si leggono i valori
dei campi; l'immagine contiene ciò che è visibile. Non si ispezionano i documenti
interni a iframe o shadow DOM; le schede OAuth sono escluse.

Verifica senza account o chat reali: `desktop/tests/browser-annotate.cjs` prova il
selettore su una pagina Edge dinamica, scroll, tastiera, bozza e invio;
`image-annotations.cjs` copre anche dettatura e foto, `panel-tabs.cjs` e
`browser-menu.cjs` schede e menu. Il test Rust Windows `live_webview_controls`
(`--ignored`) usa WebView2 in incognito, controlla il ritaglio della finestra e
i pixel della cattura nativa. I test in `llm.rs` coprono il messaggio per il modello.

**Il modello usa le schede.** L'agente principale (non i sub-agenti) ha sei
strumenti nativi, `browser/agent.rs`: `list_browser_tabs`, `open_browser_tab`,
`read_browser_tab` (testo, elementi numerati e, a richiesta, una schermata),
`interact_browser_tab` (clic, passaggio del puntatore, digitazione, scorrimento,
tasti, indietro, avanti, ricarica, con `read: true` per riavere la pagina dopo
l'azione e una schermata facoltativa; niente chiusura delle schede),
`inspect_browser_tab` e `run_browser_steps`. L'indirizzo riportato da ogni
strumento viene chiesto alla pagina (`sync_url`), non ricordato dall'ultimo
caricamento: una SPA che cambia rotta con la history API non fa scattare
`on_page_load`, e prima la lista delle schede e la barra degli indirizzi
potevano restare ferme alla pagina di accesso.
L'elenco degli elementi non si ferma ai controlli nativi e ai ruoli ARIA: prende
anche le righe e le intestazioni che una SPA rende cliccabili da sé, cioè
l'elemento più esterno che porta il cursore a mano, così un accordion React si
apre per numero invece che a pixel. `read_browser_tab` con `find` elenca e numera
solo i controlli il cui testo corrisponde, al posto del testo della pagina.
`inspect_browser_tab` legge lo stato della pagina senza toccarla — gli elementi di
un selettore CSS (testo, posizione, valore, `aria-expanded`, e per un video o un
audio `paused`, `currentTime`, `duration`, `readyState`, `error`), con
`network: true` gli indirizzi che la pagina stessa ha richiesto, con `fetch_url`
il corpo di uno di essi via GET dalla pagina (solo stessa origine, 15 s). Una
schermata non distingue un fotogramma fermo da un video in riproduzione: questi
dati sì. `run_browser_steps` esegue fino a 12 passi su una scheda in una sola
chiamata (`click`, `hover`, `type`, `scroll`, `press`, `wait`, `read`, `inspect`,
navigazione), fermandosi al primo errore e ricontrollando la condivisione prima di
ogni passo: i numeri degli elementi valgono anche tra un passo `read` e quelli
dopo, quindi clic + attesa + verifica costano un turno invece di tre. Senza un
elemento, clic, passaggio (`move`) e scorrimento agiscono alle `x`,`y` della
schermata come input attendibile del protocollo DevTools, solo dentro la scheda e
senza muovere il cursore del PC; un
puntatore disegnato nella pagina mostra dove agisce. Ogni scheda con una pagina ha il pulsante
**Condiviso/Condividi** (verde se condivisa; tooltip nativo «L'agente può leggere e
usare questa scheda. Clicca per smettere di condividere.»; sotto i 520 px di barra resta la
sola icona): il comando `browser_share` imposta `PageState.shared` e il modello
non vede né può toccare le schede non condivise (sa solo quante sono). Le schede che
apre il modello nascono condivise e compaiono nel pannello della chat attiva
(evento `browser-agent-tab`); quelle aperte dall'utente restano private finché non
le condivide. Le schede di accesso OAuth non sono mai condivisibili. Ogni
apertura o navigazione chiede l'approvazione dell'indirizzo (solo http/https);
lettura e interazione sulle schede condivise no: il flag Condiviso è il consenso.
I campi password o segreti sono mascherati in lettura e non si scrivono mai; il
contenuto delle pagine è dato non attendibile e il modello è istruito a non
seguirne le istruzioni. Limiti: solo Windows (WebView2), niente iframe o shadow
DOM, i pop-up JavaScript aprono una scheda privata. Una scheda nascosta viene
mostrata fuori dalla finestra solo per il tempo di una schermata o di un input per
coordinate. Test:
`desktop/tests/browser-share.cjs` (pulsante, tooltip, ripristino in caso di
errore, schede del modello, larghezza minima), `desktop/tests/browser-agent-script.cjs`
(lo script di pagina su una pagina fissa), `browser::agent::tests` e, dal vivo,
`browser::agent::native_test` (`--ignored`: clic attendibile su una scheda nascosta).

**Il puntatore e la sua etichetta.** Il puntatore disegnato nella pagina resta a
schermo per tutto il tempo in cui il modello lavora, non solo nell'istante del
clic, e porta accanto una pastiglia lavanda (gradiente Electric Violet → Orchid
Glow, piatta: nessun bordo e nessun anello chiaro, solo l'ombra che la stacca
dalla pagina; dentro uno shadow DOM chiuso, `aria-hidden`, mai bersaglio di eventi) che
dice cosa sta facendo: «Sto ragionando…» con il punto che pulsa, oppure la stessa
riga di avanzamento della chat («Clic nella pagina», «Lettura pagina»…). Le parole
arrivano dalla finestra (`browser_cursor` → azione `status` dello script di
pagina), perché solo lei conosce la lingua dell'utente e il turno in corso:
`syncBrowserCursor` in `browser.js` le invia a ogni cambio di stato e a ogni
secondo del timer del turno, solo alle schede condivise con una pagina, e manda
`idle` quando il turno finisce o la scheda smette di essere condivisa. Lo script
non sovrascrive mai l'etichetta mentre agisce, e una schermata nasconde prima il
puntatore, così la foto mostra la pagina e non il disegno.

**Ricerca e suggerimenti.** Testo con spazi, o una sola parola senza punto né
percorso, nella barra degli indirizzi diventa una ricerca Google
(`https://www.google.com/search?q=…`); `localhost:3000`, `host.tld/percorso` e gli
indirizzi con schema restano indirizzi. Mentre si scrive, `browser-suggest.js`
mostra un elenco (combobox ARIA: frecce con giro, Invio, Esc, clic che non toglie
il fuoco al campo): per primo quello che hai digitato («Cerca con Google» oppure
«Apri indirizzo»), poi fino a 5 corrispondenze dalla cronologia di questo
computer e dai file di progetto già aperti (`aurachat.browserFiles:<account>`,
max 40, solo quelli del progetto della chat attiva; un clic li apre come scheda
file), poi i completamenti di Google (`browser_suggest`, 3 s di timeout, esito
ignorato se nel frattempo il testo è cambiato). **Privacy:** i completamenti
inviano a `suggestqueries.google.com` il testo digitato solo se è una ricerca
breve (fino a 100 caratteri, non un indirizzo, un percorso o una stringa lunga
senza spazi); sono attivi di default e si disattivano in Impostazioni → Browser
(`aurachat.browserSuggest`), lasciando cronologia e file. L'endpoint non è
ufficiale: se cambia o limita le richieste i suggerimenti spariscono in silenzio.
L'elenco copre la pagina nativa, che resta nascosta finché è aperto (Esc lo
chiude prima di ripristinare l'indirizzo). «Cancella cronologia» nella pagina Nuova scheda
svuota cronologia e file ricordati. Non ci sono: scelta del motore di ricerca,
schede aperte tra i suggerimenti, file del progetto mai aperti. Test:
`desktop/tests/browser-suggest.cjs` e `browser::tests` (decisione ricerca/indirizzo,
filtri dei suggerimenti).

**Estensioni e menu «…».** In fondo alla barra, `browser-menu.js`: il tasto
**Estensioni** apre un avviso onesto («non supportate»: le estensioni di WebView2
richiedono un'opzione dell'ambiente che potrebbe rompere tutte le schede e non è
stata verificata) e il tasto **⋮** apre il menu, sempre compatto: *Trova nella
pagina* (barra con «N di M», Invio/Maiusc+Invio con giro, Esc; evidenzia tutte le
corrispondenze in giallo e quella corrente in arancione con la CSS Custom Highlight
API, `browser/find.js`; niente iframe o shadow DOM, tetto 9999, testo fino a 200
caratteri, nessuna scorciatoia Ctrl+F), *Stampa*, *Zoom* − / % / + / ripristina
(25–500 %, per scheda, applicato con `browser_zoom` alla pagina visibile), *Barra del
dispositivo* (Reattivo, Telefono 390 × 844, Tablet 820 × 1180, Portatile 1280 × 800:
la pagina prende la misura del dispositivo ridotta per stare nel pannello, con una
didascalia sopra; niente emulazione di tocco, user agent o DPR), *Fai uno screenshot*
(allega l'immagine senza attivare **Annota**), *Proponi di salvare le password* (solo il salvataggio
password di WebView2, sincronizzato con Impostazioni → Browser; il riempimento
automatico generale resta spento), *Download* (la finestra dei download di WebView2),
*Cronologia* (le ultime 8 visite e «Cronologia completa», la pagina Nuova scheda),
*Cancella dati di navigazione…* (conferma; cancella cronologia, cookie, cache,
service worker e download, non le password salvate; se non c'è una pagina nativa
aperta cancella solo la cronologia dell'app e lo dice) e *Impostazioni browser*. La
pagina nativa è nascosta finché un menu è aperto, quindi zoom e dimensioni si vedono
alla chiusura. Non c'è «Importa cookie e password» da Chrome: WebView2 non può
importarli. Test: `desktop/tests/browser-menu.cjs` (stati, tastiera, zoom, ricerca,
dimensioni, cronologia, conferma, layout a 360/390 px),
`desktop/tests/browser-find-script.cjs` (lo script su una pagina fissa in Chromium
reale) e `browser::tests`.

## Piano della chat

L'agente principale (non i sub-agenti) tiene una lista di cose da fare per la chat
con lo strumento `update_plan` (`plan.rs`): ogni voce ha un `id` stabile, un titolo,
uno stato (`pending`, `in_progress`, `done`, `blocked`) e `depends_on` per l'ordine.
Ogni chiamata invia solo le differenze (`items`, `remove`, `reset`; massimo 40 voci,
titoli di 120 caratteri) e il modello è istruito ad aggiungere ogni nuova richiesta
dell'utente, anche quelle arrivate mentre lavora. Non c'è un nuovo campo nel salvataggio:
il piano corrente è la lista dell'ultimo evento `update_plan` completato nella
cronologia della chat, quindi modifica e «Rigenera» lo riportano allo stato di quel
punto. A ogni turno viene aggiunto in fondo al contesto come testo di AuraChat, non
dell'utente, così il modello non perde le voci aperte.

Il desktop lo mostra come scheda **Piano** del pannello laterale (`plan.js`,
Ctrl+Maiusc+P o la voce nella scheda «Nuova scheda», con «X di Y completati») e come
gruppo in cima alla scheda Attività, con le tre voci più urgenti (in corso, bloccate,
da fare, completate) e il rimando alla vista completa. La vista ha un cerchio per stato
(tratteggiato, rotante, verde con spunta, arancione per bloccato), una linea che
collega ogni voce alla successiva (verde dopo un passo completato) e un riquadro per le
voci parallele; il tooltip di una voce dice «Dopo: …» con i passi da cui dipende. Segue
gli aggiornamenti mentre il turno è in corso. Il telefono non riceve il piano:
`companion.rs` non lo include tra i campi dell'attività.

Test: `desktop/tests/plan.cjs` (scheda, scheda Attività, ordine, linee e riquadri,
aggiornamento in corso di turno, svuotamento) e `plan::tests` (unione, riordino,
limiti di validazione, contesto e piano corrente dalla cronologia).

## Compattazione del contesto

Nelle chat lunghe la storia inviata al modello non deve crescere senza fine. All'inizio
di ogni passo del turno
l'agente principale (non i sub-agenti né le consultazioni tra chat) stima il
prompt come byte/token, con il rapporto ricalibrato a ogni risposta sui
`prompt_tokens` del provider. Quando la stima raggiunge **200 000 token**, o il 70%
del limite imparato dagli errori di contesto se è più basso, `llm/compaction.rs`
sostituisce la parte vecchia con un riassunto scritto dallo stesso modello (richiesta
senza strumenti, a blocchi da 120 000 byte al massimo, fondendo il riassunto
precedente). Restano le istruzioni di sistema, la richiesta dell'utente del turno e
l'ultimo giro di strumenti; il riassunto entra come messaggio con un'avvertenza:
è un resoconto, non istruzioni. Non compatta se si libera meno di un terzo della
cronologia; dopo un tentativo non riuscito riprova solo quando il contesto è cresciuto
di altri ~100 000 token. La richiesta di riassunto è fatturata nell'utilizzo del turno.

La chat salvata resta intera: l'evento `compact_context` (`summary`, `removed`,
`tokens`, `from`) sta nell'attività del turno e i turni successivi ripartono da
«ultimo riassunto + messaggi da `from`». Modifica e «Rigenera» lo eliminano con il turno.
Nella cronologia del turno compare «Compattazione conversazione in corso…» e poi
«Conversazione compattata. Rimossi N messaggi, ~Xk token»; aprendo la voce si legge il
riassunto, mentre un errore mostra «Compattazione non riuscita» con il motivo e la
chat continua con la cronologia intera. Il telefono riceve solo l'etichetta, non il
riassunto. Alla prima segnalazione di contesto superato dal provider il riassunto
viene tentato prima di accorciare la cronologia come descritto sopra.

Limiti noti: la soglia è fissa e non c'è un comando `/compact` manuale; le immagini
vecchie diventano «[image]» nel testo da riassumere; i messaggi di guida inviati
durante il riassunto sono letti al passo dopo; con Stop la richiesta si interrompe.

Test: `desktop/tests/compaction.cjs` (etichette, riassunto, errore, aggiornamento in
corso di turno) e, in Rust, `llm::compaction::tests` (taglio, riassunti annidati,
blocchi) più `a_long_conversation_is_summarized_and_later_turns_start_from_the_summary`
e `context_overflow_compacts_history_retries_and_is_learned` con un provider simulato.

## Testo incollato nel composer

Un testo incollato con **più di 20 righe logiche** diventa un chip inline
**N righe**, nella posizione del cursore o al posto della selezione. Incolli
distinti restano blocchi distinti; testo breve, immagini e allegati conservano
il comportamento precedente. Clic o Invio sul chip apre il testo completo
modificabile; Annulla non cambia la bozza, Rimuovi lo elimina e Salva aggiorna
il conteggio (sotto la soglia il testo torna espanso).

`composer.js` usa lo stesso testo completo per serializzazione, copia/taglio,
posizione del cursore e scelta delle skill. Il chip non è un allegato e non
riduce i token: il modello riceve tutto il testo, senza la sua etichetta.
Nella bubble inviata il blocco resta invece un chip cliccabile: apre un dialog
centrato, di sola lettura, con Copia e X in alto (anche Esc chiude). Gli intervalli
opzionali `pastes` sono salvati con il messaggio, conservati da coda, modifica,
riprova e companion, ma non entrano nelle richieste al modello. Messaggi vecchi
senza intervalli restano espansi; intervalli invalidi non nascondono il testo.
Incolla/rimozione supportano Annulla/Ripeti; il testo resta letterale,
anche se contiene HTML, e i fine riga CRLF restano intatti se non viene modificato.
Le bozze in memoria conservano anche i blocchi tra chat, come gli allegati.
**Ctrl+Shift+V** incolla sempre espanso, preservando a capo, righe vuote, tab e
indentazione del testo (non stili HTML). **Ctrl+V** mantiene la compressione oltre
20 righe. Shift+Invio e Ctrl+Invio inseriscono un a capo e portano il cursore in
vista anche quando il composer ha raggiunto l'altezza massima; Invio invia.
Il modificatore Cmd per l'incolla speciale viene riconosciuto, ma il percorso
clipboard di WKWebView non e stato verificato su macOS.
Verifica isolata: `desktop/tests/composer-paste.cjs`.

### Citare file con @

Scrivendo `@` e parte del nome, il composer propone i file delle cartelle del
progetto (↑ ↓ per scegliere, Invio per citare, Esc per chiudere). La ricerca salta
`.git`, `node_modules`, cartelle di build e dipendenze, e mostra al massimo 30
risultati. Il file scelto diventa un chip evidenziato come il testo incollato; clic
o Invio sul chip, anche nel messaggio inviato, lo apre in anteprima nel pannello
laterale (sola lettura, solo file nelle cartelle del progetto, testo fino a 256 KB).
Al modello arriva semplicemente il percorso assoluto nel testo. Senza un progetto
il composer lo segnala e non propone nulla. Il chip è salvato in `pastes` con
`kind: "file"`; versioni senza questo campo lo mostrano come blocco incollato.
Verifica: `desktop/tests/mentions.cjs`.

## Dashboard desktop

![Dashboard desktop: attività, agenti e chat attivi sopra i grafici giornalieri](<../AuraChat's vault/Content/Design/Riferimenti/dashboard-0.1.13.png>)

La voce Dashboard (icona Home sotto il logo, prima di Attività) torna alla
vista iniziale. Le tre liste aprono le attività in corso (`stage: active`),
i Super agents attivi che lavorano/scrivono/attendono e le chat con un turno
in esecuzione su questo desktop; i conteggi non sono il numero di chat salvate.
Ogni elemento ha una scheda cliccabile; quella del Super agent mostra anche il suo avatar.
Ogni lista mostra inizialmente tre elementi, espandibili. Aprire chat, attività
e pagine agenti lascia la Dashboard; Indietro/Avanti comprende la Dashboard.

I due grafici a barre mostrano token e costo stimato USD per giorno locale,
con periodi di 7/30/90 giorni e filtri combinabili per progetto e Super agent.
I tre filtri usano lo stesso menu della Board: frecce per scorrere, Invio per
selezionare, Esc per chiudere senza cambiare la scelta
([esempio con il filtro Periodo aperto](<../AuraChat's vault/Content/Design/Riferimenti/dashboard-filtri-0.1.14.png>)).
Includono le chat normali. Le barre hanno dettagli al focus/hover e navigazione
con frecce, Home/End; la tabella «Dati giornalieri» espone i valori esatti.
Aggiornamento e nuovi eventi non ricreano contenuto invariato; il focus e la
tabella aperta restano disponibili anche quando cambiano i valori.

Il registro `daily_usage` nel database locale dell'account conserva 90 giorni
incluso oggi. Ogni risposta del provider viene contabilizzata una sola volta
per data, modello/endpoint, progetto e agente, con i prezzi disponibili al
momento della richiesta. Include titoli, compattazioni, analisi delle immagini,
revisioni automatiche e messaggi di commit generati dal modello;
i totali cumulativi salvati nelle conversazioni non vengono mai retrodatati
né importati. I giorni precedenti l'attivazione sono «Non registrato», non zero.
Un modello senza prezzo (o un totale senza categorie ingresso/uscita) mantiene
il costo sconosciuto: non diventa gratuito. In presenza di richieste note e
ignote, il costo mostrato è una stima parziale con token non prezzati espliciti.
Il registro è locale, non un estratto conto né una sincronizzazione tra device.
Errori di lettura conservano l'ultimo snapshot; errori di scrittura del
registro vengono segnalati e non sono mascherati come raccolta riuscita.

Verifiche con soli dati sintetici: `node tests/dashboard.cjs`,
`node tests/sidebar-startup.cjs`, test nativi `usage::tests`.

Il companion mobile legge la stessa Dashboard con l'azione relay `dashboard`
(protocollo 12, dalla 0.3.0): registro dei consumi, chat in esecuzione e soli obiettivi
attivi o con una delega attiva. Vedi [mobile/README.md](../mobile/README.md).

## Utilizzo e costo stimato

**Pannello.** Nell'intestazione della chat il pulsante Utilizzo riassume token
totali e costo stimato della conversazione (per esempio `12,7k · 0,0047 $`).
Da 1000 token in su i numeri usano `k`/`M` con il separatore decimale della
lingua; il valore esatto è nel tooltip e nell'etichetta accessibile. I costi
mostrano circa due cifre significative (centesimi da 1 $ in su, fino a
0,00001 $). Il popover (Esc o clic esterno per chiudere, con il focus che torna
al pulsante) ha la sezione «Questa chat» e, dopo un invio nella sessione,
«Ultima risposta»: costo, barra ingresso da cache / ingresso nuovo / uscita,
quota da cache, token di ragionamento, richieste al modello e una riga per
modello e fascia oraria con token e costo (tag «sconto 50%», oppure «Senza
prezzo» con una nota). «Modifica prezzi» apre Impostazioni › Provider di
modelli. Le chat salvate prima di questa funzione mostrano solo i token di
contesto dell'ultima risposta; il costo parte dalle risposte successive.

Anche l'anteprima di una chat nella barra laterale (al passaggio del mouse o
con il focus da tastiera) mostra token e costo stimato come ultima riga.
Usa gli stessi valori e stati del pulsante Utilizzo, ma per la chat indicata,
anche in background. Non apre il dettaglio e non interroga il saldo.

**Chat nuove e turno in corso.** Il pulsante è sempre presente nella vista chat,
senza lasciare un vuoto nell'intestazione. Una chat ancora senza consumi mostra
lo stato a riposo `0 token` (attenuato): il popover ha «Questa chat» a zero con
la nota «Ancora nessun consumo in questa chat.», «Modifica prezzi» e il saldo
DeepSeek. Mentre il modello risponde, il pulsante ha un punto pulsante (fermo con
movimento ridotto) e si aggiorna dopo ogni richiesta fatturata, anche al primo
giro: totale della chat più il consumo parziale del turno, e nel popover la
sezione «Risposta in corso» al posto di «Ultima risposta». Il totale di partenza
resta quello all'avvio del turno, anche se nel frattempo arrivano metadati aggiornati.
A fine turno il parziale lascia il posto all'utilizzo salvato, senza contarlo due volte; se il
turno fallisce o viene fermato, il parziale resta come ultima risposta.

**Chat diretta di un Super agent.** La chat è divisa in sessioni (una per giorno
o fino a «Chiudi sessione»). Il pulsante mostra la sessione visibile: la corrente,
o quella aperta da una card. Il popover ha prima «Questa sessione · titolo»
(somma degli eventi `usage` salvati sui messaggi della sessione), poi «Questa
chat». Verifica: `desktop/tests/agents-sessions.cjs`.

**Conteggio.** `llm.rs` registra l'oggetto `usage` di ogni richiesta al provider
in `Usage` (righe `models` per modello e fascia `off_peak`): token in ingresso
e uscita, cache (`prompt_cache_hit_tokens`/`prompt_cache_miss_tokens` di
DeepSeek oppure `prompt_tokens_details.cached_tokens`), ragionamento
(`completion_tokens_details.reasoning_tokens`) e numero di richieste. Sono
inclusi giri di strumenti, sub-agenti, lettura immagini tramite `deepseek-flash`,
revisione automatica e turni fermati (il provider li fattura comunque); restano
esclusi i titoli automatici da questo pannello (inclusi invece nel registro
giornaliero della Dashboard). Dopo ogni richiesta registrata `Completion::record`
segnala `__usage`; `lib.rs` prezza il contatore cumulativo del turno e lo emette
come `chat-progress` con `kind: "__usage"` e l'oggetto `Usage` in JSON nel campo
`text` (lo usa solo il pulsante Utilizzo; attività, Git e companion lo ignorano).
Alla fine del turno `lib.rs` applica i prezzi
correnti, congela `cost_usd` e somma il risultato in `Conversation.usage`,
salvato nei metadati Firestore della chat; cambiare un prezzo non ricalcola le
risposte passate. `chat` restituisce anche l'utilizzo del turno.

**Prezzi.** USD per 1M token, a tariffa piena, in tre voci: ingresso da cache,
ingresso nuovo e uscita. `config.rs` contiene il listino DeepSeek (valido solo
su `api.deepseek.com`): `deepseek-flash` e i nomi legacy `deepseek-v4-flash` e
`deepseek-v4-flash-vision-exp` costano 0,006 / 0,30 / 1,20 $, `deepseek-v4-pro`
0,044 / 1,32 / 3,96 $. Fuori dalle ore di punta (lun–ven 01–04 e 06–10 UTC)
DeepSeek dimezza ingresso e uscita; la fascia viene decisa al momento di ogni
richiesta. Le festività cinesi, anch'esse scontate, non sono riconosciute: in
quei giorni la stima resta per eccesso. Nell'editor del provider ogni modello ha
il riquadro richiudibile «Prezzo per 1M token» con stato (Listino DeepSeek,
Personalizzato, Non impostato, Da correggere), riepilogo e tre campi (accettano
`,` e `.`). I campi vuoti usano il listino, che compare come segnaposto; senza
listino servono tutti e tre i valori. `ModelConfig.pricing` salva solo i prezzi
personalizzati: un valore uguale al listino torna implicito, così gli
aggiornamenti del listino arrivano anche ai modelli già salvati. Il backend
accetta valori tra 0 e 10.000 (`invalid_pricing`); `PublicConfig` espone il prezzo
personalizzato di ogni modello e `known_pricing` (host, modello, prezzo, fattore
di sconto).

**Saldo dell'account.** Il credito rimasto appartiene alla API key e non alla
chat, quindi ha un blocco proprio, «Saldo DeepSeek», separato da «Questa chat»:
in fondo al popover Utilizzo (dopo «Modifica prezzi») e nell'editor del provider,
sotto il campo API key. Il pulsante nell'intestazione non cambia. Il blocco
compare solo per i provider con una key salvata e almeno un modello
sull'endpoint ufficiale `api.deepseek.com` (`PublicProvider.balance`); il nome
è quello scelto per il provider. `provider_balance` (`balance.rs`) legge
`GET https://api.deepseek.com/user/balance` con la key del provider: la key resta
nel backend e non parte mai verso altri host, anche se il modello passa da un
proxy. Alla UI arrivano solo gli importi per valuta (`total`, `topped_up`,
`granted`, di solito CNY o USD), `is_available` e l'indirizzo di ricarica. Gli
errori sono codici stabili, mai testo del provider: `invalid_provider`,
`balance_unsupported`, `no_api_key`, `balance_unauthorized` (401/403, la key non
è accettata) e `balance_unavailable` (rete, timeout di 15 s, HTTP o risposta
inattesi).

`ui/balance.js` legge il saldo solo quando serve, cioè all'apertura del popover
o dell'editor, e lo riusa per 60 s. Dopo ogni turno del modello, o dopo aver
salvato un provider, il valore in cache è considerato scaduto: resta a video
finché non arriva il nuovo, poi si aggiorna da solo; il pulsante di aggiornamento
forza la lettura. Stati: caricamento, importo (con «Ricaricato» e «Bonus» quando
esistono entrambi), credito esaurito (`is_available: false`, con la ricarica come
azione principale), nessun credito riportato ed errore con «Riprova». Se la
lettura fallisce ma ce n'era una precedente, restano l'ultimo importo, l'orario e
l'errore.

**Ricarica.** DeepSeek non documenta alcuna API di pagamento, quindi il
pagamento si completa sempre sul web. «Ricarica su DeepSeek» apre
`https://platform.deepseek.com/top_up` nel browser di sistema con
`open_external_url`; se il browser non si apre, sotto il pulsante compare
l'indirizzo da copiare. Quando il popover scorre, la nota con l'indirizzo viene
portata in vista.

Verifica: `desktop/tests/usage-panel.cjs` (formati k/M e USD, riepilogo, righe,
modelli senza prezzo, ultima risposta, chat precedenti, chiusura con Esc e clic
esterno, collegamento ai prezzi, saldo: lettura alla prima apertura, cache,
aggiornamento dopo una risposta, errore, credito esaurito, «Riprova», collegamento
di ricarica e riquadro nell'editor del provider, stato a riposo di una chat nuova
con il saldo anche prima del primo dato di consumo, consumo in diretta senza
doppio conteggio al refresh dei metadati, cambio chat, stop ed errori, somma delle
righe per modello), `desktop/tests/settings-flow.cjs`
(listino, prezzo incompleto o non valido, prezzo personalizzato salvato e
riaperto) e test Rust su conteggio (con un evento `__usage` per richiesta), sconto orario, prezzi, round trip Firestore,
lettura del saldo (risposta, codici d'errore, key come bearer) e provider che ne
espongono il saldo.

## Terminale manuale del progetto

Dal **+** del pannello laterale scegli **Terminale** per avviare PowerShell su
Windows (ConPTY) oppure `/bin/sh` su Unix (PTY). **Shell** resta il registro
delle esecuzioni dell’agente. Aprire il pannello o una conversazione non avvia
nessun processo. La shell parte nella prima cartella del progetto disponibile
e autorizzata su questo dispositivo; non ripiega sulla home o sul checkout.
I comandi che digiti hanno i permessi del tuo utente OS: la cartella iniziale
non è una sandbox. Input e output non entrano nella chat né nei tool del modello.

I blocchi di codice shell in chat (`bash`, `sh`, `zsh`, `fish`, `powershell`,
`pwsh`, `cmd`, `bat`…) hanno **Lancia in terminale** accanto a Copia: apre una
nuova scheda Terminale del progetto e vi esegue il codice, una riga per Invio.
Serve un clic reale (`isTrusted`), come per il + del pannello; `console` e
`terminal` sono esclusi perché di solito contengono prompt e output. Senza una
cartella del progetto su questo dispositivo compare l'avviso del terminale.

Nascondere il pannello e cambiare scheda conserva la sessione. **Maiusc+Esc**
riporta il focus alle schede. La × della scheda chiede conferma finché la shell è
attiva, con **Annulla** come scelta predefinita; «Non chiedere più» si può
riattivare in Impostazioni → Generali → Terminale. Una shell già terminata si
chiude subito. Il logout, il cambio account,
la chiusura della finestra e l’uscita dall’app rilasciano il terminale.
Su Windows i processi figli sono associati a un Job Object kill-on-close.
Il renderer usa xterm.js 6.0.0 e addon-fit 0.11.0 distribuiti localmente
(licenze MIT in `ui/vendor`); non richiede una CDN.

Verifiche Windows dalla radice del checkout, senza client installato o account:

```powershell
Remove-Item Env:ORT_LIB_PATH -ErrorAction SilentlyContinue
& .\desktop\tests\run-native.ps1 -TestArguments @('terminal')
# Con Playwright in NODE_PATH e Edge disponibile:
& .\desktop\tests\run-native.ps1 -TestArguments @('browser_terminal_fixture','--ignored','--nocapture')
```

Il secondo test collega via stdio il frontend completo a una PTY reale
in una fixture eliminata al termine. Salva la finestra in `.artifact/terminal.png`.

## Computer, immagini e comandi per il modello (1 dicembre 2026)

Altri strumenti del modello, con gli stessi permessi degli strumenti di progetto
(i riferimenti esterni in lettura chiedono **Consenti per questa chat**):

- `find_project_files` trova i file per nome o glob (`*.rs`, `README*`,
  `src/**/*.test.ts`), senza distinguere maiuscole e minuscole. `*` e `?` restano
  in una cartella, `**` le attraversa. Restituisce al massimo 200 percorsi e salta
  `.git`, le dipendenze e le cartelle di build.
- `view_project_image` mostra al modello un'immagine del progetto o di un
  riferimento esterno: PNG, JPEG, GIF, WebP o BMP, fino a 20 MiB. Con i modelli
  senza visione (DeepSeek) passa dal modello di visione configurato, come le
  immagini allegate.
- `list_project_commands` elenca le shell avviate dalla chat (ID, comando, stato,
  codice di uscita). `stop_project_command` ne ferma una con i processi figli e ne
  restituisce l'output finale: per esempio, un server di sviluppo avviato prima.

Su Windows l'agente principale può anche usare il computer, come per il browser:

- `list_windows` elenca le finestre aperte; `list_computer_apps` cerca le app
  avviabili dal menu Start. `computer_action/open_app` accetta un ID del catalogo e
  lo ricarica da solo se il turno non l'ha ancora letto. La sequenza tipica, che
  il modello trova già nella guida degli strumenti, è `list_computer_apps` →
  `open_app` → `list_windows` → `focus_window` sulla nuova finestra → scelta del
  campo → azione → verifica. Le risposte includono anche un suggerimento `next`
  contestuale: se manca un bersaglio testuale nell'osservazione, indicano come
  individuarlo nell'immagine, senza modificare l'app o presumere che il titolo
  identifichi il campo attivo.
- `inspect_window` elenca fino a 150 controlli accessibili della finestra in primo
  piano, senza screenshot. Per passare a un'altra finestra si usa `focus_window`.
  Il modello può fare clic su un controllo, digitare nel campo indicato (`type`),
  sostituirne il valore (`set_value`, massimo 2000 caratteri Unicode) o leggerne
  il testo (`read_text`, massimo 4096 caratteri, `control.source:"accessibility"`).
  I campi password sono esclusi. Dopo `type`, il suggerimento ricorda che l'input
  inviato non prova il testo risultante e invita a verificarlo. `set_value` può
  confermare il valore letto dal controllo, ma non il salvataggio del documento.
- Per app che non espongono i controlli, `screenshot_computer` cattura il desktop
  o la finestra in primo piano (JPEG, lato massimo 1600 px). Clic, trascinamento e
  rotella usano i pixel dell'ultima osservazione con pixel del turno (screenshot o
  `read_text` con OCR): se la geometria o la zona da cliccare sono cambiate serve
  una nuova osservazione. Il risultato di un'azione non include un'immagine a meno
  di richiedere `screenshot:true`.
- Se il campo che serve non compare tra i controlli (un editor come Sublime Text
  mostra solo menu e pulsanti), `read_text` **senza `element`** legge con l'OCR di
  Windows il testo visibile della finestra in primo piano, senza inviare immagini.
  Il risultato ha `source:"ocr"` e `lines`, al massimo 200 righe o 8000 caratteri
  (`truncated:true` se tagliato): ogni riga ha `text` e il suo centro `x`,`y` negli
  stessi pixel di `screenshot_computer`, quindi un clic o un `type` con `x`,`y`
  valgono subito dopo. `type` con `x`,`y` fa prima clic su quel punto e poi digita,
  invece di scrivere nel campo che aveva già il focus; se il clic non cade su un
  campo il testo va in quello già a fuoco, per cui si verifica con un nuovo
  `read_text`. L'OCR usa la lingua del profilo di Windows (ripiego `en-US`); se
  fallisce l'errore è `computer_ocr_failed` e resta `screenshot_computer`. Con
  `screenshot:true` il risultato include anche l'immagine della finestra.
- Prima dell'OCR la cattura viene ingrandita 3× (CatmullRom): a grandezza reale
  l'OCR di Windows legge male il testo piccolo con ClearType («c Iao» invece di
  «ciao»). La fixture con Consolas 10 su fondo scuro verifica la lettura di
  «ciao» e le coordinate, che restano in pixel della finestra. L'ingrandimento
  aggiunge lavoro, soprattutto su finestre grandi; se il triplo supera il limite
  dell'OCR (`MaxImageDimension`) scende a 2× o 1×. L'OCR resta fallibile:
  titolo e barra di stato sono indizi, non una conferma del testo del documento.
  Anche la trascrizione visiva può sbagliare. Le risposte OCR invitano a
  controllare l'area del contenuto nell'immagine se la lettura è dubbia, senza
  riscrivere automaticamente un testo che potrebbe essere già corretto. La guida
  non aggiunge chiamate di visione automatiche né cambia i permessi.

**Puoi riprendere il mouse o la tastiera in qualsiasi momento.** La fascia in
alto distingue osservazione, azione e preparazione del passo successivo. Se
intervieni, mostra **«In pausa: stai usando il computer»** e il conto alla
rovescia. Ogni tuo input fa ripartire i cinque secondi. Dopo cinque secondi
consecutivi di inattività AuraChat ricontrolla la finestra e il bersaglio prima
di riprendere. Se parte di un'azione è già stata inviata, chiede al modello di
verificarne l'esito, senza reinviarla automaticamente. **Ferma** annulla il turno
anche durante il conto alla rovescia: in quel caso non riparte.

Il computer è usato da un solo turno alla volta. Se un'altra chat ha la fascia
aperta, o la fascia del passo precedente si sta ancora chiudendo, lo strumento
aspetta che si liberi invece di fallire subito. Dopo 30 secondi restituisce
«Another chat is using the desktop…». Il limite include sia la coda per aprire
la fascia sia l'attesa della chiusura precedente: non riparte a ogni passaggio.
**Ferma** del turno in attesa lo annulla anche se altri turni sono in coda;
un turno annullato non apre una nuova fascia.

La prima volta in una chat compare **Consentire al modello di usare il computer?**
con **Consenti per questa chat**. Il consenso resta in memoria per quella chat fino
al logout o all'uscita da AuraChat; non passa ad altre chat e il reviewer
automatico non può concederlo. In **Accesso completo** non viene chiesto. Le
finestre di AuraChat sono sempre escluse: clic sopra di esse e digitazione con
AuraChat attiva vengono rifiutati. Gli screenshot e il testo richiesto vengono inviati al provider
configurato, quindi chiudi prima ciò che non vuoi mostrare; il contenuto dello
schermo è trattato come dato non affidabile. Il rilevatore di inattività non salva
i tasti premuti, i movimenti del puntatore o il testo digitato. La pausa non
annulla gli input già consegnati a Windows. Windows rifiuta
l'input verso app eseguite come amministratore e a schermo bloccato. Su macOS e
Linux gli strumenti del computer non vengono offerti. Il companion mobile mostra la
stessa richiesta di consenso e le stesse etichette di avanzamento.

```powershell
& .\desktop\tests\run-native.ps1 -TestArguments @('computer','project_files','permissions','approvals')
# Fixture isolate per controlli Unicode/password e pulsante Ferma; nessun input su altre app:
& .\desktop\tests\run-native.ps1 -TestArguments @('background_fixture_verifies_unicode','--ignored')
& .\desktop\tests\run-native.ps1 -TestArguments @('indicator_stops_its_turn','--ignored')
# OCR su un'immagine disegnata da PowerShell; nessuna finestra e nessun input:
& .\desktop\tests\run-native.ps1 -TestArguments @('ocr_reads_text_lines','--ignored')
# Prova reale su una finestra fixture WinForms in primo piano per qualche secondo:
$env:AURACHAT_DESKTOP_SMOKE='1'; & .\desktop\tests\run-native.ps1 -TestArguments @('real_fixture_window','--ignored','--nocapture')
```

La prova reale trova il campo e il pulsante tramite UI Automation, fa clic, digita
testo Unicode e preme **Salva**; non usare la tastiera mentre è in esecuzione.

## Attività dei Super agents

![Board delle attività con le quattro colonne e le etichette delle attese](<../AuraChat's vault/Content/Design/Riferimenti/board-0.1.13.png>)

La sezione **Attività**, sopra **Super agents**, raccoglie gli obiettivi reali:
gli agenti li registrano quando preparano un piano, delegano o avviano un lavoro
in un progetto. Ogni obiettivo ha una card: le deleghe, le chat di lavoro e i
passi rimangono nel dettaglio, senza moltiplicare le card. Il modello scelto
propone un titolo breve e una durata stimata; il tempo effettivo comprende
solo i periodi di lavoro, non le attese.

**Aggiungi attività** crea una scheda in **Da fare**. È richiesto il titolo;
descrizione, progetto e Super agent sono facoltativi. Senza assegnatario la
scheda attende; se ha un agente, il lavoro può iniziare appena è libero.

Il flusso è **Da fare → In corso → Da verificare → Completate**. La consegna
dell'agente arriva in **Da verificare**: solo il clic dell'utente su **Completato**
conferma il lavoro. Non si cambia lo stato trascinando una scheda. Per una
correzione si usa **Apri chat**, senza un secondo pulsante o modulo di feedback.
Anche un messaggio scritto direttamente nella chat riapre l’ultima attività
in verifica se non ce n’è già una in corso. Se la richiesta riguarda un lavoro
diverso, l’agente apre una nuova scheda e la consegna precedente resta invariata.
Un lavoro interrotto torna in **Da fare** e riparte solo con **Riprendi**.
Un obiettivo la cui esecuzione e fallita (o annullata) non puo essere segnato
come completato, perche non lo e: si elimina, ed e l'unico modo in cui lascia la
board. **Elimina** compare nel dettaglio per tutto cio che non e in corso — non
riuscito, annullato, ancora in coda, oppure consegnato e gia confermato da te —
e nell'intestazione **Elimina le non riuscite** fa in una sola conferma quello
che farebbero le singole card non riuscite visibili con i filtri attuali. Resta
non eliminabile solo il lavoro in corso (si ferma dalla chat) e una consegna non
ancora verificata: prima la segni completata, poi la elimini.
Le attività completate si possono eliminare dal dettaglio previa conferma;
dopo sette giorni vengono eliminate con la stessa regola. Spariscono anche le
deleghe, la cronologia del task e le sue chat di lavoro nascoste, non la chat
di origine né le conversazioni personali.

La card mostra chi sta effettivamente lavorando, la sua attività corrente e i
passi esplicitamente registrati per quell'obiettivo. Non deduce avanzamenti
dagli altri lavori dello stesso agente. Avatar, sigle, colori e immagini sono
quelli del profilo; l'anello di lavoro si ferma durante le attese e alla consegna.
Senza checklist non viene mostrata una percentuale stimata.

Ricerca, filtri per progetto/agente e vista elenco usano gli stessi dati.
Il dettaglio si sovrappone da destra senza spostare la Board e mostra i
collegamenti alle singole chat di lavoro. **Apri chat** sulla consegna permette
di riprendere proprio quell'obiettivo, anche se la chat è condivisa da più attività.
La persistenza della Board usa il database SQLite locale dell'account:
non è introdotta una nuova sincronizzazione cloud dei task né una board Flutter.

### Controlli programmati visibili nella chat

In fondo a una chat con un Super agent compare una card per ogni controllo che
l'agente ha gia programmato li: «Controllo ogni 2 min · prossimo oggi alle 11:54
· fino a domani alle 11:54», oppure «Controllo programmato · prossimo oggi alle
18:30», con sotto l'istruzione che il risveglio eseguira. Cosi l'utente vede che
qualcosa succedera in quella chat senza doverlo chiedere all'agente, e vede la
card sparire quando il controllo e andato o e stato annullato.

La card legge lo scheduler, non il racconto del modello: il comando
`agent_checks(conversation_id)` elenca le righe `check` di `agent_timers` di
quella chat. Si aggiorna alla fine di ogni turno e poi ogni trenta secondi
mentre la chat e aperta; una lettura non sposta e non cancella nulla.

Verifiche: `tests/agents-chat.cjs`.

### Apertura di una chat con molte sessioni

La chat diretta di un Super agent cresce per mesi: quella di Rodrigo conta 1166
messaggi e circa 80 MB di `activity` (screenshot, output degli strumenti,
ragionamento). Le sessioni precedenti sono card piegate, ma fino a questa
versione `renderMessages` costruiva comunque il fumetto di *ogni* messaggio e
poi lo nascondeva con la classe `sa-folded`: all'apertura si pagavano il parsing
Markdown, le righe di attività e centinaia di immagini che nessuno vedeva.

Ora `agents.js` espone `renderRange()` — l'intervallo della sola sessione
mostrata — e `renderMessages` costruisce soltanto quei messaggi; le voci di
`renderedMessages` fuori intervallo vengono lasciate cadere, così il DOM non
trattiene decine di MB. Le card si impilano in ordine sopra la sessione mostrata
(i messaggi precedenti non esistono più nel DOM a cui agganciarle) e aprire o
chiudere una card rifà il render (`sessionsChanged`) invece di limitarsi a
cambiare le classi. La cronologia completa resta in `state.messages`: aprire una
sessione vecchia non rilegge la chat.

Nello stesso giro `activityItems` ha smesso di rifare il parsing Markdown di
tutti i messaggi utente a ogni render per estrarne i link: ora i link sono
memorizzati in una `WeakMap` sul messaggio.

Misura su una copia reale della chat di Rodrigo (Playwright, Edge, stessi dati
letti da `aurachat.db`): apertura da **4,29 s a 0,87 s**, di cui il render passa
da **3,36 s a 0,21 s**; un render successivo (ogni cambio di stato) da **453 ms
a 17 ms**; l'HTML di `#messages` da **50 MB a 11 KB** e le immagini costruite da
**465 a 0**. Restano invariati il tempo di lettura nativo e il trasferimento
della cronologia completa dal comando `get_conversation`.

Verifica: `tests/agents-session-render.cjs` (480 messaggi in 12 sessioni: si
costruiscono solo i 40 della sessione corrente, una card apre la sua sessione
senza una seconda `get_conversation`).

### Pulizia delle chat di progetto

Le chat che il Super agent crea in un progetto non compaiono in **Progetti**
o **Recenti**. Mentre il lavoro è attivo compaiono sotto l'agente; anche dopo
la consegna restano apribili dalla card nella sua chat diretta. Le chat create
dall'utente e affidate con `@` restano invece nell'indice del progetto.
Il badge si aggiorna quando arriva un messaggio e quando la chat diretta
viene letta in primo piano, sul desktop o sul companion connesso.

I Super agents possono usare `list_project_chats` per trovare ID, titoli e
attività collegate, poi `delete_project_chats` per proporre una selezione esatta
di 1–20 chat dello stesso progetto. La cancellazione richiede sempre una
conferma umana singola, anche in **Accesso completo**. Desktop e companion mobile
mostrano progetto, titoli e ID prima di consentire l'operazione.

**È una cancellazione, non un'archiviazione ripristinabile.** I file del progetto
non vengono toccati. Sono escluse la chat corrente, quelle speciali degli agenti
e quelle con lavoro in corso o in coda. Dopo il consenso, l'intera selezione
viene ricontrollata: se una chat è cambiata o non è più eliminabile, non viene
cancellata nessuna chat del gruppo. Le eliminazioni riusano tombstone e outbox
esistenti; anche seguiti e timer delle chat eliminate vengono aggiornati.

Verifiche isolate, senza modificare chat reali:

```powershell
node .\desktop\tests\agents-tasks.cjs
& .\desktop\tests\run-native.ps1 -TestArguments @('super_agents','localdb','approvals')
# Dalla cartella mobile:
flutter test --no-pub test\mentions_test.dart
```

### Super agents e anagrafica su più PC

Con lo stesso account, un altro PC riceve Super agents (profilo e versioni,
memoria, esempi, mandati, chat seguite, pacchetti, nodi grill) e anagrafica
clienti (schede, progetti collegati, osservazioni), comprese modifiche e
cancellazioni. Restano su ogni PC la Board delle attività, timer e report, i
messaggi tra agenti, il journal e il consumo del budget, così niente di
programmato parte due volte.

Le righe passano dal Firestore dell'utente (`users/{uid}/rows`, accessibile
solo al proprietario) con la stessa sincronizzazione di progetti e chat
(`src-tauri/src/sync/rows.rs`). Servono la nuova versione su entrambi i PC: il
PC che ha già agenti e clienti li carica una volta al primo avvio dopo
l'aggiornamento. Una modifica locale non ancora inviata ha la precedenza.

```powershell
& .\desktop\tests\run-native.ps1 -TestArguments @('sync::tests')
```
