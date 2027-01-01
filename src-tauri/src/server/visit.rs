//! Entrare nel server di un amico (o nel proprio): bussare, preparare l'isola
//! con le stesse mod e partire, senza mai scrivere un indirizzo.

use iroh::endpoint::Connection;
use iroh::{EndpointAddr, EndpointId};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Emitter, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::watch;

use super::invite::Invite;
use super::link::VOICE_PORT;
use super::run::Servers;
use super::{relay, setup, skins};
use super::store::Server;
use super::wire::{self, Card, Entering, Hello, Need, Refusal, Reply};
use crate::minecraft::downloader::{self, file_sha1, DownloadItem, TempFile, Tracker};
use crate::minecraft::session::{self, lock, Join, Session};
use crate::minecraft::{content, modpack, needs as mod_cards};
use crate::store::Profile;
use crate::utils;

/// Quanto si aspetta un server che sta passando di mano.
const MOVE_LIMIT: Duration = Duration::from_secs(6 * 60);
/// Ogni quanto si dice al gioco "un attimo": dopo 30 secondi di silenzio rinuncerebbe.
const PATIENCE: Duration = Duration::from_secs(8);

/// Le mod si scaricano da sole solo da qui.
const TRUSTED: &str = "https://cdn.modrinth.com/";
/// L'elenco delle mod messe da noi in un'isola: solo quelle si possono togliere.
const MANAGED: &str = "novacraft-server.json";

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct VisitState {
    /// "", "connecting", "waiting", "ready" o "failed".
    pub status: &'static str,
    pub code: String,
    pub card: Option<Card>,
    /// Perché no: "off", "refused", "oldlink", "nametaken".
    pub why: String,
    /// Mod che non stanno su Modrinth: arrivano da chi ospita, se ci si fida.
    pub strangers: Vec<String>,
}

#[derive(Default)]
pub struct Visits {
    state: Mutex<VisitState>,
    conn: Mutex<Option<Connection>>,
    /// Le skin di chi gioca nel server che ci ha aperto.
    skins: Mutex<Vec<skins::Worn>>,
    task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// Occhiate in corso a server di amici.
    peeks: AtomicUsize,
    /// Un link aperto prima che la pagina fosse pronta.
    pub opened: Mutex<Option<String>>,
}

impl Visits {
    pub fn state(&self) -> VisitState {
        lock(&self.state).clone()
    }

    fn change(&self, app: &tauri::AppHandle, edit: impl FnOnce(&mut VisitState)) {
        let state = {
            let mut s = lock(&self.state);
            edit(&mut s);
            s.clone()
        };
        let _ = app.emit("visit", state);
    }

    /// Smette di aspettare, o chiude il collegamento.
    pub fn leave(&self, app: &tauri::AppHandle) {
        if let Some(task) = lock(&self.task).take() {
            task.abort();
        }
        if let Some(conn) = lock(&self.conn).take() {
            conn.close(0u32.into(), b"ciao");
        }
        self.change(app, |s| *s = VisitState::default());
        self.rest(app);
    }

    /// Fra poco, se non serve più a nessuno, chiude il collegamento. Non subito:
    /// chi preme "Riprova" ne ha bisogno un attimo dopo, e se lo vedrebbe togliere.
    fn rest(&self, app: &tauri::AppHandle) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let (servers, visits) = (app.state::<Servers>(), app.state::<Visits>());
            let trying = ["connecting", "waiting", "ready"].contains(&visits.state().status) || visits.peeks.load(Ordering::Relaxed) > 0;
            servers.net.rest(!servers.is_off() || trying || relay::any(&app)).await;
        });
    }
}

fn is_stranger(need: &Need) -> bool {
    !need.url.as_deref().is_some_and(|u| u.starts_with(TRUSTED))
}

async fn reach(app: &tauri::AppHandle, invite: &Invite) -> Result<Connection, Refusal> {
    let endpoint = app.state::<Servers>().net.endpoint().await.map_err(|_| Refusal::Off)?;
    let host = EndpointId::from_bytes(&invite.host_key).map_err(|_| Refusal::OldLink)?;
    let connecting = endpoint.connect(EndpointAddr::from(host), wire::ALPN);
    tokio::time::timeout(Duration::from_secs(25), connecting).await.map_err(|_| Refusal::Off)?.map_err(|_| Refusal::Off)
}

/// Bussa a un server. Quello che succede si racconta con l'evento "visit".
pub fn knock(app: &tauri::AppHandle, code: &str) -> Result<Invite, String> {
    let invite = Invite::parse(code)?;
    let visits = app.state::<Visits>();
    visits.leave(app);
    let code = invite.code();
    visits.change(app, |s| *s = VisitState { status: "connecting", code, ..VisitState::default() });
    let (handle, target) = (app.clone(), invite.clone());
    let task = tauri::async_runtime::spawn(async move {
        let visits = handle.state::<Visits>();
        if let Err(why) = talk(&handle, &target).await {
            let why = serde_json::to_value(why).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
            visits.change(&handle, |s| {
                s.status = "failed";
                s.why = why;
            });
        }
    });
    *lock(&visits.task) = Some(task);
    Ok(invite)
}

async fn talk(app: &tauri::AppHandle, invite: &Invite) -> Result<(), Refusal> {
    let visits = app.state::<Visits>();
    let (conn, mut card, skins) = introduce(app, invite, || visits.change(app, |s| s.status = "waiting")).await?;
    // Se la copia la teniamo già, non c'è niente da proporre.
    card.keeper &= !app.state::<Servers>().store().servers.iter().any(|s| s.relay.is_some() && s.token_bytes() == invite.token);
    *lock(&visits.skins) = skins;
    *lock(&visits.conn) = Some(conn);
    visits.change(app, |s| {
        s.status = "ready";
        s.strangers = card.mods.iter().filter(|n| is_stranger(n)).map(|n| n.file.clone()).collect();
        s.card = Some(card);
    });
    Ok(())
}

/// Si presenta a chi ospita e aspetta la risposta. `waiting` si chiama se deve chiedere il permesso.
async fn introduce(app: &tauri::AppHandle, invite: &Invite, waiting: impl Fn()) -> Result<(Connection, Card, Vec<skins::Worn>), Refusal> {
    let name = app.state::<Session>().store().settings.username.clone();
    let (conn, skin) = tokio::join!(reach(app, invite), skins::mine(&name));
    let conn = conn?;
    let (skin, custom) = skin.map_or((None, false), |(s, c)| (Some(s), c));
    let (mut tx, mut rx) = conn.open_bi().await.map_err(|_| Refusal::Off)?;
    wire::send(&mut tx, &Hello { token: invite.token, name, peek: false, skin, custom }).await.map_err(|_| Refusal::Off)?;
    loop {
        match wire::receive::<_, Reply>(&mut rx).await.map_err(|_| Refusal::Off)? {
            Reply::Wait => waiting(),
            Reply::No { why } => {
                conn.close(0u32.into(), b"ok");
                return Err(why);
            }
            Reply::Welcome { card, skins } => return Ok((conn, *card, skins::unpack(skins))),
        }
    }
}

/// Guarda se il server di un amico è acceso, senza disturbare nessuno.
pub async fn peek(app: &tauri::AppHandle, code: &str) -> Result<Card, String> {
    let visits = app.state::<Visits>();
    visits.peeks.fetch_add(1, Ordering::Relaxed);
    let card = look(app, code).await;
    visits.peeks.fetch_sub(1, Ordering::Relaxed);
    visits.rest(app);
    card
}

async fn look(app: &tauri::AppHandle, code: &str) -> Result<Card, String> {
    let invite = Invite::parse(code)?;
    let off = |_| "spento".to_string();
    let conn = reach(app, &invite).await.map_err(|_| "spento".to_string())?;
    let (mut tx, mut rx) = conn.open_bi().await.map_err(|e| e.to_string())?;
    let name = app.state::<Session>().store().settings.username.clone();
    wire::send(&mut tx, &Hello { token: invite.token, name, peek: true, skin: None, custom: false }).await.map_err(off)?;
    let reply = tokio::time::timeout(Duration::from_secs(10), wire::receive::<_, Reply>(&mut rx)).await;
    conn.close(0u32.into(), b"ok");
    match reply {
        Ok(Ok(Reply::Welcome { card, .. })) => Ok(*card),
        _ => Err("spento".to_string()),
    }
}

/// Da dove arrivano le mod che non stanno su Modrinth.
enum Source {
    Friend(Connection),
    Local(PathBuf),
}

/// Il permesso c'è: prepara l'isola e parte.
pub async fn enter(app: tauri::AppHandle, trust: bool) -> Result<Profile, String> {
    let visits = app.state::<Visits>();
    let state = visits.state();
    let (Some(card), Some(conn)) = (state.card, lock(&visits.conn).clone()) else {
        return Err("Il collegamento si è chiuso: riapri il link".to_string());
    };
    if !state.strangers.is_empty() && !trust {
        return Err("Prima serve sapere se ti fidi di chi ospita".to_string());
    }
    let profile = island_for(&app, &card, &state.code, false)?;
    fill_island(&app, &profile, &card, Source::Friend(conn.clone())).await?;

    let door = TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
    let port = door.local_addr().map_err(|e| e.to_string())?.port();
    let (target, looking) = watch::channel(Target::Friend(conn.clone()));
    let tunnel = tauri::async_runtime::spawn(carry(door, looking));
    let join = Join { port, skins: lock(&visits.skins).clone() };
    let played = session::play(app.clone(), profile.id.clone(), None, Some(join)).await;
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        // Finché si gioca il collegamento resta su, anche senza finestra, e se il server
        // passa di mano lo si segue.
        remain(&handle, card.link, Some(conn), port, target).await;
        tunnel.abort();
        handle.state::<Visits>().leave(&handle);
    });
    played.map(|_| profile)
}

/// Dove porta adesso la porta del gioco.
#[derive(Clone)]
pub enum Target {
    /// Al server di un amico.
    Friend(Connection),
    /// A un server acceso su questo computer.
    Here(u16),
    /// Il server sta passando di mano: chi arriva aspetta.
    Wait,
    /// Da nessuna parte: è finita.
    Gone,
}

/// Aspetta che il gioco si chiuda.
async fn game_over(app: &tauri::AppHandle) {
    while app.state::<Session>().game().status != "idle" {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Resta collegato finché si gioca. Se chi ospita se ne va e il server può passare di
/// mano, aspetta che un altro lo accenda e ci porta il gioco.
async fn remain(app: &tauri::AppHandle, link: Option<String>, first: Option<Connection>, port: u16, target: watch::Sender<Target>) {
    let link = Arc::new(Mutex::new(link));
    let mut conn = first;
    loop {
        if let Some(now) = conn.take() {
            tauri::async_runtime::spawn(tell_door(app.clone(), now.clone(), port, link.clone()));
            // Se la porta è già presa (il server è su questo stesso computer) la voce va da sola.
            let ear = UdpSocket::bind(("127.0.0.1", VOICE_PORT)).await;
            let voice = ear.ok().map(|ear| tauri::async_runtime::spawn(voice_to_friend(now.clone(), ear)));
            let over = tokio::select! {
                _ = game_over(app) => true,
                _ = now.closed() => false,
            };
            // Anche solo per lasciare libera la porta della voce, se adesso tocca a noi ospitare.
            if let Some(v) = voice {
                v.abort();
            }
            if over {
                return;
            }
        }
        let invite = lock(&link).as_deref().and_then(|l| Invite::parse(l).ok());
        let Some(invite) = &invite else {
            let _ = target.send(Target::Gone);
            return game_over(app).await;
        };
        let _ = target.send(Target::Wait);
        let search = async {
            loop {
                if let Some(port) = own_port(app, invite) {
                    return Err(port);
                }
                if !own_soon(app, invite) {
                    if let Ok((conn, ..)) = introduce(app, invite, || ()).await {
                        return Ok(conn);
                    }
                }
                tokio::time::sleep(Duration::from_millis(1200)).await;
            }
        };
        let found = tokio::select! {
            _ = game_over(app) => return,
            f = tokio::time::timeout(MOVE_LIMIT, search) => f,
        };
        match found {
            Ok(Ok(new)) => {
                let _ = target.send(Target::Friend(new.clone()));
                conn = Some(new);
            }
            Ok(Err(port)) => {
                let _ = target.send(Target::Here(port));
                // Adesso ospitiamo noi: se si spegne, si ricomincia ad aspettare.
                while own_port(app, invite).is_some() {
                    if app.state::<Session>().game().status == "idle" {
                        return;
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
            Err(_) => {
                let _ = target.send(Target::Gone);
                return game_over(app).await;
            }
        }
    }
}

/// Dice a chi ospita dove aspetta il nostro gioco, e resta in ascolto: se il link del
/// server cambia lo si viene a sapere da qui. Un launcher vecchio non capisce, e pazienza.
async fn tell_door(app: tauri::AppHandle, conn: Connection, port: u16, link: Arc<Mutex<Option<String>>>) {
    let Ok((mut tx, mut rx)) = conn.open_bi().await else { return };
    let _ = tx.write_all(&[&[wire::DOOR][..], &port.to_be_bytes()].concat()).await;
    while let Ok(code) = wire::receive::<_, String>(&mut rx).await {
        let Ok(new) = Invite::parse(&code) else { continue };
        *lock(&link) = Some(code.clone());
        // Anche l'isola se lo ricorda, per la prossima volta.
        let session = app.state::<Session>();
        let mut store = session.store();
        for p in store.profiles.iter_mut().filter(|p| !p.hidden && Invite::parse(&p.invite).is_ok_and(|i| i.token == new.token)) {
            p.invite = code.clone();
        }
        let _ = store.save();
    }
}

fn is_invited(server: &Server, invite: &Invite) -> bool {
    server.relay.as_ref().and_then(|r| r.public().ok()) == Some(invite.host_key)
}

/// Quel server è acceso qui, e pronto?
fn own_port(app: &tauri::AppHandle, invite: &Invite) -> Option<u16> {
    app.state::<Servers>().open().filter(|(s, _)| is_invited(s, invite)).map(|(_, port)| port)
}

/// Quel server si sta accendendo (o spegnendo) qui: inutile cercarlo in giro.
fn own_soon(app: &tauri::AppHandle, invite: &Invite) -> bool {
    let servers = app.state::<Servers>();
    let id = servers.live().id;
    !servers.is_off() && servers.server(&id).is_ok_and(|s| is_invited(&s, invite))
}

/// Chi ospitava passa il server ma vuole restare a giocare: anche il suo gioco avrà una
/// porta come quella degli amici. Restituisce quale.
pub async fn stay(app: &tauri::AppHandle, server: &Server) -> Result<u16, String> {
    let host = app.state::<Session>().store().settings.username.clone();
    let link = super::invite::of(server, &host)?.code();
    let door = TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
    let port = door.local_addr().map_err(|e| e.to_string())?.port();
    let (target, looking) = watch::channel(Target::Wait);
    let tunnel = tauri::async_runtime::spawn(carry(door, looking));
    let (app, id) = (app.clone(), server.id.clone());
    tauri::async_runtime::spawn(async move {
        // Il nostro deve prima finire di spegnersi.
        while app.state::<Servers>().is_using(&id) {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        remain(&app, Some(link), None, port, target).await;
        tunnel.abort();
    });
    Ok(port)
}

/// Chi ospita entra nel suo server, che sta su questo stesso computer.
pub async fn enter_own(app: tauri::AppHandle, id: String) -> Result<Profile, String> {
    let servers = app.state::<Servers>();
    let (server, port) = servers.open().filter(|(s, _)| s.id == id).ok_or("Il server non è ancora acceso")?;
    super::run::own_name(&app, &id)?;
    let host = app.state::<Session>().store().settings.username.clone();
    let card = servers.card(&server, &host);
    let own = app.state::<Session>().profile(&server.island).ok();
    let profile = match own {
        // L'isola da cui è nato, finché è ancora compatibile.
        Some(p) if !p.hidden && p.version == card.version && p.loader == card.loader => p,
        // Un server affidato: si usa l'isola con cui ci si giocava da ospiti.
        _ if card.link.as_deref().is_some_and(|l| guest_island(&app, l)) => island_for(&app, &card, card.link.as_deref().unwrap_or_default(), false)?,
        _ => {
            let p = island_for(&app, &card, &format!("mio:{}", server.id), true)?;
            let mut store = servers.store();
            if let Ok(s) = store.get_mut(&server.id) {
                s.island = p.id.clone();
            }
            store.save()?;
            p
        }
    };
    fill_island(&app, &profile, &card, Source::Local(server.path())).await?;
    // Riletto adesso: intanto può essere entrato qualcuno di nuovo.
    let join = Join { port, skins: skins::friends(&servers.server(&id)?) };
    session::play(app.clone(), profile.id.clone(), None, Some(join)).await?;
    Ok(profile)
}

/// C'è già un'isola nata da questo invito?
fn guest_island(app: &tauri::AppHandle, link: &str) -> bool {
    let token = |l: &str| Invite::parse(l).ok().map(|i| i.token);
    let wanted = token(link);
    wanted.is_some() && app.state::<Session>().store().profiles.iter().any(|p| !p.hidden && token(&p.invite) == wanted)
}

/// L'isola di quel server: quella già fatta, aggiornata, oppure una nuova.
fn island_for(app: &tauri::AppHandle, card: &Card, code: &str, hidden: bool) -> Result<Profile, String> {
    // Conta il segreto del server: l'indirizzo cambia quando può passare di mano.
    let same = |other: &str| match (Invite::parse(other), Invite::parse(code)) {
        (Ok(a), Ok(b)) => a.token == b.token,
        _ => other == code,
    };
    let session = app.state::<Session>();
    let mut store = session.store();
    let active = store.active.clone();
    let known = store.profiles.iter().find(|p| !p.invite.is_empty() && same(&p.invite)).map(|p| p.id.clone());
    let id = match known {
        Some(id) => id,
        None => {
            let draft = Profile { name: card.name.clone(), biome: card.biome.clone(), seed: card.seed, ..Profile::default() };
            store.create(draft)?.id
        }
    };
    let p = store.profile_mut(&id)?;
    p.version = card.version.clone();
    p.loader = card.loader.clone();
    p.loader_version = card.loader_version.clone();
    p.invite = card.link.clone().filter(|_| !hidden).unwrap_or_else(|| code.to_string());
    p.hidden = hidden;
    let copy = p.clone();
    // La propria resta dietro le quinte; quella di un amico si va a vederla, anche se c'era già.
    store.active = if hidden { active } else { id };
    store.normalize();
    store.save()?;
    Ok(copy)
}

async fn fill_island(app: &tauri::AppHandle, profile: &Profile, card: &Card, source: Source) -> Result<(), String> {
    let dir = profile.game_dir();
    let (card, first) = (card.clone(), !dir.join(MANAGED).exists());
    session::with_progress(app, &profile.id, |tracker| async move {
        // Da un modpack arrivano anche le sue impostazioni, ma solo la prima volta.
        if let (Some(url), true, Source::Friend(_)) = (&card.pack, first, &source) {
            // Le mod no: valgono quelle del server, che può averne cambiata qualcuna.
            modpack::fetch_url(url).await?.install_settings(&dir, &tracker).await?;
        }
        sync_mods(&dir, &card.mods, source, &tracker).await
    })
    .await?;
    session::finish_job(app);
    Ok(())
}

/// Porta nell'isola le mod che servono e toglie quelle di prima che non servono
/// più. Le mod aggiunte a mano da chi gioca non si toccano, a meno che siano la
/// stessa mod in un'altra versione: due copie insieme non partono.
async fn sync_mods(dir: &Path, needs: &[Need], source: Source, tracker: &Arc<Tracker>) -> Result<(), String> {
    let mods = dir.join("mods");
    let list = dir.join(MANAGED);
    let before: Vec<String> =
        std::fs::read_to_string(&list).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let here = content::hashes(&mods).await;
    let mut items = Vec::new();
    let mut by_hand = Vec::new();
    let mut ours: HashSet<String> = HashSet::new();
    for need in needs {
        let file = utils::bare_file_name(&need.file)?;
        if !content::is_mod_file(&file) {
            return Err(format!("Il server chiede un file che non è una mod: {}", file));
        }
        if let Some(same) = here.get(&need.sha1).filter(|f| content::is_mod_file(f)) {
            ours.insert(same.clone()); // c'è già, magari con un altro nome
            continue;
        }
        ours.insert(file.clone());
        match &need.url {
            Some(url) if !is_stranger(need) => items.push(DownloadItem {
                url: url.clone(),
                path: mods.join(&file),
                sha1: Some(need.sha1.clone()),
                size: Some(need.size),
            }),
            _ => by_hand.push((need, mods.join(&file))),
        }
    }
    tracker.phase("download");
    tracker.expect(by_hand.iter().map(|(n, _)| n.size).sum());
    downloader::download_all(downloader::missing(items, false).await, tracker).await?;
    for (need, path) in by_hand {
        std::fs::create_dir_all(&mods).map_err(|e| e.to_string())?;
        match &source {
            Source::Local(server) => {
                let from = ["mods", setup::CLIENT_MODS].iter().map(|f| server.join(f).join(&need.file)).find(|p| p.is_file());
                std::fs::copy(from.ok_or("Una mod del server è sparita")?, &path).map_err(|e| e.to_string())?;
                tracker.add(need.size);
            }
            Source::Friend(conn) => ask_file(conn, need, &path, tracker).await?,
        }
    }
    let wanted: HashSet<&str> = needs.iter().map(|n| n.file.as_str()).collect();
    for old in before.iter().filter(|f| !wanted.contains(f.as_str())) {
        if let Ok(name) = utils::bare_file_name(old) {
            let _ = crate::files::trash(&mods.join(name));
        }
    }
    drop_doubles(&mods, &ours);
    let names: Vec<&str> = needs.iter().map(|n| n.file.as_str()).collect();
    downloader::write_atomic(&list, serde_json::to_string(&names).unwrap_or_default().as_bytes())
}

/// Di ogni mod del server resta solo la sua versione: le altre vanno nel cestino.
fn drop_doubles(mods: &Path, ours: &HashSet<String>) {
    let here = mod_cards::in_folder(mods);
    let wanted: HashSet<&str> = here.iter().filter(|(f, _)| ours.contains(f)).map(|(_, c)| c.id()).collect();
    for (file, card) in &here {
        if !ours.contains(file) && wanted.contains(card.id()) {
            let _ = crate::files::trash(&mods.join(file));
        }
    }
}

/// Si fa passare un file da chi ospita, e controlla che sia proprio quello.
async fn ask_file(conn: &Connection, need: &Need, path: &Path, tracker: &Arc<Tracker>) -> Result<(), String> {
    let lost = |e: &dyn std::fmt::Display| format!("Collegamento interrotto mentre arrivava {}: {}", need.file, e);
    let (mut tx, mut rx) = conn.open_bi().await.map_err(|e| lost(&e))?;
    tx.write_u8(wire::FILE).await.map_err(|e| lost(&e))?;
    tx.write_all(need.sha1.as_bytes()).await.map_err(|e| lost(&e))?;
    let _ = tx.finish();
    let temp = TempFile::new()?;
    let mut file = tokio::fs::File::create(&temp.0).await.map_err(|e| e.to_string())?;
    let mut buf = vec![0; 64 * 1024];
    let mut got = 0u64;
    while let Some(n) = rx.read(&mut buf).await.map_err(|e| lost(&e))? {
        got += n as u64;
        if got > need.size {
            return Err(format!("{} è più grande del previsto", need.file));
        }
        file.write_all(&buf[..n]).await.map_err(|e| e.to_string())?;
        tracker.add(n as u64);
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);
    if !file_sha1(&temp.0).is_ok_and(|h| h.eq_ignore_ascii_case(&need.sha1)) {
        return Err(format!("{} è arrivata danneggiata", need.file));
    }
    std::fs::rename(&temp.0, path).or_else(|_| std::fs::copy(&temp.0, path).map(|_| ())).map_err(|e| e.to_string())
}

/// Il gioco crede di collegarsi a questo computer: noi portiamo tutto di là.
pub(super) async fn carry(door: TcpListener, target: watch::Receiver<Target>) {
    while let Ok((game, _)) = door.accept().await {
        let target = target.clone();
        tauri::async_runtime::spawn(async move {
            let _ = carry_one(game, target).await;
        });
    }
}

async fn carry_one(mut game: TcpStream, mut target: watch::Receiver<Target>) -> Result<(), String> {
    let _ = game.set_nodelay(true);
    // Quello che il gioco ha già detto: va ripetuto a chi alla fine lo accoglie.
    let mut said = Vec::new();
    loop {
        let now = target.borrow_and_update().clone();
        let done = match now {
            Target::Friend(conn) => match conn.open_bi().await {
                Ok((mut tx, mut rx)) => {
                    let _ = tx.write_u8(wire::GAME).await;
                    let done = through(&mut game, &mut said, &mut rx, &mut tx, true).await;
                    let _ = tx.finish();
                    done
                }
                Err(_) => false,
            },
            Target::Here(port) => match TcpStream::connect(("127.0.0.1", port)).await {
                Ok(mut server) => {
                    let _ = server.set_nodelay(true);
                    let (mut rx, mut tx) = server.split();
                    through(&mut game, &mut said, &mut rx, &mut tx, false).await
                }
                Err(_) => false,
            },
            Target::Wait => false,
            Target::Gone => return Ok(()),
        };
        if done {
            return Ok(());
        }
        hold(&mut game, &mut said, &mut target).await?;
    }
}

/// Fa passare il gioco di là. `false` se dall'altra parte non ha risposto nessuno: il
/// server sta passando di mano, e il gioco può ancora aspettare. Con `polite` una
/// chiusura educata è un no (il nome non è quello approvato), non un trasloco.
async fn through<R, W>(game: &mut TcpStream, said: &mut Vec<u8>, rx: &mut R, tx: &mut W, polite: bool) -> bool
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    if tx.write_all(said).await.is_err() {
        return false;
    }
    let (mut from_game, mut to_game) = game.split();
    let mut buf = vec![0; 16 * 1024];
    // Finché non arriva la prima risposta si tiene a mente quello che il gioco dice.
    loop {
        let mut more = [0; 2048];
        tokio::select! {
            got = rx.read(&mut buf) => match got {
                Ok(n) if n > 0 => {
                    if to_game.write_all(&buf[..n]).await.is_err() {
                        return true;
                    }
                    break;
                }
                Ok(_) => return polite,
                Err(_) => return false,
            },
            got = from_game.read(&mut more) => match got {
                Ok(n) if n > 0 => {
                    if said.len() < 64 * 1024 {
                        said.extend(&more[..n]);
                    }
                    if tx.write_all(&more[..n]).await.is_err() {
                        return false;
                    }
                }
                _ => return true, // il gioco se n'è andato
            },
        }
    }
    tokio::select! {
        _ = tokio::io::copy(&mut from_game, tx) => {}
        _ = tokio::io::copy(rx, &mut to_game) => {}
    }
    true
}

/// Tiene il gioco sulla schermata di caricamento finché non cambia qualcosa.
async fn hold(game: &mut TcpStream, said: &mut Vec<u8>, target: &mut watch::Receiver<Target>) -> Result<(), String> {
    let (mut asked, mut answered) = (0u32, 0u32);
    let mut late = Vec::new();
    let mut buf = [0; 1024];
    let mut tick = tokio::time::interval(PATIENCE);
    let gone = || "il gioco se n'è andato".to_string();
    loop {
        let entering = match wire::who_enters(said) {
            Entering::Login(_) => true,
            Entering::More => false,
            _ => return Err(gone()), // guardava soltanto se era acceso
        };
        tokio::select! {
            changed = target.changed() => {
                changed.map_err(|_| gone())?;
                break;
            }
            got = game.read(&mut buf) => {
                let n = got.ok().filter(|n| *n > 0).ok_or_else(gone)?;
                if entering {
                    late.extend(&buf[..n]);
                    answered += take_answers(&mut late)?;
                } else {
                    said.extend(&buf[..n]);
                }
            }
            _ = tick.tick(), if entering => {
                asked += 1;
                game.write_all(&wire::wait_question(asked as u8)).await.map_err(|_| gone())?;
            }
        }
    }
    // Il server nuovo non deve sentire le risposte alle nostre domande.
    while answered < asked {
        let n = tokio::time::timeout(Duration::from_secs(10), game.read(&mut buf)).await.map_err(|_| gone())?;
        let n = n.ok().filter(|n| *n > 0).ok_or_else(gone)?;
        late.extend(&buf[..n]);
        answered += take_answers(&mut late)?;
    }
    said.extend(late);
    Ok(())
}

/// Toglie le risposte intere e dice quante erano.
fn take_answers(data: &mut Vec<u8>) -> Result<u32, String> {
    let mut n = 0;
    while let Some(answer) = wire::wait_answer(data) {
        data.drain(..answer.map_err(|_| "il gioco ha detto altro".to_string())?);
        n += 1;
    }
    Ok(n)
}

/// L'altra metà della chat vocale.
pub(super) async fn voice_to_friend(conn: Connection, socket: UdpSocket) {
    let mut game = None;
    let mut buf = [0; 2048];
    loop {
        tokio::select! {
            got = socket.recv_from(&mut buf) => if let Ok((n, from)) = got {
                game = Some(from);
                let _ = conn.send_datagram(bytes::Bytes::copy_from_slice(&buf[..n]));
            },
            packet = conn.read_datagram() => match (packet, game) {
                (Ok(data), Some(to)) => drop(socket.send_to(&data, to).await),
                (Ok(_), None) => {}
                (Err(_), _) => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Il gioco arriva mentre il server passa di mano: aspetta, riceve le domande "un
    /// attimo", e alla fine entra nel server nuovo come se niente fosse.
    #[test]
    fn the_game_waits_for_the_new_host() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let door = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let at = door.local_addr().unwrap();
            let (target, looking) = watch::channel(Target::Wait);
            tokio::spawn(async move {
                let (game, _) = door.accept().await.unwrap();
                carry_one(game, looking).await
            });
            let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = server.local_addr().unwrap().port();

            let mut game = TcpStream::connect(at).await.unwrap();
            let hello = wire::tests::hello(3, "Ricky");
            game.write_all(&hello).await.unwrap();
            // La prima domanda arriva subito; il gioco risponde "non capisco"
            let mut question = vec![0; wire::wait_question(1).len()];
            game.read_exact(&mut question).await.unwrap();
            assert_eq!(question, wire::wait_question(1));
            game.write_all(&[3, 2, 1, 0]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            // Un server che non risponde (si sta spegnendo) non deve far cadere il gioco
            let closing = TcpListener::bind("127.0.0.1:0").await.unwrap();
            target.send(Target::Here(closing.local_addr().unwrap().port())).unwrap();
            drop(closing.accept().await.unwrap());
            game.read_exact(&mut question).await.unwrap();
            game.write_all(&[3, 2, 1, 0]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;

            target.send(Target::Here(port)).unwrap();
            let (mut inside, _) = server.accept().await.unwrap();
            let mut heard = vec![0; hello.len()];
            inside.read_exact(&mut heard).await.unwrap();
            assert_eq!(heard, hello, "il server nuovo sente solo il saluto");
            inside.write_all(b"benvenuto").await.unwrap();
            let mut said = [0; 9];
            game.read_exact(&mut said).await.unwrap();
            assert_eq!(&said, b"benvenuto");
            game.write_all(b"gioco").await.unwrap();
            let mut heard = [0; 5];
            inside.read_exact(&mut heard).await.unwrap();
            assert_eq!(&heard, b"gioco");
        });
    }

    #[test]
    fn only_our_mods_are_replaced() {
        let dir = std::env::temp_dir().join(format!("novacraft-visita-{}", std::process::id()));
        let (server, island) = (dir.join("server"), dir.join("isola"));
        std::fs::create_dir_all(server.join("mods")).unwrap();
        std::fs::create_dir_all(island.join("mods")).unwrap();
        std::fs::write(island.join("mods/mia.jar"), b"mia").unwrap();
        let need = |file: &str, data: &[u8]| {
            std::fs::write(server.join("mods").join(file), data).unwrap();
            let sha1 = file_sha1(&server.join("mods").join(file)).unwrap();
            Need { file: file.into(), sha1, size: data.len() as u64, url: None }
        };
        let (a, b) = (need("a.jar", b"uno"), need("b.jar", b"due"));
        let sync = |needs: Vec<Need>| {
            let (island, server) = (island.clone(), server.clone());
            tauri::async_runtime::block_on(async move { sync_mods(&island, &needs, Source::Local(server), &Tracker::new()).await })
        };
        sync(vec![a.clone()]).unwrap();
        assert!(island.join("mods/a.jar").is_file());
        sync(vec![b.clone()]).unwrap();
        assert!(!island.join("mods/a.jar").exists() && island.join("mods/b.jar").is_file());
        assert_eq!(std::fs::read(island.join("mods/mia.jar")).unwrap(), b"mia");
        // La stessa mod in un'altra versione, aggiornata nell'isola: resta quella del server
        let jar = |id: &str, version: &str| {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            zip.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut zip, format!(r#"{{"id":"{}","version":"{}"}}"#, id, version).as_bytes()).unwrap();
            zip.finish().unwrap().into_inner()
        };
        std::fs::write(island.join("mods/iris-2.jar"), jar("iris", "2")).unwrap();
        std::fs::write(island.join("mods/altra.jar"), jar("altra", "1")).unwrap();
        let iris = need("iris-1.jar", &jar("iris", "1"));
        sync(vec![iris.clone()]).unwrap();
        assert!(island.join("mods/iris-1.jar").is_file() && !island.join("mods/iris-2.jar").exists());
        assert!(island.join("mods/altra.jar").is_file() && island.join("mods/mia.jar").is_file());
        // E se quella giusta c'è già con un altro nome, non si tocca
        std::fs::rename(island.join("mods/iris-1.jar"), island.join("mods/rinominata.jar")).unwrap();
        sync(vec![iris]).unwrap();
        assert!(island.join("mods/rinominata.jar").is_file());
        // Un nome che prova a uscire dalla cartella, o un file che non è una mod
        assert!(sync(vec![Need { file: "../fuori.jar".into(), ..b.clone() }]).is_err());
        assert!(sync(vec![Need { file: "virus.exe".into(), ..b.clone() }]).is_err());
        assert!(is_stranger(&b) && is_stranger(&Need { url: Some("https://example.com/x.jar".into()), ..b.clone() }));
        assert!(!is_stranger(&Need { url: Some("https://cdn.modrinth.com/data/x.jar".into()), ..b }));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
