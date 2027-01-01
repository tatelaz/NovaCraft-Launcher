//! Quello che la pagina può chiedere al lato server.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use tauri::{Manager, State};

use super::invite::Invite;
use super::run::{self, Live, Servers};
use super::setup::{self, Backup};
use super::store::{Server, ServerStore, Software};
use super::visit::{self, VisitState, Visits};
use super::wire::Card;
use super::relay::{self, How, Shown};
use super::{invite, names, software};
use crate::files;
use crate::minecraft::downloader::Progress;
use crate::minecraft::session::{self, lock, LogPage, Session};
use crate::minecraft::{modpack, worlds};
use crate::store::Profile;

type Res<T> = Result<T, String>;

async fn blocking<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(job).await.map_err(|e| e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerBoot {
    store: ServerStore,
    live: Live,
    progress: Progress,
    /// Per ogni programma, gli interruttori che hanno senso.
    options: HashMap<&'static str, Vec<&'static str>>,
    visit: VisitState,
    /// Un invito aperto dal browser, da mostrare appena possibile.
    opened: Option<String>,
    /// I server che possono passare di mano: chi li ha adesso.
    relays: HashMap<String, Shown>,
    /// La chiave di questo launcher, per riconoscersi fra i custodi.
    me: String,
}

#[tauri::command]
pub fn server_boot(servers: State<'_, Servers>, visits: State<'_, Visits>) -> ServerBoot {
    ServerBoot {
        store: servers.store().clone(),
        live: servers.live(),
        progress: servers.progress(),
        options: Software::ALL.iter().map(|s| (s.id(), setup::possible_options(*s))).collect(),
        visit: visits.state(),
        opened: lock(&visits.opened).take(),
        relays: servers.relays.shown(),
        me: relay::me().unwrap_or_default(),
    }
}

/// Le regole di Minecraft per i server: le accetta una persona, con un clic.
#[tauri::command]
pub fn server_accept_rules(servers: State<'_, Servers>) -> Res<()> {
    let mut store = servers.store();
    store.eula = true;
    store.save()
}

#[tauri::command]
pub async fn softwares_available(version: String) -> HashMap<&'static str, bool> {
    software::available(&version).await
}

/// Da dove nasce un server.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Origin {
    New,
    Island { island: String },
    Modpack { project: Option<String>, path: Option<String> },
}

#[derive(Deserialize)]
pub struct WorldChoice {
    island: String,
    folder: String,
}

#[tauri::command]
pub async fn server_create(
    app: tauri::AppHandle,
    draft: Server,
    origin: Origin,
    world: Option<WorldChoice>,
) -> Res<Server> {
    let servers = app.state::<Servers>();
    let session = app.state::<Session>();
    let world = match world {
        Some(w) => Some((session.profile(&w.island)?.game_dir(), w.folder)),
        None => None,
    };
    let made = match origin {
        Origin::New => {
            let mut store = servers.store();
            let server = store.create(draft)?;
            store.save()?;
            server
        }
        Origin::Island { island } => {
            let profile = session.profile(&island)?;
            let draft = Server {
                software: if profile.is_modded() { profile.loader.clone() } else { draft.software.clone() },
                version: profile.version.clone(),
                loader_version: profile.loader_version.clone(),
                island,
                ..draft
            };
            let server = servers.store().create(draft)?;
            let copied = if profile.is_modded() {
                setup::copy_mods(&profile.game_dir(), &server.path(), &HashSet::new()).await.map(|_| ())
            } else {
                Ok(())
            };
            keep_or_forget(&servers, server, copied)?
        }
        Origin::Modpack { project, path } => from_modpack(&app, draft, project, path).await?,
    };
    if let Some((dir, folder)) = world {
        let target = made.path();
        let copied = blocking(move || setup::copy_world(&dir, &folder, &target)).await?;
        keep_or_forget(&servers, made.clone(), copied)?;
    }
    Ok(made)
}

/// Un server a metà non deve restare nell'elenco.
fn keep_or_forget(servers: &Servers, server: Server, result: Res<()>) -> Res<Server> {
    let mut store = servers.store();
    if let Err(e) = result {
        store.servers.retain(|s| s.id != server.id);
        store.save()?;
        drop(store);
        let _ = std::fs::remove_dir_all(server.path());
        return Err(e);
    }
    store.save()?;
    Ok(server)
}

/// Un modpack diventa due cose: l'isola con cui entrare e il server.
async fn from_modpack(app: &tauri::AppHandle, draft: Server, project: Option<String>, path: Option<String>) -> Res<Server> {
    let (session, servers) = (app.state::<Session>(), app.state::<Servers>());
    let mut made: (Option<Profile>, Option<Server>) = (None, None);
    let slot = &mut made;
    let handle = app.clone();
    let result = session::with_progress(app, "server-new", |tracker| async move {
        let (session, servers) = (handle.state::<Session>(), handle.state::<Servers>());
        let pack = match (project, path) {
            (Some(p), _) => modpack::fetch(&p).await?,
            (None, Some(p)) => blocking(move || modpack::open_local(&PathBuf::from(p))).await??,
            _ => return Err("Nessun modpack indicato".to_string()),
        };
        let island = {
            let mut store = session.store();
            let active = store.active.clone();
            let id = store
                .create(Profile {
                    name: draft.name.clone(),
                    biome: draft.biome.clone(),
                    seed: draft.seed,
                    version: pack.game_version.clone(),
                    loader: pack.loader.id().into(),
                    loader_version: pack.loader_version.clone(),
                    unfinished: true,
                    ..Profile::default()
                })?
                .id;
            let p = store.profile_mut(&id)?;
            p.hidden = true;
            let copy = p.clone();
            store.active = active;
            store.save()?;
            copy
        };
        slot.0 = Some(island.clone());
        let server = servers.store().create(Server {
            software: pack.loader.id().into(),
            version: pack.game_version.clone(),
            loader_version: pack.loader_version.clone(),
            island: island.id.clone(),
            pack: pack.url.clone(),
            ..draft
        })?;
        slot.1 = Some(server.clone());
        let client_only = pack.client_only();
        pack.install_server_part(&server.path(), &tracker).await?;
        pack.install(&island.game_dir(), &tracker).await?;
        setup::copy_mods(&island.game_dir(), &server.path(), &client_only).await?;
        // L'isola è legata al server, e non si vede fra le altre.
        let mut store = session.store();
        if let Ok(p) = store.profile_mut(&island.id) {
            p.invite = format!("mio:{}", server.id);
            p.unfinished = false;
        }
        store.save()?;
        servers.store().save()?;
        session::finish_job(&handle);
        Ok(server)
    })
    .await;
    if result.is_err() {
        if let Some(p) = made.0 {
            let mut store = session.store();
            store.profiles.retain(|x| x.id != p.id);
            store.normalize();
            let _ = store.save();
            drop(store);
            let _ = std::fs::remove_dir_all(p.game_dir());
        }
        if let Some(s) = made.1 {
            servers.store().servers.retain(|x| x.id != s.id);
            let _ = servers.store().save();
            let _ = std::fs::remove_dir_all(s.path());
        }
    }
    result
}

#[tauri::command]
pub fn server_update(servers: State<'_, Servers>, id: String, patch: Value) -> Res<Server> {
    if servers.is_using(&id) && ["software", "version"].iter().any(|k| patch.get(k).is_some()) {
        let now = servers.server(&id)?;
        let same = |k: &str, v: &str| patch.get(k).is_none_or(|x| x.as_str() == Some(v));
        if !same("software", &now.software) || !same("version", &now.version) {
            return Err("Spegni il server prima di cambiargli versione o tipo".to_string());
        }
    }
    let mut store = servers.store();
    store.update(&id, patch)?;
    let server = store.get_mut(&id)?;
    // Le regole nuove valgono anche per gli altri a cui è affidato: arrivano come una copia.
    // Solo se la nostra è l'ultima, però: se no sembrerebbe più nuova di quella vera.
    if let Some(r) = server.relay.as_mut().filter(|r| r.is_latest_here()) {
        r.step += 1;
    }
    let server = server.clone();
    store.save()?;
    Ok(server)
}

#[tauri::command]
pub fn server_select(servers: State<'_, Servers>, id: String) -> Res<()> {
    let mut store = servers.store();
    store.get(&id)?;
    store.active = id;
    store.save()
}

#[derive(Serialize, Deserialize)]
pub struct Removed {
    server: Server,
    token: String,
}

/// Toglie un server. La sua cartella va nel cestino del launcher, mondo compreso.
#[tauri::command]
pub async fn server_remove(session: State<'_, Session>, servers: State<'_, Servers>, id: String) -> Res<Removed> {
    if servers.is_using(&id) {
        return Err("Spegni il server prima di eliminarlo".to_string());
    }
    let server = servers.server(&id)?;
    let path = server.path();
    let token = blocking(move || files::trash(&path)).await??;
    let mut store = servers.store();
    store.servers.retain(|s| s.id != id);
    store.save()?;
    drop(store);
    // L'isola per entrarci non si vede da nessuna parte: resterebbe lì a occupare spazio
    // per sempre. Diventa un'isola tolta, che si ritrova nelle Impostazioni.
    let mut islands = session.store();
    if let Some(own) = own_island(&islands.profiles, &id) {
        islands.remove(&own)?;
        islands.save()?;
    }
    Ok(Removed { server, token })
}

/// L'isola nascosta con cui chi ospita entra in quel server.
fn own_island<'a>(all: impl IntoIterator<Item = &'a Profile>, server: &str) -> Option<String> {
    let invite = format!("mio:{}", server);
    all.into_iter().find(|p| p.hidden && p.invite == invite).map(|p| p.id.clone())
}

#[tauri::command]
pub fn server_restore(session: State<'_, Session>, servers: State<'_, Servers>, removed: Removed) -> Res<()> {
    files::restore(&removed.token)?;
    {
        let mut islands = session.store();
        if let Some(own) = own_island(islands.removed.iter().map(|r| &r.profile), &removed.server.id) {
            islands.bring_back(&own);
            islands.save()?;
        }
    }
    let mut store = servers.store();
    if store.get(&removed.server.id).is_err() {
        store.active = removed.server.id.clone();
        store.servers.push(removed.server);
    }
    store.save()
}

// ---------- Accendere e spegnere ----------

#[tauri::command]
pub async fn server_start(app: tauri::AppHandle, id: String, anyway: Option<bool>) -> Res<()> {
    run::start(app, id, if anyway.unwrap_or(false) { How::Anyway } else { How::Check }).await
}

// ---------- La staffetta ----------

/// Affida il server a un amico, o smette.
#[tauri::command]
pub async fn server_keeper(app: tauri::AppHandle, id: String, key: String, on: bool) -> Res<Server> {
    relay::set_keeper(&app, &id, &key, on)
}

/// Passa il server acceso a un custode, con tutti dentro.
#[tauri::command]
pub async fn server_pass(app: tauri::AppHandle, id: String, key: String) -> Res<()> {
    relay::pass(&app, &id, &key).await
}

/// Accetta di tenere la copia del server di un amico.
#[tauri::command]
pub async fn relay_accept(app: tauri::AppHandle, text: String) -> Res<Server> {
    let invite = Invite::parse(&text)?;
    relay::accept(&app, &invite.host_key, invite.token).await
}

#[tauri::command]
pub fn server_stop(app: tauri::AppHandle) -> Res<()> {
    run::stop(&app)
}

/// Chi ospita entra nel suo server.
#[tauri::command]
pub async fn server_enter(app: tauri::AppHandle, id: String) -> Res<Profile> {
    visit::enter_own(app, id).await
}

#[tauri::command]
pub fn server_command(servers: State<'_, Servers>, text: String) -> Res<()> {
    servers.command(&text)
}

#[tauri::command]
pub fn server_log(servers: State<'_, Servers>, since: u64) -> LogPage {
    servers.log_page(since)
}

// ---------- Amici ----------

#[tauri::command]
pub fn server_link(session: State<'_, Session>, servers: State<'_, Servers>, id: String) -> Res<String> {
    let host = session.store().settings.username.clone();
    Ok(invite::of(&servers.server(&id)?, &host)?.link())
}

/// Rifà il link: quello vecchio smette di funzionare per chi non è già amico… e per tutti.
#[tauri::command]
pub fn server_new_link(servers: State<'_, Servers>, id: String) -> Res<Server> {
    let mut store = servers.store();
    let server = store.get_mut(&id)?;
    server.new_token();
    let copy = server.clone();
    store.save()?;
    Ok(copy)
}

#[tauri::command]
pub fn server_answer(servers: State<'_, Servers>, key: String, yes: bool) {
    servers.net.answer(&key, yes);
}

#[tauri::command]
pub async fn server_forget_friend(app: tauri::AppHandle, servers: State<'_, Servers>, id: String, key: String) -> Res<Server> {
    servers.net.send_away(&key);
    if servers.server(&id)?.relay.is_some_and(|r| r.trusts(&key)) {
        relay::set_keeper(&app, &id, &key, false)?; // non può nemmeno più ospitarlo
    }
    let mut store = servers.store();
    let server = store.get_mut(&id)?;
    server.friends.retain(|f| f.key != key);
    names::forget(&mut server.names, &key);
    let copy = server.clone();
    store.save()?;
    Ok(copy)
}

// ---------- Copie del mondo ----------

#[tauri::command]
pub async fn server_backups(servers: State<'_, Servers>, id: String) -> Res<Vec<Backup>> {
    let server = servers.server(&id)?;
    blocking(move || setup::list_backups(&server)).await
}

#[tauri::command]
pub async fn server_backup(app: tauri::AppHandle, id: String) -> Res<()> {
    blocking(move || run::backup_now(&app, &id)).await?
}

#[tauri::command]
pub async fn server_restore_backup(servers: State<'_, Servers>, id: String, file: String) -> Res<()> {
    if servers.is_using(&id) {
        return Err("Spegni il server prima di tornare a una copia".to_string());
    }
    let server = servers.server(&id)?;
    blocking(move || setup::restore_backup(&server, &file)).await?
}

/// I mondi delle isole che si possono copiare su un server.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldOffer {
    island: String,
    island_name: String,
    folder: String,
    name: String,
    version: Option<String>,
}

#[tauri::command]
pub async fn server_worlds(session: State<'_, Session>) -> Res<Vec<WorldOffer>> {
    let profiles = session.store().profiles.clone();
    blocking(move || {
        profiles
            .iter()
            .flat_map(|p| {
                worlds::list(&p.game_dir(), false).into_iter().map(|w| WorldOffer {
                    island: p.id.clone(),
                    island_name: p.name.clone(),
                    folder: w.folder,
                    name: w.name,
                    version: w.version,
                })
            })
            .collect()
    })
    .await
}

// ---------- Andare a trovare un amico ----------

#[tauri::command]
pub fn visit_open(app: tauri::AppHandle, text: String) -> Res<Invite> {
    visit::knock(&app, &text)
}

/// Legge un invito senza bussare.
#[tauri::command]
pub fn visit_read(text: String) -> Res<Invite> {
    Invite::parse(&text)
}

#[tauri::command]
pub fn visit_leave(app: tauri::AppHandle, visits: State<'_, Visits>) {
    visits.leave(&app);
}

#[tauri::command]
pub async fn visit_enter(app: tauri::AppHandle, trust: bool) -> Res<Profile> {
    visit::enter(app, trust).await
}

#[tauri::command]
pub async fn visit_peek(app: tauri::AppHandle, code: String) -> Res<Card> {
    visit::peek(&app, &code).await
}
