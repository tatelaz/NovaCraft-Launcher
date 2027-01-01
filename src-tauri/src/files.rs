//! File dell'utente: skin, foto, cestino, trascinamenti e spazio occupato.

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use crate::minecraft::loader::{self, Loader};
use crate::minecraft::{anvil, content, downloader, forge, manifest, worlds};
use crate::server::store::ServerStore;
use crate::store::{clean_username, now_ms, Profile, Store};
use crate::utils;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Dopo quanto il cestino del launcher si svuota da solo.
const TRASH_DAYS: u64 = 30;

// ---------- Skin ----------

fn custom_skin_path(username: &str) -> PathBuf {
    utils::get_novacraft_dir()
        .join("skins")
        .join(format!("{}.png", utils::safe_file_stem(username)))
}

#[derive(Serialize)]
pub struct Skin {
    /// Immagine PNG come data URL; `None` se non si riesce ad averla.
    pub url: Option<String>,
    /// Caricata dall'utente (e non quella dell'account online).
    pub custom: bool,
}

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Le immagini che la pagina sa trasformare in una skin: anche JPEG e WebP,
/// perché le app di messaggi convertono così i PNG che ricevono.
fn data_url(image: &[u8]) -> Option<String> {
    let kind = match image {
        i if i.starts_with(PNG_MAGIC) => "png",
        i if i.starts_with(b"\xff\xd8\xff") => "jpeg",
        i if i.starts_with(b"RIFF") && i.get(8..12) == Some(b"WEBP") => "webp",
        _ => return None,
    };
    Some(format!("data:image/{};base64,{}", kind, STANDARD.encode(image)))
}

fn read_png(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok().filter(|d| d.starts_with(PNG_MAGIC))
}

pub async fn skin(username: &str) -> Skin {
    match skin_png(username).await {
        Some((png, custom)) => Skin { url: data_url(&png), custom },
        None => Skin { url: None, custom: false },
    }
}

/// La skin di un giocatore: quella caricata a mano (`true`), oppure quella online
/// (tenuta da parte per un giorno, e per sempre se manca internet).
///
/// È la stessa per il launcher e per il gioco: quella che si vede è quella che si ha.
pub async fn skin_png(username: &str) -> Option<(Vec<u8>, bool)> {
    let name = clean_username(username);
    if let Some(png) = read_png(&custom_skin_path(&name)) {
        return Some((png, true));
    }
    let cache = utils::cache_dir().join("skins").join(format!("{}.png", name));
    let age = std::fs::metadata(&cache).map(|m| now_ms().saturating_sub(utils::modified_ms(&m)));
    if !age.is_ok_and(|a| a < DAY_MS) {
        let fresh = async {
            let resp = downloader::http_client()
                .get(format!("https://mc-heads.net/skin/{}", name))
                .timeout(Duration::from_secs(8))
                .send()
                .await
                .ok()?;
            let body = resp.error_for_status().ok()?.bytes().await.ok()?;
            body.starts_with(PNG_MAGIC).then_some(body)
        }
        .await;
        if let Some(png) = fresh {
            let _ = downloader::write_atomic(&cache, &png);
        }
    }
    read_png(&cache).map(|png| (png, false))
}

pub fn save_skin(username: &str, data: &str) -> Result<(), String> {
    let encoded = data.split_once("base64,").map_or(data, |(_, b)| b);
    let png = STANDARD
        .decode(encoded.trim())
        .map_err(|_| "Immagine non valida".to_string())?;
    if !png.starts_with(PNG_MAGIC) {
        return Err("La skin deve essere un'immagine PNG".to_string());
    }
    downloader::write_atomic(&custom_skin_path(&clean_username(username)), &png)
}

pub fn remove_skin(username: &str) -> Result<(), String> {
    let path = custom_skin_path(&clean_username(username));
    if path.exists() {
        trash(&path)?;
    }
    Ok(())
}

// ---------- Cestino ----------
// Niente viene cancellato davvero al primo clic: si sposta qui e si può annullare.

fn trash_dir() -> PathBuf {
    utils::get_novacraft_dir().join("launcher-trash")
}

/// Sposta un file nel cestino e restituisce il codice per ripristinarlo.
pub fn trash(path: &Path) -> Result<String, String> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let name = path.file_name().ok_or("File non valido")?;
    let token = format!("{}-{}", now_ms(), COUNTER.fetch_add(1, Ordering::Relaxed));
    let slot = trash_dir().join(&token);
    let fail = |e: std::io::Error| format!("Impossibile eliminare (il gioco è aperto?): {}", e);
    std::fs::create_dir_all(&slot).map_err(fail)?;
    std::fs::write(slot.join("origine.txt"), path.to_string_lossy().as_bytes()).map_err(fail)?;
    if let Err(e) = move_path(path, &slot.join(name)) {
        let _ = std::fs::remove_dir_all(&slot);
        return Err(fail(e));
    }
    Ok(token)
}

pub fn restore(token: &str) -> Result<(), String> {
    let slot = trash_dir().join(utils::bare_file_name(token)?);
    let origin = std::fs::read_to_string(slot.join("origine.txt"))
        .map(PathBuf::from)
        .map_err(|_| "Non è più possibile annullare".to_string())?;
    let name = origin.file_name().ok_or("File non valido")?;
    if origin.exists() {
        return Err("Esiste già un file con lo stesso nome".to_string());
    }
    move_path(&slot.join(name), &origin).map_err(|e| format!("Impossibile ripristinare: {}", e))?;
    let _ = std::fs::remove_dir_all(&slot);
    Ok(())
}

pub fn move_path(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to).or_else(|e| {
        if !from.is_file() {
            return Err(e);
        }
        // Dischi diversi: copia e poi togli l'originale.
        std::fs::copy(from, to)?;
        std::fs::remove_file(from)
    })
}

/// Pulizie all'avvio: temporanei rimasti e cestino più vecchio di un mese.
pub fn housekeeping() {
    let _ = std::fs::remove_dir_all(utils::cache_dir().join("tmp"));
    let limit = now_ms().saturating_sub(TRASH_DAYS * DAY_MS);
    for entry in std::fs::read_dir(trash_dir()).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let when = name.split('-').next().and_then(|t| t.parse::<u64>().ok());
        if when.is_some_and(|t| t < limit) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Svuota il cestino adesso, senza aspettare i 30 giorni. Restituisce lo spazio liberato.
pub fn empty_trash() -> u64 {
    let mut freed = 0;
    for entry in std::fs::read_dir(trash_dir()).into_iter().flatten().flatten() {
        let size = utils::dir_size(&entry.path());
        if std::fs::remove_dir_all(entry.path()).is_ok() {
            freed += size;
        }
    }
    freed
}

// ---------- Isole tolte ----------
// Togliere un'isola non tocca i suoi file: qui si ritrovano, per rimetterla o liberare spazio.

/// Un'isola che non è più nell'elenco, ma che occupa ancora spazio.
#[derive(Serialize)]
pub struct Lost {
    pub profile: Profile,
    /// Quando è stata tolta; 0 se non si sa.
    pub when: u64,
    pub size: u64,
    pub worlds: usize,
}

fn instances_dir() -> PathBuf {
    utils::get_novacraft_dir().join("instances")
}

/// Un'isola di cui resta solo la cartella, ricostruita da quello che c'è dentro.
pub fn orphan(folder: &str) -> Option<Profile> {
    let folder = utils::bare_file_name(folder).ok()?;
    let dir = instances_dir().join(&folder);
    if !dir.is_dir() {
        return None;
    }
    let seed = crate::store::hash(&folder);
    let version = last_world(&dir).and_then(|w| w.version).unwrap_or_default();
    Some(Profile {
        name: "Isola ritrovata".into(),
        biome: crate::store::BIOMES[seed as usize % crate::store::BIOMES.len()].into(),
        seed,
        loader: content::wanted_loader(&dir, &version).id().into(),
        version,
        dir: format!("instances/{}", folder),
        id: folder,
        ..Profile::default()
    })
}

pub fn lost_islands(store: &Store) -> Vec<Lost> {
    let here: HashSet<PathBuf> = store.profiles.iter().map(Profile::game_dir).collect();
    let known: HashSet<PathBuf> = store.removed.iter().map(|r| r.profile.game_dir()).collect();
    let forgotten = std::fs::read_dir(instances_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !known.contains(&e.path()))
        .filter_map(|e| Some((orphan(&e.file_name().to_string_lossy())?, 0)));
    let mut lost: Vec<Lost> = store
        .removed
        .iter()
        .map(|r| (r.profile.clone(), r.when))
        .chain(forgotten)
        .filter(|(p, _)| !here.contains(&p.game_dir()) && p.game_dir().starts_with(instances_dir()) && p.game_dir().is_dir())
        .map(|(profile, when)| {
            let dir = profile.game_dir();
            Lost { when, size: utils::dir_size(&dir), worlds: worlds::list(&dir, false).len(), profile }
        })
        .filter(|l| l.worlds > 0 || l.size > 1 << 20)
        .collect();
    lost.sort_by_key(|l| std::cmp::Reverse(l.size));
    lost
}

/// Mette nel cestino i file di un'isola tolta. Il ricordo resta: annullando torna nell'elenco.
pub fn forget_island(store: &Store, id: &str) -> Result<String, String> {
    let gone = || "La cartella di quest'isola non c'è più".to_string();
    let profile = match store.removed.iter().find(|r| r.profile.id == id) {
        Some(r) => r.profile.clone(),
        None => orphan(id).ok_or_else(gone)?,
    };
    let dir = profile.game_dir();
    if store.profiles.iter().any(|p| p.game_dir() == dir) || !dir.starts_with(instances_dir()) || dir == instances_dir() {
        return Err("Quest'isola è ancora in uso".to_string());
    }
    if !dir.is_dir() {
        return Err(gone());
    }
    trash(&dir)
}

// ---------- Foto ----------

#[derive(Serialize)]
pub struct Shot {
    pub file: String,
    pub time: u64,
}

pub fn shots(game_dir: &Path) -> Vec<Shot> {
    let mut list: Vec<Shot> = std::fs::read_dir(game_dir.join("screenshots"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| is_image(&e.file_name().to_string_lossy()))
        .filter_map(|e| {
            Some(Shot {
                time: utils::modified_ms(&e.metadata().ok()?),
                file: e.file_name().to_string_lossy().to_string(),
            })
        })
        .collect();
    list.sort_by_key(|s| std::cmp::Reverse(s.time));
    list
}

fn is_image(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".png") || lower.ends_with(".jpg")
}

pub fn trash_shot(game_dir: &Path, file: &str) -> Result<String, String> {
    let file = utils::bare_file_name(file)?;
    trash(&game_dir.join("screenshots").join(file))
}

// ---------- Immagini per la pagina (indirizzi nova://…) ----------

/// Le uniche cose che la pagina può leggere dal disco: foto, icone dei mondi e
/// icone delle mod, sempre e solo dentro le cartelle delle isole.
pub fn serve(store: &Store, servers: &ServerStore, path: &str) -> Option<(Vec<u8>, &'static str)> {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let dir = |id: &str| store.profile(id).ok().map(Profile::game_dir).or_else(|| servers.get(id).ok().map(|s| s.path()));
    match parts.as_slice() {
        ["shot", id, file] if is_image(file) => {
            let path = dir(id)?.join("screenshots").join(utils::bare_file_name(file).ok()?);
            let mime = if file.to_lowercase().ends_with(".png") { "image/png" } else { "image/jpeg" };
            Some((std::fs::read(path).ok()?, mime))
        }
        ["world", id, folder] => {
            let path = dir(id)?.join("saves").join(utils::bare_file_name(folder).ok()?).join("icon.png");
            Some((std::fs::read(path).ok()?, "image/png"))
        }
        // Un quadrato della mappa: r = "0.-1", più un numero che cambia quando il mondo cambia.
        ["tile", id, folder, at, _] => {
            let world = dir(id)?.join("saves").join(utils::bare_file_name(folder).ok()?);
            let (rx, rz) = at.split_once('.')?;
            Some((anvil::tile(&world, rx.parse().ok()?, rz.parse().ok()?)?, "application/octet-stream"))
        }
        ["icon", id, kind, file] => Some((content::icon(&dir(id)?, kind, file)?, "image/png")),
        _ => None,
    }
}

// ---------- Trascina e rilascia ----------

/// Cosa è successo a un file trascinato sulla finestra.
#[derive(Serialize)]
pub struct Imported {
    pub name: String,
    /// "mod", "shader", "resourcepack", "world", "skin", "modpack" oppure "" se non riconosciuto.
    pub kind: &'static str,
    /// Messaggio d'errore, se non è andata.
    pub error: Option<String>,
    /// Percorso del modpack, che va installato a parte perché crea un'isola nuova.
    pub path: Option<String>,
    /// Immagine della skin, da controllare nella pagina prima di salvarla.
    pub image: Option<String>,
    /// Per mod e shader: il caricatore che l'isola deve usare.
    pub loader: Option<Loader>,
}

/// Dove finiscono i file trascinati: un'isola, oppure un server.
#[derive(Clone, Copy)]
pub struct Target<'a> {
    pub dir: &'a Path,
    pub loader: Loader,
    pub version: &'a str,
    pub server: bool,
}

/// Riconosce da solo che cos'è ogni file e lo mette al posto giusto. Se l'isola
/// è ancora senza mod, sceglie il caricatore adatto a quelle che arrivano.
pub fn import(target: &Target, paths: &[String]) -> Vec<Imported> {
    let loader = match target.loader {
        Loader::Vanilla if !target.server => {
            let mods: Vec<_> = paths.iter().map(|p| content::mod_loaders(Path::new(p))).collect();
            content::best_loader(&mods, target.version)
        }
        l => l,
    };
    let target = Target { loader, ..*target };
    paths
        .iter()
        .map(|p| {
            let path = Path::new(p);
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let mut done = Imported { name: name.clone(), kind: "", error: None, path: None, image: None, loader: None };
            if let Err(e) = import_one(&target, path, &name, &mut done) {
                done.error = Some(e);
            }
            done
        })
        .collect()
}

fn import_one(target: &Target, path: &Path, name: &str, done: &mut Imported) -> Result<(), String> {
    let Target { dir: game_dir, loader, version: game_version, server } = *target;
    const NOT_HERE: &str = "Su un server puoi trascinare solo mod e plugin: questo va su un'isola";
    let lower = name.to_lowercase();
    let copy_to = |folder: &str| {
        let target = game_dir.join(folder).join(utils::bare_file_name(name)?);
        if target.exists() {
            return Err("È già presente".to_string());
        }
        std::fs::create_dir_all(game_dir.join(folder)).map_err(|e| e.to_string())?;
        std::fs::copy(path, target).map(|_| ()).map_err(|e| format!("Copia non riuscita: {}", e))
    };

    if [".png", ".jpg", ".jpeg", ".webp"].iter().any(|e| lower.ends_with(e)) {
        done.kind = "skin";
        let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if meta.len() > 1 << 20 {
            return Err("È troppo grande per essere una skin".to_string());
        }
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        done.image = data_url(&data);
        return done.image.is_some().then_some(()).ok_or("Non è un'immagine valida".to_string());
    }
    if lower.ends_with(".mrpack") {
        done.kind = "modpack";
        done.path = Some(path.to_string_lossy().to_string());
        return Ok(());
    }
    if path.is_dir() {
        // Un mondo preso così com'è dalla cartella `saves` di un altro Minecraft.
        if !path.join("level.dat").is_file() {
            return Err("Questa cartella non è un mondo di Minecraft".to_string());
        }
        done.kind = "world";
        if server {
            return Err(NOT_HERE.to_string());
        }
        return worlds::bring(path, game_dir);
    }
    if !lower.ends_with(".jar") && !lower.ends_with(".zip") {
        return Err("Non so cosa farne: accetto mod, shader, texture, mondi, modpack e skin".to_string());
    }

    let file = std::fs::File::open(path).map_err(|e| format!("File non leggibile: {}", e))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|_| "Archivio danneggiato".to_string())?;
    let has = |wanted: &str| zip.file_names().any(|n| n == wanted);

    // Ai tempi dei primi Forge le mod erano anche in .zip.
    if lower.ends_with(".jar") || has("mcmod.info") {
        done.kind = if loader == Loader::Paper { "plugin" } else { "mod" };
        if server && loader == Loader::Vanilla {
            return Err("Questo server è Vanilla: non accetta né mod né plugin".to_string());
        }
        check_mod(&content::mod_loaders(path), loader, game_version, if server { "questo server" } else { "quest'isola" })?;
        copy_to(content::folder_for(done.kind))?;
        done.loader = Some(loader);
        return Ok(());
    }
    if server {
        return Err(NOT_HERE.to_string());
    }

    let level = zip
        .file_names()
        .filter(|n| *n == "level.dat" || n.ends_with("/level.dat"))
        .min_by_key(|n| n.len())
        .map(String::from);
    if let Some(level) = level {
        done.kind = "world";
        let prefix = level.trim_end_matches("level.dat").to_string();
        let stem = prefix.trim_end_matches('/').rsplit('/').next().filter(|s| !s.is_empty());
        let wanted = utils::safe_world_name(stem.unwrap_or(name.trim_end_matches(".zip")));
        return extract_world(&mut zip, &prefix, &game_dir.join("saves"), &wanted);
    }
    if zip.file_names().any(|n| n.starts_with("shaders/")) {
        done.kind = "shader";
        done.loader = Some(if loader == Loader::Vanilla { Loader::Fabric } else { loader });
        return copy_to("shaderpacks");
    }
    if has("pack.mcmeta") {
        done.kind = "resourcepack";
        return copy_to("resourcepacks");
    }
    Err("Questo zip non è un mondo, uno shader o un pacchetto di texture".to_string())
}

/// Questa mod può funzionare qui?
fn check_mod(made_for: &[Loader], loader: Loader, game_version: &str, here: &str) -> Result<(), String> {
    if made_for.is_empty() {
        // Tante mod dei vecchi Forge non dicono niente di sé: ci fidiamo.
        let old_forge = loader == Loader::Forge && !loader::is_modern(game_version);
        return old_forge.then_some(()).ok_or("Non sembra una mod".to_string());
    }
    if made_for.iter().any(|l| loader.runs(game_version).contains(l)) {
        return Ok(());
    }
    if made_for == [Loader::Paper] {
        return Err(if here == "questo server" { format!("È un plugin: funziona sui server Paper, e {} usa {}", here, loader.name()) } else { "È un plugin: va messo in un server, non in un'isola".to_string() });
    }
    if loader == Loader::Paper {
        return Err("È una mod, ma questo server usa i plugin: cerca un plugin che faccia la stessa cosa".to_string());
    }
    let names = made_for.iter().map(|l| l.name()).collect::<Vec<_>>().join(" e ");
    Err(format!("È una mod per {}, ma {} usa {}. Cerca la versione per {}", names, here, loader.name(), loader.name()))
}

fn extract_world<R: Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    prefix: &str,
    saves: &Path,
    name: &str,
) -> Result<(), String> {
    let target = worlds::free_place(saves, name);
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        // `enclosed_name` scarta i percorsi che proverebbero a uscire dalla cartella.
        let Some(inside) = entry.enclosed_name() else { continue };
        let Ok(relative) = inside.strip_prefix(prefix) else { continue };
        let out = target.join(relative);
        if entry.is_dir() {
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut file = std::fs::File::create(&out).map_err(|e| format!("Impossibile scrivere {}: {}", out.display(), e))?;
        std::io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
    }
    if target.join("level.dat").is_file() {
        Ok(())
    } else {
        Err("Il mondo nello zip non è completo".to_string())
    }
}

// ---------- Spazio occupato ----------

#[derive(Serialize)]
pub struct VersionSize {
    pub id: String,
    pub size: u64,
}

#[derive(Serialize)]
pub struct Storage {
    /// File di Minecraft condivisi da tutte le isole.
    pub game: u64,
    pub java: u64,
    /// Mod, mondi e foto di tutte le isole.
    pub islands: u64,
    pub servers: u64,
    /// Quello che si è eliminato negli ultimi 30 giorni.
    pub trash: u64,
    /// Versioni scaricate che nessuna isola usa più.
    pub unused: Vec<VersionSize>,
}

const ISLAND_FOLDERS: [&str; 7] = ["mods", "saves", "shaderpacks", "resourcepacks", "screenshots", "config", "backups"];

pub fn storage(profiles: &[Profile]) -> Storage {
    let base = utils::get_novacraft_dir();
    let size = |name: &str| utils::dir_size(&base.join(name));
    Storage {
        game: size("versions") + size("libraries") + size("assets"),
        java: size("runtimes"),
        islands: size("instances") + ISLAND_FOLDERS.iter().map(|f| size(f)).sum::<u64>(),
        servers: size("servers") + size("server-files"),
        trash: utils::dir_size(&trash_dir()),
        unused: unused_versions(profiles)
            .into_iter()
            .map(|id| VersionSize { size: version_dirs(&id).iter().map(|d| utils::dir_size(d)).sum(), id })
            .collect(),
    }
}

/// Versioni installate che non servono a nessuna isola, caricatori di mod compresi.
fn unused_versions(profiles: &[Profile]) -> Vec<String> {
    let used: HashSet<&str> = profiles.iter().map(|p| p.version.as_str()).collect();
    let mut unused: Vec<String> = manifest::installed_ids().into_iter().filter(|id| !used.contains(id.as_str())).collect();
    // Di ogni caricatore serve l'ultima versione, più quella voluta da un modpack.
    let needed: HashSet<String> = profiles
        .iter()
        .flat_map(|p| {
            let l = p.loader();
            let mut folders = loader::installed_folders(l, &p.version);
            let newest = folders.pop();
            let wanted = !p.loader_version.is_empty();
            let own = folders.into_iter().find(|f| {
                wanted && l.build_of(f, &p.version).is_some_and(|b| loader::same_build(b, &p.loader_version))
            });
            newest.into_iter().chain(own)
        })
        .collect();
    let loaders = std::fs::read_dir(utils::get_novacraft_dir().join("versions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| Loader::ALL.iter().any(|l| name.starts_with(&l.folder_prefix())) && !needed.contains(name));
    unused.extend(loaders);
    unused.sort();
    unused
}

/// Tutte le cartelle che se ne vanno insieme a una versione. Forge e NeoForge
/// tengono la loro copia del gioco in mezzo alle librerie.
fn version_dirs(id: &str) -> Vec<PathBuf> {
    let mut dirs = vec![utils::get_novacraft_dir().join("versions").join(id)];
    for l in [Loader::Forge, Loader::NeoForge] {
        if let Some((game, build)) = id.strip_prefix(&l.folder_prefix()).and_then(|rest| rest.split_once('-')) {
            dirs.extend(forge::own_folders(l, game, build));
        }
    }
    dirs
}

/// Elimina le versioni indicate, ma solo se davvero nessuno le usa. Si possono sempre riscaricare.
pub fn remove_versions(profiles: &[Profile], ids: &[String]) -> Result<u64, String> {
    let mut freed = 0;
    for id in unused_versions(profiles).iter().filter(|id| ids.contains(id)) {
        for dir in version_dirs(&utils::bare_file_name(id)?).iter().filter(|d| d.is_dir()) {
            let size = utils::dir_size(dir);
            std::fs::remove_dir_all(dir).map_err(|e| format!("Impossibile eliminare la {}: {}", id, e))?;
            freed += size;
        }
    }
    Ok(freed)
}

/// Il mondo giocato per ultimo, per il pulsante "Continua".
pub fn last_world(game_dir: &Path) -> Option<worlds::World> {
    worlds::list(game_dir, false).into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_with(path: &Path, files: &[&str]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for f in files {
            zip.start_file(*f, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"x").unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn recognises_dropped_files() {
        let dir = std::env::temp_dir().join(format!("novacraft-import-{}", std::process::id()));
        let game = dir.join("gioco");
        std::fs::create_dir_all(&game).unwrap();
        let make = |name: &str, files: &[&str]| {
            zip_with(&dir.join(name), files);
            dir.join(name).to_string_lossy().to_string()
        };
        let paths = vec![
            make("sodium.jar", &["fabric.mod.json"]),
            make("forge.jar", &["META-INF/mods.toml"]),
            make("bello.zip", &["shaders/a.fsh"]),
            make("texture.zip", &["pack.mcmeta"]),
            make("mondo.zip", &["Isola/level.dat", "Isola/region/r.mca", "../../cattivo.txt"]),
            make("boh.zip", &["x.txt"]),
            make("pacco.mrpack", &["modrinth.index.json"]),
        ];
        let on = |dir, loader, version, server| Target { dir, loader, version, server };
        let done = import(&on(&game, Loader::Fabric, "1.20.1", false), &paths);
        let kinds: Vec<&str> = done.iter().map(|d| d.kind).collect();
        assert_eq!(kinds, ["mod", "mod", "shader", "resourcepack", "world", "", "modpack"]);
        let ok: Vec<bool> = done.iter().map(|d| d.error.is_none()).collect();
        assert_eq!(ok, [true, false, true, true, true, false, true]);
        assert!(done[1].error.as_ref().unwrap().contains("per Forge, ma quest'isola usa Fabric"));
        assert_eq!((done[0].loader, done[2].loader), (Some(Loader::Fabric), Some(Loader::Fabric)));
        assert!(game.join("mods/sodium.jar").is_file());
        assert!(game.join("saves/Isola/region/r.mca").is_file());
        assert!(!dir.join("cattivo.txt").exists() && !game.join("cattivo.txt").exists());
        // Di nuovo: la mod c'è già, il mondo non viene sovrascritto
        let again = import(&on(&game, Loader::Fabric, "1.20.1", false), &paths[..5]);
        assert!(again[0].error.is_some());
        assert!(game.join("saves/Isola (2)/level.dat").is_file());
        // Isola senza mod: il caricatore lo decide quello che arriva
        let empty = dir.join("vuota");
        let first = import(&on(&empty, Loader::Vanilla, "1.20.1", false), &paths[1..2]);
        assert_eq!((first[0].loader, first[0].error.is_none()), (Some(Loader::Forge), true));
        // I Forge vecchi accettano anche mod che non si presentano
        let plain = [make("vecchia.jar", &["a.class"])];
        assert!(import(&on(&empty, Loader::Forge, "1.7.10", false), &plain)[0].error.is_none());
        assert!(import(&on(&empty, Loader::Forge, "1.20.1", false), &plain)[0].error.is_some());
        // La cartella di un mondo, presa da un altro Minecraft
        let folder = [game.join("saves/Isola").to_string_lossy().to_string(), dir.to_string_lossy().to_string()];
        let worlds = import(&on(&empty, Loader::Fabric, "1.20.1", false), &folder);
        assert!(worlds[0].error.is_none() && empty.join("saves/Isola/region/r.mca").is_file());
        assert!(worlds[1].error.is_some(), "una cartella qualsiasi non è un mondo");
        // Su un server: i plugin fra i plugin, e niente di quello che serve solo a chi gioca
        let server = dir.join("server");
        let plugin = make("bello.jar", &["plugin.yml"]);
        let all = [plugin, paths[0].clone(), paths[2].clone(), paths[4].clone()];
        let ok = |loader| import(&on(&server, loader, "1.20.1", true), &all).iter().map(|d| d.error.is_none()).collect::<Vec<_>>();
        assert_eq!(ok(Loader::Paper), [true, false, false, false]);
        assert!(server.join("plugins/bello.jar").is_file());
        assert_eq!(ok(Loader::Fabric), [false, true, false, false]);
        assert_eq!(ok(Loader::Vanilla), [false; 4]);
        assert!(!server.join("saves").exists() && !server.join("shaderpacks").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
