//! La staffetta: un server che passa di mano senza fermare la partita.
//!
//! Chi ospita sceglie di chi fidarsi (i "custodi"). Ognuno di loro tiene sul suo
//! computer una copia del server, che si aggiorna da sola mentre si gioca: viaggiano
//! solo i pezzi cambiati (`copies.rs`). Quando chi ospita va a letto, un custode
//! accende la sua copia e gli altri ci si ritrovano dentro.
//!
//! Tre idee tengono insieme il tutto:
//! - il server ha una chiave sua, che i custodi si dividono: il link è legato a quella
//!   e non al computer di qualcuno, quindi resta lo stesso per sempre;
//! - ogni accensione è un "turno" e ogni copia un "passo": fra due copie vince quella
//!   col numero più alto, e la più vecchia non si butta mai (resta fra le copie);
//! - chi spegne lascia un biglietto pubblico accanto alla chiave ("turno 7, passo 3"):
//!   chi torna dopo sa se la sua copia è ancora buona, anche se gli altri dormono.

use futures_util::StreamExt;
use iroh::endpoint::{presets, Connection, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{Emitter, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use super::names;
use super::run::{self, Servers};
use super::store::{random_hex, Friend, Server};
use super::{link, setup, software, wire};
use crate::copies::{hash_of, Copy, Shelf};
use crate::minecraft::downloader::Tracker;
use crate::minecraft::session::{lock, Session};
use crate::store::now_ms;
use crate::utils;

pub const ALPN: &[u8] = b"novacraft/staffetta/1";
/// L'elenco dei file di un server con tante mod può essere lungo.
const MAX_LIST: u32 = 48 << 20;
/// Un file più grande di così in un server non c'è.
const MAX_PIECE: u32 = 512 << 20;
/// Quanti pezzi si chiedono per volta.
const BATCH: usize = 24;
/// Ogni quanto si fa una copia mentre si gioca.
pub const EVERY: Duration = Duration::from_secs(8 * 60);

/// Quello che si ricorda di un server con dei custodi.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Relay {
    /// La chiave segreta del server: ce l'hanno solo i custodi.
    pub key: String,
    /// Quante volte è stato acceso, da chiunque.
    pub turn: u64,
    /// Quante copie in questo turno.
    pub step: u64,
    /// Chi lo ha tenuto acceso per ultimo (la chiave del suo launcher).
    pub holder: String,
    pub keepers: Vec<Keeper>,
    /// Quale copia ho, e quale c'è davvero nella cartella del server.
    pub copy: u64,
    pub placed: u64,
    /// Quando è arrivata l'ultima copia.
    pub fresh: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Keeper {
    pub key: String,
    pub name: String,
}

impl Relay {
    pub fn secret(&self) -> Result<SecretKey, String> {
        Ok(SecretKey::from_bytes(&hex32(&self.key).ok_or("La chiave di questo server è rovinata")?))
    }
    pub fn public(&self) -> Result<[u8; 32], String> {
        Ok(*self.secret()?.public().as_bytes())
    }
    fn public_id(&self) -> String {
        self.secret().map(|s| s.public().to_string()).unwrap_or_default()
    }
    fn at(&self) -> (u64, u64) {
        (self.turn, self.step)
    }
    /// L'ultimo ad averlo tenuto acceso siamo noi, e la cartella è quella dell'ultima copia.
    pub fn is_latest_here(&self) -> bool {
        self.copy > 0 && self.placed == self.copy && me().is_ok_and(|m| m == self.holder)
    }
    pub fn trusts(&self, key: &str) -> bool {
        self.keepers.iter().any(|k| k.key == key)
    }
    fn name_of(&self, key: &str) -> String {
        self.keepers.iter().find(|k| k.key == key || k.key.starts_with(key)).map_or("Un amico".into(), |k| k.name.clone())
    }
}

fn hex32(text: &str) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// La chiave di questo launcher, come la vedono gli altri.
pub fn me() -> Result<String, String> {
    Ok(EndpointId::from_bytes(&link::public_key()?).map_err(|e| e.to_string())?.to_string())
}

// ---------- Come si parlano due custodi ----------

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "ask", rename_all = "lowercase")]
enum Ask {
    /// "Mi hai affidato un server: qual è?" (il segreto dell'invito lo indica)
    Mine { token: [u8; 8] },
    State { server: String },
    List { server: String },
    Pieces { server: String, hashes: Vec<String> },
    /// Resta in ascolto: da qui arrivano le novità, e si risponde sullo stesso canale.
    Watch { server: String, power: u32 },
}

/// A che punto è un server, visto da uno dei custodi.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Stand {
    turn: u64,
    step: u64,
    /// Acceso adesso, proprio da chi risponde.
    live: bool,
    server: Box<Server>,
}

impl Stand {
    fn at(&self) -> (u64, u64) {
        (self.turn, self.step)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "news", rename_all = "lowercase")]
enum News {
    Stand { stand: Stand },
    /// "Fra poco tocca a te": scarica quello che serve per accenderlo.
    Prepare,
    /// "Vai": da adesso lo tieni acceso tu.
    Take { stand: Stand },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "echo", rename_all = "lowercase")]
enum Echo {
    Have { turn: u64, step: u64 },
    Ready,
    Cannot { why: String },
}

/// Un custode in ascolto.
struct Watcher {
    news: mpsc::UnboundedSender<News>,
    have: (u64, u64),
    power: u32,
    ready: Option<Result<(), String>>,
}

#[derive(Default)]
pub struct Relays {
    /// Per ogni custode collegato adesso (la chiave del suo launcher).
    watchers: Mutex<HashMap<String, Watcher>>,
    /// Il server che sta per passare a qualcuno, e a chi.
    heir: Mutex<Option<String>>,
    /// L'indirizzo del server acceso, quello legato alla sua chiave.
    door: tokio::sync::Mutex<Option<Endpoint>>,
    /// Una copia alla volta.
    pulling: tokio::sync::Mutex<()>,
    /// Chi sta già seguendo quali server.
    following: Mutex<HashSet<String>>,
    /// Le cose da raccontare alla pagina, per server.
    shown: Mutex<HashMap<String, Shown>>,
    saved: AtomicBool,
    /// Chi prova a entrare adesso arriva già da un trasloco: deve aspettare quello nuovo.
    moving: AtomicBool,
}

/// Lo stato della staffetta, come lo vede la pagina.
#[derive(Serialize, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    /// "" = nessuno raggiungibile, "live" = acceso da un altro, "pulling" = arriva una copia,
    /// "ok" = la mia copia è l'ultima.
    pub status: &'static str,
    /// Chi lo tiene acceso.
    pub who: String,
    pub done: u64,
    pub total: u64,
    /// I custodi collegati adesso, col loro punteggio e se sono in pari.
    pub near: Vec<Near>,
}

#[derive(Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Near {
    pub key: String,
    pub name: String,
    pub power: u32,
    pub synced: bool,
}

/// Quanto è adatto questo computer a ospitare, da 0 a 100: conta soprattutto la memoria.
pub fn power() -> u32 {
    let ram = (utils::system_ram_mb() as f64 / 1024.0 / 32.0).min(1.0);
    let cores = (std::thread::available_parallelism().map_or(4, |n| n.get()) as f64 / 16.0).min(1.0);
    (ram * 60.0 + cores * 40.0).round() as u32
}

// ---------- Che cosa si copia ----------

/// I file che restano di ogni computer: programmi scaricabili, registri, copie, permessi.
fn stays(path: &str) -> bool {
    const FOLDERS: [&str; 12] =
        ["staffetta", "backups", "logs", "crash-reports", "cache", "libraries", "versions", "bundler", ".fabric", ".mixin.out", "ripristino.tmp", "debug"];
    const FILES: [&str; 8] =
        ["eula.txt", "ops.json", "ops.txt", "novacraft-installato.txt", "run.bat", "run.sh", "user_jvm_args.txt", "prova.log"];
    let first = path.split('/').next().unwrap_or(path);
    FOLDERS.contains(&first)
        || FILES.contains(&path)
        || path.ends_with("session.lock")
        || path.ends_with(".part")
        || path.starts_with("plugins/.paper-remapped")
        // Il programma del server (Forge vecchi): lo scarica ognuno per conto suo.
        || (!path.contains('/') && path.ends_with(".jar"))
}

fn shelf(server: &Server) -> Shelf {
    Shelf(server.path().join("staffetta"))
}

/// Il server raccontato a un altro custode: senza ciò che vale solo su questo computer.
fn export(server: &Server, my_key: &str, my_name: &str) -> Server {
    let mut out = Server { id: String::new(), dir: String::new(), island: String::new(), ram_mb: 0, last_backup: None, last_on: None, ..server.clone() };
    for c in out.names.iter_mut().filter(|c| c.key == names::HOST) {
        c.key = my_key.into();
    }
    out.friends.retain(|f| f.key != my_key);
    out.friends.push(Friend { key: my_key.into(), name: my_name.into(), allowed: true, last_seen: now_ms(), custom: false });
    if let Some(r) = &mut out.relay {
        r.placed = 0;
        if let Some(k) = r.keepers.iter_mut().find(|k| k.key == my_key) {
            k.name = my_name.into();
        }
    }
    out
}

/// Il contrario: quello che arriva diventa il mio, tenendo ciò che è di questo computer.
fn import(mine: &mut Server, theirs: &Server, my_key: &str) {
    let relay = mine.relay.clone().unwrap_or_default();
    let mut new = Server {
        id: mine.id.clone(),
        dir: mine.dir.clone(),
        island: mine.island.clone(),
        ram_mb: mine.ram_mb,
        last_backup: mine.last_backup,
        last_on: mine.last_on,
        created: mine.created,
        ..theirs.clone()
    };
    for c in new.names.iter_mut().filter(|c| c.key == my_key) {
        c.key = names::HOST.into();
    }
    new.friends.retain(|f| f.key != my_key);
    if let Some(r) = &mut new.relay {
        (r.copy, r.placed, r.fresh, r.turn, r.step) = (relay.copy, relay.placed, relay.fresh, relay.turn, relay.step);
    }
    *mine = new;
}

// ---------- Rispondere agli altri custodi ----------

fn find(servers: &Servers, public: &str) -> Option<Server> {
    servers.store().servers.iter().find(|s| s.relay.as_ref().is_some_and(|r| r.public_id() == public)).cloned()
}

fn stand(app: &tauri::AppHandle, server: &Server) -> Option<Stand> {
    let relay = server.relay.as_ref()?;
    let name = app.state::<Session>().store().settings.username.clone();
    let servers = app.state::<Servers>();
    let live = servers.is_using(&server.id) && servers.live().status != "preparing";
    Some(Stand { turn: relay.turn, step: relay.step, live, server: Box::new(export(server, &me().ok()?, &name)) })
}

/// Un altro launcher si è collegato per la staffetta.
pub async fn serve(app: tauri::AppHandle, conn: Connection) {
    let peer = conn.remote_id().to_string();
    while let Ok((tx, rx)) = conn.accept_bi().await {
        let (app, peer) = (app.clone(), peer.clone());
        tauri::async_runtime::spawn(async move {
            if let Err(e) = answer(&app, &peer, tx, rx).await {
                eprintln!("[NovaCraft] staffetta: {}", e);
            }
        });
    }
    app.state::<Servers>().relays.leave(&app, &peer);
}

async fn answer(app: &tauri::AppHandle, peer: &str, mut tx: SendStream, mut rx: RecvStream) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let ask: Ask = tokio::time::timeout(Duration::from_secs(20), wire::receive(&mut rx)).await.map_err(|_| "tempo scaduto")??;
    let server = match &ask {
        Ask::Mine { token } => servers.store().servers.iter().find(|s| s.token_bytes() == *token).cloned(),
        Ask::State { server } | Ask::List { server } | Ask::Pieces { server, .. } | Ask::Watch { server, .. } => find(&servers, server),
    };
    // A chi non è un custode non si dice nemmeno che il server esiste.
    let server = server.filter(|s| s.relay.as_ref().is_some_and(|r| r.trusts(peer))).ok_or("chiede chi non è un custode")?;
    match ask {
        Ask::Mine { .. } | Ask::State { .. } => {
            wire::send(&mut tx, &stand(app, &server).ok_or("niente da dire")?).await?;
        }
        Ask::List { .. } => {
            let copy = server.relay.as_ref().and_then(|r| shelf(&server).get(r.copy)).ok_or("ancora nessuna copia")?;
            wire::send(&mut tx, &copy).await?;
        }
        Ask::Pieces { hashes, .. } => {
            let shelf = shelf(&server);
            for hash in hashes.iter().take(BATCH) {
                let data = if shelf.has(hash) { tokio::fs::read(shelf.piece(hash)).await.unwrap_or_default() } else { Vec::new() };
                tx.write_u32_le(data.len() as u32).await.map_err(|e| e.to_string())?;
                tx.write_all(&data).await.map_err(|e| e.to_string())?;
            }
        }
        Ask::Watch { power, .. } => return watched(app, peer, &server, power, tx, rx).await,
    }
    tx.finish().map_err(|e| e.to_string())
}

/// Un custode resta in ascolto: gli si raccontano le novità e si ascolta a che punto è.
async fn watched(app: &tauri::AppHandle, peer: &str, server: &Server, power: u32, mut tx: SendStream, mut rx: RecvStream) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let (news, mut inbox) = mpsc::unbounded_channel();
    if let Some(stand) = stand(app, server) {
        let _ = news.send(News::Stand { stand });
    }
    lock(&servers.relays.watchers).insert(peer.to_string(), Watcher { news, have: (0, 0), power, ready: None });
    servers.relays.show_near(app);
    let talk = async {
        while let Some(n) = inbox.recv().await {
            wire::send(&mut tx, &n).await?;
        }
        Ok::<_, String>(())
    };
    let hear = async {
        loop {
            let echo: Echo = wire::receive(&mut rx).await?;
            if let Some(w) = lock(&servers.relays.watchers).get_mut(peer) {
                match echo {
                    Echo::Have { turn, step } => w.have = (turn, step),
                    Echo::Ready => w.ready = Some(Ok(())),
                    Echo::Cannot { why } => w.ready = Some(Err(why)),
                }
            }
            servers.relays.show_near(app);
        }
    };
    let end: Result<(), String> = tokio::select! { r = talk => r, r = hear => r };
    servers.relays.leave(app, peer);
    end.or(Ok(())) // se n'è andato: è normale
}

impl Relays {
    fn leave(&self, app: &tauri::AppHandle, peer: &str) {
        if lock(&self.watchers).remove(peer).is_some() {
            self.show_near(app);
        }
    }

    fn tell(&self, news: &News) {
        for w in lock(&self.watchers).values() {
            let _ = w.news.send(news.clone());
        }
    }

    pub fn is_moving(&self) -> bool {
        self.moving.load(Ordering::Relaxed)
    }

    /// Il registro dice che il mondo è salvato.
    pub fn world_saved(&self) {
        self.saved.store(true, Ordering::Relaxed);
    }

    pub fn shown(&self) -> HashMap<String, Shown> {
        lock(&self.shown).clone()
    }

    fn show(&self, app: &tauri::AppHandle, id: &str, edit: impl FnOnce(&mut Shown)) {
        let all = {
            let mut all = lock(&self.shown);
            let one = all.entry(id.to_string()).or_default();
            let before = one.clone();
            edit(one);
            if *one == before {
                return;
            }
            all.clone()
        };
        let _ = app.emit("relay", all);
    }

    /// Aggiorna l'elenco dei custodi collegati al server acceso qui.
    fn show_near(&self, app: &tauri::AppHandle) {
        let servers = app.state::<Servers>();
        let Ok(server) = servers.server(&servers.live().id) else { return };
        let Some(relay) = &server.relay else { return };
        let mut near: Vec<Near> = lock(&self.watchers)
            .iter()
            .filter(|(k, _)| relay.trusts(k))
            .map(|(k, w)| Near { key: k.clone(), name: relay.name_of(k), power: w.power, synced: w.have == relay.at() && relay.copy > 0 })
            .collect();
        near.sort_by_key(|n| std::cmp::Reverse(n.power));
        self.show(app, &server.id, |s| s.near = near);
    }
}

// ---------- Il server acceso qui ----------

/// Il server è acceso: gli si apre l'indirizzo legato alla sua chiave, quello del link.
pub async fn open_door(app: &tauri::AppHandle, server: &Server) -> Result<(), String> {
    let Some(relay) = &server.relay else { return Ok(()) };
    let servers = app.state::<Servers>();
    let mut slot = servers.relays.door.lock().await;
    if slot.is_some() {
        return Ok(());
    }
    let endpoint = Endpoint::builder(presets::N0)
        .secret_key(relay.secret()?)
        .alpns(vec![wire::ALPN.to_vec(), ALPN.to_vec()])
        .bind()
        .await
        .map_err(|e| format!("Collegamento non riuscito: {}", e))?;
    leave_note(&endpoint, relay, true);
    let (handle, door) = (app.clone(), endpoint.clone());
    tauri::async_runtime::spawn(async move { link::listen(handle, door).await });
    tokio::time::timeout(Duration::from_secs(25), endpoint.online()).await.map_err(|_| "Senza internet")?;
    *slot = Some(endpoint);
    Ok(())
}

/// Il biglietto pubblico: solo numeri, niente nomi.
fn leave_note(endpoint: &Endpoint, relay: &Relay, on: bool) {
    let holder: String = relay.holder.chars().take(10).collect();
    let text = format!("nc1 {} {} {} {}", relay.turn, relay.step, if holder.is_empty() { "-" } else { &holder }, if on { "on" } else { "off" });
    endpoint.set_user_data_for_address_lookup(text.parse().ok());
}

#[derive(Debug, PartialEq, Clone)]
struct Note {
    turn: u64,
    step: u64,
    holder: String,
}

fn read_note(text: &str) -> Option<Note> {
    let mut parts = text.split(' ');
    (parts.next()? == "nc1").then_some(())?;
    Some(Note { turn: parts.next()?.parse().ok()?, step: parts.next()?.parse().ok()?, holder: parts.next()?.to_string() })
}

/// Il biglietto lasciato dall'ultimo che ha tenuto acceso il server.
///
/// Le risposte sono più d'una, e la prima è spesso un ricordo di qualche minuto fa:
/// si ascoltano tutte e vale la più avanti, se no si accenderebbe una copia vecchia.
async fn find_note(app: &tauri::AppHandle, relay: &Relay) -> Option<Note> {
    let endpoint = app.state::<Servers>().net.endpoint().await.ok()?;
    let id = EndpointId::from_bytes(&relay.public().ok()?).ok()?;
    let mut found = Box::pin(endpoint.address_lookup().ok()?.resolve(id));
    let mut notes = Vec::new();
    let search = async {
        while let Some(item) = found.next().await {
            if let Ok(Ok(item)) = item {
                notes.extend(item.user_data().and_then(|d| read_note(d.as_ref())));
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(8), search).await;
    latest(notes)
}

fn latest(notes: Vec<Note>) -> Option<Note> {
    notes.into_iter().max_by_key(|n| (n.turn, n.step))
}

/// Chiude l'indirizzo del server, lasciando scritto a che punto si è arrivati.
async fn close_door(app: &tauri::AppHandle, id: &str) {
    let servers = app.state::<Servers>();
    let Some(endpoint) = servers.relays.door.lock().await.take() else { return };
    if let Some(relay) = servers.server(id).ok().and_then(|s| s.relay) {
        leave_note(&endpoint, &relay, false);
        tokio::time::sleep(Duration::from_millis(1800)).await; // il tempo di pubblicarlo
    }
    endpoint.close().await;
}

/// Una copia del server com'è adesso. Se è acceso, prima gli si fa salvare tutto.
/// Va chiamata da un thread qualsiasi, non da quello della pagina.
pub fn snapshot(app: &tauri::AppHandle, id: &str) -> Result<(), String> {
    // Due insieme si farebbero i dispetti: una riaccende i salvataggi mentre l'altra copia.
    static ONE: Mutex<()> = Mutex::new(());
    let _alone = lock(&ONE);
    let servers = app.state::<Servers>();
    let server = servers.server(id)?;
    if server.relay.is_none() {
        return Ok(());
    }
    let running = servers.is_using(id) && servers.live().status == "on";
    if running {
        servers.relays.saved.store(false, Ordering::Relaxed);
        servers.command("save-off")?;
        servers.command("save-all flush")?;
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(200));
            if servers.relays.saved.load(Ordering::Relaxed) {
                break;
            }
        }
    }
    let taken = shelf(&server).take(&server.path(), "auto", &stays, &|| false);
    if running {
        let _ = servers.command("save-on");
    }
    let copy = taken?;
    {
        let mut store = servers.store();
        let relay = store.get_mut(id)?.relay.as_mut().ok_or("niente staffetta")?;
        if relay.copy != copy.time {
            relay.step += 1;
            (relay.copy, relay.placed, relay.fresh) = (copy.time, copy.time, now_ms());
        }
        store.save()?;
    }
    shelf(&server).tidy();
    let server = servers.server(id)?;
    if let Some(stand) = stand(app, &server) {
        servers.relays.tell(&News::Stand { stand });
    }
    if let (Ok(slot), Some(relay)) = (servers.relays.door.try_lock(), &server.relay) {
        if let Some(endpoint) = slot.as_ref() {
            leave_note(endpoint, relay, true);
        }
    }
    servers.relays.show_near(app);
    Ok(())
}

/// Il server si è spento: ultima copia, il tempo che arrivi ai custodi, e se qualcuno
/// lo aspetta gli si dà il via. Chiamata dal thread che guardava il server.
pub fn after_stop(app: &tauri::AppHandle, id: &str) {
    let servers = app.state::<Servers>();
    let Some(relay) = servers.server(id).ok().and_then(|s| s.relay) else { return };
    if let Err(e) = snapshot(app, id) {
        eprintln!("[NovaCraft] ultima copia: {}", e);
    }
    let now = servers.server(id).ok().and_then(|s| s.relay).unwrap_or(relay);
    let heir = lock(&servers.relays.heir).take();
    servers.relays.moving.store(false, Ordering::Relaxed);
    // Chi riceve ha bisogno di tutto; agli altri si lascia un po' di tempo.
    for tick in 0..600 {
        let late = lock(&servers.relays.watchers).iter().any(|(k, w)| now.trusts(k) && w.have < now.at() && heir.as_ref().is_none_or(|h| h == k));
        if !late || (heir.is_none() && tick > 300) {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if let (Some(to), Ok(server)) = (&heir, servers.server(id)) {
        let stand = stand(app, &server).map(|s| Stand { live: false, ..s });
        if let (Some(w), Some(stand)) = (lock(&servers.relays.watchers).get(to), stand) {
            let _ = w.news.send(News::Take { stand });
        }
        std::thread::sleep(Duration::from_millis(400)); // che parta prima di chiudere
    }
    tauri::async_runtime::block_on(close_door(app, id));
    servers.relays.show(app, id, |s| s.near.clear());
}

/// Passa il server acceso a un custode, con tutti dentro.
pub async fn pass(app: &tauri::AppHandle, id: &str, to: &str) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let (server, _) = servers.open().filter(|(s, _)| s.id == id).ok_or("Il server non è acceso")?;
    let relay = server.relay.clone().ok_or("Questo server non ha custodi")?;
    let name = relay.name_of(to);
    let gone = || format!("{} non è più collegato", name);
    {
        let mut all = lock(&servers.relays.watchers);
        let w = all.get_mut(to).ok_or_else(gone)?;
        w.ready = None;
        let _ = w.news.send(News::Prepare);
    }
    servers.change(app, |l| l.passing = name.clone());
    let result = async {
        // La prima volta deve scaricare il programma del server.
        let mut ready = None;
        for _ in 0..1500 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            ready = lock(&servers.relays.watchers).get(to).ok_or_else(gone)?.ready.clone();
            if ready.is_some() {
                break;
            }
        }
        ready.ok_or_else(|| format!("{} non risponde", name))??;
        // Quasi tutto parte adesso, mentre si gioca ancora: dopo resta solo l'ultimo pezzetto.
        let (handle, own) = (app.clone(), id.to_string());
        tauri::async_runtime::spawn_blocking(move || snapshot(&handle, &own)).await.map_err(|e| e.to_string())??;
        let wanted = servers.server(id)?.relay.ok_or("niente staffetta")?.at();
        for _ in 0..1500 {
            let have = lock(&servers.relays.watchers).get(to).ok_or_else(gone)?.have;
            if have >= wanted {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Err(format!("La copia per {} ci mette troppo: riprova fra poco", name))
    }
    .await;
    if let Err(e) = result {
        servers.change(app, |l| l.passing.clear());
        return Err(e);
    }
    move_players(app, &server, &name).await;
    *lock(&servers.relays.heir) = Some(to.to_string());
    run::stop(app).inspect_err(|_| drop(lock(&servers.relays.heir).take()))
}

/// Manda ognuno alla porta del suo launcher, che lo tiene in attesa e lo porta nel
/// server nuovo. Il gioco sa farlo dalla 1.20.5; prima bisogna rientrare a mano.
async fn move_players(app: &tauri::AppHandle, server: &Server, to: &str) {
    let servers = app.state::<Servers>();
    let say = |text: String| {
        let _ = servers.command(&format!("tellraw @a {{\"text\":\"[NovaCraft] {}\",\"color\":\"yellow\"}}", text));
    };
    if !can_transfer(&server.version) {
        announce(app, server); // così l'isola di ognuno sa già dove tornare
        say(format!("Il server passa a {}. Quando vi fa uscire, chiudete il gioco e premete di nuovo Entra: ci vuole un minuto.", to));
        return tokio::time::sleep(Duration::from_secs(4)).await;
    }
    say(format!("Il server passa a {}: restate qui, vi ci porto io.", to));
    tokio::time::sleep(Duration::from_secs(3)).await;
    servers.relays.moving.store(true, Ordering::Relaxed);
    announce(app, server);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut doors = servers.net.doors();
    let host = app.state::<Session>().store().settings.username.clone();
    if servers.live().players.contains(&host) {
        // Anche chi ospitava può restare a giocare, da adesso come gli altri.
        match super::visit::stay(app, server).await {
            Ok(port) => doors.push((host, port)),
            Err(e) => eprintln!("[NovaCraft] chi ospitava non può restare: {}", e),
        }
    }
    for (name, port) in doors {
        let _ = servers.command(&format!("transfer 127.0.0.1 {} {}", port, name));
    }
    tokio::time::sleep(Duration::from_millis(1200)).await;
}

/// Dice a chi è dentro qual è il link del server.
fn announce(app: &tauri::AppHandle, server: &Server) {
    let host = app.state::<Session>().store().settings.username.clone();
    if let Ok(invite) = super::invite::of(server, &host) {
        app.state::<Servers>().net.announce(&invite.code());
    }
}

pub fn can_transfer(version: &str) -> bool {
    crate::minecraft::loader::version_key(version) >= crate::minecraft::loader::version_key("1.20.5")
}

// ---------- Seguire un server che è altrove ----------

/// C'è almeno un server con dei custodi? Allora il collegamento resta aperto.
pub fn any(app: &tauri::AppHandle) -> bool {
    app.state::<Servers>().store().servers.iter().any(|s| s.relay.is_some())
}

/// Comincia a seguire i server affidati (o prestati). Si può chiamare quante volte si vuole.
pub fn follow_all(app: &tauri::AppHandle) {
    let servers = app.state::<Servers>();
    let ids: Vec<String> = servers.store().servers.iter().filter(|s| s.relay.is_some()).map(|s| s.id.clone()).collect();
    for id in ids {
        if lock(&servers.relays.following).insert(id.clone()) {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { follow(app, id).await });
        }
    }
}

async fn follow(app: tauri::AppHandle, id: String) {
    let servers = app.state::<Servers>();
    let _ = servers.net.listen(&app).await;
    loop {
        let Some(server) = servers.server(&id).ok().filter(|s| s.relay.is_some()) else { break };
        let relay = server.relay.clone().unwrap_or_default();
        if servers.is_using(&id) {
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        }
        // Prima chi lo tiene acceso, poi gli altri custodi che hanno il launcher aperto.
        let live = async { connect(&app, &relay.public()?, 9).await }.await;
        if let Ok(conn) = live {
            if let Err(e) = watch(&app, &id, &conn).await {
                eprintln!("[NovaCraft] staffetta: {}", e);
            }
            conn.close(0u32.into(), b"ciao");
            servers.relays.show(&app, &id, |s| *s = Shown::default());
            tokio::time::sleep(Duration::from_secs(3)).await;
            continue;
        }
        if meet(&app, &id).await.is_ok() {
            // Mod o impostazioni cambiate a server spento: sono una copia nuova anche loro.
            let (handle, own) = (app.clone(), id.clone());
            let _ = tauri::async_runtime::spawn_blocking(move || note_changes(&handle, &own)).await;
        }
        tokio::time::sleep(Duration::from_secs(45)).await;
    }
    lock(&servers.relays.following).remove(&id);
}

/// Se l'ultima copia è la nostra e la cartella è cambiata, se ne fa una nuova. Guarda
/// solo grandezze e date, quindi quando non è cambiato niente è un attimo.
fn note_changes(app: &tauri::AppHandle, id: &str) {
    let servers = app.state::<Servers>();
    let Some(relay) = servers.server(id).ok().and_then(|s| s.relay) else { return };
    if relay.is_latest_here() && servers.is_off() {
        if let Err(e) = snapshot(app, id) {
            eprintln!("[NovaCraft] copia per i custodi: {}", e);
        }
    }
}

async fn connect(app: &tauri::AppHandle, key: &[u8; 32], secs: u64) -> Result<Connection, String> {
    let endpoint = app.state::<Servers>().net.endpoint().await?;
    let id = EndpointId::from_bytes(key).map_err(|e| e.to_string())?;
    let connecting = endpoint.connect(EndpointAddr::from(id), ALPN);
    tokio::time::timeout(Duration::from_secs(secs), connecting).await.map_err(|_| "nessuno risponde")?.map_err(|e| e.to_string())
}

async fn ask<T: serde::de::DeserializeOwned>(conn: &Connection, ask: &Ask) -> Result<T, String> {
    let (mut tx, mut rx) = conn.open_bi().await.map_err(|e| e.to_string())?;
    wire::send(&mut tx, ask).await?;
    tokio::time::timeout(Duration::from_secs(40), wire::receive_up_to(&mut rx, MAX_LIST)).await.map_err(|_| "tempo scaduto")?
}

/// Resta collegato a chi lo tiene acceso: riceve le copie e, se tocca a noi, accende.
async fn watch(app: &tauri::AppHandle, id: &str, conn: &Connection) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let public = servers.server(id)?.relay.ok_or("niente staffetta")?.public_id();
    let (mut tx, mut rx) = conn.open_bi().await.map_err(|e| e.to_string())?;
    wire::send(&mut tx, &Ask::Watch { server: public, power: power() }).await?;
    loop {
        let news: News = wire::receive_up_to(&mut rx, MAX_LIST).await?;
        match news {
            News::Stand { stand } => {
                let who = holder_name(&stand);
                if stand.live {
                    servers.relays.show(app, id, |s| (s.status, s.who) = ("live", who.clone()));
                }
                let pulled = pull(app, id, conn, &stand).await;
                if let Err(e) = &pulled {
                    eprintln!("[NovaCraft] copia non arrivata: {}", e);
                }
                servers.relays.show(app, id, |s| s.status = if stand.live { "live" } else { "ok" });
                let (turn, step) = servers.server(id)?.relay.map_or((0, 0), |r| r.at());
                wire::send(&mut tx, &Echo::Have { turn, step }).await?;
            }
            News::Prepare => {
                let echo = match get_ready(app, id).await {
                    Ok(()) => Echo::Ready,
                    Err(why) => Echo::Cannot { why },
                };
                wire::send(&mut tx, &echo).await?;
            }
            News::Take { stand } => {
                pull(app, id, conn, &stand).await?;
                servers.relays.show(app, id, |s| *s = Shown::default());
                let (app, id) = (app.clone(), id.to_string());
                tauri::async_runtime::spawn(async move {
                    // Chi lo aveva sta chiudendo il suo indirizzo: dal nostro si passa subito dopo.
                    if let Err(e) = run::start(app.clone(), id, How::Handed).await {
                        eprintln!("[NovaCraft] il server passato non si accende: {}", e);
                        let _ = app.emit("relay-failed", e);
                    }
                });
                return Ok(());
            }
        }
    }
}

fn holder_name(stand: &Stand) -> String {
    stand.server.relay.as_ref().map(|r| r.name_of(&r.holder)).unwrap_or_default()
}

/// Tutto ciò che serve per accenderlo in fretta, scaricato prima.
async fn get_ready(app: &tauri::AppHandle, id: &str) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let server = servers.server(id)?;
    if !servers.store().eula {
        return Err("deve prima accettare le regole di Minecraft per i server, dal suo launcher".to_string());
    }
    if !servers.is_off() {
        return Err("ha già un altro server acceso".to_string());
    }
    software::prepare(&server, &Tracker::new()).await.map(|_| ())
}

/// Chiede agli altri custodi con il launcher aperto se hanno una copia più nuova.
async fn meet(app: &tauri::AppHandle, id: &str) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let relay = servers.server(id)?.relay.ok_or("niente staffetta")?;
    let (mine, public) = (me()?, relay.public_id());
    let others = relay.keepers.iter().filter(|k| k.key != mine).map(|k| {
        let public = public.clone();
        async move {
            let key: EndpointId = k.key.parse().ok()?;
            let conn = connect(app, key.as_bytes(), 7).await.ok()?;
            let stand: Stand = ask(&conn, &Ask::State { server: public }).await.ok()?;
            Some((conn, stand))
        }
    });
    let found: Vec<(Connection, Stand)> = futures_util::future::join_all(others).await.into_iter().flatten().collect();
    if let Some((conn, stand)) = found.iter().max_by_key(|(_, s)| s.at()) {
        if stand.at() > relay.at() {
            pull(app, id, conn, stand).await?;
        }
        servers.relays.show(app, id, |s| s.status = "ok");
    }
    for (conn, _) in found {
        conn.close(0u32.into(), b"ciao");
    }
    Ok(())
}

/// Porta qui una copia più nuova della nostra: prima l'elenco, poi solo i pezzi che mancano.
/// La cartella del server non si tocca: succede quando lo si accende (`place`).
async fn pull(app: &tauri::AppHandle, id: &str, conn: &Connection, stand: &Stand) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let _one = servers.relays.pulling.lock().await;
    let server = servers.server(id)?;
    let relay = server.relay.clone().ok_or("niente staffetta")?;
    let my_key = me()?;
    if stand.at() <= relay.at() && relay.copy > 0 {
        return Ok(());
    }
    if stand.server.relay.as_ref().is_none_or(|r| r.copy == 0) {
        return Ok(()); // non ne ha ancora fatta nessuna
    }
    let public = relay.public_id();
    let copy: Copy = ask(conn, &Ask::List { server: public.clone() }).await?;
    if copy.files.iter().any(|f| !utils::is_inside(&f.path) || stays(&f.path)) {
        return Err("la copia contiene file che non dovrebbe avere".to_string());
    }
    let shelf = shelf(&server);
    let mut sizes: HashMap<String, u64> = HashMap::new();
    for f in copy.files.iter().filter(|f| !shelf.has(&f.hash)) {
        sizes.insert(f.hash.clone(), f.size);
    }
    let total: u64 = sizes.values().sum();
    if utils::free_space(&utils::get_novacraft_dir()).is_some_and(|free| free < total * 2 + (1 << 30)) {
        return Err("sul disco non c'è spazio per la copia del server".to_string());
    }
    let before = servers.relays.shown().get(id).cloned().unwrap_or_default().status;
    if total > 0 {
        servers.relays.show(app, id, |s| (s.status, s.done, s.total) = ("pulling", 0, total));
    }
    let missing: Vec<String> = sizes.into_keys().collect();
    let mut done = 0;
    for part in missing.chunks(BATCH) {
        let (mut tx, mut rx) = conn.open_bi().await.map_err(|e| e.to_string())?;
        wire::send(&mut tx, &Ask::Pieces { server: public.clone(), hashes: part.to_vec() }).await?;
        for hash in part {
            let len = rx.read_u32_le().await.map_err(|e| e.to_string())?;
            if len > MAX_PIECE {
                return Err("un pezzo della copia è troppo grande".to_string());
            }
            let mut data = vec![0; len as usize];
            rx.read_exact(&mut data).await.map_err(|e| e.to_string())?;
            // Il nome di un pezzo è il suo contenuto: se non torna, non è quello.
            if hash_of(&data) != *hash {
                return Err("un pezzo della copia è arrivato danneggiato".to_string());
            }
            shelf.store(&data)?;
            done += len as u64;
            servers.relays.show(app, id, |s| s.done = done);
        }
    }
    shelf.save(&copy)?;
    {
        let mut store = servers.store();
        let mine = store.get_mut(id)?;
        import(mine, &stand.server, &my_key);
        if let Some(r) = &mut mine.relay {
            (r.turn, r.step, r.copy, r.fresh) = (stand.turn, stand.step, copy.time, now_ms());
        }
        store.save()?;
    }
    shelf.tidy();
    servers.relays.show(app, id, |s| (s.status, s.done, s.total) = (if before == "pulling" { "ok" } else { before }, 0, 0));
    let _ = app.emit("servers-changed", ());
    Ok(())
}

// ---------- Accendere la propria copia ----------

/// Perché lo si accende.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum How {
    /// L'ha chiesto una persona: prima si controlla tutto.
    Check,
    /// Una persona ha deciso di partire comunque dalla sua copia.
    Anyway,
    /// Ce l'ha appena passato chi lo teneva acceso.
    Handed,
}

/// Si può accendere qui? Controlla che non lo stia già tenendo un altro e che la copia
/// sia l'ultima, la mette al suo posto e apre un turno nuovo.
///
/// Gli errori che la pagina sa spiegare cominciano con "staffetta:".
pub async fn take_turn(app: &tauri::AppHandle, id: &str, how: How) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let Some(relay) = servers.server(id)?.relay else { return Ok(()) };
    let my_key = me()?;
    let _ = servers.net.listen(app).await;
    let mut known = relay.at();
    if how == How::Check {
        let public = relay.public()?;
        let live = async {
            let conn = connect(app, &public, 8).await.ok()?;
            let stand: Option<Stand> = ask(&conn, &Ask::State { server: relay.public_id() }).await.ok();
            conn.close(0u32.into(), b"ciao");
            stand.filter(|s| s.live)
        };
        // Tutto insieme: chi aspetta davanti a "Accendi" non deve aspettare tre volte.
        let (live, _, note) = tokio::join!(live, meet(app, id), find_note(app, &relay));
        if let Some(stand) = live {
            return Err(format!("staffetta:acceso:{}", holder_name(&stand)));
        }
        let now = servers.server(id)?.relay.ok_or("niente staffetta")?;
        known = now.at();
        if let Some(note) = note {
            let theirs = (note.turn, note.step);
            if theirs > known && !my_key.starts_with(&note.holder) {
                return Err(format!("staffetta:indietro:{}:{}", now.name_of(&note.holder), now.fresh));
            }
            known = known.max(theirs);
        }
    } else if how == How::Anyway {
        if let Some(note) = find_note(app, &relay).await {
            known = known.max((note.turn, note.step));
        }
    }
    let (handle, own) = (app.clone(), id.to_string());
    tauri::async_runtime::spawn_blocking(move || place(&handle, &own)).await.map_err(|e| e.to_string())??;
    let mut store = servers.store();
    if let Some(r) = &mut store.get_mut(id)?.relay {
        (r.turn, r.step, r.holder) = (known.0.max(r.turn) + 1, 0, my_key);
    }
    store.save()
}

/// Mette nella cartella del server l'ultima copia arrivata. Quello che c'era prima
/// diventa a sua volta una copia: non si perde niente.
fn place(app: &tauri::AppHandle, id: &str) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let server = servers.server(id)?;
    let Some(relay) = &server.relay else { return Ok(()) };
    if relay.copy == 0 || relay.copy == relay.placed {
        return Ok(());
    }
    let shelf = shelf(&server);
    let copy = shelf.get(relay.copy).ok_or("L'ultima copia del server non c'è più")?;
    if server.path().join(setup::WORLD).join("level.dat").is_file() {
        shelf.take(&server.path(), "prima", &stays, &|| false)?;
    }
    shelf.bring(&copy, &server.path(), &stays)?;
    let mut store = servers.store();
    if let Some(r) = &mut store.get_mut(id)?.relay {
        r.placed = copy.time;
    }
    store.save()
}

// ---------- Scegliere i custodi ----------

/// Affida il server a un amico (o smette). La prima volta il server riceve la sua chiave.
/// Togliendo qualcuno la chiave cambia, e con lei il link: lui aveva quella vecchia.
pub fn set_keeper(app: &tauri::AppHandle, id: &str, key: &str, on: bool) -> Result<Server, String> {
    let servers = app.state::<Servers>();
    let my_name = app.state::<Session>().store().settings.username.clone();
    let my_key = me()?;
    let server = {
        let mut store = servers.store();
        let server = store.get_mut(id)?;
        let friend = server.friends.iter().find(|f| f.key == key && f.allowed).ok_or("Questo amico non c'è più")?.clone();
        let fresh = || Relay { key: random_hex(32), keepers: vec![Keeper { key: my_key.clone(), name: my_name.clone() }], holder: my_key.clone(), ..Relay::default() };
        if on {
            let relay = server.relay.get_or_insert_with(fresh);
            if !relay.trusts(key) {
                relay.keepers.push(Keeper { key: friend.key, name: friend.name });
            }
        } else if let Some(relay) = &mut server.relay {
            relay.keepers.retain(|k| k.key != key);
            relay.key = random_hex(32);
            if relay.keepers.len() < 2 {
                server.relay = None;
            }
        }
        let copy = server.clone();
        store.save()?;
        copy
    };
    if !on {
        lock(&servers.relays.watchers).remove(key);
    }
    // Se è acceso, l'indirizzo cambia subito.
    if servers.is_using(id) {
        let (app, server) = (app.clone(), server.clone());
        tauri::async_runtime::spawn(async move {
            close_door(&app, &server.id).await;
            let _ = open_door(&app, &server).await;
            announce(&app, &server);
            let id = server.id.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || snapshot(&app, &id)).await;
        });
    }
    follow_all(app);
    Ok(server)
}

/// Un amico ci ha affidato il suo server: da adesso ne teniamo una copia.
pub async fn accept(app: &tauri::AppHandle, host_key: &[u8; 32], token: [u8; 8]) -> Result<Server, String> {
    let servers = app.state::<Servers>();
    let conn = connect(app, host_key, 20).await.map_err(|_| "Non riesco a collegarmi: il server è ancora acceso?".to_string())?;
    let stand: Stand = ask(&conn, &Ask::Mine { token }).await.map_err(|_| "Questo server non ti è stato affidato".to_string())?;
    let my_key = me()?;
    let public = stand.server.relay.as_ref().ok_or("Questo server non si può affidare")?.public_id();
    let server = match find(&servers, &public) {
        Some(s) => s,
        None => {
            let mut store = servers.store();
            let active = store.active.clone();
            let made = store.create((*stand.server).clone())?.id;
            if !active.is_empty() {
                store.active = active; // resta davanti il proprio
            }
            let mine = store.get_mut(&made)?;
            mine.relay = Some(Relay::default());
            import(mine, &stand.server, &my_key);
            if let Some(r) = &mut mine.relay {
                (r.turn, r.step, r.copy, r.placed, r.fresh) = (0, 0, 0, 0, 0);
            }
            let copy = mine.clone();
            store.save()?;
            copy
        }
    };
    conn.close(0u32.into(), b"ciao");
    follow_all(app);
    Ok(server)
}

#[cfg(test)]
mod tests {
    use super::super::names::Claim;
    use super::*;

    #[test]
    fn notes_say_only_numbers() {
        assert_eq!(read_note("nc1 7 3 abc12 off"), Some(Note { turn: 7, step: 3, holder: "abc12".into() }));
        // Un ricordo vecchio non deve vincere su quello di adesso, in qualunque ordine arrivino.
        let note = |t: &str| read_note(t).unwrap();
        let (old, new) = (note("nc1 2 1 aaa on"), note("nc1 3 0 bbb off"));
        assert_eq!(latest(vec![old.clone(), new.clone()]), Some(new.clone()));
        assert_eq!(latest(vec![new.clone(), old]), Some(new));
        for bad in ["", "nc1", "nc1 x 3 a on", "altro 7 3 a on", "nc1 7"] {
            assert_eq!(read_note(bad), None, "{}", bad);
        }
    }

    #[test]
    fn each_computer_keeps_its_own_files() {
        for path in ["staffetta/pezzi/ab/x", "logs/latest.log", "eula.txt", "ops.json", "world/session.lock", "libraries/a/b.jar", "forge-1.16.5.jar"] {
            assert!(stays(path), "{}", path);
        }
        for path in ["world/level.dat", "world/region/r.0.0.mca", "mods/sodium.jar", "config/a.toml", "server.properties", "mods-amici/x.jar", "plugins/Essentials.jar", "novacraft-skins/a.png"] {
            assert!(!stays(path), "{}", path);
        }
    }

    #[test]
    fn names_follow_people_when_the_host_changes() {
        let c = |name: &str, key: &str| Claim { name: name.into(), key: key.into() };
        let f = |key: &str, name: &str| Friend { key: key.into(), name: name.into(), allowed: true, last_seen: 1, custom: false };
        let relay = Relay { key: random_hex(32), keepers: vec![Keeper { key: "a".into(), name: "CR7".into() }, Keeper { key: "b".into(), name: "Ricky".into() }], copy: 5, placed: 5, ..Relay::default() };
        let at_a = Server {
            id: "s1".into(),
            dir: "servers/s1".into(),
            island: "i1".into(),
            ram_mb: 4096,
            names: vec![c("CR7", names::HOST), c("Leo", names::HOST), c("Ricky", "b"), c("Sofi", "c")],
            friends: vec![f("b", "Ricky"), f("c", "Sofi")],
            relay: Some(relay),
            ..Server::default()
        };
        // Da A a B: i nomi di A diventano di A, quelli di B di chi ospita
        let mut at_b = Server { id: "s9".into(), dir: "servers/s9".into(), ram_mb: 2048, ..Server::default() };
        import(&mut at_b, &export(&at_a, "a", "CR7"), "b");
        assert_eq!((at_b.id.as_str(), at_b.dir.as_str(), at_b.ram_mb, at_b.island.as_str()), ("s9", "servers/s9", 2048, ""));
        assert_eq!(names::owners(&at_b.names, "Leo"), ["a"]);
        assert_eq!(names::owners(&at_b.names, "Ricky"), [names::HOST]);
        assert_eq!(names::owners(&at_b.names, "Sofi"), ["c"]);
        let who: HashSet<&str> = at_b.friends.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(who, HashSet::from(["a", "c"]));
        // Chi ospitava prima entra senza bussare, e nessuno può prendergli il nome
        use super::super::link::{decide, Verdict};
        assert_eq!(decide(&at_b, "Ricky", "a", "CR7", |_| false), Verdict::In);
        assert!(matches!(decide(&at_b, "Ricky", "c", "CR7", |_| false), Verdict::No(_)));
        // E tornando ad A è tutto come prima
        let mut back = at_a.clone();
        import(&mut back, &export(&at_b, "b", "Ricky"), "a");
        assert_eq!(names::owners(&back.names, "CR7"), [names::HOST]);
        assert_eq!(names::owners(&back.names, "Ricky"), ["b"]);
        assert_eq!((back.id.as_str(), back.island.as_str()), ("s1", "i1"));
        let r = back.relay.unwrap();
        assert_eq!((r.copy, r.placed), (5, 5));
    }

    /// Il biglietto vero, passando da internet: `cargo test --lib note_survives -- --ignored --nocapture`
    #[test]
    #[ignore = "usa la rete vera"]
    fn note_survives_its_writer() {
        tauri::async_runtime::block_on(async {
            let relay = Relay { key: random_hex(32), turn: 7, step: 3, holder: "abcdefghijklmn".into(), ..Relay::default() };
            let t = std::time::Instant::now();
            let writer = Endpoint::builder(presets::N0).secret_key(relay.secret().unwrap()).bind().await.unwrap();
            leave_note(&writer, &relay, true);
            writer.online().await;
            println!("in linea dopo {:?}", t.elapsed());
            let reader = Endpoint::builder(presets::N0).bind().await.unwrap();
            let id = EndpointId::from_bytes(&relay.public().unwrap()).unwrap();
            let look = async |when: &str| {
                let mut found = Box::pin(reader.address_lookup().unwrap().resolve(id));
                while let Ok(Some(item)) = tokio::time::timeout(Duration::from_secs(7), found.next()).await {
                    match item {
                        Ok(Ok(i)) => println!("{} [{}] {:?} {:?}", when, i.provenance(), i.user_data(), i.last_updated()),
                        Ok(Err(e)) => println!("{} errore {:?}", when, e),
                        Err(e) => println!("{} niente {:?}", when, e),
                    }
                }
            };
            tokio::time::sleep(Duration::from_secs(2)).await;
            look("acceso").await;
            leave_note(&writer, &Relay { step: 9, ..relay.clone() }, false);
            tokio::time::sleep(Duration::from_millis(1800)).await;
            writer.close().await;
            look("appena spento").await;
            tokio::time::sleep(Duration::from_secs(12)).await;
            look("dopo 12 s").await;
        });
    }

    #[test]
    fn a_strong_computer_scores_more() {
        assert!((1..=100).contains(&power()));
    }
}
