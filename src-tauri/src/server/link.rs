//! Il collegamento diretto fra chi ospita e i suoi amici.
//!
//! I due launcher si trovano grazie a una chiave (quella dentro l'invito) e poi
//! si parlano direttamente, senza toccare il router. Il server di Minecraft non
//! è mai su internet: ascolta solo questo computer, e siamo noi ad aprirgli la
//! porta, sapendo già chi sta entrando.

use iroh::endpoint::{presets, Connection, RecvStream, SendStream};
use iroh::{Endpoint, SecretKey};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::Manager;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};

use super::run::{Knock, Servers};
use super::store::{random_hex, Friend, Server};
use super::{names, relay, setup, skins};
use super::wire::{self, Entering, Hello, Refusal, Reply};
use crate::minecraft::session::{lock, Session};
use crate::store::{clean_username, now_ms};
use crate::utils;

/// Quanto aspetta chi bussa prima di arrendersi.
const KNOCK_LIMIT: Duration = Duration::from_secs(5 * 60);
/// La porta della chat vocale (Simple Voice Chat usa questa).
pub const VOICE_PORT: u16 = 24454;

#[derive(Default)]
pub struct Net {
    /// Uno solo per tutto il launcher: serve sia a ospitare sia a entrare.
    endpoint: tokio::sync::Mutex<Option<Endpoint>>,
    listening: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// La porta che ogni amico ha aperto per il suo gioco.
    doors: Mutex<HashMap<String, Door>>,
    /// Amici collegati adesso, per poterli salutare se li si toglie.
    guests: Mutex<HashMap<String, Connection>>,
    /// Chi aspetta una risposta alla porta.
    waiting: Mutex<HashMap<String, tokio::sync::oneshot::Sender<bool>>>,
}

/// Dove aspetta il gioco di un amico, e come fargli sapere che il link è cambiato.
struct Door {
    name: String,
    port: u16,
    news: tokio::sync::mpsc::UnboundedSender<String>,
}

/// La chiave di questo launcher: è la sua carta d'identità, e non esce mai da qui.
fn identity() -> Result<SecretKey, String> {
    let path: PathBuf = utils::get_novacraft_dir().join("identity.key");
    let read = || {
        let text = std::fs::read_to_string(&path).ok()?;
        let text = text.trim();
        let mut key = [0u8; 32];
        for (i, b) in key.iter_mut().enumerate() {
            *b = u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()?;
        }
        Some(SecretKey::from_bytes(&key))
    };
    if let Some(key) = read() {
        return Ok(key);
    }
    crate::minecraft::downloader::write_atomic(&path, random_hex(32).as_bytes())?;
    read().ok_or_else(|| "Impossibile creare la chiave di questo launcher".to_string())
}

/// La chiave pubblica, quella che finisce negli inviti.
pub fn public_key() -> Result<[u8; 32], String> {
    Ok(*identity()?.public().as_bytes())
}

impl Net {
    pub async fn endpoint(&self) -> Result<Endpoint, String> {
        let mut slot = self.endpoint.lock().await;
        if let Some(e) = slot.as_ref().filter(|e| !e.is_closed()) {
            return Ok(e.clone());
        }
        let endpoint = Endpoint::builder(presets::N0)
            .secret_key(identity()?)
            .bind()
            .await
            .map_err(|e| format!("Collegamento non riuscito: {}", e))?;
        *slot = Some(endpoint.clone());
        Ok(endpoint)
    }

    /// Chiude il collegamento se non serve più a nessuno.
    pub async fn rest(&self, still_needed: bool) {
        if still_needed {
            return;
        }
        if let Some(e) = self.endpoint.lock().await.take() {
            e.close().await;
        }
    }

    /// Comincia a rispondere a chi si collega, se non lo si fa già.
    pub async fn listen(&self, app: &tauri::AppHandle) -> Result<Endpoint, String> {
        let endpoint = self.endpoint().await?;
        endpoint.set_alpns(vec![wire::ALPN.to_vec(), relay::ALPN.to_vec()]);
        let mut task = lock(&self.listening);
        if task.as_ref().is_none_or(|t| t.inner().is_finished()) {
            *task = Some(tauri::async_runtime::spawn(listen(app.clone(), endpoint.clone())));
        }
        Ok(endpoint)
    }

    /// Dove aspetta il gioco di ogni amico che è dentro.
    pub fn doors(&self) -> Vec<(String, u16)> {
        let guests = lock(&self.guests);
        lock(&self.doors).iter().filter(|(k, _)| guests.contains_key(*k)).map(|(_, d)| (d.name.clone(), d.port)).collect()
    }

    /// Il link è cambiato: chi è dentro lo deve sapere adesso, non la prossima volta.
    pub fn announce(&self, link: &str) {
        for door in lock(&self.doors).values() {
            let _ = door.news.send(link.to_string());
        }
    }

    pub fn stop_hosting(&self) {
        lock(&self.doors).clear();
        for (_, conn) in lock(&self.guests).drain() {
            conn.close(0u32.into(), b"spento");
        }
        lock(&self.waiting).clear();
    }

    /// La risposta a chi ha bussato.
    pub fn answer(&self, key: &str, yes: bool) {
        if let Some(tx) = lock(&self.waiting).remove(key) {
            let _ = tx.send(yes);
        }
    }

    /// Un amico tolto dalla lista esce subito.
    pub fn send_away(&self, key: &str) {
        if let Some(conn) = lock(&self.guests).remove(key) {
            conn.close(1u32.into(), b"tolto");
        }
    }
}

/// Il server è acceso: da adesso si può bussare.
pub async fn host(app: tauri::AppHandle) {
    let servers = app.state::<Servers>();
    let opened = async {
        let endpoint = servers.net.listen(&app).await?;
        // Se può passare di mano ha anche un indirizzo tutto suo, quello del link.
        if let Some((server, _)) = servers.open() {
            relay::open_door(&app, &server).await?;
        }
        tokio::time::timeout(Duration::from_secs(25), endpoint.online()).await.map_err(|_| "Senza internet")?;
        Ok::<_, String>(())
    }
    .await;
    if let Err(e) = opened {
        eprintln!("[NovaCraft] collegamento: {}", e);
        return servers.change(&app, |l| l.link = if l.status == "on" { "error" } else { "" });
    }
    servers.change(&app, |l| l.link = if l.status == "on" { "ready" } else { "" });
}

/// Risponde a chi si collega: amici che vogliono giocare, o custodi di un server condiviso.
pub async fn listen(app: tauri::AppHandle, endpoint: Endpoint) {
    while let Some(incoming) = endpoint.accept().await {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let Ok(conn) = incoming.await else { return };
            if conn.alpn() == relay::ALPN {
                relay::serve(app, conn).await;
            } else {
                let _ = guest(app, conn).await;
            }
        });
    }
}

/// Dopo un "no", per un po' non si può richiedere.
const REFUSED_MS: u64 = 10 * 60 * 1000;

#[derive(Debug, PartialEq)]
pub enum Verdict {
    In,
    No(Refusal),
    /// Va chiesto a chi ospita. `moved`: il nome è di un amico, ma il computer è nuovo.
    Ask { moved: bool },
}

/// Decide se chi bussa può entrare. `inside` dice se il launcher con quella chiave è collegato adesso.
pub fn decide(server: &Server, host: &str, key: &str, name: &str, inside: impl Fn(&str) -> bool) -> Verdict {
    let owners = names::owners(&server.names, name);
    if name.eq_ignore_ascii_case(host) || owners.contains(&names::HOST) {
        return Verdict::No(Refusal::NameTaken);
    }
    let known = server.friends.iter().find(|f| f.key == key);
    let friend = known.is_some_and(|f| f.allowed);
    let just_refused = !friend && known.is_some_and(|f| now_ms().saturating_sub(f.last_seen) < REFUSED_MS);
    if !owners.is_empty() && !owners.contains(&key) {
        // Un amico che conosciamo già non può diventare un altro, e chi è dentro non può essere anche fuori.
        return match () {
            _ if friend || owners.iter().any(|k| inside(k)) => Verdict::No(Refusal::NameTaken),
            _ if just_refused => Verdict::No(Refusal::Refused),
            _ => Verdict::Ask { moved: true },
        };
    }
    match () {
        _ if friend => Verdict::In,
        _ if just_refused => Verdict::No(Refusal::Refused),
        _ if !server.options.approve => Verdict::In,
        _ => Verdict::Ask { moved: false },
    }
}

/// Un amico alla porta: si riconosce, si chiede il permesso, si fa entrare.
async fn guest(app: tauri::AppHandle, conn: Connection) -> Result<(), String> {
    let servers = app.state::<Servers>();
    let key = conn.remote_id().to_string();
    let limit = Duration::from_secs(15);
    let (mut tx, mut rx) = tokio::time::timeout(limit, conn.accept_bi())
        .await
        .map_err(|_| "tempo scaduto")?
        .map_err(|e| e.to_string())?;
    let hello: Hello = tokio::time::timeout(limit, wire::receive(&mut rx)).await.map_err(|_| "tempo scaduto")??;
    let name = clean_username(&hello.name);

    let refuse = async |tx: &mut SendStream, why| {
        let _ = wire::send(tx, &Reply::No { why }).await;
        let _ = tx.finish();
        let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
        Ok(())
    };
    let Some((server, port)) = servers.open() else { return refuse(&mut tx, Refusal::Off).await };
    if server.token_bytes() != hello.token {
        return refuse(&mut tx, Refusal::OldLink).await;
    }
    let host_name = app.state::<Session>().store().settings.username.clone();
    let inside = |k: &str| lock(&servers.net.guests).contains_key(k);
    let mut same_person = false;
    let verdict = match decide(&server, &host_name, &key, &name, inside) {
        Verdict::In => Ok(()),
        Verdict::No(why) => Err(why),
        Verdict::Ask { .. } if hello.peek => Err(Refusal::Refused),
        Verdict::Ask { moved } => {
            wire::send(&mut tx, &Reply::Wait).await?;
            match ask_host(&app, &key, &name, moved, &conn).await {
                Some(true) => {
                    same_person = moved;
                    Ok(())
                }
                Some(false) => {
                    remember(&servers, &server.id, &key, &name, false, false, false);
                    Err(Refusal::Refused)
                }
                // Se n'è andato o nessuno ha risposto: non è un no, può ribussare.
                None => Err(Refusal::Refused),
            }
        }
    };
    if let Err(why) = verdict {
        return refuse(&mut tx, why).await;
    }
    let skins = if hello.peek { Vec::new() } else { skins::for_guest(&server, &host_name, &name).await };
    let mut card = servers.card(&server, &host_name);
    card.keeper = server.relay.as_ref().is_some_and(|r| r.trusts(&key));
    wire::send(&mut tx, &Reply::Welcome { card: Box::new(card), skins }).await?;
    if hello.peek {
        let _ = tx.finish();
        let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
        return Ok(());
    }

    skins::keep(&server, &name, hello.skin.as_deref());
    remember(&servers, &server.id, &key, &name, true, same_person, hello.custom && hello.skin.is_some());
    lock(&servers.net.guests).insert(key.clone(), conn.clone());
    let voice = tauri::async_runtime::spawn(voice_to_server(conn.clone(), VOICE_PORT));
    while let Ok((mut tx, rx)) = conn.accept_bi().await {
        let (dir, name, needs) = (server.path(), name.clone(), servers.needs());
        let (app, key) = (app.clone(), key.clone());
        // Mentre passa di mano il gioco bussa di nuovo: qui non deve più entrare.
        if servers.relays.is_moving() {
            let _ = tx.reset(1u32.into()); // non è un no: chi sta di là lo tiene in attesa
            continue;
        }
        tauri::async_runtime::spawn(async move {
            let Ok(Some((port, mut tx))) = channel(tx, rx, port, &name, &dir, &needs).await else { return };
            let (news, mut inbox) = tokio::sync::mpsc::unbounded_channel();
            lock(&app.state::<Servers>().net.doors).insert(key, Door { name, port, news });
            while let Some(link) = inbox.recv().await {
                if wire::send(&mut tx, &link).await.is_err() {
                    return;
                }
            }
        });
    }
    voice.abort();
    // Se nel frattempo è rientrato, in elenco c'è già il collegamento nuovo.
    let mut guests = lock(&servers.net.guests);
    if guests.get(&key).is_some_and(|c| c.stable_id() == conn.stable_id()) {
        guests.remove(&key);
    }
    Ok(())
}

/// "Luca vuole entrare": aspetta la risposta, senza bloccare gli altri.
async fn ask_host(app: &tauri::AppHandle, key: &str, name: &str, moved: bool, conn: &Connection) -> Option<bool> {
    let servers = app.state::<Servers>();
    let (tx, rx) = tokio::sync::oneshot::channel();
    lock(&servers.net.waiting).insert(key.to_string(), tx);
    let knock = Knock { key: key.to_string(), name: name.to_string(), moved };
    servers.change(app, |l| {
        l.knocks.retain(|k| k.key != knock.key);
        l.knocks.push(knock);
    });
    super::tray::someone_knocks(app, name, moved);
    let answer = tokio::select! {
        a = rx => a.ok(),
        _ = conn.closed() => None,
        _ = tokio::time::sleep(KNOCK_LIMIT) => None,
    };
    lock(&servers.net.waiting).remove(key);
    servers.change(app, |l| l.knocks.retain(|k| k.key != key));
    answer
}

fn remember(servers: &Servers, id: &str, key: &str, name: &str, allowed: bool, same_person: bool, custom: bool) {
    let mut store = servers.store();
    if let Ok(s) = store.get_mut(id) {
        if same_person {
            names::same_person(&mut s.names, name, key);
        } else if allowed {
            names::claim(&mut s.names, name, key);
        }
        s.friends.retain(|f| f.key != key);
        s.friends.push(Friend { key: key.into(), name: name.into(), allowed, last_seen: now_ms(), custom });
    }
    let _ = store.save();
}

/// Un canale aperto da un amico già riconosciuto.
async fn channel(
    mut tx: SendStream,
    mut rx: RecvStream,
    port: u16,
    name: &str,
    dir: &std::path::Path,
    needs: &[wire::Need],
) -> Result<Option<(u16, SendStream)>, String> {
    let err = |e: std::io::Error| e.to_string();
    match rx.read_u8().await.map_err(err)? {
        wire::GAME => {
            let _here = Playing::start();
            play_through(tx, rx, port, name).await.map(|_| None)
        }
        wire::DOOR => rx.read_u16().await.map(|port| Some((port, tx))).map_err(err),
        wire::FILE => {
            let mut sha1 = [0; 40];
            rx.read_exact(&mut sha1).await.map_err(|e| e.to_string())?;
            let sha1 = String::from_utf8_lossy(&sha1).to_string();
            // Solo i file che servono per entrare, mai altro.
            let need = needs.iter().find(|n| n.sha1 == sha1).ok_or("file non richiesto")?;
            let file = utils::bare_file_name(&need.file)?;
            let path = ["mods", setup::CLIENT_MODS].iter().map(|f| dir.join(f).join(&file)).find(|p| p.is_file());
            let mut data = tokio::fs::File::open(path.ok_or("file sparito")?).await.map_err(err)?;
            tokio::io::copy(&mut data, &mut tx).await.map_err(err)?;
            tx.finish().map(|_| None).map_err(|e| e.to_string())
        }
        _ => Err("canale sconosciuto".into()),
    }
}

static PLAYING: AtomicUsize = AtomicUsize::new(0);

/// Conta una partita finché esiste, comunque vada a finire.
struct Playing;

impl Playing {
    fn start() -> Self {
        PLAYING.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        PLAYING.fetch_sub(1, Ordering::Relaxed);
    }
}

/// C'è almeno un amico che sta giocando?
pub fn someone_plays() -> bool {
    PLAYING.load(Ordering::Relaxed) > 0
}

/// Fa passare il gioco verso il server, dopo aver controllato il nome.
async fn play_through(mut tx: SendStream, mut rx: RecvStream, port: u16, name: &str) -> Result<(), String> {
    let mut first = Vec::new();
    let mut part = [0; 1024];
    loop {
        match wire::who_enters(&first) {
            Entering::More if first.len() < 8192 => {}
            Entering::Ping => break,
            Entering::Login(n) if n.eq_ignore_ascii_case(name) => break,
            _ => {
                let _ = tx.finish();
                return Err("nome diverso da quello approvato".into());
            }
        }
        match rx.read(&mut part).await.map_err(|e| e.to_string())? {
            Some(n) => first.extend(&part[..n]),
            None => return Ok(()),
        }
    }
    let mut server = TcpStream::connect(("127.0.0.1", port)).await.map_err(|e| e.to_string())?;
    let _ = server.set_nodelay(true);
    server.write_all(&first).await.map_err(|e| e.to_string())?;
    let (mut from_server, mut to_server) = server.split();
    tokio::select! {
        r = tokio::io::copy(&mut rx, &mut to_server) => { r.map_err(|e| e.to_string())?; }
        r = tokio::io::copy(&mut from_server, &mut tx) => { r.map_err(|e| e.to_string())?; }
    }
    let _ = tx.finish();
    Ok(())
}

/// La chat vocale viaggia a pacchettini sciolti: se uno si perde, pazienza.
async fn voice_to_server(conn: Connection, port: u16) {
    let Ok(socket) = UdpSocket::bind("127.0.0.1:0").await else { return };
    if socket.connect(("127.0.0.1", port)).await.is_err() {
        return;
    }
    let mut buf = [0; 2048];
    loop {
        tokio::select! {
            packet = conn.read_datagram() => match packet {
                Ok(data) => drop(socket.send(&data).await),
                Err(_) => return,
            },
            // Se nessuno ascolta su quella porta Windows si lamenta: non importa.
            got = socket.recv(&mut buf) => match got {
                Ok(n) => drop(conn.send_datagram(bytes::Bytes::copy_from_slice(&buf[..n]))),
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Due launcher veri collegati fra loro, con un finto gioco e un finto
    /// server ai capi: passano il gioco, la voce, e non passa chi cambia nome.
    #[test]
    fn game_and_voice_cross_the_bridge() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let test = async {
            let make = || Endpoint::builder(presets::Minimal).alpns(vec![wire::ALPN.to_vec()]).bind();
            let (host, friend) = (make().await.unwrap(), make().await.unwrap());
            let (there, here) = tokio::join!(async { host.accept().await.unwrap().await.unwrap() }, friend.connect(host.addr(), wire::ALPN));
            let here = here.unwrap();

            // Chi ospita: un server che ripete quello che sente, e la voce uguale.
            let game = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let game_port = game.local_addr().unwrap().port();
            tokio::spawn(async move {
                while let Ok((mut s, _)) = game.accept().await {
                    tokio::spawn(async move {
                        let (mut r, mut w) = s.split();
                        let _ = tokio::io::copy(&mut r, &mut w).await;
                    });
                }
            });
            let voice = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let voice_port = voice.local_addr().unwrap().port();
            tokio::spawn(async move {
                let mut buf = [0; 2048];
                while let Ok((n, from)) = voice.recv_from(&mut buf).await {
                    let _ = voice.send_to(&buf[..n], from).await;
                }
            });
            tokio::spawn(voice_to_server(there.clone(), voice_port));
            tokio::spawn(async move {
                while let Ok((tx, rx)) = there.accept_bi().await {
                    tokio::spawn(async move { channel(tx, rx, game_port, "Ricky", std::path::Path::new("."), &[]).await });
                }
            });

            // L'amico: la porta del gioco e quella della voce sul suo computer.
            let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let door_at = door.local_addr().unwrap();
            let (_keep, target) = tokio::sync::watch::channel(super::super::visit::Target::Friend(here.clone()));
            tokio::spawn(super::super::visit::carry(door, target));
            let ear = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let ear_at = ear.local_addr().unwrap();
            tokio::spawn(super::super::visit::voice_to_friend(here.clone(), ear));

            let mut game = TcpStream::connect(door_at).await.unwrap();
            let mut sent = wire::tests::hello(2, "Ricky");
            sent.extend(vec![7u8; 300_000]);
            let mut back = vec![0; sent.len()];
            let (mut r, mut w) = game.split();
            let (wrote, read) = tokio::join!(w.write_all(&sent), r.read_exact(&mut back));
            (wrote.unwrap(), read.unwrap());
            assert!(back == sent, "il gioco arriva diverso");
            assert!(someone_plays(), "chi gioca va contato");
            drop(game);
            while someone_plays() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }

            let mouth = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            for size in [40, 400, 1100] {
                let word = vec![size as u8; size];
                let mut buf = [0; 2048];
                mouth.send_to(&word, ear_at).await.unwrap();
                let (n, _) = tokio::time::timeout(Duration::from_secs(5), mouth.recv_from(&mut buf)).await.expect("la voce non torna").unwrap();
                assert_eq!(&buf[..n], &word[..], "pacchetto da {}", size);
            }

            let mut thief = TcpStream::connect(door_at).await.unwrap();
            thief.write_all(&wire::tests::hello(2, "CR7")).await.unwrap();
            let mut buf = [0; 16];
            assert_eq!(thief.read(&mut buf).await.unwrap_or(0), 0, "un nome diverso non deve passare");
        };
        runtime.block_on(async { tokio::time::timeout(Duration::from_secs(30), test).await.expect("troppo lento") });
    }

    #[test]
    fn who_can_enter() {
        use super::names::Claim;
        let f = |key: &str, name: &str, allowed| Friend { key: key.into(), name: name.into(), allowed, last_seen: 0, custom: false };
        let c = |name: &str, key: &str| Claim { name: name.into(), key: key.into() };
        let mut server = Server {
            friends: vec![f("k1", "Rick", true), f("k2", "Sofi", false), f("k3", "Teo", true)],
            // Ricky ora si chiama Rick, e chi ospita prima si chiamava Leo
            names: vec![c("Ricky", "k1"), c("Rick", "k1"), c("Teo", "k3"), c("Leo", names::HOST), c("CR7", names::HOST)],
            ..Server::default()
        };
        let ask = |s: &Server, key, name| decide(s, "CR7", key, name, |k| k == "k3");
        let taken = || Verdict::No(Refusal::NameTaken);
        assert_eq!(ask(&server, "k1", "Rick"), Verdict::In);
        assert_eq!(ask(&server, "k1", "Ricky"), Verdict::In); // torna al nome di prima
        assert_eq!(ask(&server, "k1", "Nuovo"), Verdict::In);
        assert_eq!(ask(&server, "k9", "Luca"), Verdict::Ask { moved: false });
        assert_eq!(ask(&server, "k2", "Sofi"), Verdict::Ask { moved: false }); // rifiutata tempo fa
        // Nessuno entra col nome di un altro, nemmeno se quell'altro l'ha cambiato
        assert_eq!(ask(&server, "k3", "ricky"), taken());
        assert_eq!(ask(&server, "k1", "teo"), taken());
        for host in ["cr7", "Leo"] {
            assert_eq!(ask(&server, "k1", host), taken());
            assert_eq!(ask(&server, "k9", host), taken());
        }
        // Un computer mai visto col nome di un amico: decide chi ospita, ma non se l'amico è dentro
        assert_eq!(ask(&server, "k9", "Ricky"), Verdict::Ask { moved: true });
        assert_eq!(ask(&server, "k9", "Teo"), taken());
        // Porta aperta a tutti: i nomi restano comunque protetti
        server.options.approve = false;
        assert_eq!(ask(&server, "k9", "Luca"), Verdict::In);
        assert_eq!(ask(&server, "k9", "Rick"), Verdict::Ask { moved: true });
        assert_eq!(ask(&server, "k9", "CR7"), taken());
        server.friends[1].last_seen = now_ms();
        assert_eq!(ask(&server, "k2", "Sofi"), Verdict::No(Refusal::Refused));
        assert_eq!(ask(&server, "k2", "Rick"), Verdict::No(Refusal::Refused));
    }
}
