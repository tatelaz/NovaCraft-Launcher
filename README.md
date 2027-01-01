# NovaCraft Launcher

Un launcher per Minecraft in cui **ogni profilo è un'isola**: un piccolo mondo voxel fluttuante, generato al momento, col tuo personaggio sopra e un cielo che segue l'ora vera.

Backend in Rust con **Tauri v2**, interfaccia in HTML/CSS/JavaScript senza framework.

## Cosa sa fare

- **Isole**: ognuna ha la sua versione di Minecraft, le sue mod, i suoi mondi e il suo aspetto (8 ambienti, forme infinite). Mentre il gioco si scarica, l'isola si costruisce blocco per blocco.
- **La tua isola è il tuo mondo**: in Mondi, **Isola** prende il pezzo di mondo dove hai passato più tempo e lo fa galleggiare in Home (mondi dalla 1.18). Dopo ogni partita si aggiorna da sola.
- **Costruisci sull'isola**: un centinaio di blocchi, alberi e casette già pronti, e l'isola si allarga fino a 45×45. Si gira trascinando, ci si avvicina con la rotella, Ctrl+Z annulla.
- **Mappa del mondo** vista dall'alto, senza aprire il gioco. Cliccando un punto lo si può far diventare l'isola.
- Scarica e avvia qualsiasi versione di Minecraft, anche **senza internet** se è già installata. Il Java giusto arriva da solo.
- **Continua**: entra direttamente nell'ultimo mondo giocato (dalla 1.20).
- **Porta i tuoi mondi**: dal Minecraft ufficiale o da un'altra isola con un clic, oppure trascinando la cartella o lo zip. Dai tre puntini di un mondo se ne fa uno zip da mandare, o lo si elimina.
- **Cambi versione e le mod ti seguono**: ognuna passa a quella giusta per il nuovo Minecraft (o per il nuovo tipo di mod). Quelle che lì non esistono si spengono, e tornano se l'isola cambia ancora.
- **Fabric, Forge, NeoForge e Quilt**: si sceglie nel pannello dell'isola e si installano da soli. Forge va dalla 1.7.10 a oggi (più la 1.6.4), NeoForge dalla 1.20.1, Fabric e Quilt dalla 1.14.
- **Mod, shader, texture e modpack** da Modrinth, con dipendenze, aggiornamenti e raccolte pronte ("Più fluido", "Più bello", "Più comodo"). La ricerca mostra solo ciò che funziona su quell'isola; se non ha ancora un tipo di mod, lo decide la prima che aggiungi.
- **Trascina e rilascia**: mod, shader, texture, mondi in zip, modpack `.mrpack` e skin finiscono al posto giusto da soli.
- **Copie dei mondi da sole**, dopo ogni partita: si salva solo ciò che è cambiato, e si torna indietro con un clic. **Foto**: galleria degli screenshot.
- **Impostazioni uguali su ogni isola**: lingua, comandi, volume e visuale si cambiano una volta in gioco e valgono ovunque.
- **Skin** dell'account col nome scelto oppure caricata da te (PNG, ma vanno bene anche JPEG e WebP), visibile nel launcher e in gioco.
- **Se il gioco non parte lo aggiusta da solo**: aggiunge la mod che manca, cambia versione a quelle che litigano, dà più memoria, spegne quella che fa cadere tutto, e riprova finché va ([come](#il-dottore)). Se non ci riesce rimette tutto com'era e spiega la causa in parole semplici.
- **Server per gli amici in un clic**, gratis e senza toccare il router ([come funziona](#i-server)).
- **Segnalazioni dal launcher**: in Impostazioni o nella finestra di un crash, senza account e senza aprire siti ([cosa viene inviato](#segnalazioni)).
- Tutto ciò che si elimina si può annullare. Le isole tolte si ritrovano in Impostazioni, dove si vede anche quanto occupano e si svuota il cestino.
- **Si aggiorna da solo**: quando esce una versione nuova la installa all'avvio in pochi secondi e racconta le novità.
- Chi arriva dal **vecchio NovaCraft** ritrova profili, mondi, mod, foto e nome: basta installare quello nuovo sopra.

> Il gioco parte senza accesso Microsoft: i server "premium" (online-mode) non sono ancora supportati.

## I server

Scheda **Server** → **Crea server** → **Accendi**. In circa mezzo minuto è pronto, col link da mandare agli amici.

- **Che server**: normale (Paper), con i plugin, uguale a una tua isola (stessa versione e mod), oppure da un modpack di Modrinth. Chi vuole sceglie il programma: Vanilla, Paper, Purpur, Fabric, Quilt, Forge, NeoForge.
- **Il link**: chi lo apre vede l'isola e il pulsante **Entra**. NovaCraft gli prepara versione e mod uguali e lo porta dentro, senza indirizzi da scrivere. Serve NovaCraft anche a lui: la pagina gli dice dove scaricarlo.
- **Chi entra lo decidi tu**: la prima volta l'amico "bussa" e tu dici sì o no, dal launcher o scrivendo `si` nella chat del gioco. Un nome approvato vale solo da quel launcher, anche dopo che l'amico lo ha cambiato: nessuno può prendersi il personaggio di un altro. Se un amico cambia computer, il launcher ti chiede se è davvero lui.
- **Preset** (interruttori): approva chi entra, annulla i danni, anti-trucchi, meno lag, prepara il terreno, spegniti da solo, case e teletrasporti, chat vocale, skin, copie di sicurezza. Ogni tipo di server mostra solo quelli che funzionano lì.
- **Mod e plugin** si aggiungono come nelle isole; le mod arrivano da sole anche agli amici. Quelle che non stanno su Modrinth passano dal computer di chi ospita, e l'amico deve dire di fidarsi.
- **Copie del mondo** ogni giorno (le ultime 7), da ripristinare con un clic.
- **Può passare di mano**: in Amici si affida il server a chi ci si fida. Quando vai via glielo passi con un clic e la partita continua sul suo computer ([la staffetta](#la-staffetta)).

Cose da sapere:

- Il server gira **sul tuo computer**: è acceso finché lo è lui. Uno alla volta. Se chiudi la finestra resta acceso vicino all'orologio.
- Il collegamento è diretto e cifrato ([iroh](https://www.iroh.computer/), gratis e senza account). Quando le due reti non si lasciano collegare passa da un ripetitore pubblico: funziona, ma più lento.
- Le **skin** se le scambiano i launcher quando si entra, anche quelle caricate a mano: non serve un account né una mod. Chi arriva per la prima volta mentre stai già giocando lo vedi con la sua dal tuo prossimo ingresso (subito, se il server ha l'aggiunta per le skin e il nome è di un account).
- Il server ascolta solo su `127.0.0.1`: da internet non si vede e non si aprono porte.

### La staffetta

Un server affidato a uno o più amici ("custodi") può essere ospitato da chiunque di loro, uno alla volta, con lo stesso link.

- **Le copie viaggiano da sole**: appena si accende, ogni 8 minuti di gioco e quando si spegne. Passano solo i pezzi cambiati, controllati uno per uno.
- **Passaggio al volo** (Minecraft dalla 1.20.5): chi è dentro resta sulla schermata di caricamento e si ritrova nello stesso posto. Prima della 1.20.5 bisogna chiudere il gioco e premere di nuovo Entra.
- **Chi ha l'ultima versione** si sa sempre: chi spegne lascia un biglietto pubblico con due numeri (turno e copia) accanto alla chiave del server. Se la tua copia è indietro il launcher te lo dice, prima di accendere.
- **Non si perde niente**: quando arriva una copia più nuova, quella di prima resta nella cartella `staffetta` del server.
- Un custode ha tutti i comandi e riceve anche le mod: va scelto fra le persone di cui ci si fida, e deve dire di sì. Togliendolo, la chiave e il link cambiano.
- Non si può dividere un mondo solo fra più computer insieme: ogni blocco dovrebbe aspettare internet, e andrebbe più piano per tutti.

La paginetta del link è in `docs/` (GitHub Pages). L'invito sta dopo il `#`, che il browser non manda a nessun sito.

## Il dottore

Quando il gioco (o un server) cade, `doctor.rs` legge il registro e il rapporto del crash e prova una cura per volta:

1. memoria finita o troppa: la cambia;
2. una mod che manca o due che non vanno d'accordo: la aggiunge da Modrinth o cambia versione, e solo se non si può la spegne (con quelle che senza non partono);
3. la stessa mod due volte, o un file di impostazioni rovinato;
4. la mod da cui è partito l'errore, trovata dal nome o dalla classe scritta nell'errore;
5. i file di Minecraft, ricontrollati tutti;
6. la mod arrivata dopo l'ultima volta che funzionava.

Al massimo 8 tentativi, tutti raccontati e annullati se non bastano. Prima di spegnere una mod fa una copia dei mondi, a chi stava già giocando non ne spegne nessuna, e senza internet non tocca niente. Si disattiva in Impostazioni.

## Segnalazioni

Problemi, idee e crash arrivano a chi fa NovaCraft con un pulsante. Non parte niente da solo, a meno che chi gioca accenda "Segnala i crash da solo".

- **Cosa parte**: il messaggio, le versioni di NovaCraft, Windows e Minecraft, l'elenco delle mod e le ultime righe del registro. "Guarda cosa viene inviato" lo mostra prima.
- **Cosa viene tolto prima di partire**: nomi dei giocatori, nome utente del computer, indirizzi, email, chat, chiavi di accesso e inviti.
- Senza internet la segnalazione aspetta e parte appena torna.
- Arrivano su un modulo di Netlify (`segnalazioni/`), leggibile solo da chi gestisce il progetto. Come ogni sito, Netlify vede anche l'indirizzo internet di chi invia.

## Windows 10

Funziona. NovaCraft usa WebView2, il componente di Microsoft che disegna la finestra: su alcuni Windows 10 manca, e **l'installer (Setup) lo aggiunge da solo**. Per questo agli amici conviene sempre dare il Setup e non il solo `.exe`.

## Perché è leggero

- Quando Minecraft si apre, la finestra del launcher **si chiude del tutto** e libera la memoria; torna da sola alla fine della partita. (Si può disattivare nelle Impostazioni.)
- L'isola è disegnata da un motore 3D scritto apposta, senza librerie: luci e ombre si calcolano una volta sola, e quando non la guardi non si disegna niente.
- I download vanno dritti sul disco, e al secondo avvio non si riscarica e non si ricontrolla nulla di inutile.

## Avvio per lo sviluppo

Servono [Node.js](https://nodejs.org/) e [Rust](https://rustup.rs/).

- Doppio clic su `avvia.bat`, oppure:

```bash
npm install
npm run tauri dev
```

Con `npm run dev` l'interfaccia si apre anche in un normale browser, con dati finti (`src/js/mock.js`).

I test del backend: `cargo test --lib` dentro `src-tauri`. In `src/minecraft/prova.rs` c'è anche un banco di prova che avvia il gioco vero con ogni caricatore di mod, e accende server veri controllando che un nome mai visto riesca a entrarci; lavora in una cartella a parte.

## Creare l'eseguibile

- Doppio clic su `compila-release.bat`: i file pronti finiscono in `NovaCraft-Release\`.
- La versione per Mac viene compilata da GitHub Actions a ogni push su `main`.

## Pubblicare un aggiornamento

Doppio clic su `pubblica-aggiornamento.bat`: chiede numero di versione e novità, compila, firma, e dopo la tua conferma pubblica su GitHub (gratis). Da quel momento ogni launcher installato si aggiorna alla prossima apertura.

- Link sempre valido da dare agli amici: `https://github.com/tatelaz/NovaCraft-Launcher/releases/latest/download/NovaCraft-Launcher-Setup.exe`
- Gli aggiornamenti sono firmati con la chiave in `%USERPROFILE%\.tauri\novacraft.key`. **Fanne una copia e non darla a nessuno**: senza, i launcher già installati rifiutano gli aggiornamenti; con quella, chiunque potrebbe pubblicarne di falsi.
- L'aggiornamento automatico per ora riguarda Windows.

## Dove salva i file

Tutto in `%APPDATA%\NovaCraft` (Windows) o `~/Library/Application Support/NovaCraft` (Mac):

- `launcher.json`: impostazioni e isole; `impostazioni-comuni.json`: lingua, comandi e volume in comune;
- `isole\`: il terreno di ogni isola, se l'hai costruito o preso da un mondo;
- `versions`, `libraries`, `assets`, `runtimes`: file di gioco in comune;
- `instances\`: una cartella per ogni isola (quella principale usa la cartella base);
- `servers\`: una cartella per ogni server, con mondo e copie; `servers.json` l'elenco e chi può entrare; `server-files` i programmi in comune;
- `identity.key`: la carta d'identità di questo launcher per entrare nei server degli amici. Non va data a nessuno;
- `launcher-trash`: ciò che hai eliminato negli ultimi 30 giorni;
- `launcher-cache`: file temporanei, si può cancellare.

## Com'è fatto

| Dove | Cosa |
| --- | --- |
| `src/js/world/` | generatore delle isole, motore 3D, personaggio, cielo; `blocks.js` (i blocchi di Minecraft), `lands.js` (isole costruite o prese da un mondo) |
| `src/js/views/` | le schermate |
| `src/js/scene.js` | decide quando disegnare (e quando no) |
| `src-tauri/src/store.rs` | impostazioni e isole |
| `src-tauri/src/update.rs` | aggiornamenti automatici |
| `src-tauri/src/minecraft/session.rs` | la partita: avvio, log, chiusura, ore giocate |
| `src-tauri/src/minecraft/doctor.rs` | aggiusta da solo i crash; `needs.rs` legge che cosa vogliono le mod |
| `src-tauri/src/minecraft/anvil.rs` | legge i mondi: dov'è casa, il pezzo per l'isola, la mappa |
| `src-tauri/src/copies.rs` | le copie a pezzi, di mondi e server |
| `src-tauri/src/minecraft/worlds.rs` | elenco dei mondi, e come si portano da un posto all'altro |
| `src-tauri/src/minecraft/modrinth.rs` | cerca, installa e aggiorna le mod; `follow_version` le porta su un altro Minecraft |
| `src-tauri/src/minecraft/install.rs` | controllo e download dei file |
| `src-tauri/src/minecraft/loader.rs` | i caricatori di mod: `fabric.rs` (con Quilt) e `forge.rs` (con NeoForge) |
| `src-tauri/src/server/` | i server: `software.rs` (i programmi), `setup.rs` (preset, mod, copie), `run.rs` (accensione e registro), `link.rs` e `visit.rs` (il ponte: chi ospita e chi entra), `invite.rs` (il link), `relay.rs` (la staffetta) |
| `src-tauri/src/report.rs` | le segnalazioni: cosa parte e cosa si toglie prima |
| `docs/` | la pagina che si apre col link di invito |
