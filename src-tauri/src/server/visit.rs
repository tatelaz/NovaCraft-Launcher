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
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream, UdpSocket};

use super::invite::Invite;
use super::link::VOICE_PORT;
use super::run::Servers;
use super::{setup, skins};
use super::wire::{self, Card, Hello, Need, Refusal, Reply};
use crate::minecraft::downloader::{self, file_sha1, DownloadItem, TempFile, Tracker};
use crate::minecraft::session::{self, lock, Join, Session};
use crate::minecraft::{content, modpack};
use crate::store::Profile;
use crate::utils;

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
            servers.net.rest(!servers.is_off() || trying).await;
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
    let name = app.state::<Session>().store().settings.username.clone();
    let (conn, skin) = tokio::join!(reach(app, invite), skins::mine(&name));
    let conn = conn?;
    let (skin, custom) = skin.map_or((None, false), |(s, c)| (Some(s), c));
    let (mut tx, mut rx) = conn.open_bi().await.map_err(|_| Refusal::Off)?;
    wire::send(&mut tx, &Hello { token: invite.token, name, peek: false, skin, custom }).await.map_err(|_| Refusal::Off)?;
    loop {
        match wire::receive::<_, Reply>(&mut rx).await.map_err(|_| Refusal::Off)? {
            Reply::Wait => visits.change(app, |s| s.status = "waiting"),
            Reply::No { why } => {
                conn.close(0u32.into(), b"ok");
                return Err(why);
            }
            Reply::Welcome { card, skins } => {
                *lock(&visits.skins) = skins::unpack(skins);
                *lock(&visits.conn) = Some(conn);
                visits.change(app, |s| {
                    s.status = "ready";
                    s.strangers = card.mods.iter().filter(|n| is_stranger(n)).map(|n| n.file.clone()).collect();
                    s.card = Some(*card);
                });
                return Ok(());
            }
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
    let tunnel = tauri::async_runtime::spawn(carry(door, conn.clone()));
    // Se la porta è già presa (il server è su questo stesso computer) la voce va da sola.
    let ear = UdpSocket::bind(("127.0.0.1", VOICE_PORT)).await;
    let voice = ear.ok().map(|ear| tauri::async_runtime::spawn(voice_to_friend(conn.clone(), ear)));
    let join = Join { port, skins: lock(&visits.skins).clone() };
    let played = session::play(app.clone(), profile.id.clone(), None, Some(join)).await;
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        // Finché si gioca il collegamento resta su, anche senza finestra.
        while handle.state::<Session>().is_running() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        tunnel.abort();
        if let Some(v) = voice {
            v.abort();
        }
        handle.state::<Visits>().leave(&handle);
    });
    played.map(|_| profile)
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

/// L'isola di quel server: quella già fatta, aggiornata, oppure una nuova.
fn island_for(app: &tauri::AppHandle, card: &Card, code: &str, hidden: bool) -> Result<Profile, String> {
    let same = |other: &str| match (Invite::parse(other), Invite::parse(code)) {
        (Ok(a), Ok(b)) => a.host_key == b.host_key && a.token == b.token,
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
    p.invite = code.to_string();
    p.hidden = hidden;
    let copy = p.clone();
    if hidden {
        store.active = active; // non cambia l'isola che si stava guardando
    }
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
            modpack::fetch_url(url).await?.install(&dir, &tracker).await?;
        }
        sync_mods(&dir, &card.mods, source, &tracker).await
    })
    .await?;
    session::finish_job(app);
    Ok(())
}

/// Porta nell'isola le mod che servono e toglie quelle di prima che non servono
/// più. Le mod aggiunte a mano da chi gioca non si toccano mai.
async fn sync_mods(dir: &Path, needs: &[Need], source: Source, tracker: &Arc<Tracker>) -> Result<(), String> {
    let mods = dir.join("mods");
    let list = dir.join(MANAGED);
    let before: Vec<String> =
        std::fs::read_to_string(&list).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let here = content::hashes(&mods).await;
    let mut items = Vec::new();
    let mut by_hand = Vec::new();
    for need in needs {
        let file = utils::bare_file_name(&need.file)?;
        if !content::is_mod_file(&file) {
            return Err(format!("Il server chiede un file che non è una mod: {}", file));
        }
        if here.get(&need.sha1).is_some_and(|f| content::is_mod_file(f)) {
            continue;
        }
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
    let names: Vec<&str> = needs.iter().map(|n| n.file.as_str()).collect();
    downloader::write_atomic(&list, serde_json::to_string(&names).unwrap_or_default().as_bytes())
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
pub(super) async fn carry(door: TcpListener, conn: Connection) {
    while let Ok((game, _)) = door.accept().await {
        let conn = conn.clone();
        tauri::async_runtime::spawn(async move {
            let _ = carry_one(game, conn).await;
        });
    }
}

async fn carry_one(mut game: TcpStream, conn: Connection) -> Result<(), String> {
    let _ = game.set_nodelay(true);
    let (mut tx, mut rx) = conn.open_bi().await.map_err(|e| e.to_string())?;
    tx.write_u8(wire::GAME).await.map_err(|e| e.to_string())?;
    let (mut from_game, mut to_game) = game.split();
    tokio::select! {
        r = tokio::io::copy(&mut from_game, &mut tx) => { r.map_err(|e| e.to_string())?; }
        r = tokio::io::copy(&mut rx, &mut to_game) => { r.map_err(|e| e.to_string())?; }
    }
    let _ = tx.finish();
    Ok(())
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
        // Un nome che prova a uscire dalla cartella, o un file che non è una mod
        assert!(sync(vec![Need { file: "../fuori.jar".into(), ..b.clone() }]).is_err());
        assert!(sync(vec![Need { file: "virus.exe".into(), ..b.clone() }]).is_err());
        assert!(is_stranger(&b) && is_stranger(&Need { url: Some("https://example.com/x.jar".into()), ..b.clone() }));
        assert!(!is_stranger(&Need { url: Some("https://cdn.modrinth.com/data/x.jar".into()), ..b }));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
