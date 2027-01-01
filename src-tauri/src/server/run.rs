//! Il server acceso: avvio, giocatori, comandi, spegnimento e copie.
//!
//! Uno alla volta: due server insieme lascerebbero senza memoria il gioco.

use serde::Serialize;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

use super::link::Net;
use super::store::{Server, ServerStore};
use super::wire::{Card, Need};
use super::relay::{self, How, Relays};
use super::{invite, names, setup, skins, software};
use crate::minecraft::doctor::{self, Cure, Next};
use crate::minecraft::downloader::{Progress, Reporter, Tracker};
use crate::minecraft::session::{decode, explain, lock, LogBuffer, LogPage, Session, CANCELLED};
use crate::minecraft::{content, modrinth};
use crate::store::now_ms;
use crate::utils;

/// Senza nessuno dentro per tutto questo tempo, si spegne.
const EMPTY_LIMIT: Duration = Duration::from_secs(15 * 60);
/// Quanto aspettare che il server salvi e si chiuda, prima di forzarlo.
const STOP_LIMIT: Duration = Duration::from_secs(60);
const HOUR_MS: u64 = 60 * 60 * 1000;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Knock {
    pub key: String,
    pub name: String,
    /// Il nome è di un amico, ma arriva da un computer mai visto.
    pub moved: bool,
}

/// Cosa sta succedendo, come lo vede la pagina.
#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    /// "off", "preparing", "starting", "on" o "stopping".
    pub status: &'static str,
    pub id: String,
    pub since: u64,
    pub players: Vec<String>,
    /// Chi sta aspettando il permesso di entrare.
    pub knocks: Vec<Knock>,
    /// Il collegamento con gli amici: "", "opening", "ready" o "error".
    pub link: &'static str,
    /// Quando ha rallentato l'ultima volta.
    pub lag: u64,
    /// Terreno già preparato, da 0 a 100; -1 = non lo sta facendo.
    pub pregen: i8,
    /// Cose non gravi da dire (un'aggiunta che non esiste per quella versione…).
    pub problems: Vec<String>,
    /// Perché si è spento da solo, se è andata male.
    pub error: Option<String>,
    /// Che cosa ho aggiustato per farlo accendere.
    pub fixes: Vec<String>,
    /// Sta passando a un amico: il suo nome.
    pub passing: String,
    #[serde(skip)]
    pub port: u16,
}

pub struct Servers {
    store: Mutex<ServerStore>,
    live: Mutex<Live>,
    log: Mutex<LogBuffer>,
    progress: Arc<Mutex<Progress>>,
    cancel: tokio::sync::Notify,
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Option<Child>>,
    /// Lo sta spegnendo una persona (o noi): non è un errore.
    stopping: AtomicBool,
    /// Le mod che servono a chi entra.
    needs: Mutex<Vec<Need>>,
    /// Gli aggiustamenti fatti da quando si è premuto Accendi.
    cure: Mutex<Cure>,
    pub net: Net,
    pub relays: Relays,
}

impl Servers {
    pub fn new() -> Servers {
        Servers {
            store: Mutex::new(ServerStore::load()),
            live: Mutex::new(Live { status: "off", pregen: -1, ..Live::default() }),
            log: Mutex::default(),
            progress: Arc::default(),
            cancel: tokio::sync::Notify::new(),
            stdin: Mutex::default(),
            child: Mutex::default(),
            stopping: AtomicBool::new(false),
            needs: Mutex::default(),
            cure: Mutex::default(),
            net: Net::default(),
            relays: Relays::default(),
        }
    }

    pub fn store(&self) -> MutexGuard<'_, ServerStore> {
        lock(&self.store)
    }

    pub fn server(&self, id: &str) -> Result<Server, String> {
        self.store().get(id).cloned()
    }

    pub fn live(&self) -> Live {
        lock(&self.live).clone()
    }

    pub fn progress(&self) -> Progress {
        lock(&self.progress).clone()
    }

    pub fn is_off(&self) -> bool {
        lock(&self.live).status == "off"
    }

    pub fn is_using(&self, id: &str) -> bool {
        let l = lock(&self.live);
        l.status != "off" && l.id == id
    }

    /// Il server acceso e pronto a far entrare, con la sua porta.
    pub fn open(&self) -> Option<(Server, u16)> {
        let (id, port) = {
            let l = lock(&self.live);
            (l.status == "on").then(|| (l.id.clone(), l.port))?
        };
        Some((self.server(&id).ok()?, port))
    }

    pub fn log_page(&self, since: u64) -> LogPage {
        lock(&self.log).page(since)
    }

    fn note(&self, text: impl Into<String>) {
        lock(&self.log).push(false, format!("[NovaCraft] {}", text.into()));
    }

    pub fn needs(&self) -> Vec<Need> {
        lock(&self.needs).clone()
    }

    /// Cambia lo stato e lo racconta alla pagina.
    pub fn change(&self, app: &tauri::AppHandle, edit: impl FnOnce(&mut Live)) {
        let live = {
            let mut l = lock(&self.live);
            edit(&mut l);
            l.clone()
        };
        let _ = app.emit("server", live);
    }

    /// Scrive un comando nella console del server.
    pub fn command(&self, text: &str) -> Result<(), String> {
        let clean: String = text.trim().trim_start_matches('/').chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return Ok(());
        }
        match lock(&self.stdin).as_mut() {
            Some(input) => writeln!(input, "{}", clean).and_then(|_| input.flush()).map_err(|e| format!("Comando non riuscito: {}", e)),
            None => Err("Il server è spento".to_string()),
        }
    }

    pub fn cancel(&self) {
        self.cancel.notify_waiters();
    }

    /// Il biglietto da visita per chi entra.
    pub fn card(&self, server: &Server, host: &str) -> Card {
        Card {
            name: server.name.clone(),
            host: host.to_string(),
            biome: server.biome.clone(),
            seed: server.seed,
            version: server.version.clone(),
            loader: server.software().client_loader().id().into(),
            loader_version: server.loader_version.clone(),
            mods: self.needs(),
            pack: server.pack.clone(),
            players: self.live().players,
            max_players: server.rules.max_players,
            link: server.relay.as_ref().and_then(|_| invite::of(server, host).ok()).map(|i| i.code()),
            keeper: false,
        }
    }
}

/// Le mod che deve avere chi entra: quelle del server che servono anche a chi
/// gioca, più quelle solo per chi gioca. Le aggiunte dei preset restano fuori.
async fn find_needs(server: &Server) -> Vec<Need> {
    if server.software().client_loader() == crate::minecraft::loader::Loader::Vanilla {
        return Vec::new();
    }
    let dir = server.path();
    let mut out = Vec::new();
    for folder in ["mods", setup::CLIENT_MODS] {
        let hashes = content::hashes(&dir.join(folder)).await;
        let known = modrinth::identify(hashes.keys().cloned().collect()).await;
        for (sha1, file) in hashes {
            let from_preset = server.addons.iter().any(|(o, files)| o != "voice" && files.contains(&file));
            let info = known.get(&sha1);
            if !content::is_mod_file(&file) || from_preset || (folder == "mods" && info.is_some_and(|k| !k.client)) {
                continue;
            }
            let size = std::fs::metadata(dir.join(folder).join(&file)).map(|m| m.len()).unwrap_or(0);
            out.push(Need { url: info.map(|k| k.url.clone()), file, sha1, size });
        }
    }
    out.sort_by(|a, b| a.file.cmp(&b.file));
    out.dedup_by(|a, b| a.sha1 == b.sha1);
    out
}

/// Anche i nomi di chi ospita restano suoi, compresi quelli di prima: hanno tutti i comandi.
/// Quello di un amico invece non lo può prendere, o gli darebbe i suoi poteri.
pub fn own_name(app: &tauri::AppHandle, id: &str) -> Result<(), String> {
    let name = app.state::<Session>().store().settings.username.clone();
    let servers = app.state::<Servers>();
    let mut store = servers.store();
    let server = store.get_mut(id)?;
    let owners = names::owners(&server.names, &name);
    if !owners.is_empty() && !owners.contains(&names::HOST) {
        return Err(format!("Su questo server {} è un tuo amico: scegli un altro nome, in alto a destra", name));
    }
    names::claim(&mut server.names, &name, names::HOST);
    store.save()
}

/// Accende un server: prepara tutto, lo avvia e resta a guardarlo.
pub async fn start(app: tauri::AppHandle, id: String, how: How) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let server = servers.server(&id)?;
    if !servers.store().eula {
        return Err("Prima servono le regole di Minecraft per i server".to_string());
    }
    own_name(&app, &id)?;
    if server.version.is_empty() {
        return Err("Scegli prima una versione di Minecraft per questo server".to_string());
    }
    {
        let mut live = lock(&servers.live);
        if live.status != "off" {
            return Err("C'è già un server acceso: spegnilo prima di accenderne un altro".to_string());
        }
        *live = Live { status: "preparing", id: id.clone(), pregen: -1, ..Live::default() };
    }
    *lock(&servers.cure) = Cure::default();
    servers.stopping.store(false, Ordering::Relaxed);
    servers.change(&app, |_| {});
    // Se può passare di mano: la mia copia è l'ultima? E non lo sta già tenendo un altro?
    if let Err(e) = relay::take_turn(&app, &id, how).await {
        servers.change(&app, |l| *l = Live { status: "off", id, pregen: -1, ..Live::default() });
        return Err(e);
    }
    let server = servers.server(&server.id)?;
    get_ready(app.clone(), server).await
}

/// Prepara e avvia: la prima volta, e di nuovo dopo ogni aggiustamento.
async fn get_ready(app: tauri::AppHandle, server: Server) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let id = server.id.clone();
    let fixes = lock(&servers.cure).said.clone();
    servers.change(&app, |l| *l = Live { status: "preparing", id: id.clone(), pregen: -1, fixes, ..Live::default() });
    *lock(&servers.progress) = Progress { phase: "check", ..Default::default() };
    *lock(&servers.log) = LogBuffer::default();

    let tracker = Tracker::new();
    let reporter = Reporter::start(app.clone(), "server-progress", tracker.clone(), servers.progress.clone());
    let result = tokio::select! {
        r = prepare(&app, server, &tracker) => r,
        _ = servers.cancel.notified() => Err(CANCELLED.to_string()),
    };
    drop(reporter);
    if let Err(e) = result {
        servers.change(&app, |l| *l = Live { status: "off", id, pregen: -1, ..Live::default() });
        return Err(e);
    }
    Ok(())
}

async fn prepare(app: &tauri::AppHandle, server: Server, tracker: &Arc<Tracker>) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let ready = software::prepare(&server, tracker).await?;
    tracker.phase("finish");
    follow_island(app, &server).await;
    let (addons, problems) = setup::sync_addons(&server).await;
    let server = {
        let mut store = servers.store();
        let s = store.get_mut(&server.id)?;
        s.addons = addons;
        s.last_on = Some(now_ms());
        let copy = s.clone();
        store.save()?;
        copy
    };
    *lock(&servers.needs) = find_needs(&server).await;

    // Una porta libera qualsiasi: tanto da fuori non ci si arriva.
    let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
    let host = app.state::<Session>().store().settings.username.clone();
    setup::write_config(&server, port, &host)?;
    launch(app, &server, ready, port, problems)
}

/// Un server nato da un'isola ne segue gli aggiornamenti: se no, entrando, le mod
/// vecchie del server finirebbero accanto a quelle nuove dell'isola.
async fn follow_island(app: &tauri::AppHandle, server: &Server) {
    let island = app.state::<Session>().profile(&server.island).ok().filter(|p| !p.hidden && p.invite.is_empty()); // non quella nata per il server di un amico
    let Some(island) = island.filter(|p| p.version == server.version && p.loader == server.software().client_loader().id() && p.is_modded()) else { return };
    let (from, to) = (island.game_dir(), server.path());
    let done = tauri::async_runtime::spawn_blocking(move || setup::catch_up(&from, &to)).await.unwrap_or_default();
    if !done.is_empty() {
        app.state::<Servers>().note(format!("Aggiornate come nell'isola {}: {}", island.name, done.join(", ")));
    }
}

fn launch(
    app: &tauri::AppHandle,
    server: &Server,
    ready: software::Ready,
    port: u16,
    problems: Vec<String>,
) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let mods = if server.software().has_plugins() { 0 } else { modrinth::count_enabled_mods(&server.path()) };
    let ram_mb = match server.ram_mb {
        0 => software::auto_ram_mb(utils::system_ram_mb(), server.software(), mods),
        n => n,
    };
    servers.note(format!("Accendo {} ({} {}), {} MB di memoria", server.name, server.software().name(), server.version, ram_mb));
    let mut cmd = Command::new(&ready.java);
    cmd.args(software::memory_args(ram_mb))
        .args(&ready.args)
        .arg("nogui")
        .current_dir(server.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| format!("Impossibile accendere il server: {}", e))?;
    utils::die_together(&child);
    let mut readers = Vec::new();
    if let Some(out) = child.stdout.take() {
        readers.push(read_log(app.clone(), out, false));
    }
    if let Some(err) = child.stderr.take() {
        readers.push(read_log(app.clone(), err, true));
    }
    *lock(&servers.stdin) = child.stdin.take();
    *lock(&servers.child) = Some(child);
    servers.stopping.store(false, Ordering::Relaxed);
    servers.change(app, |l| {
        l.status = "starting";
        l.since = now_ms();
        l.port = port;
        l.problems = problems;
    });
    let (app, server) = (app.clone(), server.clone());
    thread::spawn(move || watch(app, server, readers));
    Ok(())
}

/// Per dare a qualcuno il personaggio di un altro un "ok" distratto non basta.
fn says_yes(said: &str, moved: bool) -> bool {
    let words: &[&str] = if moved { &["è lui", "é lui", "e lui", "e' lui", "è lei", "é lei", "e lei", "e' lei"] } else { &["si", "sì", "sí", "ok"] };
    words.contains(&said.trim().to_lowercase().as_str())
}

// ---------- Capire cosa scrive il server ----------

#[derive(Debug, PartialEq)]
pub enum Event<'a> {
    Ready,
    Joined(&'a str),
    Left(&'a str),
    Lag,
    Pregen(i8),
    /// Chi ha scritto e cosa.
    Chat(&'a str, &'a str),
}

/// Ogni programma scrive data e provenienza a modo suo, ma la frase è sempre
/// quella. I messaggi in chat cominciano con `<nome>`, quindi non ingannano.
pub fn understand(line: &str) -> Option<Event<'_>> {
    let text = line.split_once("]: ").map_or(line, |(_, t)| t).trim();
    // Da Minecraft 26.3 gli annunci del server sono scritti così.
    let text = text.strip_prefix("System chat: ").unwrap_or(text);
    let name = |t: &'static str| text.strip_suffix(t).filter(|n| !n.is_empty() && n.len() <= 16 && !n.contains(' '));
    if text.starts_with("Done (") && text.contains("For help") {
        return Some(Event::Ready);
    }
    if let Some((who, said)) = text.trim_start_matches("[Not Secure] ").strip_prefix('<').and_then(|t| t.split_once("> ")) {
        return Some(Event::Chat(who, said.trim()));
    }
    if text.starts_with("Can't keep up!") {
        return Some(Event::Lag);
    }
    if let Some(n) = name(" joined the game") {
        return Some(Event::Joined(n));
    }
    if let Some(n) = name(" left the game") {
        return Some(Event::Left(n));
    }
    if text.contains("[Chunky]") || line.contains("Chunky") {
        if text.contains("Task finished") {
            return Some(Event::Pregen(100));
        }
        let percent = text.split_once('(')?.1.split_once('%')?.0.replace(',', ".");
        return percent.parse::<f32>().ok().map(|p| Event::Pregen(p.clamp(0.0, 99.0) as i8));
    }
    None
}

fn read_log<R: Read + Send + 'static>(app: tauri::AppHandle, stream: R, err: bool) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let servers = app.state::<Servers>();
        let mut reader = BufReader::new(stream);
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match reader.read_until(b'\n', &mut raw) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = decode(&raw);
            let line = line.trim_end_matches(['\r', '\n']).trim_start_matches("> ").to_string();
            if line.trim().is_empty() || line == ">" {
                continue;
            }
            if let Some(event) = understand(&line) {
                react(&app, event);
            } else if line.contains("Saved the game") || line.contains("Saved the world") {
                servers.relays.world_saved();
            }
            lock(&servers.log).push(err, line);
        }
    })
}

fn react(app: &tauri::AppHandle, event: Event) {
    let servers = app.state::<Servers>();
    match event {
        Event::Ready => {
            if servers.live().status != "starting" {
                return;
            }
            servers.change(app, |l| {
                l.status = "on";
                l.since = now_ms();
                l.link = "opening";
            });
            let handle = app.clone();
            tauri::async_runtime::spawn(async move { super::link::host(handle).await });
            if let Ok(server) = servers.server(&servers.live().id) {
                for command in setup::rule_commands(&server) {
                    let _ = servers.command(&command);
                }
            }
            pregenerate(&servers);
            // La prima copia per i custodi parte subito, le altre ogni tanto (`watch`).
            let (handle, id) = (app.clone(), servers.live().id);
            thread::spawn(move || {
                if let Err(e) = relay::snapshot(&handle, &id) {
                    eprintln!("[NovaCraft] copia per i custodi: {}", e);
                }
            });
        }
        Event::Joined(name) => {
            let name = name.to_string();
            let (handle, who) = (app.clone(), name.clone());
            tauri::async_runtime::spawn(async move { dress(&handle, &who).await });
            servers.change(app, |l| {
                if !l.players.contains(&name) {
                    l.players.push(name);
                }
            });
            // Il terreno si prepara quando non c'è nessuno, per non rallentare chi gioca.
            if (0..100).contains(&servers.live().pregen) {
                let _ = servers.command("chunky pause");
            }
        }
        Event::Left(name) => {
            servers.change(app, |l| l.players.retain(|p| p != name));
            let live = servers.live();
            if live.players.is_empty() && (0..100).contains(&live.pregen) {
                let _ = servers.command("chunky continue");
            }
        }
        Event::Lag => servers.change(app, |l| l.lag = now_ms()),
        // Chi ospita sta giocando e risponde da lì a chi bussa.
        Event::Chat(who, said) => {
            let Some(knock) = servers.live().knocks.first().cloned() else { return };
            let host = app.state::<Session>().store().settings.username.clone();
            let yes = says_yes(said, knock.moved);
            if who == host && (yes || said.eq_ignore_ascii_case("no")) {
                servers.net.answer(&knock.key, yes);
            }
        }
        Event::Pregen(p) => {
            servers.change(app, |l| l.pregen = if p == 100 { -1 } else { p });
            if p == 100 {
                let id = servers.live().id;
                let mut store = servers.store();
                if let Ok(s) = store.get_mut(&id) {
                    s.pregenerated = true;
                }
                let _ = store.save();
            }
        }
    }
}

/// Fa mettere a chi è entrato la skin giusta, dove ci pensa un'aggiunta del server.
async fn dress(app: &tauri::AppHandle, name: &str) {
    let servers = app.state::<Servers>();
    let Ok(server) = servers.server(&servers.live().id) else { return };
    let host = app.state::<Session>().store().settings.username.clone();
    let custom = skins::is_custom(&server, &host, name).await;
    if let Some(command) = skins::on_join(&server, name, custom) {
        let _ = servers.command(&command);
    }
}

fn pregenerate(servers: &Servers) {
    let Ok(server) = servers.server(&servers.live().id) else { return };
    let has_chunky = server.addons.iter().any(|(o, f)| o == "pregen" && !f.is_empty());
    if server.options.pregen && has_chunky && !server.pregenerated {
        for command in ["chunky quiet 5", "chunky radius 600", "chunky start"] {
            let _ = servers.command(command);
        }
    }
}

/// Segue il server fino alla fine, in un thread quasi sempre addormentato.
fn watch(app: tauri::AppHandle, server: Server, readers: Vec<thread::JoinHandle<()>>) {
    let servers = app.state::<Servers>();
    let started = now_ms();
    let mut empty_since = Instant::now();
    let mut asked_to_stop: Option<Instant> = None;
    let mut played = false;
    let mut last_copy = Instant::now();
    let copying = Arc::new(AtomicBool::new(false));

    let code = loop {
        thread::sleep(Duration::from_millis(400));
        let status = match lock(&servers.child).as_mut() {
            Some(child) => child.try_wait(),
            None => break None,
        };
        match status {
            Ok(None) => {}
            Ok(Some(s)) => break s.code(),
            Err(_) => break None,
        }
        let live = servers.live();
        // Il registro può cambiare parole da una versione all'altra: chi sta
        // giocando attraverso il ponte conta comunque, per non spegnergli il server.
        let someone = !live.players.is_empty() || super::link::someone_plays();
        if someone || live.status != "on" {
            empty_since = Instant::now();
            played |= someone;
        }
        // Una copia ogni tanto per chi potrebbe prendere il testimone, mentre qualcuno gioca.
        if someone && live.status == "on" && last_copy.elapsed() > relay::EVERY && !copying.swap(true, Ordering::Relaxed) {
            last_copy = Instant::now();
            let (app, id, copying) = (app.clone(), server.id.clone(), copying.clone());
            thread::spawn(move || {
                if let Err(e) = relay::snapshot(&app, &id) {
                    eprintln!("[NovaCraft] copia per i custodi: {}", e);
                }
                copying.store(false, Ordering::Relaxed);
            });
        }
        let options = servers.server(&server.id).map(|s| s.options).unwrap_or_default();
        // Preparare il terreno è un lavoro: finché dura, non è "vuoto".
        if options.auto_stop && live.pregen < 0 && empty_since.elapsed() > EMPTY_LIMIT && live.status == "on" {
            servers.note("Nessuno dentro da un quarto d'ora: mi spengo.");
            let _ = stop(&app);
        }
        if live.status == "stopping" {
            let since = *asked_to_stop.get_or_insert_with(Instant::now);
            if since.elapsed() > STOP_LIMIT {
                if let Some(child) = lock(&servers.child).as_mut() {
                    let _ = child.kill();
                }
            }
        }
        if options.backups && live.status == "on" && now_ms().saturating_sub(last_backup(&servers, &server.id).max(started)) > 24 * HOUR_MS {
            live_backup(&servers, &server.id);
        }
    };
    for r in readers {
        let _ = r.join();
    }
    *lock(&servers.stdin) = None;
    *lock(&servers.child) = None;
    servers.net.stop_hosting();
    // Lo tengo ancora un attimo in "si sta spegnendo": arriva l'ultima copia a chi serve.
    relay::after_stop(&app, &server.id);

    let asked = || servers.stopping.load(Ordering::Relaxed);
    if !asked() && code != Some(0) && servers.live().status == "starting" && mend(&app, &server) {
        return; // è già ripartito, e ha chi lo guarda
    }
    let wanted = asked(); // anche mentre lo si aggiustava
    let fixes = {
        let mut cure = std::mem::take(&mut *lock(&servers.cure));
        if !wanted && code != Some(0) {
            cure.take_back(&server.path());
        }
        cure.said
    };
    let error = (!wanted && code != Some(0)).then(|| {
        let log = lock(&servers.log);
        let tail: Vec<&str> = log.tail(400).iter().map(|l| l.text.as_str()).collect();
        why(&tail)
    });
    servers.note(format!("Server spento (codice {})", code.map_or("?".into(), |c| c.to_string())));

    // Una copia quando si spegne: è il momento migliore, perché il mondo è fermo.
    if let Ok(s) = servers.server(&server.id) {
        if s.options.backups && played && now_ms().saturating_sub(s.last_backup.unwrap_or(0)) > 12 * HOUR_MS {
            make_backup(&servers, &s.id);
        }
    }
    servers.change(&app, |l| *l = Live { status: "off", id: server.id.clone(), pregen: -1, error, fixes, ..Live::default() });

    // Finestra chiusa e nessun gioco aperto: il launcher era rimasto acceso solo per il server.
    super::tray::hide(&app);
    if app.get_webview_window("main").is_none() && !app.state::<Session>().is_running() {
        app.exit(0);
    }
}

/// Non si è acceso: chiama il dottore e, se ha trovato qualcosa da fare, riprova.
fn mend(app: &tauri::AppHandle, server: &Server) -> bool {
    let servers = app.state::<Servers>();
    let loader = server.software().client_loader();
    if loader == crate::minecraft::loader::Loader::Vanilla || !app.state::<Session>().store().settings.auto_fix {
        return false;
    }
    let mut cure = lock(&servers.cure).clone();
    let dir = server.path();
    let ram_mb = match server.ram_mb {
        0 => software::auto_ram_mb(utils::system_ram_mb(), server.software(), modrinth::count_enabled_mods(&dir)),
        n => n,
    };
    let case = doctor::Case {
        dir: &dir,
        loader,
        version: &server.version,
        log: lock(&servers.log).tail(2000).iter().map(|l| l.text.clone()).collect(),
        report: newest_report(&dir, servers.live().since),
        playing: false,
        server: true,
        ram_mb,
        system_ram_mb: utils::system_ram_mb(),
        pinned: !server.loader_version.is_empty(),
    };
    let next = tauri::async_runtime::block_on(async {
        tokio::select! {
            next = doctor::treat(&case, &mut cure) => next,
            _ = servers.cancel.notified() => None,
        }
    });
    let removed = cure.removed;
    *lock(&servers.cure) = cure;
    let Some(next) = next.filter(|_| !servers.stopping.load(Ordering::Relaxed)) else { return false };
    if removed && dir.join(setup::WORLD).is_dir() {
        // Senza una mod il mondo perderebbe i suoi blocchi: se non si può copiare, non si rischia.
        if let Err(e) = setup::backup(server, &now_ms().to_string()) {
            servers.note(e);
            return false;
        }
    }
    let server = {
        let mut store = servers.store();
        let Ok(s) = store.get_mut(&server.id) else { return false };
        match next {
            Next::Ram(mb) => s.ram_mb = mb,
            Next::Unpin => s.loader_version.clear(),
            Next::Again | Next::Repair => {}
        }
        let copy = s.clone();
        let _ = store.save();
        copy
    };
    tauri::async_runtime::block_on(get_ready(app.clone(), server)).is_ok()
}

/// Il rapporto che il server ha scritto cadendo, se ne ha scritto uno.
fn newest_report(dir: &std::path::Path, since: u64) -> Option<String> {
    let newest = std::fs::read_dir(dir.join("crash-reports"))
        .ok()?
        .flatten()
        .filter_map(|e| Some((utils::modified_ms(&e.metadata().ok()?), e.path())))
        .filter(|(t, _)| *t >= since)
        .max_by_key(|(t, _)| *t)?;
    std::fs::read(newest.1).ok().map(|d| decode(&d))
}

/// Perché si è spento da solo, in parole semplici.
fn why(lines: &[&str]) -> String {
    let has = |t: &str| lines.iter().any(|l| l.contains(t));
    if has("FAILED TO BIND TO PORT") {
        return "Un altro programma sta usando la sua porta. Riprova ad accenderlo.".into();
    }
    if has("session.lock") || has("already locked") {
        return "Il suo mondo è già aperto da un altro programma. Chiudilo e riprova.".into();
    }
    if has("downgrade") || has("Server attempted to load chunk saved with newer version") {
        return "Il mondo è di una versione di Minecraft più nuova di quella del server.".into();
    }
    match explain(lines.iter().copied(), false) {
        ("memory", _) => "È finita la memoria: dagliene di più nelle opzioni del server.".into(),
        ("missing-mod", d) => format!("Manca una mod: {}", d),
        ("wrong-version", d) => format!("Due mod vogliono versioni diverse: {}", d),
        ("bad-mods", d) => format!("Una mod non va d'accordo con le altre: {}", d),
        _ => lines
            .iter()
            .rev()
            .find(|l| l.contains("Exception") || l.contains("ERROR") || l.contains("Error"))
            .map_or("Non riconosco il motivo: guarda la console del server.".into(), |l| {
                l.trim().chars().take(240).collect()
            }),
    }
}

/// Chiede al server di salvare e chiudersi.
pub fn stop(app: &tauri::AppHandle) -> Result<(), String> {
    let servers = app.state::<Servers>();
    match servers.live().status {
        "off" | "stopping" => return Ok(()),
        "preparing" => {
            servers.stopping.store(true, Ordering::Relaxed);
            servers.cancel();
            return Ok(());
        }
        _ => {}
    }
    servers.stopping.store(true, Ordering::Relaxed);
    servers.change(app, |l| {
        l.status = "stopping";
        l.knocks.clear();
    });
    if lock(&servers.child).is_none() {
        servers.cancel(); // era caduto e lo stavo aggiustando: basta smettere
        return Ok(());
    }
    servers.command("stop")
}

fn last_backup(servers: &Servers, id: &str) -> u64 {
    servers.server(id).ok().and_then(|s| s.last_backup).unwrap_or(0)
}

/// Copia a server acceso: gli si chiede di non scrivere mentre si copia.
fn live_backup(servers: &Servers, id: &str) {
    let _ = servers.command("save-off");
    let _ = servers.command("save-all flush");
    thread::sleep(Duration::from_secs(6));
    make_backup(servers, id);
    let _ = servers.command("save-on");
}

fn make_backup(servers: &Servers, id: &str) {
    let Ok(server) = servers.server(id) else { return };
    match setup::backup(&server, &now_ms().to_string()) {
        Ok(_) => {
            let mut store = servers.store();
            if let Ok(s) = store.get_mut(id) {
                s.last_backup = Some(now_ms());
            }
            let _ = store.save();
            servers.note("Copia del mondo fatta.");
        }
        Err(e) => servers.note(e),
    }
}

/// Il pulsante "Fai una copia adesso".
pub fn backup_now(app: &tauri::AppHandle, id: &str) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let before = last_backup(&servers, id);
    if servers.is_using(id) {
        live_backup(&servers, id);
    } else {
        make_backup(&servers, id);
    }
    if last_backup(&servers, id) > before {
        Ok(())
    } else {
        Err("Copia non riuscita: c'è già un mondo su questo server?".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_every_software() {
        for line in [
            "[12:00:01 INFO]: Done (5.123s)! For help, type \"help\"",
            "[12:00:01] [Server thread/INFO]: Done (5.123s)! For help, type \"help\" or \"?\"",
            "[12:00:01] [Server thread/INFO] [minecraft/DedicatedServer]: Done (3.2s)! For help, type \"help\"",
            "[28dic2026 12:00:01.123] [Server thread/INFO] [net.minecraft.server.dedicated.DedicatedServer/]: Done (9.1s)! For help, type \"help\"",
        ] {
            assert_eq!(understand(line), Some(Event::Ready), "{}", line);
        }
        assert_eq!(understand("[12:00:01 INFO]: Ricky joined the game"), Some(Event::Joined("Ricky")));
        assert_eq!(understand("[12:00:01] [Server thread/INFO]: Ricky left the game"), Some(Event::Left("Ricky")));
        assert_eq!(understand("[12:00:01 INFO]: System chat: Ricky joined the game"), Some(Event::Joined("Ricky")));
        assert_eq!(understand("[12:00:01] [Server thread/INFO]: System chat: Ricky left the game"), Some(Event::Left("Ricky")));
        assert_eq!(understand("[12:00:01] [Server thread/WARN]: Can't keep up! Is the server overloaded?"), Some(Event::Lag));
        assert_eq!(understand("[12:00:01 INFO]: [Chunky] Task running for world. Processed: 300 chunks (12.50%), ETA: 0:01:00"), Some(Event::Pregen(12)));
        assert_eq!(understand("[12:00:01 INFO]: [Chunky] Task finished for world. Processed: 5625 chunks"), Some(Event::Pregen(100)));
        assert_eq!(understand("[12:00:01 INFO]: [Not Secure] <CR7> sì"), Some(Event::Chat("CR7", "sì")));
        // La chat non può far credere cose false
        for line in [
            "[12:00:01 INFO]: <Teo> Ricky left the game",
            "[12:00:01 INFO]: [Not Secure] <Teo> Done (1s)! For help",
            "[12:00:01 INFO]: <Teo> Done (1s)! For help",
            "[12:00:01 INFO]: [Not Secure] <Teo> System chat: Ricky left the game",
        ] {
            assert!(matches!(understand(line), Some(Event::Chat("Teo", _))), "{}", line);
        }
    }

    #[test]
    fn a_body_needs_a_clear_yes() {
        assert!(says_yes("Sì", false) && says_yes("ok", false) && !says_yes("no", false));
        assert!(says_yes("È lui", true) && says_yes(" e lei ", true));
        assert!(!says_yes("si", true) && !says_yes("ok", true) && !says_yes("è lui", false));
    }

    #[test]
    fn says_why_it_stopped() {
        assert!(why(&["x", "**** FAILED TO BIND TO PORT!"]).contains("porta"));
        assert!(why(&["java.lang.OutOfMemoryError: Java heap space"]).contains("memoria"));
        assert!(why(&["tutto bene"]).contains("console"));
    }
}
