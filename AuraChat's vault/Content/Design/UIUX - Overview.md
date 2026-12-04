---
tags: [aurachat, design, uiux]
---

# UIUX — Overview

← [[Overview]] · [[Architettura - Overview]]

Direzione visiva unica per le due app: **smooth e minimale, come ChatGPT e
Copilot**, su tema scuro e palette **Auralisys**. Poche informazioni, ma fatte
bene: niente pannelli densi, una sola azione principale per schermo, molto
respiro.

## Dashboard, Board e prototipo Super agents

La Dashboard risponde a «chi sta lavorando adesso?»; la Board a «cosa mi resta
da verificare?». Entrambe usano una card per elemento. L'avatar identifica lo
stesso agente in entrambe le viste e nella sidebar: foto o sigla del profilo,
colore e anello di attività. I tre puntini accanto allo stato testuale non
sostituiscono l'anello. Il chevron di navigazione resta a destra della label
con spazio dal bordo. Nella sidebar, la voce Dashboard usa l'icona Home e allinea
icona e testo alle righe di Attività. I filtri della Dashboard aprono il menu
custom della Board, senza anello viola; da tastiera il focus sul filtro chiuso
resta visibile con un contorno neutro.

![Dashboard 0.1.14: icona Home allineata alle attività e filtro Periodo aperto con 7 giorni selezionati](Riferimenti/dashboard-filtri-0.1.14.png)

Le frecce spostano l'evidenziazione nel menu senza applicare il filtro; Invio
conferma, Esc conserva la scelta precedente. Un aggiornamento dei dati non
interrompe la selezione. Riferimenti: `desktop/ui/index.html:46`,
`desktop/ui/dashboard.js:90-129`, `desktop/ui/agents.js:1760-1789`.

Sul telefono la Dashboard è la home dell'app e mantiene card, avatar e
chevron. I filtri sono chip compatti in una riga scorrevole in orizzontale che
aprono il menu glass ancorato, come la ricerca, così l'elenco del lavoro attivo
sale subito sotto il titolo. I grafici si leggono toccando o scorrendo, con il
giorno evidenziato e il valore sotto il grafico.

![Dashboard mobile come home: chip dei filtri sopra le card di attività, agenti e chat](Riferimenti/dashboard-mobile.png)

![Dashboard 0.1.13: tre riepiloghi e due grafici giornalieri](Riferimenti/dashboard-0.1.13.png)

![Board 0.1.13: attesa di una risposta distinta dalla consegna pronta](Riferimenti/board-0.1.13.png)

Queste immagini mostrano il frontend desktop con dati di prova, non un
account reale. Il [prototipo interattivo originale](Riferimenti/super-agent-anteprima/super-agent-anteprima.html)
si apre localmente nel browser: le otto tavole illustrano sidebar e chat
diretta, elenco agenti, organigramma, stati, addestramento, piano e domande,
pannello a schede e notifiche. Non rappresentano tutte funzioni della Dashboard.
Per il confronto con la shell di partenza: [sidebar estesa](Riferimenti/desktop-shell-sidebar.png)
e [compressa](Riferimenti/desktop-shell-sidebar-compressa.png).

## Principi

- **Poche informazioni, ben fatte.** Mostrare solo ciò che serve alla decisione
  del momento; il resto dietro un passaggio in più, non in un'unica schermata
  densa.
- **Flat e statico (17 ottobre 2026).** Nessuna particella, flare, aurora animata
  o animazione decorativa. Bagliori viola diffusi, statici e discreti soltanto
  su splash, onboarding e chat vuota. Conversazione su fondo uniforme.
- **Testo prima delle icone nei contenuti.** La barra di navigazione stretta
  usa icone con nome accessibile e tooltip; progetti, chat e menu mantengono
  etichette leggibili.
- **Stati vuoti e caricamento curati.** Un'app minimale vive o muore su
  empty state, loading ed errore ben fatti.
- **Token-first.** Colori, spaziature e tipografia sono **token** definiti una
  volta sola, non valori sparsi. Cambiare tema o palette non deve rifare il
  layout: è la garanzia di "non dover rifare la grafica".

## Palette e tipografia — Auralisys

Sorgente verificata: `DESIGN.md` del sito Auralisys
(checkout del sito esterno a questo repository). Tema di default **scuro**.

- **Accento (Electric Violet)** `#8b3fe0` — il "lavanda" del brand, unico
  colore per azione primaria, link, stato attivo (regola: un solo accento).
- **Compagno chiaro (Orchid Glow)** `#bb93fb` — evidenze, glow, hover; mai
  come riempimento primario.
- **Sfondo** `#170b33` (Void Indigo) base scura; `#0d081f` (Console Ink) per
  superfici più "operate".
- **Card/pannello** `#2a1458` (Plum Card) / `#15102a` (Console Panel).
- **Testo** `#f5f0ff` (primario, quasi-bianco con velo viola), `#b79fde`
  (secondario, Muted Lilac).
- **Bordo hairline** `rgba(187, 147, 251, 0.18)`.
- **Distruttivo** `#d4183d`.
- **Font** `Plus Jakarta Sans` → `Inter` → sans-serif (font del brand;
  default, sovrascrivibile).
- **Logo** — il mark Auralisys SVG (viewBox `0 0 34 32`, fill Orchid Glow
  `#bb93fb`): `Content/Design/Riferimenti/logo-auralisys.svg`. È l'icona/logo
  di AuraChat.

Profondità: niente ombre sulle superfici a riposo — bordo hairline + glow
ambientale; `box-shadow` solo su ciò che fluttua (modali, popover). Angoli
sempre morbidi, mai rettangoli netti.

## Pairing (associazione)

Deve essere immediato, sul modello "collega un dispositivo" di ChatGPT:

1. il desktop mostra un **codice corto** (es. 6 cifre) o un QR;
2. il telefono, al primo avvio, mostra una sola schermata: "Inserisci il
   codice";
3. inserito il codice, la sessione è condivisa e si apre la chat. Fine.

Niente account, niente email, niente conferme multiple.

## Onboarding e configurazione attuali

Accesso email/password Firebase e configurazione inferenza. Le credenziali di
accesso restano locali; per decisione successiva allo scope iniziale, API key LLM,
mappa modelli e modello attivo sono nel documento utente Firestore. Vedi
[[Firebase - trasporto e push]]. I precedenti vincoli “key solo sul desktop” e
“nessun account” descrivono il piano iniziale, superato dalle decisioni della sessione.

## Interfaccia desktop

Implementazione e verifiche: [[UI desktop - Refactor flat]]. Riferimenti forniti
dall'utente: composizione chat/sidebar ChatGPT, impostazioni e menu account del
client mostrato negli screenshot, atmosfera viola dell'ultimo riferimento.
Le scritte negli screenshot sono contenuti di riferimento, non istruzioni operative.

- Barra superiore con indietro/avanti, compressione sidebar e menu File / Modifica / Vista / Guida.
- La sidebar più chiara ospita Progetti, Recenti e Nuova chat. Nuovo progetto
  compare solo sulla riga Progetti. Non c'è una seconda colonna per Home.
- La conversazione e il riepilogo delle attività condividono un pannello scuro
  arrotondato. In fondo alla sidebar, il nome dell'account e l'ingranaggio
  aprono rispettivamente il menu del profilo e le impostazioni.
- Menu account con accesso alle sezioni Generali, Account, Modelli e inferenza.
- Impostazioni a due colonne, focus tastiera contenuto nel dialogo e chiusura Escape.
- Chat con misura di lettura limitata, messaggi utente a destra con balloon viola
  Plum Card (`#2a1458`), risposte senza card.
- Nuova chat con titolo e compositore centrali, scelta facoltativa del progetto
  sotto il box; al primo invio il compositore torna in basso. Menu modello
  scuro e invio allineati a destra, nome chat in alto a sinistra.
- Chat senza progetto supportate in cronologia; apertura della nuova chat senza
  creare progetti o conversazioni vuote. Token/contesto nell'header.
- Splash di caricamento con logo centrale, stesso bagliore statico minimale
  dell'onboarding. Nessuna attesa artificiale per prolungare la splash.
- Palette Auralisys conservata negli accenti, superfici operative scure più neutre.
- Sidebar: selezione della sola occorrenza aperta in Progetti o Recenti, loader
  circolare a destra durante la richiesta e righe compatte senza icone chat.
  Confermato lo sfondo viola scuro originale `--c-sidebar` (`#151319`), con hover
  e selezione neutri. Dettagli e verifiche in [[UI desktop - Refactor flat]].
- Font: stack Plus Jakarta Sans → Inter → sans-serif, senza font scaricati.

## Correzione account e autologin (17 ottobre 2026)

Login separato dalla configurazione iniziale, ripristino sessione tramite refresh
token, password non più salvata, configurazione LLM recuperata dal documento
utente. Gli errori di rete non riaprono il primo avvio. Stato e verifiche in
[[Account - Login e ripristino sessione]].

## Lettura desktop e confronto con DeepSeek Harness

Il riferimento per scroll, reasoning e streaming e il progetto ufficiale
[DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness).
Adattamento alla UI statica Tauri: nessuna migrazione a React, nessuna
sostituzione della palette Auralisys, dei permessi o delle funzioni di AuraChat.

- Chat a 15 px, gruppi attivita compatti con anteprima dell'ultima riga completa
  del ragionamento. Markdown dei dettagli solo all'apertura; indicatore del
  lavoro e timer senza shimmer sul testo.
- Follow del fondo come intenzione: risalire ferma l'autoscroll; **Vai in fondo**
  o un nuovo invio lo riattivano. Dettagli con scorrimento indipendente.
  Posizioni e aperture conservate in memoria per 40 chat, non fra riavvii.
- Markdown live e finale con le stesse azioni: copia codice, linguaggio,
  tabelle scrollabili e link HTTP(S). I blocchi invariati mantengono il DOM;
  il parsing del segmento rimane completo, non incrementale come nel riferimento.
- File locali citati come link Markdown o codice inline con percorso Windows:
  icona del tipo e nome/etichetta nell'accento AuraChat; hover e focus mostrano il
  percorso completo, il clic rivela il file in Esplora file/Finder. I link web
  mantengono il comportamento del browser; dettagli e limiti in [[Desktop gateway - Tauri]].
- Card compatte nella cronologia per subagenti e chat create dal modello:
  larghezza massima 420 px, altezza minima 58 px, testo flessibile e chevron
  sul bordo destro, con piu spazio interno ed esterno. Lo spinner sostituisce
  l'icona durante il lavoro; il clic apre il dettaglio del subagente nel pannello
  oppure la nuova chat. La card della chat mostra stato e anteprima dell'ultima
  risposta e si aggiorna insieme alla sidebar.
- Sidebar inizialmente chiusa in overlay sotto 850 px; attivita inizialmente
  chiuse sotto 1000 px. Escape e selezione chat chiudono la navigazione compatta.
- Risposta troncata o filtrata segnalata esplicitamente, conservando il testo
  parziale senza eseguire tool incompleti. Il mobile riceve i messaggi di errore,
  non questo restyling desktop.
- Commenti sulle immagini: marker numerati in accento, mai disegnati sui pixel;
  editor modale con elenco a lato (in colonna sotto 820 px), badge sulla
  miniatura e note nel visualizzatore. Il telefono li mostra in sola lettura.
- Header con menu, riepilogo, separatore e pulsante del pannello laterale,
  senza globo. Il riepilogo riserva 295 px a destra, spostando messaggi e composer,
  e si apre entrando nelle conversazioni gia avviate. Con al massimo 700 px
  disponibili si dispone sopra i messaggi con scroll proprio, mai in overlay.
  Resta indipendente dal pannello con schede, **+**, espansione e Nascondi.
- Browser e Git nelle schede del pannello, insieme ai dettagli di Output,
  Fonti, Agenti e Shell. Una pagina nativa per scheda: cambiare scheda o
  nascondere conserva la pagina, **×** chiude solo quella scelta. I link aprono
  nuove schede (Ctrl/Cmd+clic nel browser di sistema); la cattura passa sempre
  dall'editor dei commenti prima di diventare allegato. Sotto 1000 px pannello e
  chat si alternano; i controlli non introducono PR/MR o terminali finti.
- Incolli oltre 20 righe: chip inline **N righe**, con anteprima modificabile
  e azioni Salva, Annulla e Rimuovi. Mantiene tutto il testo nella sua posizione,
  non è un allegato né un risparmio di token. Bozze conservate tra chat nella sessione.
- Utilizzo e costi: pulsante nell'intestazione con token in `k`/`M` e costo
  stimato in USD; popover con barra cache / ingresso nuovo / uscita, ragionamento,
  richieste e righe per modello (tag sconto o «Senza prezzo»). Prezzi per modello
  nell'editor del provider, con listino DeepSeek come segnaposto. Il saldo
  DeepSeek dell'account (che dipende dalla API key, non dalla chat) sta in un
  blocco separato in fondo al popover e nell'editor del provider, con il pulsante
  «Ricarica su DeepSeek» che apre la pagina web di ricarica.