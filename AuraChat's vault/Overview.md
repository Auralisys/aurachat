---
tags: [aurachat, overview]
---

# AuraChat

Vault tecnico di AuraChat, un'app personale open source per portare un LLM
OpenAI-compatible (DeepSeek di default) dietro un gateway che gira sul proprio
computer e si comanda dal telefono, come ChatGPT/Copilot. BYOK: ognuno usa la
propria API key.

Il vault è una cartella del progetto AuraChat
(`AuraChat's vault/`, dalla root del repository): codice e documentazione vivono
insieme. Aprire questa cartella come vault in Obsidian.

## Mappa

**Roadmap** — [[Roadmap]] è il punto di partenza: build order, criteri di
accettazione e cosa non è ancora autorizzato. Stato al 17 ottobre 2026:
gateway desktop Tauri implementato in `desktop/`, account Firebase e cronologia
Firestore in uso; shell desktop approvata con barra stretta, menu superiori e
sidebar interna. Sono implementati lettura delle root di progetto tramite tool,
dettatura locale Cohere e cronologia Firestore v2 separata dal tree utente.
Scrittura file, comandi, tre modalità di permesso e sub-agenti cancellabili
sono implementati; i comandi usano l'account Windows senza sandbox OS.
Mobile Android, relay e push sono operativi; i turni in corso sono visibili sul
telefono. iOS è configurato (app Firebase e plist) ma attende chiave APNs e
verifica su macOS. Stato UI e verifiche: [[UI desktop - Refactor flat]]; stato
operativo: [[Desktop gateway - Tauri]].

**Architettura** — [[Architettura - Overview]] è il punto di ingresso tecnico.
Da lì si diramano le note su client (desktop + mobile) e trasporto/push.

**Design** — [[UIUX - Overview]] fissa la direzione visiva unica: smooth,
minimale, alla ChatGPT/Copilot, con pairing e onboarding dell'inferenza
semplificati.

**REA** — [[ChatGPT desktop - Analisi locale]], nella cartella `Content/REA`,
documenta pacchetto analizzato, permessi, remoto, chat, baseline di 206 icone,
evidenze e limiti. [[Superwhisper - Analisi locale]] documenta come
Superwhisper per Windows registra, incolla e gestisce le scorciatoie, base della
dettatura ovunque di AuraChat. Estrazioni, sessioni e screenshot restano in
`.artifact/`, solo locali e ignorati da Git.

**Client** — [[Client - Overview]] descrive le due app:
[[Desktop gateway - Tauri]] (gateway locale in Rust/Tauri) e
[[Companion mobile - Flutter]] (compagna in Flutter).

**Trasporto e push** — [[Firebase - trasporto e push]] descrive Firestore come
relay tra telefono e desktop, FCM per le notifiche e la Cloud Function che le
scatena. Firebase (`auralisys-chat`) è già in uso per account, configurazione
utente e cronologia; relay tra dispositivi e push restano pianificati.

**Avvio con altri agenti** — [[Handoff - prompt per agenti]] contiene i prompt
per riprendere il desktop esistente o avviare il mobile con contesto azzerato.

## Vincoli del progetto

- **DeepSeek è solo il default, non una dipendenza**: endpoint, modello e key
  sono configurabili; il gateway deve parlare con qualsiasi API
  OpenAI-compatible.
- **La grafica si decide prima di iniziare e non si rifà**: smooth e minimale
  come ChatGPT/Copilot, token-first. Direzione in [[UIUX - Overview]].
- **Firebase è in uso** per account, configurazione e cronologia
  (`auralisys-chat`). Quando servirà la push ad app chiusa, passerà comunque da
  FCM/APNs (non esiste alternativa self-hosted su iOS/Android).
- **Il desktop è un gateway con UI chat**: Tauri/Rust, tray e processo in
  background; frontend statico con progetti, conversazioni e impostazioni.
- **Nessuna key di API nel repository né nel vault**: la key (e la lista modelli)
  sta nel documento utente Firestore (decisione 17 ottobre 2026), non nel codice
  né nel vault.
- **L'accesso remoto non aumenta i costi del modello**: si paga solo
  input/output del LLM; il trasporto (Firestore/FCM) non consuma token.

## Come contribuire

Documentare una parte **reale** del progetto, collegandola da
[[Architettura - Overview]]. Le parti non implementate restano piano e decisioni con la loro motivazione,
**senza inventare dettagli non ancora decisi**.

Quando il codice esiste, le note contengono **fatti verificati sul codice** con
`file:riga`: non stimare, e se un numero non è stato verificato, verificarlo o
non scriverlo. Non duplicare in una nota nuova ciò che sta già in un'altra:
linkare con `[[...]]`.

Quando cambia un comportamento, aggiornare insieme codice e nota. Quando si
trova un difetto, aggiungerlo a [[Problemi noti]] con il rimando alla nota dove
è descritto.

## Desktop 0.3.2 — 30 dicembre 2026

Dettatura ovunque come Superwhisper: **Ctrl+Spazio** in qualsiasi app registra,
mostra una pillola di ascolto, trascrive in locale con Whisper e incolla il
testo nel campo attivo lasciandolo negli appunti, con segnale sonoro e musica in
pausa. Chiudendo la finestra AuraChat resta nell'area di notifica come sola
dettatura: 115 MB di RAM a riposo contro i 941 MB misurati per Superwhisper
(stessa grandezza, working set), con un avviso se ci sono lavori in corso. In
Impostazioni: modello voce, ultime dettature con limite, chiusura
nell'area di notifica e avvio con il sistema (spento, ridotto, finestra aperta).
La dettatura ovunque è solo Windows; su macOS il resto va ancora provato.
Superwhisper va chiuso o deve usare un'altra scorciatoia. Pubblicata per Windows
il 30 dicembre 2026 (release `v0.3.2`, commit `ed1564a`); il Mac segue con lo
script consueto. Dettagli in [[Desktop gateway - Tauri]], analisi di partenza in
[[Superwhisper - Analisi locale]], pubblicazione in [[Build e distribuzione]],
limiti aperti in [[Problemi noti]].

## Desktop — 7 dicembre 2026

Su `main` e installata su questo PC come build 0.3.0; non è ancora in una
release pubblicata, quindi gli altri PC non la ricevono. I Super agents hanno
accesso completo di base: lavorano su tutto il PC partendo dalla home, creano
cartelle e progetti (`create_project`) e le chat che aprono non chiedono
permessi. I controlli accettano anche i secondi (un minuto e mezzo) e possono
programmare il controllo successivo, per attese che cambiano di volta in
volta. Nuova estensione AuraChat per Chrome, Edge e Brave: l'agente elenca,
apre, legge e comanda in background le schede del browser dell'utente, anche
sui siti dove è già autenticato, senza chiedere conferme; si installa da
Impostazioni → MCP con «Installa in Chrome» e si aggiorna da sola. Il titolo
Dashboard non mostra più il riquadro di focus all'avvio. La sessione della
chat diretta di un Super agent si chiude da sola quando supera circa 40K token,
così il modello non allucina sulle chat lunghissime; i comandi finiti di un
turno si impilano in una sola card, che aperta resta larga quanto il testo
della chat; dopo «Chiudi sessione» non ricompaiono
più il vecchio obiettivo, il suo piano e le chat già concluse in «Chat che
segue». Nel browser interno il modello clicca, passa sopra e scorre anche per
coordinate, con input veri solo dentro la scheda e senza computer use, e fa
screenshot anche con la scheda in background; un puntatore disegnato nella
pagina mostra all'utente dove agisce. Dettagli in [[Desktop gateway - Tauri]].

## Desktop 0.3.0 — 4 dicembre 2026

Prima release pubblicata con l'updater dopo la 0.1.6: raccoglie le versioni
locali 0.1.7–0.1.15, tra cui Dashboard, Board e Super agents, e porta il relay
al protocollo 12. Pubblicazione in sequenza: prima Windows, poi il Mac con
`desktop/scripts/release-macos.command` (procedura in `desktop/RELEASING.md`,
contesto in [[Build e distribuzione]]).

La Dashboard è anche la home dell'app mobile: si apre lì e mostra subito il
lavoro in corso del PC selezionato, con filtri a chip e grafici da toccare o
scorrere; il menu laterale cambia il contenuto principale come sul desktop.
[Schermata con dati di prova](Content/Design/Riferimenti/dashboard-mobile.png).
Sul telefono serve una nuova build mobile; il PC deve avere la 0.3.0.
Sul desktop i comandi eseguiti dall'agente sono card terminale in chat (output
in diretta, si richiudono a fine comando, restano aperte in rosso se falliscono)
e i blocchi di codice shell hanno **Lancia in terminale** accanto a Copia.
Su un secondo PC con lo stesso account arrivano ora anche Super agents
(profili, memoria, configurazione) e anagrafica clienti; Board, timer e budget
restano per PC. Serve la nuova versione su entrambi i PC. Nella chat mobile
aprire o chiudere la tastiera non sposta più la lettura e **Vai in fondo**
compare quando si è risaliti di oltre mezzo schermo (nuova build mobile).
Dettagli in [[Companion mobile - Flutter]] e [[Desktop gateway - Tauri]].

## Desktop 0.1.14 — 4 dicembre 2026

La Dashboard si raggiunge dalla voce con l'icona Home, allineata alle attività
nella sidebar. I filtri Periodo, Progetto e Super agent mantengono l'aspetto
precedente da chiusi e aprono il menu della Board, senza il bordo viola.
[Schermata con il filtro Periodo aperto](Content/Design/Riferimenti/dashboard-filtri-0.1.14.png).
L'aggiornamento riguarda solo il desktop.

## Desktop 0.1.13 — 4 dicembre 2026

All'avvio la **Dashboard** mostra il lavoro attivo e i consumi di questo
computer. La **Board** segue un obiettivo dalla presa in carico alla verifica
umana, senza creare una scheda per ogni chat aperta dall'agente. Per i flussi,
i dati conservati e le regole di cancellazione: [[Desktop gateway - Tauri]].
Per visibilità delle chat e badge sul telefono: [[Companion mobile - Flutter]].
Le [schermate della 0.1.13 e il prototipo originale](<Content/Design/UIUX - Overview.md#dashboard-board-e-prototipo-super-agents>)
sono raccolti nella guida di design.

## Aggiornamento precedente — 30 ottobre 2026

Push al telefono opt-in per chat: arrivano solo per chat aperte o usate dal
telefono negli ultimi 30 minuti; scrivere dal PC le ferma. Relay Firestore più
economico: poll adattivo, probe di isolamento in cache, `live_turns` senza
riscritture ogni secondo, albero chat pubblicato solo se cambia. Dettagli in
[[Desktop gateway - Tauri]], [[Companion mobile - Flutter]] e
[[Firebase - trasporto e push]]. Desktop e mobile vanno aggiornati.

## Aggiornamento precedente — 29 ottobre 2026

In [[Desktop gateway - Tauri]]: la dettatura mantiene chat/account di origine
anche cambiando conversazione durante preparazione o trascrizione. Registrazioni
su altre chat possono accodarsi: inferenza FIFO, risultati e invii nelle chat
originali, annullamento isolato e recupero di testo/allegati in errore.
Nessuna reinstallazione della produzione.

## Aggiornamento precedente — 26 ottobre 2026

In [[Desktop gateway - Tauri]]: collegamenti alle cartelle separati per computer
e controllo delle chat in esecuzione sull'altro desktop, riusando il relay del
companion: invio, coda, guida immediata, Stop, domande e approvazioni.
Icona computer a sinistra del titolo; consensi locali invariati. Le
nuove chat generano inoltre un titolo sintetico in background dopo la prima
risposta, con contesto ridotto e protezione delle rinomine manuali.
Dal fix dell'11 novembre 2026 il titolo parte gia all'avvio del primo turno,
in parallelo alla risposta, usando solo il primo messaggio.
Entrambe le installazioni vanno aggiornate. Modifiche non ancora verificate
sulle app installate; eseguiti solo controlli statici, nessuna suite di test,
build di produzione o reinstallazione.

## Aggiornamento precedente — 22 ottobre 2026

Nuova nota [[Build e distribuzione]] con gli script per installare la build di
prod e generare installer Windows/macOS sul Desktop. In [[Desktop gateway - Tauri]]:
controlli finestra nativi, Git nelle sottocartelle, MCP generali con import dei
server esistenti, strumenti file più economici, repo con più modifiche
selezionato in automatico, loader della dettatura, coda e pallino giallo di
attesa. Riepilogo e Git dal telefono in [[Companion mobile - Flutter]]. Limiti
in [[Problemi noti]].

## Aggiornamento precedente — 17 ottobre 2026

[[Impostazioni e provider di modelli]] documenta il nuovo dialogo compatto,
provider preset/custom, modelli e API key indipendenti. Correzione della dettatura
in [[Desktop gateway - Tauri]]; reasoning unificato e chat a 13 px in
[[UI desktop - Refactor flat]]. Il modello vocale viene caricato all'avvio e il
microfono mostra un loader finché non è pronto; stati e verifiche in
[[Desktop gateway - Tauri]]. Limiti in [[Problemi noti]].
