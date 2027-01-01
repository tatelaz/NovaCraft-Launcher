//! I comandi che la pagina può chiedere al backend.

use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use tauri::{Manager, State};

use crate::minecraft::session::{self, ExitReport, GameState, LogPage, Session};
use crate::minecraft::{anvil, content, downloader::Progress, java, launch, loader::{self, Loader}, manifest, modpack, modrinth, worlds};
use crate::server::run::Servers;
use crate::store::{Profile, Settings, Store};
use crate::{copies, files, report, update, utils};

type Res<T> = Result<T, String>;

/// Un posto dove stanno delle mod: un'isola oppure un server.
struct Place {
    dir: PathBuf,
    loader: Loader,
    version: String,
    server: bool,
}

fn place(app: &tauri::AppHandle, id: &str) -> Res<Place> {
    if let Ok(s) = app.state::<Servers>().server(id) {
        let loader = s.software().addons().map_or(Loader::Vanilla, |(_, l)| l);
        return Ok(Place { dir: s.path(), loader, version: s.version, server: true });
    }
    let p = app.state::<Session>().profile(id)?;
    Ok(Place { dir: p.game_dir(), loader: p.loader(), version: p.version, server: false })
}

/// Esegue un lavoro sul disco senza bloccare l'interfaccia.
async fn blocking<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(job).await.map_err(|e| e.to_string())
}

fn game_dir(session: &State<'_, Session>, id: &str) -> Res<PathBuf> {
    session.profile(id).map(|p| p.game_dir())
}

// ---------- Avvio della pagina ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Boot {
    store: Store,
    game: GameState,
    progress: Progress,
    /// Com'è finita la partita, se la finestra è appena tornata.
    exit: Option<ExitReport>,
    /// Novità da raccontare dopo un aggiornamento del launcher.
    news: Option<String>,
    system_ram_mb: u64,
    data_dir: String,
    version: String,
}

#[tauri::command]
pub fn boot(app: tauri::AppHandle, session: State<'_, Session>) -> Boot {
    let version = app.package_info().version.to_string();
    let news = session.store().take_news(&version);
    Boot {
        news,
        store: session.store().clone(),
        game: session.game(),
        progress: session.progress(),
        exit: session.take_exit(),
        system_ram_mb: utils::system_ram_mb(),
        data_dir: utils::get_novacraft_dir().to_string_lossy().to_string(),
        version,
    }
}

/// Impostazioni e isole come sono adesso. A differenza di `boot` non porta via niente:
/// com'è finita la partita e le novità si raccontano una volta sola.
#[tauri::command]
pub fn store_get(session: State<'_, Session>) -> Store {
    session.store().clone()
}

/// La pagina è pronta: ora la finestra può comparire (prima sarebbe bianca).
#[tauri::command]
pub fn window_ready(window: tauri::WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
}

#[tauri::command]
pub fn take_exit(session: State<'_, Session>) -> Option<ExitReport> {
    session.take_exit()
}

/// Porta dentro i profili delle versioni precedenti del launcher.
#[tauri::command]
pub fn import_legacy(session: State<'_, Session>, settings: Value, instances: Value) -> Res<Store> {
    let mut store = session.store();
    store.import_legacy(&settings, &instances);
    store.save()?;
    Ok(store.clone())
}

// ---------- Impostazioni e isole ----------

#[tauri::command]
pub fn save_settings(session: State<'_, Session>, patch: Value) -> Res<Settings> {
    session.store().change_settings(&patch)
}

#[tauri::command]
pub fn create_profile(session: State<'_, Session>, draft: Profile) -> Res<Profile> {
    let mut store = session.store();
    let profile = store.create(draft)?;
    store.save()?;
    Ok(profile)
}

#[tauri::command]
pub fn update_profile(session: State<'_, Session>, id: String, patch: Value) -> Res<Profile> {
    let mut store = session.store();
    let profile = store.update(&id, patch)?;
    store.save()?;
    Ok(profile)
}

#[tauri::command]
pub fn select_profile(session: State<'_, Session>, id: String) -> Res<()> {
    let mut store = session.store();
    store.profile(&id)?;
    store.active = id;
    store.save()
}

/// Toglie l'isola dall'elenco. Mondi e mod restano nella loro cartella, e
/// `restore_profile` la rimette com'era.
#[tauri::command]
pub fn remove_profile(session: State<'_, Session>, id: String) -> Res<Profile> {
    if id == "default" {
        return Err("L'isola principale non si può eliminare".to_string());
    }
    if session.is_busy(&id) {
        return Err("Quest'isola è in uso: chiudi prima il gioco".to_string());
    }
    let mut store = session.store();
    let profile = store.remove(&id)?;
    store.save()?;
    Ok(profile)
}

/// Rimette un'isola tolta. Quelle tolte dalle versioni prima della 1.2 il launcher non se
/// le ricorda: si ricostruiscono da quello che c'è nella loro cartella.
#[tauri::command]
pub async fn restore_profile(session: State<'_, Session>, id: String) -> Res<Profile> {
    let known = session.store().removed.iter().any(|r| r.profile.id == id);
    let folder = id.clone();
    let orphan = if known { None } else { blocking(move || files::orphan(&folder)).await? };
    let mut store = session.store();
    if store.profile(&id).is_err() {
        if let Some(p) = store.bring_back(&id) {
            // Era l'isola per entrare in un server che non c'è più: adesso è come le altre.
            if p.hidden {
                (p.hidden, p.invite) = (false, String::new());
            }
        } else {
            store.profiles.push(orphan.ok_or("La cartella di quest'isola non c'è più")?);
        }
    }
    store.active = id.clone();
    store.normalize();
    store.save()?;
    store.profile(&id).cloned()
}

/// Le isole tolte che occupano ancora spazio.
#[tauri::command]
pub async fn lost_islands(session: State<'_, Session>) -> Res<Vec<files::Lost>> {
    let store = session.store().clone();
    blocking(move || files::lost_islands(&store)).await
}

/// Manda nel cestino la cartella di un'isola tolta; restituisce il codice per annullare.
#[tauri::command]
pub async fn forget_island(session: State<'_, Session>, id: String) -> Res<String> {
    let store = session.store().clone();
    blocking(move || files::forget_island(&store, &id)).await?
}

/// Quello che la schermata principale racconta dell'isola.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    installed: bool,
    mods: usize,
    /// L'isola è senza mod, ma nella sua cartella ce ne sono: il caricatore che le accenderebbe.
    sleeping: Option<Loader>,
    auto_ram_mb: u32,
    /// L'ultimo mondo giocato, se questa versione permette di entrarci direttamente.
    world: Option<worlds::World>,
}

#[tauri::command]
pub async fn profile_summary(session: State<'_, Session>, id: String) -> Res<Summary> {
    let profile = session.profile(&id)?;
    blocking(move || {
        let base = utils::get_novacraft_dir();
        let dir = profile.game_dir();
        let version = launch::VersionJson::load(&base, &profile.version).ok();
        let jar = base.join("versions").join(&profile.version).join(format!("{}.jar", profile.version));
        let mods = if profile.is_modded() { modrinth::count_enabled_mods(&dir) } else { 0 };
        let sleeping = if profile.is_modded() { Loader::Vanilla } else { content::wanted_loader(&dir, &profile.version) };
        let legacy = version.as_ref().is_some_and(|v| v.is_legacy());
        Summary {
            installed: version.is_some() && jar.exists(),
            mods,
            sleeping: Some(sleeping).filter(|l| *l != Loader::Vanilla),
            auto_ram_mb: launch::auto_ram_mb(utils::system_ram_mb(), mods, legacy),
            world: version.filter(|v| v.supports_quick_play()).and_then(|_| files::last_world(&dir)),
        }
    })
    .await
}

#[tauri::command]
pub async fn versions(refresh: bool) -> Res<Vec<manifest::VersionInfo>> {
    manifest::list(refresh).await
}

#[tauri::command]
pub async fn loaders_available(version: String) -> HashMap<&'static str, bool> {
    loader::available(&version).await
}

// ---------- Giocare ----------

#[tauri::command]
pub async fn play(app: tauri::AppHandle, id: String, world: Option<String>) -> Res<()> {
    session::play(app, id, world, None).await
}

#[tauri::command]
pub async fn repair(app: tauri::AppHandle, id: String) -> Res<()> {
    session::repair(app, id).await
}

#[tauri::command]
pub fn cancel(session: State<'_, Session>) {
    session.cancel();
}

#[tauri::command]
pub fn stop_game(session: State<'_, Session>) -> Res<()> {
    session.stop()
}

#[tauri::command]
pub fn game_log(session: State<'_, Session>, since: u64) -> LogPage {
    session.log_since(since)
}

// ---------- Mod, shader, texture, modpack ----------

#[tauri::command]
pub async fn content_search(
    kind: String,
    query: String,
    loader: String,
    version: Option<String>,
    sort: String,
    offset: u32,
    server: Option<bool>,
) -> Res<modrinth::SearchResult> {
    let loader = if kind == "plugin" { Loader::Paper } else { Loader::parse(&loader) };
    modrinth::search(&kind, &query, loader, version.as_deref(), &sort, offset, server.unwrap_or(false)).await
}

#[tauri::command]
pub async fn content_install(
    app: tauri::AppHandle,
    session: State<'_, Session>,
    id: String,
    kind: String,
    project: String,
) -> Res<modrinth::InstallReport> {
    let at = place(&app, &id)?;
    let mut report = modrinth::install(&at.dir, &kind, &project, at.loader, &at.version).await?;
    if kind != "resourcepack" && !report.installed.is_empty() {
        report.unpinned = unpin_loader(&session, &id);
    }
    Ok(report)
}

/// Un modpack fissa la versione di Forge o NeoForge, ma una mod aggiunta dopo
/// può volerne una più nuova: da quel momento l'isola usa sempre l'ultima.
fn unpin_loader(session: &State<'_, Session>, id: &str) -> bool {
    let mut store = session.store();
    let Ok(profile) = store.profile_mut(id) else { return false };
    if profile.loader_version.is_empty() {
        return false;
    }
    profile.loader_version.clear();
    store.save().is_ok()
}

#[tauri::command]
pub async fn content_installed_ids(app: tauri::AppHandle, id: String, kind: String) -> Res<Vec<String>> {
    Ok(modrinth::installed_project_ids(&place(&app, &id)?.dir, &kind).await)
}

#[tauri::command]
pub async fn content_list(app: tauri::AppHandle, id: String, kind: String) -> Res<Vec<content::Item>> {
    let dir = place(&app, &id)?.dir;
    blocking(move || content::list(&dir, &kind)).await
}

#[tauri::command]
pub fn content_toggle(app: tauri::AppHandle, id: String, kind: String, file: String) -> Res<String> {
    content::toggle(&place(&app, &id)?.dir, &kind, &file)
}

/// Mette il file nel cestino e restituisce il codice per annullare.
#[tauri::command]
pub fn content_remove(app: tauri::AppHandle, id: String, kind: String, file: String) -> Res<String> {
    let file = utils::bare_file_name(&file)?;
    files::trash(&place(&app, &id)?.dir.join(content::folder_for(&kind)).join(file))
}

#[tauri::command]
pub async fn content_updates(app: tauri::AppHandle, id: String) -> Res<Vec<modrinth::Update>> {
    let at = place(&app, &id)?;
    modrinth::updates(&at.dir, at.loader, &at.version).await
}

#[tauri::command]
pub async fn content_update(
    app: tauri::AppHandle,
    session: State<'_, Session>,
    id: String,
    files: Vec<String>,
) -> Res<modrinth::Updated> {
    let at = place(&app, &id)?;
    let result = modrinth::apply_updates(&at.dir, at.loader, &at.version, &files).await?;
    if result.done > 0 {
        unpin_loader(&session, &id);
    }
    Ok(result)
}

/// L'isola ha cambiato Minecraft o tipo di mod: le sue mod la seguono.
#[tauri::command]
pub async fn content_follow(app: tauri::AppHandle, id: String) -> Res<modrinth::Moved> {
    let at = place(&app, &id)?;
    let moved = session::with_progress(&app, &id, |tracker| async move {
        modrinth::follow_version(&at.dir, at.loader, &at.version, &tracker).await
    })
    .await?;
    session::finish_job(&app);
    Ok(moved)
}

/// Installa un modpack in un'isola tutta sua. `project` è un modpack di
/// Modrinth; in alternativa `path` è un file .mrpack sul computer.
#[tauri::command]
pub async fn modpack_install(
    app: tauri::AppHandle,
    session: State<'_, Session>,
    name: String,
    biome: String,
    project: Option<String>,
    path: Option<String>,
) -> Res<Profile> {
    let seed = crate::store::hash(&name);
    let before = session.store().active.clone();
    let mut created: Option<Profile> = None;
    let made = &mut created;
    let handle = app.clone();
    let result = session::with_progress(&app, "modpack", |tracker| async move {
        let pack = match (project, path) {
            (Some(p), _) => modpack::fetch(&p).await?,
            (None, Some(p)) => blocking(move || modpack::open_local(&PathBuf::from(p))).await??,
            _ => return Err("Nessun modpack indicato".to_string()),
        };
        let session = handle.state::<Session>();
        let profile = {
            let mut store = session.store();
            let profile = store.create(Profile {
                name,
                biome,
                seed,
                version: pack.game_version.clone(),
                loader: pack.loader.id().into(),
                loader_version: pack.loader_version.clone(),
                unfinished: true,
                ..Profile::default()
            })?;
            store.save()?;
            profile
        };
        *made = Some(profile.clone());
        pack.install(&profile.game_dir(), &tracker).await?;
        let ready = {
            let mut store = session.store();
            let p = store.profile_mut(&profile.id)?;
            p.unfinished = false;
            let ready = p.clone();
            store.save()?;
            ready
        };
        session::finish_job(&handle);
        Ok(ready)
    })
    .await;
    // Annullato o fallito a metà: l'isola incompleta non deve restare.
    if let (Err(_), Some(profile)) = (&result, created) {
        let mut store = session.store();
        store.profiles.retain(|p| p.id != profile.id);
        if store.active == profile.id {
            store.active = before; // si torna a guardare quella di prima
        }
        store.normalize();
        let _ = store.save();
        drop(store);
        let _ = std::fs::remove_dir_all(profile.game_dir());
    }
    result
}

// ---------- Mondi, foto, file ----------

#[tauri::command]
pub async fn world_list(session: State<'_, Session>, id: String) -> Res<Vec<worlds::World>> {
    let dir = game_dir(&session, &id)?;
    blocking(move || worlds::list(&dir, true)).await
}

/// Mette un mondo nel cestino, con le sue copie: se ne nascesse un altro con lo stesso nome
/// se le ritroverebbe. Restituisce i codici per annullare.
#[tauri::command]
pub async fn world_remove(session: State<'_, Session>, id: String, folder: String) -> Res<Vec<String>> {
    if session.is_busy(&id) {
        return Err("Chiudi prima il gioco: il mondo potrebbe essere aperto".to_string());
    }
    let dir = game_dir(&session, &id)?;
    blocking(move || {
        let world = worlds::closed(&dir, &folder)?;
        let mut tokens = vec![files::trash(&world)?];
        let copies = copies::shelf(&dir, &folder).0;
        if copies.is_dir() {
            tokens.extend(files::trash(&copies));
        }
        Ok(tokens)
    })
    .await?
}

/// Un mondo in un solo file, da mandare a un amico: finisce nella cartella Download.
#[tauri::command]
pub async fn world_zip(session: State<'_, Session>, id: String, folder: String) -> Res<String> {
    let dir = game_dir(&session, &id)?;
    blocking(move || {
        let downloads = dirs::download_dir().or_else(dirs::home_dir).ok_or("Non trovo la cartella Download")?;
        let file = worlds::zip(&worlds::closed(&dir, &folder)?, &downloads)?;
        utils::reveal(&file)?;
        Ok(file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
    })
    .await?
}

/// I mondi che si possono portare su un'isola: quelli delle altre, e quelli del Minecraft ufficiale.
#[tauri::command]
pub async fn world_offers(session: State<'_, Session>, id: String) -> Res<Vec<worlds::Offer>> {
    let islands: Vec<_> = session.store().profiles.iter().filter(|p| p.id != id).map(|p| (p.id.clone(), p.name.clone(), p.game_dir())).collect();
    blocking(move || worlds::offers(islands)).await
}

/// Copia un mondo su un'isola. L'originale non si tocca.
#[tauri::command]
pub async fn world_bring(session: State<'_, Session>, id: String, from: String, folder: String) -> Res<()> {
    let source = if from == worlds::OFFICIAL { worlds::official_dir() } else { game_dir(&session, &from)? };
    let dir = game_dir(&session, &id)?;
    blocking(move || worlds::bring(&worlds::closed(&source, &folder)?, &dir)).await?
}

/// Una copia chiesta da chi gioca, o fatta `before` qualcosa che non si può annullare.
#[tauri::command]
pub async fn world_backup(session: State<'_, Session>, id: String, folder: String, before: bool) -> Res<()> {
    let dir = game_dir(&session, &id)?;
    blocking(move || copies::take_world(&dir, &folder, if before { "prima" } else { "mano" }, &|| false)).await?.map(|_| ())
}

#[tauri::command]
pub async fn world_copies(session: State<'_, Session>, id: String, folder: String) -> Res<Vec<copies::Shown>> {
    let dir = game_dir(&session, &id)?;
    blocking(move || copies::list_world(&dir, &folder)).await?
}

/// Torna a una copia; restituisce il codice per annullare.
#[tauri::command]
pub async fn world_restore(session: State<'_, Session>, id: String, folder: String, copy: String) -> Res<String> {
    if session.is_busy(&id) {
        return Err("Chiudi prima il gioco: il mondo potrebbe essere aperto".to_string());
    }
    let dir = game_dir(&session, &id)?;
    blocking(move || copies::restore_world(&dir, &folder, &copy)).await?
}

#[tauri::command]
pub async fn world_restore_undo(session: State<'_, Session>, id: String, folder: String, token: String) -> Res<()> {
    if session.is_busy(&id) {
        return Err("Chiudi prima il gioco: il mondo potrebbe essere aperto".to_string());
    }
    let dir = game_dir(&session, &id)?;
    blocking(move || copies::undo_restore(&dir, &folder, &token)).await?
}

// ---------- L'isola fatta da chi gioca ----------

/// Più grande di così non è un'isola.
const MAX_LAND: usize = 8 << 20;

/// Un pezzo di un mondo da far galleggiare: intorno al punto scelto, o dove si è vissuto di più.
#[tauri::command]
pub async fn land_cut(session: State<'_, Session>, id: String, folder: String, at: Option<(i32, i32)>, size: usize) -> Res<anvil::Cut> {
    let world = game_dir(&session, &id)?.join("saves").join(utils::bare_file_name(&folder)?);
    blocking(move || anvil::cut(&world, at, size)).await?
}

#[tauri::command]
pub async fn land_get(session: State<'_, Session>, id: String) -> Res<Option<Value>> {
    let path = session.profile(&id)?.land_path();
    blocking(move || std::fs::read(path).ok().and_then(|d| serde_json::from_slice(&d).ok())).await
}

/// Salva il terreno dell'isola; `None` torna a quello inventato. Il file di prima resta
/// nel cestino del launcher.
#[tauri::command]
pub fn land_save(session: State<'_, Session>, id: String, land: Option<Value>) -> Res<Profile> {
    let path = session.profile(&id)?.land_path();
    match &land {
        Some(land) => {
            let text = serde_json::to_vec(land).map_err(|e| e.to_string())?;
            if text.len() > MAX_LAND {
                return Err("L'isola è diventata troppo grande".to_string());
            }
            crate::minecraft::downloader::write_atomic(&path, &text)?;
        }
        None if path.exists() => drop(files::trash(&path)?),
        None => {}
    }
    let mut store = session.store();
    let profile = store.profile_mut(&id)?;
    profile.land = if land.is_some() { profile.land.wrapping_add(1).max(1) } else { 0 };
    let copy = profile.clone();
    store.save()?;
    Ok(copy)
}

/// Che cosa è stato esplorato di un mondo, per la mappa.
#[tauri::command]
pub async fn world_atlas(session: State<'_, Session>, id: String, folder: String) -> Res<anvil::Atlas> {
    let world = game_dir(&session, &id)?.join("saves").join(utils::bare_file_name(&folder)?);
    blocking(move || anvil::atlas(&world)).await
}

#[tauri::command]
pub async fn shot_list(session: State<'_, Session>, id: String) -> Res<Vec<files::Shot>> {
    let dir = game_dir(&session, &id)?;
    blocking(move || files::shots(&dir)).await
}

#[tauri::command]
pub fn shot_remove(session: State<'_, Session>, id: String, file: String) -> Res<String> {
    files::trash_shot(&game_dir(&session, &id)?, &file)
}

#[tauri::command]
pub fn undo_remove(token: String) -> Res<()> {
    files::restore(&token)
}

#[tauri::command]
pub async fn import_files(app: tauri::AppHandle, session: State<'_, Session>, id: String, paths: Vec<String>) -> Res<Vec<files::Imported>> {
    let at = place(&app, &id)?;
    let done = blocking(move || files::import(&files::Target { dir: &at.dir, loader: at.loader, version: &at.version, server: at.server }, &paths)).await?;
    if done.iter().any(|f| f.kind == "mod" && f.error.is_none()) {
        unpin_loader(&session, &id);
    }
    Ok(done)
}

/// Apre una cartella dell'isola ("" = quella principale dell'isola).
#[tauri::command]
pub fn open_folder(app: tauri::AppHandle, id: Option<String>, folder: String) -> Res<()> {
    let base = match id {
        Some(id) => place(&app, &id)?.dir,
        None => utils::get_novacraft_dir(),
    };
    let path = if folder.is_empty() { base } else { base.join(utils::bare_file_name(&folder)?) };
    utils::open_in_file_manager(&path)
}

// ---------- Skin ----------

#[tauri::command]
pub async fn skin_get(name: String) -> files::Skin {
    files::skin(&name).await
}

#[tauri::command]
pub fn skin_set(name: String, data: String) -> Res<()> {
    files::save_skin(&name, &data)
}

#[tauri::command]
pub fn skin_remove(name: String) -> Res<()> {
    files::remove_skin(&name)
}

// ---------- Manutenzione ----------

#[tauri::command]
pub async fn java_status() -> Res<java::JavaStatus> {
    blocking(java::java_status).await
}

#[tauri::command]
pub async fn storage(session: State<'_, Session>) -> Res<files::Storage> {
    let profiles = session.store().profiles.clone();
    blocking(move || files::storage(&profiles)).await
}

/// Svuota il cestino del launcher. Con un gioco o un server aperto no: il dottore potrebbe
/// averci messo una mod che deve poter rimettere.
#[tauri::command]
pub async fn empty_trash(app: tauri::AppHandle) -> Res<u64> {
    if app.state::<Session>().game().status != "idle" || !app.state::<Servers>().is_off() {
        return Err("Prima chiudi il gioco e spegni il server".to_string());
    }
    blocking(files::empty_trash).await
}

#[tauri::command]
pub async fn remove_versions(session: State<'_, Session>, ids: Vec<String>) -> Res<u64> {
    if session.game().status != "idle" {
        return Err("Aspetta che il gioco sia chiuso".to_string());
    }
    let profiles = session.store().profiles.clone();
    blocking(move || files::remove_versions(&profiles, &ids)).await?
}

// ---------- Aggiornamenti del launcher ----------

#[tauri::command]
pub async fn update_check(app: tauri::AppHandle) -> Res<Option<update::UpdateInfo>> {
    update::check(&app).await
}

#[tauri::command]
pub async fn update_install(app: tauri::AppHandle) -> Res<()> {
    update::install(&app, true)
}

// ---------- Segnalazioni ----------

fn ready_report(app: &tauri::AppHandle, draft: &report::Draft) -> report::Report {
    let session = app.state::<Session>();
    let store = session.store().clone();
    let mut names = store.settings.recent_names.clone();
    names.push(store.settings.username.clone());
    let servers = app.state::<Servers>().store().servers.clone();
    names.extend(servers.iter().flat_map(|s| s.friends.iter().map(|f| f.name.clone())));
    let server = servers.iter().find(|s| s.id == draft.profile_id);
    let island = match store.profiles.iter().find(|p| p.id == draft.profile_id) {
        _ if server.is_some() => server.map_or_else(report::Island::default, |s| report::Island {
            build: format!("server {} {} {}", s.software, s.version, s.loader_version).trim().to_string(),
            dir: Some(s.path()),
        }),
        Some(p) => report::Island {
            build: format!("{} {} {}", p.loader, p.version, p.loader_version).trim().to_string(),
            dir: Some(p.game_dir()),
        },
        None => report::Island::default(),
    };
    report::prepare(draft, &island, &app.package_info().version.to_string(), &names)
}

/// Quello che partirebbe, da far leggere prima.
#[tauri::command]
pub async fn report_preview(app: tauri::AppHandle, draft: report::Draft) -> Res<report::Report> {
    blocking(move || ready_report(&app, &draft)).await
}

#[tauri::command]
pub async fn report_send(app: tauri::AppHandle, draft: report::Draft) -> Res<bool> {
    let automatic = draft.automatic;
    let ready = blocking(move || ready_report(&app, &draft)).await?;
    report::send(&ready, automatic).await
}

#[tauri::command]
pub fn last_fall() -> Option<String> {
    report::last_fall()
}
