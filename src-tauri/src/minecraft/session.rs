//! La partita in corso: preparazione, avvio, log, chiusura e ore giocate.
//!
//! Vive nel backend e non nella pagina, perché mentre si gioca la finestra del
//! launcher può sparire del tutto per lasciare la memoria a Minecraft.

use serde::Serialize;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use tauri::{Emitter, Manager};

use super::downloader::{Progress, Reporter, Tracker};
use super::install::{self, Ready};
use super::launch::{self, LaunchSpec};
use super::doctor::{self, Cure, Next};
use super::{modrinth, needs, options, skinpack};
use crate::store::{now_ms, Profile, Store};
use crate::{copies, files, utils};

pub const MAX_LOG_LINES: usize = 4000;
/// Righe di log mostrate per spiegare un crash.
const CRASH_LINES: usize = 60;
/// Se il gioco si chiude mentre si gioca, il motivo sta fra le ultime righe.
const LAST_WORDS: usize = 200;
pub const CANCELLED: &str = "annullato";

/// Un lucchetto che non si blocca mai, nemmeno se un altro thread è andato in errore.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameState {
    /// "idle", "preparing", "running" o "mending" (il gioco è caduto e lo sto aggiustando).
    pub status: &'static str,
    pub profile_id: String,
    /// Inizio della partita, in millisecondi dal 1970.
    pub since: u64,
    /// Che cosa ho già aggiustato da quando si è premuto Gioca.
    pub fixes: Vec<String>,
}

/// Com'è andata l'ultima partita.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ExitReport {
    pub profile_id: String,
    pub secs: u64,
    pub crashed: bool,
    pub code: Option<i32>,
    pub log: String,
    pub crash_report: Option<String>,
    /// Causa riconosciuta: "memory", "missing-mod", "wrong-version", "bad-mods", "graphics", "frozen" o vuota.
    pub cause: &'static str,
    /// La riga di log che spiega la causa.
    pub detail: String,
    pub new_shots: usize,
    /// Che cosa ha aggiustato il dottore per farlo partire. Se è comunque un crash,
    /// sono i tentativi andati a vuoto (già annullati).
    pub fixes: Vec<String>,
    /// Per aggiustarlo serviva internet, e non c'era.
    pub offline: bool,
}

#[derive(Serialize, Clone)]
pub struct LogLine {
    pub err: bool,
    pub text: String,
}

/// Le ultime righe del log, numerate: la console chiede solo quelle nuove.
#[derive(Default)]
pub struct LogBuffer {
    lines: VecDeque<LogLine>,
    next: u64,
}

impl LogBuffer {
    pub fn push(&mut self, err: bool, text: String) {
        self.lines.push_back(LogLine { err, text });
        self.next += 1;
        if self.lines.len() > MAX_LOG_LINES {
            self.lines.pop_front();
        }
    }

    pub fn page(&self, seq: u64) -> LogPage {
        LogPage { next: self.next, lines: self.since(seq) }
    }

    fn since(&self, seq: u64) -> Vec<LogLine> {
        let first = self.next - self.lines.len() as u64;
        self.lines.iter().skip(seq.saturating_sub(first) as usize).cloned().collect()
    }

    pub fn tail(&self, n: usize) -> Vec<&LogLine> {
        self.lines.iter().skip(self.lines.len().saturating_sub(n)).collect()
    }
}

#[derive(Serialize)]
pub struct LogPage {
    pub next: u64,
    pub lines: Vec<LogLine>,
}

pub struct Session {
    store: Mutex<Store>,
    game: Mutex<GameState>,
    log: Mutex<LogBuffer>,
    progress: Arc<Mutex<Progress>>,
    cancel: tokio::sync::Notify,
    child: Mutex<Option<Child>>,
    /// L'utente ha chiuso il gioco dal launcher: non è un crash.
    stopped: AtomicBool,
    /// È stato il launcher a togliere la finestra (e quindi deve rimetterla).
    window_freed: AtomicBool,
    last_exit: Mutex<Option<ExitReport>>,
    /// Gli aggiustamenti fatti da quando si è premuto Gioca.
    cure: Mutex<Cure>,
}

impl Session {
    pub fn new() -> Session {
        Session {
            store: Mutex::new(Store::load()),
            game: Mutex::new(GameState { status: "idle", ..Default::default() }),
            log: Mutex::default(),
            progress: Arc::default(),
            cancel: tokio::sync::Notify::new(),
            child: Mutex::default(),
            stopped: AtomicBool::new(false),
            window_freed: AtomicBool::new(false),
            last_exit: Mutex::default(),
            cure: Mutex::default(),
        }
    }

    pub fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }

    pub fn profile(&self, id: &str) -> Result<Profile, String> {
        self.store().profile(id).cloned()
    }

    pub fn game(&self) -> GameState {
        lock(&self.game).clone()
    }

    pub fn progress(&self) -> Progress {
        lock(&self.progress).clone()
    }

    /// C'è una partita da seguire fino in fondo, anche senza finestra: il gioco aperto, o
    /// caduto e in mano al dottore (chiudendosi adesso lascerebbe delle mod spente).
    pub fn is_running(&self) -> bool {
        let status = lock(&self.game).status;
        match status {
            "running" | "mending" => true,
            "preparing" => !lock(&self.cure).said.is_empty(),
            _ => false,
        }
    }

    pub fn is_busy(&self, profile_id: &str) -> bool {
        let g = lock(&self.game);
        g.status != "idle" && g.profile_id == profile_id
    }

    /// L'esito dell'ultima partita, una volta sola.
    pub fn take_exit(&self) -> Option<ExitReport> {
        lock(&self.last_exit).take()
    }

    pub fn log_since(&self, seq: u64) -> LogPage {
        lock(&self.log).page(seq)
    }

    pub fn note(&self, text: impl Into<String>) {
        lock(&self.log).push(false, format!("[NovaCraft] {}", text.into()));
    }

    pub fn cancel(&self) {
        self.cancel.notify_waiters();
    }

    /// Chiude il gioco dal launcher.
    pub fn stop(&self) -> Result<(), String> {
        self.stopped.store(true, Ordering::Relaxed);
        match lock(&self.child).as_mut() {
            Some(child) => child.kill().map_err(|e| format!("Impossibile chiudere il gioco: {}", e)),
            None => Ok(()),
        }
    }

    fn set_game(&self, app: &tauri::AppHandle, state: GameState) {
        *lock(&self.game) = state.clone();
        let _ = app.emit("game", state);
    }

    /// Prende il posto di "occupato": una sola preparazione o partita alla volta.
    fn begin(&self, app: &tauri::AppHandle, profile_id: &str) -> Result<(), String> {
        {
            let mut game = lock(&self.game);
            match game.status {
                "idle" | "mending" => {}
                "running" => return Err("Minecraft è già aperto".to_string()),
                _ => return Err("Sto già preparando un'isola: aspetta che finisca".to_string()),
            }
            game.status = "preparing";
        }
        *lock(&self.progress) = Progress { phase: "check", ..Default::default() };
        let fixes = lock(&self.cure).said.clone();
        self.set_game(app, GameState { status: "preparing", profile_id: profile_id.into(), since: 0, fixes });
        Ok(())
    }

    fn idle(&self, app: &tauri::AppHandle) {
        self.set_game(app, GameState { status: "idle", ..Default::default() });
    }
}

/// Esegue un lavoro lungo con avanzamento, annullabile, sull'isola indicata.
pub async fn with_progress<T, F, Fut>(app: &tauri::AppHandle, profile_id: &str, job: F) -> Result<T, String>
where
    F: FnOnce(Arc<Tracker>) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    let session = app.state::<Session>();
    session.begin(app, profile_id)?;
    let tracker = Tracker::new();
    let reporter = Reporter::start(app.clone(), "progress", tracker.clone(), session.progress.clone());
    let result = tokio::select! {
        r = job(tracker) => r,
        _ = session.cancel.notified() => Err(CANCELLED.to_string()),
    };
    drop(reporter);
    if result.is_err() {
        session.idle(app);
    }
    result
}

/// Il server in cui entrare subito: la sua porta su questo computer e le skin di chi ci gioca.
#[derive(Clone)]
pub struct Join {
    pub port: u16,
    pub skins: Vec<(String, Vec<u8>)>,
}

/// Il pulsante "Gioca": prepara, avvia e resta a guardare.
pub async fn play(
    app: tauri::AppHandle,
    profile_id: String,
    world: Option<String>,
    join: Option<Join>,
) -> Result<(), String> {
    {
        let session = app.state::<Session>();
        if session.game().status == "idle" {
            *lock(&session.cure) = Cure::default();
        }
    }
    launch(app, Trip { profile_id, world, join }, false).await
}

/// Dove si stava andando: serve per ripartire uguale dopo un aggiustamento.
#[derive(Clone)]
struct Trip {
    profile_id: String,
    world: Option<String>,
    join: Option<Join>,
}

async fn launch(app: tauri::AppHandle, trip: Trip, thorough: bool) -> Result<(), String> {
    let session = app.state::<Session>();
    let Trip { profile_id, world, join } = trip.clone();
    let profile = session.profile(&profile_id)?;
    let (ready, mine) = with_progress(&app, &profile_id, |t| {
        let (profile, session) = (profile.clone(), &session);
        async move {
            let ready = install::prepare(&profile, &t, thorough).await?;
            // Il nome si legge solo adesso: durante un download lungo si può cambiare.
            let username = session.store().settings.username.clone();
            let skin = files::skin_png(&username).await;
            Ok((ready, skin.map(|(png, _)| (username, png))))
        }
    })
    .await?;
    let (port, others) = join.map_or((None, Vec::new()), |j| (Some(j.port), j.skins));
    let skins: Vec<_> = mine.into_iter().chain(others).collect();
    if let Err(e) = start(&app, profile, ready, &skins, world, port, trip) {
        session.idle(&app);
        return Err(e);
    }
    Ok(())
}

/// Le isole che un modpack stava ancora riempiendo quando il launcher si è chiuso: a metà
/// sembrerebbero pronte, e non partirebbero. Si chiama una volta, all'avvio.
pub fn forget_unfinished(app: &tauri::AppHandle) {
    let gone = {
        let session = app.state::<Session>();
        let mut store = session.store();
        let gone = store.drop_unfinished();
        if !gone.is_empty() {
            let _ = store.save();
        }
        gone
    };
    if gone.is_empty() {
        return;
    }
    let servers = app.state::<crate::server::run::Servers>();
    let mut store = servers.store();
    let (half, good): (Vec<_>, Vec<_>) = std::mem::take(&mut store.servers).into_iter().partition(|s| gone.iter().any(|p| p.id == s.island));
    store.servers = good;
    if !half.is_empty() {
        let _ = store.save();
    }
    let base = utils::get_novacraft_dir();
    let folders: Vec<PathBuf> = gone.iter().map(Profile::game_dir).chain(half.iter().map(|s| s.path())).filter(|f| is_one_of_ours(&base, f)).collect();
    thread::spawn(move || folders.iter().for_each(|f| drop(std::fs::remove_dir_all(f))));
}

/// La cartella di una sola isola o di un solo server. Con un elenco rovinato il percorso
/// potrebbe essere quello di tutto NovaCraft, e quello non si cancella mai.
fn is_one_of_ours(base: &Path, folder: &Path) -> bool {
    let plain = folder.components().all(|c| !matches!(c, std::path::Component::ParentDir));
    plain && ["instances", "servers"].iter().any(|home| folder.parent() == Some(base.join(home).as_path()))
}

/// Ricontrolla a fondo tutti i file di un'isola e riscarica quelli rovinati.
pub async fn repair(app: tauri::AppHandle, profile_id: String) -> Result<(), String> {
    let session = app.state::<Session>();
    let profile = session.profile(&profile_id)?;
    with_progress(&app, &profile_id, |t| async move { install::prepare(&profile, &t, true).await }).await?;
    session.idle(&app);
    Ok(())
}

pub fn finish_job(app: &tauri::AppHandle) {
    app.state::<Session>().idle(app);
}

fn start(
    app: &tauri::AppHandle,
    profile: Profile,
    ready: Ready,
    skins: &[(String, Vec<u8>)],
    world: Option<String>,
    join: Option<u16>,
    trip: Trip,
) -> Result<(), String> {
    let session = app.state::<Session>();
    let base = utils::get_novacraft_dir();
    let game_dir = profile.game_dir();
    std::fs::create_dir_all(&game_dir).map_err(|e| format!("Impossibile creare la cartella di gioco: {}", e))?;

    let (username, free_on_play, everyone) = {
        let mut store = session.store();
        store.settings.remember_name();
        if let Ok(p) = store.profile_mut(&profile.id) {
            p.last_played = Some(now_ms());
        }
        let _ = store.save();
        let everyone = store.settings.same_options.then(|| store.profiles.clone());
        (store.settings.username.clone(), store.settings.free_on_play, everyone)
    };
    // Comandi, lingua e volume come sulle altre isole.
    let options = everyone.map(|all| options::before_play(&profile, &all));

    // Le skin diventano visibili in gioco con un pacchetto risorse.
    let worn = skinpack::apply(&game_dir, &ready.vanilla.client_jar(&base), skins, ready.vanilla.is_legacy());

    let mods = if profile.is_modded() { modrinth::count_enabled_mods(&game_dir) } else { 0 };
    let ram_mb = match profile.ram_mb {
        0 => launch::auto_ram_mb(utils::system_ram_mb(), mods, ready.vanilla.is_legacy()),
        n => n,
    };
    let world = world.map(|w| utils::bare_file_name(&w)).transpose()?;
    if world.is_some() || join.is_some() {
        skip_welcome(&game_dir);
    }
    let args = launch::build_command(&LaunchSpec {
        base_dir: &base,
        game_dir: &game_dir,
        vanilla: &ready.vanilla,
        loader: ready.loader.as_ref(),
        username: &username,
        ram_mb,
        world: world.as_deref(),
        join,
    })?;

    *lock(&session.log) = LogBuffer::default();
    session.note(format!(
        "Avvio di Minecraft {} ({}), {} MB di memoria, giocatore {}",
        ready.vanilla.id,
        profile.loader().name(),
        ram_mb,
        username
    ));

    if let Err(e) = worn {
        session.note(format!("Skin non applicata: {}", e));
    }

    let started_at = SystemTime::now();
    let mut child = Command::new(&ready.java)
        .args(&args)
        .current_dir(&game_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Impossibile avviare Minecraft: {}", e))?;

    let mut readers = Vec::new();
    if let Some(out) = child.stdout.take() {
        readers.push(read_log(app.clone(), out, false));
    }
    if let Some(err) = child.stderr.take() {
        readers.push(read_log(app.clone(), err, true));
    }
    session.stopped.store(false, Ordering::Relaxed);
    *lock(&session.child) = Some(child);
    let fixes = lock(&session.cure).said.clone();
    session.set_game(app, GameState { status: "running", profile_id: profile.id.clone(), since: now_ms(), fixes });

    let app = app.clone();
    let game = Game { profile, game_dir, started_at, free_on_play, ram_mb, trip, options };
    thread::spawn(move || watch(app, game, readers));
    Ok(())
}

/// Una partita avviata.
struct Game {
    profile: Profile,
    game_dir: PathBuf,
    started_at: SystemTime,
    free_on_play: bool,
    ram_mb: u32,
    trip: Trip,
    /// Com'erano le impostazioni di Minecraft alla partenza.
    options: Option<std::collections::BTreeMap<String, String>>,
}

/// Se resta in piedi per tanto dopo il menu, è partito davvero.
const STANDS: u64 = 20;

/// Segue la partita fino alla fine (in un thread a parte, quasi sempre addormentato).
fn watch(app: tauri::AppHandle, game: Game, readers: Vec<thread::JoinHandle<()>>) {
    let Game { profile, game_dir, started_at, free_on_play, ram_mb, trip, options } = game;
    let profile_id = profile.id.clone();
    let session = app.state::<Session>();
    let started = Instant::now();
    let mut saved = 0;
    let mut freed = !free_on_play;
    let mut menu: Option<u64> = None; // quando è arrivato al menu
    let mut doomed: Option<Instant> = None;
    let mut read = 0; // fin dove ho letto il registro
    let auto_fix = session.store().settings.auto_fix;
    let mut good = false;

    let code = loop {
        thread::sleep(Duration::from_millis(400));
        let status = match lock(&session.child).as_mut() {
            Some(child) => child.try_wait(),
            None => break None,
        };
        match status {
            Ok(None) => {}
            Ok(Some(s)) => break s.code(),
            Err(_) => break None,
        }
        let secs = started.elapsed().as_secs();
        // Un minuto alla volta: anche se salta la corrente le ore giocate restano.
        if secs >= saved + 60 {
            add_play_time(&session, &profile_id, secs - saved);
            saved = secs;
        }
        if auto_fix && doomed.is_none() && !good {
            let page = session.log_since(read);
            read = page.next;
            doomed = page.lines.iter().any(|l| is_doomed(&l.text)).then(Instant::now);
        }
        // Il tempo di scrivere tutto il motivo, poi lo si chiude: a sistemare pensiamo noi.
        if doomed.is_some_and(|d| d.elapsed() > Duration::from_millis(1500)) {
            if let Some(child) = lock(&session.child).as_mut() {
                let _ = child.kill();
            }
        }
        if !good {
            if menu.is_none() && game_window_ready(&session) {
                menu = Some(secs);
            }
            if menu.is_some_and(|m| secs >= m + STANDS) {
                good = true;
                doctor::remember_good(&game_dir);
            }
        }
        // Appena il gioco ha la sua finestra, il launcher si fa da parte.
        if !freed && (secs >= 25 || (secs >= 3 && menu.is_some())) {
            freed = true;
            if let Some(window) = app.get_webview_window("main") {
                session.window_freed.store(true, Ordering::Relaxed);
                let _ = window.destroy();
            }
        }
    };
    for r in readers {
        let _ = r.join();
    }
    *lock(&session.child) = None;

    let secs = started.elapsed().as_secs();
    add_play_time(&session, &profile_id, secs - saved);
    if let Some(before) = &options {
        options::after_play(&profile, before);
    }
    let stopped = session.stopped.load(Ordering::Relaxed);
    // Forge e NeoForge, se manca una mod, non si chiudono: mostrano una pagina
    // d'errore in inglese. Per chi gioca è comunque una partita non partita.
    // Lo stesso fanno i Minecraft antichi quando mancano i driver video.
    let refused = lock(&session.log).lines.iter().any(|l| [FORGE_REFUSES, NO_DRIVERS].iter().any(|s| l.text.contains(s)));
    let playing = game_window_ready(&session);
    let crashed = !stopped && (code != Some(0) || refused);
    let (cause, detail, tail) = {
        let log = lock(&session.log);
        let (cause, detail) = match crashed {
            false => ("", String::new()),
            true => match explain(log.lines.iter().map(|l| l.text.as_str()), playing) {
                ("", _) if code == Some(FROZEN) => ("frozen", String::new()),
                known => known,
            },
        };
        let tail = if crashed {
            log.tail(CRASH_LINES).iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n")
        } else {
            String::new()
        };
        (cause, detail, tail)
    };
    session.note(format!("Minecraft chiuso (codice {}, dopo {} s)", code.map_or("?".into(), |c| c.to_string()), secs));
    let crash_report = crashed.then(|| newest_since(&game_dir.join("crash-reports"), started_at)).flatten();

    // È caduto: prima di dare la notizia si prova ad aggiustarlo e a farlo ripartire.
    if crashed && auto_fix && code != Some(FROZEN) {
        let playing = playing && !refused;
        match mend(&app, &profile, &game_dir, crash_report.as_deref(), playing, ram_mb, trip) {
            Mended::Again => return, // la partita nuova ha già chi la guarda
            Mended::No => {}
        }
    }
    let mut cure = std::mem::take(&mut *lock(&session.cure));
    if crashed {
        // Non è bastato: tutto torna com'era.
        cure.take_back(&game_dir);
        if let Some((ram, build)) = cure.before.take() {
            let mut store = session.store();
            if let Ok(p) = store.profile_mut(&profile_id) {
                (p.ram_mb, p.loader_version) = (ram, build);
            }
            let _ = store.save();
        }
    }

    let report = ExitReport {
        profile_id,
        secs,
        crashed,
        code,
        log: tail,
        crash_report,
        cause,
        detail,
        new_shots: count_since(&game_dir.join("screenshots"), started_at),
        fixes: cure.said,
        offline: cure.offline,
    };
    *lock(&session.last_exit) = Some(report);
    session.idle(&app);

    if session.window_freed.swap(false, Ordering::Relaxed) {
        // La finestra l'avevamo tolta noi: rimettila, e dirà com'è andata.
        if app.get_webview_window("main").is_none() {
            open_window(&app);
        }
    }
    let _ = app.emit("exited", ());
    copy_worlds(&app);
    if app.get_webview_window("main").is_none() && !session.is_running() && app.state::<crate::server::run::Servers>().is_off() {
        // L'ha chiusa l'utente mentre giocava: non serve più restare aperti.
        app.exit(0);
    }
}

/// Fa le copie dei mondi giocati da poco. Se intanto si torna a giocare smette subito:
/// un mondo aperto cambia mentre lo si copia.
pub fn copy_worlds(app: &tauri::AppHandle) {
    static ONE: Mutex<()> = Mutex::new(());
    let _alone = lock(&ONE);
    let session = app.state::<Session>();
    let (wanted, profiles) = {
        let store = session.store();
        (store.settings.auto_copies, store.profiles.clone())
    };
    if !wanted {
        return;
    }
    for profile in profiles {
        copies::catch_up(&profile.game_dir(), &|| session.game().status != "idle");
    }
}

enum Mended {
    /// Aggiustato qualcosa, e il gioco sta già ripartendo.
    Again,
    No,
}

/// Chiama il dottore e, se ha trovato qualcosa da fare, riavvia il gioco.
fn mend(app: &tauri::AppHandle, profile: &Profile, dir: &Path, report: Option<&str>, playing: bool, ram_mb: u32, mut trip: Trip) -> Mended {
    let session = app.state::<Session>();
    let mut cure = lock(&session.cure).clone();
    session.set_game(app, GameState { status: "mending", profile_id: profile.id.clone(), since: 0, fixes: cure.said.clone() });
    // La finestra era sparita per far posto al gioco: adesso serve per dire che cosa succede.
    if session.window_freed.swap(false, Ordering::Relaxed) && app.get_webview_window("main").is_none() {
        open_window(app);
    }
    let case = doctor::Case {
        dir,
        loader: profile.loader(),
        version: &profile.version,
        log: lock(&session.log).lines.iter().map(|l| l.text.clone()).collect(),
        report: report.and_then(|p| std::fs::read(p).ok()).map(|d| decode(&d)),
        playing,
        server: false,
        ram_mb,
        system_ram_mb: utils::system_ram_mb(),
        pinned: !profile.loader_version.is_empty(),
    };
    let next = tauri::async_runtime::block_on(async {
        tokio::select! {
            next = doctor::treat(&case, &mut cure) => next,
            _ = session.cancel.notified() => None,
        }
    });
    if next.is_some() && cure.before.is_none() {
        cure.before = Some((profile.ram_mb, profile.loader_version.clone()));
    }
    let removed = cure.removed;
    *lock(&session.cure) = cure;
    let Some(next) = next else { return Mended::No };
    if removed {
        // Un mondo aperto senza la mod che ha fatto certi blocchi li perde: prima una
        // copia, e si riapre al menu, così a entrare è chi gioca, sapendolo.
        copies::catch_up(dir, &|| false);
        trip.world = None;
    }
    {
        let mut store = session.store();
        if let Ok(p) = store.profile_mut(&profile.id) {
            match next {
                Next::Ram(mb) => p.ram_mb = mb,
                Next::Unpin => p.loader_version.clear(),
                Next::Again | Next::Repair => {}
            }
        }
        let _ = store.save();
    }
    match tauri::async_runtime::block_on(launch(app.clone(), trip, next == Next::Repair)) {
        Ok(()) => Mended::Again,
        Err(e) => {
            session.note(format!("Non sono riuscito a riprovare: {}", e));
            Mended::No
        }
    }
}

/// Apre (o riapre) la finestra del launcher; se c'è già la porta davanti.
/// Va chiamata da un thread qualsiasi tranne quello principale.
pub fn open_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    crate::server::tray::hide(app);
    let Some(config) = app.config().app.windows.first().cloned() else { return };
    match tauri::WebviewWindowBuilder::from_config(app, &config).and_then(|b| b.build()) {
        Ok(_) => {}
        Err(e) => eprintln!("[NovaCraft] Impossibile riaprire la finestra: {}", e),
    }
}

fn add_play_time(session: &Session, profile_id: &str, secs: u64) {
    let mut store = session.store();
    if let Ok(p) = store.profile_mut(profile_id) {
        p.play_secs += secs;
        p.last_played = Some(now_ms());
    }
    let _ = store.save();
}

/// Il gioco ha già aperto la sua finestra? Lo si capisce da quello che scrive.
fn game_window_ready(session: &Session) -> bool {
    const SIGNS: [&str; 5] = [
        "Sound engine started",
        "OpenAL initialized",
        "Starting up SoundSystem",
        "Created: ",
        "Narrator library",
    ];
    lock(&session.log).lines.iter().any(|l| SIGNS.iter().any(|s| l.text.contains(s)))
}

/// Legge l'uscita del gioco riga per riga.
///
/// Attenzione: Java su Windows può scrivere lettere accentate non in UTF-8. Si
/// leggono quindi byte grezzi: fermarsi alla prima riga "strana" lascerebbe
/// riempire il canale, e il gioco si bloccherebbe.
fn read_log<R: Read + Send + 'static>(app: tauri::AppHandle, stream: R, err: bool) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let session = app.state::<Session>();
        let mut reader = BufReader::new(stream);
        let mut xml = XmlLog::default();
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match reader.read_until(b'\n', &mut raw) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = decode(&raw);
            if let Some(text) = xml.clean(line.trim_end_matches(['\r', '\n'])) {
                lock(&session.log).push(err, text);
            }
        }
    })
}

/// UTF-8 se lo è, altrimenti la codifica dell'Europa occidentale di Windows.
pub fn decode(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(s) => s.to_string(),
        Err(_) => raw.iter().map(|b| *b as char).collect(),
    }
}

/// Con la configurazione di Mojang (versioni 1.7 – 1.18) il log esce in XML:
/// qui torna leggibile.
#[derive(Default)]
struct XmlLog {
    prefix: String,
}

impl XmlLog {
    fn clean(&mut self, line: &str) -> Option<String> {
        let t = line.trim_start();
        if t.starts_with("<log4j:Event ") {
            let attr = |name: &str| {
                t.split_once(&format!("{}=\"", name))
                    .and_then(|(_, rest)| rest.split_once('"'))
                    .map_or("", |(v, _)| v)
            };
            self.prefix = format!("[{}/{}]: ", attr("thread"), attr("level"));
            return None;
        }
        if t.starts_with("</log4j:Event") {
            return None;
        }
        if !line.contains("log4j:") && !line.contains("]]>") {
            return Some(line.to_string());
        }
        let message = t.starts_with("<log4j:Message>");
        let mut text = if message || t.starts_with("<log4j:") { t.to_string() } else { line.to_string() };
        for tag in ["<log4j:Message>", "</log4j:Message>", "<log4j:Throwable>", "</log4j:Throwable>", "<![CDATA[", "]]>"] {
            text = text.replace(tag, "");
        }
        if message {
            text.insert_str(0, &self.prefix);
        }
        (!text.trim().is_empty()).then_some(text)
    }
}

/// Al primissimo avvio Minecraft mostra "Benvenuto" e aspetta un clic: chi va
/// dritto in un mondo o in un server resterebbe fermo lì. Se il file non si
/// lascia scrivere pazienza, comparirà quella schermata.
fn skip_welcome(game_dir: &Path) {
    let path = game_dir.join("options.txt");
    let original = std::fs::read_to_string(&path).unwrap_or_default();
    if let Some(updated) = without_welcome(&original) {
        let _ = std::fs::write(&path, updated);
    }
}

fn without_welcome(options: &str) -> Option<String> {
    const SEEN: &str = "onboardAccessibility:false";
    if options.contains(SEEN) {
        return None;
    }
    if options.contains("onboardAccessibility:true") {
        return Some(options.replace("onboardAccessibility:true", SEEN));
    }
    let gap = if options.is_empty() || options.ends_with('\n') { "" } else { "\n" };
    Some(format!("{options}{gap}{SEEN}\n"))
}

const NO_DRIVERS: &str = "Pixel format not accelerated";
const FORGE_REFUSES: &str = "Missing or unsupported mandatory dependencies";
/// Dopo queste righe il gioco non parte più, ma resta fermo su una finestra in
/// inglese ad aspettare un clic.
const DOOMED: [&str; 4] = ["Incompatible mods found!", "Incompatible mod set!", FORGE_REFUSES, "Mod loading has failed"];

/// Il gioco ha già rinunciato a partire?
pub fn is_doomed(line: &str) -> bool {
    DOOMED.iter().any(|s| line.contains(s))
}

/// Traduce la riga con cui Forge e NeoForge dicono che cosa manca:
/// "Mod ID: 'mantle', Requested by: 'tconstruct', Expected range: '[1.9,)', Actual version: '[MISSING]'"
fn missing_dependency(line: &str) -> Option<String> {
    let field = |name: &str| line.split_once(&format!("{}: '", name))?.1.split_once('\'').map(|(v, _)| v);
    let (needed, by) = (field("Mod ID")?, field("Requested by")?);
    let least = field("Expected range")
        .map(|r| r.trim_start_matches(['[', '(']).split([',', ']', ')']).next().unwrap_or_default())
        .filter(|v| !v.is_empty())
        .map_or(String::new(), |v| format!(" dalla versione {} in su", v));
    Some(match field("Actual version").filter(|v| !v.contains("MISSING")) {
        Some(have) => format!("{} vuole {}{}, ma qui c'è la {}", by, needed, least, have),
        None => format!("{} vuole {}{}, che non c'è", by, needed, least),
    })
}

/// Windows chiude così un gioco che non risponde più.
const FROZEN: i32 = 0xCFFF_FFFFu32 as i32;
/// Fabric segnala allo stesso modo i guai veri e i suoi consigli: questi non fermano niente.
const ADVICE: [&str; 3] = [" recommends ", " suggests ", "for the optimal experience"];

/// Riconosce le cause di crash più comuni e la riga che le racconta.
///
/// `playing`: il gioco era già arrivato al menu. Allora le mod c'erano tutte, e le
/// lamentele scritte all'avvio non c'entrano con quello che è successo dopo.
pub fn explain<'a>(lines: impl Iterator<Item = &'a str>, playing: bool) -> (&'static str, String) {
    const CAUSES: [(&str, &[&str]); 5] = [
        ("memory", &["OutOfMemoryError", "Could not reserve enough space", "insufficient memory"]),
        (
            "missing-mod",
            &[
                "which is missing!",
                "requires any version of",
                "only wrong versions are present", // Quilt
                "is not present",
                "ModResolutionException",
                // Forge e NeoForge
                "Requested by:",
                "MissingModsException",
                FORGE_REFUSES,
            ],
        ),
        ("wrong-version", &["only the wrong version"]), // Fabric
        (
            "bad-mods",
            &["Incompatible mods found", "Mixin apply failed", "MixinApplyError", "mixin.throwables", "Could not execute entrypoint", "LoaderExceptionModCrash", "ModLoadingException"],
        ),
        ("graphics", &["GLFW error 65542", "GLFW error 65543", NO_DRIVERS, "does not support OpenGL", "WGL: The driver does not appear to support OpenGL"]),
    ];
    let lines: Vec<&str> = lines.filter(|l| !ADVICE.iter().any(|a| l.contains(a))).collect();
    // Forge apre la sua finestra anche solo per dire che manca una mod.
    let started = playing && !lines.iter().any(|l| l.contains(FORGE_REFUSES));
    for (cause, signs) in CAUSES {
        if started && ["missing-mod", "wrong-version"].contains(&cause) {
            continue;
        }
        let from = if started && cause == "bad-mods" { lines.len().saturating_sub(LAST_WORDS) } else { 0 };
        for sign in signs {
            if let Some(line) = lines[from..].iter().find(|l| l.contains(sign)) {
                if let Some(text) = missing_dependency(line).or_else(|| wrong_version(line)) {
                    return (cause, text);
                }
                return (cause, line.trim().trim_start_matches("- ").chars().take(400).collect());
            }
        }
    }
    ("", String::new())
}

/// Traduce la riga con cui Fabric dice che una mod c'è, ma non della versione giusta:
/// "Mod 'Iris' (iris) 1.6.11 requires version 0.5.3 of mod 'Sodium' (sodium), but only the wrong version is present: 0.4.10+build.27!"
fn wrong_version(line: &str) -> Option<String> {
    let (asks, rest) = line.split_once(" requires ")?;
    let (range, rest) = rest.split_once(" of mod ").or_else(|| rest.split_once(" of "))?;
    let have = rest.split_once("present: ")?.1.trim().trim_end_matches('!');
    let name = |text: &str| Some(text.split_once('\'')?.1.split_once('\'')?.0.to_string());
    let (by, needed) = (name(asks)?, name(rest)?);
    let range = match range.strip_prefix("version ").map(|v| v.split_once(" or later").map_or((v, false), |(v, _)| (v, true))) {
        Some((v, true)) => format!("{} dalla {} in su", needed, needs::short(v).trim_end_matches('-')),
        Some((v, false)) if !v.contains(' ') => format!("{} {}", needed, needs::short(v)),
        _ => format!("un'altra versione di {}", needed),
    };
    Some(format!("{} vuole {}, ma qui c'è la {}", by, range, needs::short(have)))
}

fn newest_since(dir: &Path, since: SystemTime) -> Option<String> {
    files_since(dir, since).max_by_key(|(t, _)| *t).map(|(_, p)| p.to_string_lossy().to_string())
}

fn count_since(dir: &Path, since: SystemTime) -> usize {
    files_since(dir, since).count()
}

fn files_since(dir: &Path, since: SystemTime) -> impl Iterator<Item = (SystemTime, PathBuf)> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(move |e| {
        let modified = e.metadata().ok()?.modified().ok()?;
        (modified >= since).then(|| (modified, e.path()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_single_islands_are_thrown_away() {
        let base = Path::new("NovaCraft");
        assert!(is_one_of_ours(base, &base.join("instances/isola_1")) && is_one_of_ours(base, &base.join("servers/server_1")));
        for bad in ["", "instances", "servers", "instances/..", "instances/../saves", "instances/a/mods", "saves"] {
            assert!(!is_one_of_ours(base, &base.join(bad)), "{}", bad);
        }
        assert!(!is_one_of_ours(base, Path::new("C:/Giochi/vecchia")));
    }

    #[test]
    fn goes_straight_in() {
        assert_eq!(without_welcome("").as_deref(), Some("onboardAccessibility:false\n"));
        assert_eq!(
            without_welcome("fov:0.0\r\nonboardAccessibility:true\r\nlang:it_it\r\n").as_deref(),
            Some("fov:0.0\r\nonboardAccessibility:false\r\nlang:it_it\r\n")
        );
        assert_eq!(without_welcome("fov:0.0").as_deref(), Some("fov:0.0\nonboardAccessibility:false\n"));
        assert_eq!(without_welcome("onboardAccessibility:false\n"), None);
    }

    #[test]
    fn log_pages_only_give_new_lines() {
        let mut log = LogBuffer::default();
        for i in 0..5 {
            log.push(false, format!("riga {}", i));
        }
        assert_eq!(log.since(0).len(), 5);
        assert_eq!(log.since(3).len(), 2);
        assert_eq!(log.since(5).len(), 0);
        for i in 0..MAX_LOG_LINES {
            log.push(false, i.to_string());
        }
        assert_eq!(log.lines.len(), MAX_LOG_LINES);
        assert_eq!(log.since(0).len(), MAX_LOG_LINES);
        assert_eq!(log.since(log.next - 1).len(), 1);
    }

    #[test]
    fn accented_logs_never_stop_the_reader() {
        assert_eq!(decode("perché".as_bytes()), "perché");
        assert_eq!(decode(b"perch\xe9"), "perché"); // codifica di Windows
    }

    #[test]
    fn xml_logs_become_readable() {
        let mut x = XmlLog::default();
        assert_eq!(x.clean(r#"<log4j:Event logger="a" timestamp="1" level="INFO" thread="main">"#), None);
        assert_eq!(
            x.clean("  <log4j:Message><![CDATA[Setting user: Steve]]></log4j:Message>").as_deref(),
            Some("[main/INFO]: Setting user: Steve")
        );
        assert_eq!(x.clean("</log4j:Event>"), None);
        assert_eq!(x.clean("riga normale").as_deref(), Some("riga normale"));
    }

    #[test]
    fn explains_common_crashes() {
        let (c, d) = explain(["ok", "\t - Mod 'Sodium Extra' requires any version of sodium, which is missing!"].into_iter(), false);
        assert_eq!(c, "missing-mod");
        assert!(d.starts_with("Mod 'Sodium Extra'"));
        let forge = "\tMod ID: 'neoforge', Requested by: 'create', Expected range: '[21.1.219,)', Actual version: '21.1.200'";
        let (c, d) = explain([FORGE_REFUSES, forge].into_iter(), true);
        assert_eq!((c, d.as_str()), ("missing-mod", "create vuole neoforge dalla versione 21.1.219 in su, ma qui c'è la 21.1.200"));
        assert_eq!(
            missing_dependency("Mod ID: 'mantle', Requested by: 'tconstruct', Expected range: '', Actual version: '[MISSING]'").unwrap(),
            "tconstruct vuole mantle, che non c'è"
        );
        // Quello che scrive davvero Fabric, preso da una segnalazione.
        let iris = [
            "[main/ERROR]: Incompatible mods found!",
            "\t - Replace mod 'Sodium' (sodium) 0.4.10+build.27 with version 0.5.3.",
            "\t - Mod 'Iris' (iris) 1.6.11 requires version 0.5.3 of mod 'Sodium' (sodium), but only the wrong version is present: 0.4.10+build.27!",
        ];
        let (c, d) = explain(iris.into_iter(), false);
        assert_eq!((c, d.as_str()), ("wrong-version", "Iris vuole Sodium 0.5.3, ma qui c'è la 0.4.10"));
        assert_eq!(
            wrong_version("- Mod 'A' (a) 1 requires version 0.9.3- or later of mod 'B' (b), but only the wrong version is present: 0.8.0!").unwrap(),
            "A vuole B dalla 0.9.3 in su, ma qui c'è la 0.8.0"
        );
        assert_eq!(
            wrong_version("- Mod 'A' (a) 1 requires any 0.6.x version of mod 'B' (b), but only the wrong version is present: 0.8.0!").unwrap(),
            "A vuole un'altra versione di B, ma qui c'è la 0.8.0"
        );
        let cause = |line: &'static str, playing| explain([line].into_iter(), playing).0;
        assert_eq!(cause("java.lang.OutOfMemoryError: Java heap space", true), "memory");
        assert_eq!(cause("org.lwjgl.LWJGLException: Pixel format not accelerated", false), "graphics");
        assert_eq!(cause("tutto bene", false), "");
        // Una mod solo consigliata non è una mod che manca (da una segnalazione).
        let advice = "Mod 'Make Bubbles Pop' (make_bubbles_pop) 0.3.0-fabric recommends any version of midnightlib, which is missing!";
        assert_eq!(cause(advice, false), "");
        // Chi stava già giocando le mod le aveva tutte.
        assert_eq!(cause("Mod 'A' (a) 1 requires any version of b, which is missing!", true), "");
        assert_eq!(FROZEN, -805306369);
    }
}
