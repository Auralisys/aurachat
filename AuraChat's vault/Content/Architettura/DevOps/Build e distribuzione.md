---
tags: [aurachat, devops, build]
---

# Build, installazione e distribuzione

← [[Architettura - Overview]]

Quattro script in `desktop/scripts/`, uno per azione e per sistema. Si lanciano
dalla root del repo; il percorso del repo è ricavato dallo script stesso, quindi
funzionano da qualsiasi cartella corrente. Comandi anche in `desktop/README.md`.

| Script | Sistema | Cosa fa | Opzioni |
|---|---|---|---|
| `install-prod.ps1` | Windows | build NSIS, chiude **solo** `%LOCALAPPDATA%\AuraChat\aurachat.exe`, installa con `/S`, verifica, rilancia | `-SkipBuild`, `-NoLaunch` |
| `install-prod.sh` | macOS | build `AuraChat.app`, chiude l'app installata, copia in `/Applications` con `ditto`, rilancia | `--skip-build`, `--no-launch` |
| `package-installer.ps1` | Windows | build `AuraChat_<versione>_x64-setup.exe` e copia sul Desktop | `-SkipBuild` |
| `package-installer.sh` | macOS | build `AuraChat_<versione>_<arch>.dmg` e copia sul Desktop | `--skip-build` |

```powershell
powershell -ExecutionPolicy Bypass -File desktop\scripts\install-prod.ps1
powershell -ExecutionPolicy Bypass -File desktop\scripts\package-installer.ps1
```

```bash
bash desktop/scripts/install-prod.sh
bash desktop/scripts/package-installer.sh
```

## Decisioni (22 ottobre 2026)

- **install-prod** è per il computer corrente; **package-installer** produce un
  file da passare ad altri e non installa né chiude nulla.
- **Verifica dell'installazione su Windows:** Tauri scrive il tipo di bundle
  dentro l'exe installato (`__TAURI_BUNDLE_TYPE_VAR_NSS`). Lo script lo
  normalizza a `..._UNK` prima di confrontarlo con `target\release\aurachat.exe`;
  controlla anche la presenza di `DirectML.dll`. Se il confronto fallisce lo
  script si ferma con errore.
- **Desktop dinamico:** su Windows `[Environment]::GetFolderPath('Desktop')`
  (segue anche il reindirizzamento su OneDrive); su macOS `osascript` chiede a
  Finder la cartella Scrivania, con fallback `~/Desktop`. La copia viene
  confrontata con l'originale (hash su Windows, `cmp` su macOS).
- **Chiusura mirata:** mai per nome processo. Windows confronta il percorso
  dell'exe installato; macOS chiede `quit` all'id `dev.aurachat.desktop`, poi
  termina solo i processi sotto `/Applications/AuraChat.app/Contents/MacOS/`.
- **Fine riga:** `.gitattributes` forza `*.sh text eol=lf`, altrimenti un
  checkout Windows con CRLF romperebbe bash su Mac. Gli `.sh` sono salvati in Git
  come eseguibili (`100755`).

## Verifiche

- `package-installer.ps1` eseguito il 22 ottobre 2026: installer da 18 MB copiato
  nel Desktop dell'utente, hash identico, app installata non toccata.
- `install-prod.ps1`: sintassi verificata con il parser PowerShell; la stessa
  sequenza di comandi era già stata usata a mano per le reinstallazioni.
- Script macOS: solo `bash -n` da Windows. **Non ancora eseguiti su un Mac.**

### Installazione locale Windows — 12 novembre 2026

Build **0.1.6** con il fumetto immediato e la preparazione asincrona dell'invio
installata in `%LOCALAPPDATA%\AuraChat\aurachat.exe`. App riaperta e processo
rispondente; `DirectML.dll` presente. Nessun incremento di versione o upload
di una release: l'aggiornamento riguarda solo questo computer.

La ricevuta `desktop/src-tauri/target/release/updater/build-receipt.json` e stata
validata contro sorgenti, installer e firma con
`node desktop\scripts\release.cjs --skip-build`, senza ricompilare o pubblicare.
Fingerprint dei sorgenti desktop:
`683d9faffb04a097b9ee9a73d09fc506de7f7d7e9f20d205a4630a76004ad701`.

SHA-256 verificati dopo l'installazione:
- Installer `AuraChat_0.1.6_x64-setup.exe`:
  `a8ec01c97027268e416c32c5f61459cbe74d6bf3f218a1e5c9474262486ec31a`.
- Eseguibile installato, senza normalizzazione:
  `8aedb6278ded9cfb1baf2d5e624528080665b6814e7c199c7c3864709ac02544`.
- Build ed eseguibile installato, normalizzando il marcatore Tauri come nello
  script: entrambi
  `d5c2140cd043c3322cf511992898621362fe1475b22eeef09376f230c0ba396d`.

La sola data del file o il numero 0.1.6 non identificano questa build: il
confronto normalizzato conferma che l'app installata contiene il nuovo binario.
Le regressioni `background-chats.cjs` e `history-save.cjs` sono passate con
servizi nativi simulati; nessun invio reale al provider dalla Prod durante
questa verifica. Dettagli del comportamento in [[Desktop gateway - Tauri]].

### Installazione locale Windows — cronologia riusata, 12 novembre 2026

Seconda build **0.1.6** dello stesso giorno, con il rendering incrementale della
cronologia all'invio, installata con `install-prod.ps1 -SkipBuild` dopo aver
controllato che l'app non avesse turni in corso. App riaperta e chat lunga
riaperta senza errori; l'agente non ha inviato messaggi, l'utente ha poi provato
un invio reale con esito positivo. Nessun incremento di versione o upload.

Se `ORT_LIB_PATH` punta a un `onnxruntime.dll` esterno (lo eredita per esempio un
processo avviato dall'app GitHub Copilot), `ort-sys` fallisce il link: va rimossa
dall'ambiente della build.

Ricevuta validata con `node desktop\scripts\release.cjs --skip-build`.
Fingerprint dei sorgenti desktop:
`97864356567b41c811b5244e1f906cc238290d016bd7baf5a869408da62fec83`.

SHA-256 verificati dopo l'installazione:
- Installer `AuraChat_0.1.6_x64-setup.exe`:
  `0e1f5cf78ea08ecd4d1139144a7ac53637be9a97d74d3f18a230744929144083`.
- Eseguibile installato, senza normalizzazione:
  `2c61a77cb1702f2c6627dac5fca4c7dd0093a03ac003b32f69f8c95e6b74cbed`.

### Installazione locale Windows — rail di navigazione, 13 novembre 2026

Build **0.1.6** con il rail di navigazione delle chat lunghe (tacche sul bordo
destro e card con data a sinistra e posizione compatta "N/M" a destra, sulla
stessa linea di base; +6 px di spazio dalla card delle modifiche) installata con
`install-prod.ps1 -SkipBuild` dopo aver controllato in sola lettura, con
Computer Use, che l'app non avesse turni in corso. App riaperta con un nuovo
processo; i controlli dello script (eseguibile normalizzato identico alla build,
`DirectML.dll` presente) sono passati. Nessun incremento di versione o upload;
l'agente non ha inviato messaggi reali.

Ricevuta validata con `node desktop\scripts\release.cjs --skip-build`.
Fingerprint dei sorgenti desktop:
`f682a9d7fb39b10047140844f8f86971088abca74d15cf3cb61c542917dcd30e`.

SHA-256 verificati dopo l'installazione:
- Installer `AuraChat_0.1.6_x64-setup.exe`:
  `7cd5d6536bc7fae369463a3f4a206c2e47c23a9e989a58226b87a767f4a3df00`.
- Eseguibile installato, senza normalizzazione:
  `4f2d162fc20f06de59c6d157bc01919d0c24f3e813289349f47ad6d49c39ee2a`.
- Build ed eseguibile installato, normalizzando il marcatore Tauri come nello
  script: entrambi
  `812d6c9c08c5099b184c92beb858542ef5c83ef5491b4d42e642fa5dc4898897`.

La suite `chat-rail.cjs` e le altre suite dell'interfaccia sono passate, con
tre eccezioni gia presenti prima di questa modifica e invariate sul commit
precedente: `sidebar-selection`, `skills` e `ui-smoke` (mock non aggiornati al
caricamento progressivo della cronologia). Le date delle chat salvate prima di
`created_at` sono approssimate con la prima attivita della risposta. Dettagli
del comportamento in [[Desktop gateway - Tauri]].

### Installazione locale Windows — chip incolla e cursore, 13 novembre 2026

Build **0.1.6** con chip persistenti nelle bubble, viewer centrale con Copia e X,
Ctrl+Shift+V espanso e a capo con cursore visibile (Shift/Ctrl+Invio).
Installata con `install-prod.ps1 -SkipBuild` dopo aver verificato con Computer
Use il composer vuoto e il pulsante Invia, senza Stop o turni attivi. App
rilanciata e cronologia caricata; nessun messaggio reale inviato dall'agente.
Nessun incremento di versione, upload o pubblicazione di release.

Ricevuta validata con `node desktop\scripts\release.cjs --skip-build`.
Fingerprint dei sorgenti desktop:
`a8db94c36e4a69eafeaebfad01457b0be661d5c1f1365c8e4321aec354dfaf0d`.

SHA-256 verificati dopo l'installazione:
- Installer `AuraChat_0.1.6_x64-setup.exe`:
  `ab7851aa702dae82185e9c345933959fccf372d833a965de211350eedadd9a69`.
- Eseguibile installato, senza normalizzazione:
  `d69ad498725395f7a946436bae317e222664f1f419fee4b00ff8b1041c107fcb`.
- Build ed eseguibile installato, normalizzando il marcatore Tauri:
  `56bf6ed71b7743c02502eecb93c47d8dcb16a9b15549cfba0a8be493b01c4d8f`.
- `DirectML.dll`, identica alla dipendenza della build:
  `9c9e6d822561c6c41b90e6994b3e8857cf1d66dbfb1e0c4c799c7c89b4e92da1`.
  La DLL nel target e un link simbolico: la lunghezza 0 del link non indica
  un file vuoto.

Suite UI mirate passate: `composer-paste`, `composer-stop`, `pending-guidance`,
`background-chats`, `history-save`, `chat-rail`, `chat-progress`,
`image-attachments`, `voice-flow`. Verifica visiva del viewer a 1440 e 390 px.
Rust: 136 test passati, 9 ignorati. L'eseguibile standard dei test fallisce
all'avvio con `0xc0000139` su questo host: eseguita una copia dello stesso
binario compilato con manifest Common-Controls v6 incorporato tramite `mt.exe`
e DirectML disponibile. La build release standard e passata senza modifiche.
Le tre suite gia segnalate nella voce precedente restano fuori ambito.
Cmd+Shift+V su macOS non verificato. Dettagli in [[Desktop gateway - Tauri]].

### Installer pronto, installazione rimandata — 27 novembre 2026

Preparata localmente la build Windows **0.1.6** con card delle chat create dal
modello, chevron sul bordo destro e spaziatura ampliata, riepilogo da 295 px e
link ai file locali con nome, tooltip e apertura nella cartella. Dettagli in
[[Desktop gateway - Tauri]] e [[UIUX - Overview]].

Installer NSIS da 47,67 MiB e firma updater copiati nella cartella
`Desktop\AuraChat PROD 2026-11-27\`:
`AuraChat_0.1.6_x64-setup.exe` e relativo `.sig`.
**Solo preparazione: non installato, AuraChat in uso non chiusa ne riavviata.**
Hash dell'eseguibile installato invariato e stesso processo ancora rispondente.
L'installazione attende una nuova autorizzazione esplicita dell'utente.
Nessun incremento di versione, upload o pubblicazione di release.

Build con `node desktop\scripts\release.cjs`, ambiente Visual Studio `vcvars64`,
Vulkan SDK 1.4.363.0, `CARGO_TARGET_DIR=C:\act` e `ORT_LIB_PATH` rimosso.
Ricevuta `C:\act\release\updater\build-receipt.json` validata con
`node desktop\scripts\release.cjs --skip-build` nello stesso target; copia
dell'installer e della firma confrontate con gli SHA-256 della ricevuta.

- Fingerprint dei sorgenti desktop:
  `4aec20ebc0da69e07de63fd7bdca1a098e5d5f5f85a2a3ca995914e29cf20f66`.
- SHA-256 installer:
  `7706fa0fc745743d6206a35ffef5145529cdad92124041e0d2739ac47d344be6`.
- SHA-256 firma updater:
  `a3d1b1c1bc95af92033f525ef6e5759c3b0df3b701a97cea788952dd491a9be6`.

Regressioni UI mirate passate: `activity-panel`, `chat-links`,
`operations-flow`, `panel-tabs`, `mentions`. La firma updater e presente;
la firma Windows Authenticode non e configurata, quindi SmartScreen puo
comparire al momento dell'installazione.

### Installazione locale Windows — 2 dicembre 2026

Aggiornamento dalla **0.1.6 alla 0.1.7** completato con l’app chiusa, usando il
setup NSIS già preparato dal commit desktop `89cdc8d`. Dopo l’installazione,
eseguibile e registro Windows indicano 0.1.7; la finestra riaperta risponde.
Questa build include la card **Gestione squadra** con i dettagli delle proposte,
la card laterale compatta a 279 px e la sezione **Recenti** chiusa all’avvio.

- SHA-256 di `AuraChat_0.1.7_x64-setup.exe`:
  `104780d52f0694dded9518a6effaa2c070b7ee7be9eef5779b05805a6355e32a`.
- SHA-256 di `%LOCALAPPDATA%\AuraChat\aurachat.exe` installato:
  `6ae755661cad823780ee067600b28e9489cd2be223183fc7655aacc6dac7e4e0`.

Installazione solo su questo PC: nessuna pubblicazione sull’updater e nessuna
migrazione dei dati eseguita come parte dell’installazione. Il client Flutter e
le Functions per iPhone si distribuiscono separatamente; vedi [[Companion mobile - Flutter]].

### Correzioni Super agents: Windows 0.1.8 — 2 dicembre 2026

Aggiornata su questo PC la **0.1.7 alla 0.1.8**. La sezione Super agents è
richiudibile, l’organigramma laterale mostra i rami della squadra e gli
indicatori usano resoconti e deleghe reali. Le proposte accettate o rifiutate
non mostrano più i pulsanti di decisione, anche riaprendo la chat. Dettagli
in [[Desktop gateway - Tauri]].

Installer x64 e firma updater sono sul Desktop. L’aggiornamento NSIS è
terminato con codice `0`: eseguibile e registro indicano `0.1.8`, `DirectML.dll`
è presente e la finestra riaperta risponde.

- SHA-256 di `AuraChat_0.1.8_x64-setup.exe`:
  `6e218d75cc32c0ef89985c4d6a88de87c6bf8d01c46cbc00184824f9e84c49fc`.
- SHA-256 di `%LOCALAPPDATA%\AuraChat\aurachat.exe` installato:
  `ed4f53e05e1dae058bf61c183360be76ca2adad6c2dfef718112a99a85e8f6ed`.

Solo installazione locale: nessuna release pubblicata sull’updater e nessuna
distribuzione mobile.

### Super agents: sessioni, clienti e controlli — Windows 0.1.9 — 3 dicembre 2026

Aggiornata su questo PC la **0.1.8 alla 0.1.9**. Novità dei Super agents:
- tag `#progetto` nelle chat;
- anagrafica clienti aggiornata in automatico;
- chat di progetto seguite da un agente e revisione dei capi;
- controlli programmati una tantum o periodici, anche a un orario preciso;
- orario corrente sempre fornito al modello;
- immagine dell’avatar da URL;
- chat diretta divisa in sessioni giornaliere, con consumo per sessione e «Chiudi sessione».

Dettagli in [[Desktop gateway - Tauri]] e, per il telefono, in
[[Companion mobile - Flutter]].

Verifiche prima della build: suite Rust nativa 346 passati, 0 falliti, 18
ignorati; 62 suite UI desktop su 62; mobile `flutter analyze` pulito e 171 test.

Installer x64 e firma updater sono sul Desktop. Prima dell’aggiornamento è
stato terminato il processo dell’app. L’aggiornamento NSIS silenzioso è
terminato con codice `0`. Dopo l’aggiornamento:
- eseguibile e registro indicano `0.1.9`;
- `DirectML.dll` è presente;
- la finestra riaperta risponde.

- SHA-256 di `AuraChat_0.1.9_x64-setup.exe` (uguale alla ricevuta di build):
  `0a521b9a028806f2042a0942186d1ea5db00772278b6c3ec570a4ce01970bf8c`.
- SHA-256 di `%LOCALAPPDATA%\AuraChat\aurachat.exe` installato:
  `ba0ef307c384cf861a3ae6b8d47f1ae5c6e017194eb43aa8edd602739ec72f4b`.

Solo installazione locale: nessuna release pubblicata sull’updater. Le modifiche
mobile sono nel repository ma non distribuite sui telefoni.

### Clienti aggiunti a mano — Windows 0.1.10 — 3 dicembre 2026

Aggiornata su questo PC la **0.1.9 alla 0.1.10**. Novità: nella vista Clienti
dei Super agents il pulsante «Nuovo cliente» crea un cliente a mano con nome e
ruolo (`client_create`), poi ne apre il profilo. Dettagli in
[[Desktop gateway - Tauri]].

Verifiche prima della build: test Rust `super_agents` 40 passati; suite UI
`agents-clients`, `agents-org`, `agents-roster`, `agents-cards`,
`agents-settings`, `agents-sidebar`, `agents-project-tag` e `ui-smoke` passate.

Installer x64 e firma updater sono sul Desktop. Prima dell’aggiornamento è
stato terminato il processo dell’app. L’aggiornamento NSIS silenzioso è
terminato con codice `0`. Dopo l’aggiornamento:
- eseguibile e registro indicano `0.1.10`;
- `DirectML.dll` è presente;
- la finestra riaperta risponde.

- SHA-256 di `AuraChat_0.1.10_x64-setup.exe` (uguale alla ricevuta di build):
  `27064b816353a23b542ad5d11c20e5f57b3bdee5418c4bc9d84581cf4d0da5ed`.
- SHA-256 di `%LOCALAPPDATA%\AuraChat\aurachat.exe` installato:
  `a5a858174f1fc296359dea5e5d70cc0282fa984029adbc7e387843e22aa4dec6`.

Solo installazione locale: nessuna release pubblicata sull’updater.

### Estensione Chrome nell'app — 7 dicembre 2026

L'app incorpora l'estensione di `desktop/chrome-extension` e la riscrive a ogni
avvio nella sua cartella dati; un'estensione già caricata si ricarica da sola
quando la `version` del manifest cambia. Quindi a ogni modifica dell'estensione
va alzata la `version` in `desktop/chrome-extension/manifest.json`, altrimenti
i browser degli utenti restano sui file vecchi. Build firmata 0.3.0 con
l'estensione installata su questo PC con `install-prod.ps1 -SkipBuild`; la
release v0.3.0 pubblicata non è stata sostituita.

### Dettatura ovunque: Windows 0.3.2 pubblicata — 30 dicembre 2026

Release della dettatura con Ctrl+Spazio e della modalità nell'area di notifica
(vedi [[Desktop gateway - Tauri]]). Commit `8fdb21d` (funzione) e `ed1564a`
(versione 0.3.2), pubblicati su `main` e come release
[v0.3.2](https://github.com/Auralisys/aurachat/releases/tag/v0.3.2) con
installer, firma e `latest.json` per Windows. Il Mac si compila e si pubblica a
parte con lo script consueto.

**Ambiente di build.** Visual Studio 18 è stato rimosso e `vcvars64` non c'è
più. Le variabili si impostano a mano in PowerShell:
- MSVC Build Tools 2022 `14.44.35207` e Windows SDK `10.0.26100.0` in `PATH`,
  `INCLUDE`, `LIB`;
- Ninja (installato con pip nella cartella `Scripts` dell'utente),
  `CMAKE_GENERATOR=Ninja`, `CC`/`CXX=cl.exe`;
- `BINDGEN_EXTRA_CLANG_ARGS` con gli include di MSVC e UCRT;
- `CARGO_TARGET_DIR=C:\act` e `ORT_LIB_PATH` rimosso.

**Problemi incontrati.**
- La cache CMake di `whisper-rs-sys` puntava ancora a Visual Studio 18
  («Generator Ninja does not support instance»). Si risolve cancellando
  `C:\act\release\build\whisper-rs-sys-*\out\build` (lo stesso in `debug`).
- `install-prod.ps1` cerca l'installer in `$env:CARGO_TARGET_DIR\release`,
  altrimenti in `desktop\src-tauri\target\release`, dove resta un vecchio
  `AuraChat_0.1.6_x64-setup.exe`. Senza la variabile ha installato
  silenziosamente quella versione: impostare sempre `CARGO_TARGET_DIR=C:\act`
  e controllare il nome dell'installer stampato.
- L'aggiornamento NSIS con `/S /UPDATE /NS` è uscito con codice `2`; un `/S`
  semplice ha installato correttamente.
- `release.cjs --publish` rifiuta un albero Git sporco e richiede che
  l'impronta dei sorgenti coincida con la ricevuta di build
  (`C:\act\release\updater\build-receipt.json`). Il commit della versione va
  fatto dopo la build, senza altre modifiche.
- Push e pubblicazione vanno fatti con l'account Auralisys: togliere il
  `GH_TOKEN` della sessione, impostare `GH_TOKEN` con
  `gh auth token --user Auralisys`, poi
  `git -c credential.helper= -c "credential.helper=!gh auth git-credential" push origin main`
  e `node desktop\scripts\release.cjs --skip-build --publish`.
- In PowerShell 5.1 `Set-Content -Encoding UTF8` aggiunge il BOM: il messaggio
  di commit va scritto con `UTF8Encoding($false)`.

Verifiche: test di `release.cjs`, `release-publish.cjs` e `updates.cjs`
passati prima della pubblicazione. Il tag `v0.3.2` punta a `ed1564a`; la
release risulta «Latest».

- SHA-256 di `AuraChat_0.3.2_x64-setup.exe` (53.174.711 byte, uguale alla
  ricevuta di build):
  `8dcdfc9c5494ef40ea51049a169504e2020ded61909533439fd865c124409f92`.
- SHA-256 della firma `.sig`:
  `bb06341ebcad4aa65fd194de349b774b36e9c1bf9c5eea4a909849bc6102994c`.
- SHA-256 di `%LOCALAPPDATA%\AuraChat\aurachat.exe` installato (versione
  `0.3.2`):
  `ecf117937fa67fbe992e990d3bbd0cd2fa3bcc0ac44c1d0a68db5703b190a7e8`.

## Limiti

La firma dell'updater non sostituisce la firma del sistema operativo: su Windows
puo comparire SmartScreen ("Ulteriori informazioni →
Esegui comunque"), su macOS serve tasto destro → Apri al primo avvio. Firma
Authenticode, Developer ID e notarizzazione Apple non sono configurate.
Versionamento e pubblicazione seguono `desktop/RELEASING.md`; una reinstallazione
locale non incrementa la versione e non distribuisce un aggiornamento agli
altri dispositivi. Vedi [[Problemi noti]].
