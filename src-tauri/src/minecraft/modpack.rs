//! Modpack di Modrinth (.mrpack): un clic e nasce un'isola con dentro tutto.

use serde::Deserialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::downloader::{self, DownloadItem, TempFile, Tracker};
use super::loader::Loader;
use super::modrinth;
use crate::utils;

#[derive(Deserialize)]
struct Index {
    files: Vec<PackFile>,
    dependencies: HashMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackFile {
    path: String,
    hashes: HashMap<String, String>,
    downloads: Vec<String>,
    file_size: Option<u64>,
    env: Option<HashMap<String, String>>,
}

/// Un modpack aperto: sappiamo che Minecraft vuole e quali file scaricare.
pub struct Pack {
    archive: PackArchive,
    index: Index,
    pub game_version: String,
    pub loader: Loader,
    /// L'indirizzo da cui è arrivato, per poterlo ridare a un amico.
    pub url: Option<String>,
    /// La versione precisa di Forge o NeoForge con cui è stato provato.
    pub loader_version: String,
}

enum PackArchive {
    Downloaded(TempFile),
    Local(PathBuf),
}

impl PackArchive {
    fn path(&self) -> &Path {
        match self {
            PackArchive::Downloaded(t) => &t.0,
            PackArchive::Local(p) => p,
        }
    }
}

/// I soli siti da cui il formato .mrpack permette di scaricare.
const ALLOWED_HOSTS: [&str; 4] = [
    "https://cdn.modrinth.com/",
    "https://github.com/",
    "https://raw.githubusercontent.com/",
    "https://gitlab.com/",
];

/// Scarica il modpack da Modrinth e lo apre.
pub async fn fetch(project: &str) -> Result<Pack, String> {
    let version = modrinth::best_version(project, "modpack", Loader::Vanilla, None).await?;
    let file = version.main_file().ok_or("Questo modpack non contiene file")?;
    let temp = TempFile::new()?;
    downloader::download_file(&file.url, &temp.0, None).await?;
    let mut pack = open(PackArchive::Downloaded(temp))?;
    pack.url = Some(file.url.clone());
    Ok(pack)
}

/// Lo stesso modpack che usa un server, dal suo indirizzo su Modrinth.
pub async fn fetch_url(url: &str) -> Result<Pack, String> {
    if !url.starts_with(ALLOWED_HOSTS[0]) {
        return Err("Il server indica un modpack di un sito non ammesso".to_string());
    }
    let temp = TempFile::new()?;
    downloader::download_file(url, &temp.0, None).await?;
    open(PackArchive::Downloaded(temp))
}

/// Apre un file .mrpack trascinato sulla finestra.
pub fn open_local(path: &Path) -> Result<Pack, String> {
    open(PackArchive::Local(path.to_path_buf()))
}

fn open(archive: PackArchive) -> Result<Pack, String> {
    let mut zip = open_zip(archive.path())?;
    let mut text = String::new();
    zip.by_name("modrinth.index.json")
        .map_err(|_| "Questo file non è un modpack di Modrinth".to_string())?
        .read_to_string(&mut text)
        .map_err(|e| format!("Modpack non leggibile: {}", e))?;
    let index: Index = serde_json::from_str(&text).map_err(|e| format!("Modpack non valido: {}", e))?;
    let (loader, wanted) = [
        ("fabric-loader", Loader::Fabric),
        ("neoforge", Loader::NeoForge),
        ("forge", Loader::Forge),
        ("quilt-loader", Loader::Quilt),
    ]
    .into_iter()
    .find_map(|(key, l)| index.dependencies.get(key).map(|v| (l, v.clone())))
    .ok_or("Questo modpack usa un tipo di mod che NovaCraft non conosce")?;
    let game_version = index
        .dependencies
        .get("minecraft")
        .cloned()
        .ok_or("Il modpack non dice per quale Minecraft è fatto")?;
    // Fabric e Quilt vanno bene sempre nell'ultima versione; con gli altri si va sul sicuro.
    let loader_version = match loader {
        Loader::Forge | Loader::NeoForge => wanted.trim_start_matches(&format!("{}-", game_version)).to_string(),
        _ => String::new(),
    };
    Ok(Pack { archive, index, game_version, loader, loader_version, url: None })
}

fn open_zip(path: &Path) -> Result<zip::ZipArchive<std::io::BufReader<std::fs::File>>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Modpack non leggibile: {}", e))?;
    zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| format!("Modpack non leggibile: {}", e))
}

/// Un percorso scritto nel modpack può puntare solo dentro la cartella dell'isola.
fn safe_path(game_dir: &Path, relative: &str) -> Option<PathBuf> {
    utils::is_inside(relative).then(|| game_dir.join(relative.replace('\\', "/")))
}

impl Pack {
    /// Le impronte dei file che il modpack vuole solo da una parte.
    fn unsupported_by(&self, side: &str) -> impl Iterator<Item = &PackFile> {
        let side = side.to_string();
        self.index.files.iter().filter(move |f| {
            f.env.as_ref().and_then(|e| e.get(&side)).is_some_and(|v| v == "unsupported")
        })
    }

    pub fn client_only(&self) -> std::collections::HashSet<String> {
        self.unsupported_by("server").filter_map(|f| f.hashes.get("sha1").cloned()).collect()
    }

    /// Aggiunge alla cartella del server ciò che il modpack riserva ai server.
    pub async fn install_server_part(&self, server: &Path, tracker: &Arc<Tracker>) -> Result<(), String> {
        let items = self.unsupported_by("client").filter_map(|f| self.item(f, server).ok()).collect();
        downloader::download_all(downloader::missing(items, false).await, tracker).await?;
        let (path, server) = (self.archive.path().to_path_buf(), server.to_path_buf());
        tauri::async_runtime::spawn_blocking(move || extract_overrides(&path, &server, &["server-overrides/"], true))
            .await
            .map_err(|e| e.to_string())?
    }

    fn item(&self, f: &PackFile, dir: &Path) -> Result<DownloadItem, String> {
        let path = safe_path(dir, &f.path).ok_or_else(|| format!("Percorso non ammesso nel modpack: {}", f.path))?;
        let url = f
            .downloads
            .iter()
            .find(|u| ALLOWED_HOSTS.iter().any(|h| u.starts_with(h)))
            .ok_or_else(|| format!("Il modpack scarica {} da un sito non ammesso", f.path))?;
        Ok(DownloadItem { url: url.clone(), path, sha1: f.hashes.get("sha1").cloned(), size: f.file_size })
    }

    /// Scarica le mod e copia le configurazioni nella cartella dell'isola. Se il
    /// modpack è uscito con mod che insieme non partono, le mette d'accordo.
    pub async fn install(self, game_dir: &Path, tracker: &Arc<Tracker>) -> Result<(), String> {
        let (loader, version) = (self.loader, self.game_version.clone());
        self.fill(game_dir, tracker, true).await?;
        for swap in modrinth::make_peace(game_dir, loader, &version, true).await {
            eprintln!("[NovaCraft] modpack: {}", swap.said);
        }
        Ok(())
    }

    /// Tutto tranne le mod: quelle le decide il server in cui si entra, che può
    /// averne cambiata qualcuna.
    pub async fn install_settings(self, game_dir: &Path, tracker: &Arc<Tracker>) -> Result<(), String> {
        self.fill(game_dir, tracker, false).await
    }

    async fn fill(self, game_dir: &Path, tracker: &Arc<Tracker>, mods: bool) -> Result<(), String> {
        let mut items = Vec::new();
        for f in &self.index.files {
            if f.env.as_ref().and_then(|e| e.get("client")).is_some_and(|c| c == "unsupported") {
                continue; // serve solo ai server
            }
            if !mods && is_mod_path(&f.path) {
                continue;
            }
            items.push(self.item(f, game_dir)?);
        }
        tracker.phase("download");
        downloader::download_all(downloader::missing(items, false).await, tracker).await?;

        tracker.phase("finish");
        let game_dir = game_dir.to_path_buf();
        tauri::async_runtime::spawn_blocking(move || extract_overrides(self.archive.path(), &game_dir, &["overrides/", "client-overrides/"], mods))
            .await
            .map_err(|e| e.to_string())?
    }
}

/// Un file che finisce fra le mod.
fn is_mod_path(relative: &str) -> bool {
    relative.replace('\\', "/").trim_start_matches("./").to_lowercase().starts_with("mods/")
}

fn extract_overrides(archive: &Path, game_dir: &Path, folders: &[&str], mods: bool) -> Result<(), String> {
    let mut zip = open_zip(archive)?;
    // Prima i file comuni, poi quelli solo per chi gioca (che hanno la precedenza).
    for prefix in folders {
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| format!("Modpack non leggibile: {}", e))?;
            let name = entry.name().replace('\\', "/");
            let Some(relative) = name.strip_prefix(*prefix) else { continue };
            if entry.is_dir() || relative.is_empty() || (!mods && is_mod_path(relative)) {
                continue;
            }
            let Some(target) = safe_path(game_dir, relative) else { continue };
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("Impossibile scrivere {}: {}", parent.display(), e))?;
            }
            let mut file = std::fs::File::create(&target).map_err(|e| format!("Impossibile scrivere {}: {}", target.display(), e))?;
            std::io::copy(&mut entry, &mut file).map_err(|e| format!("Impossibile scrivere {}: {}", target.display(), e))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside() {
        let base = Path::new("isola");
        assert_eq!(safe_path(base, "mods/a.jar"), Some(base.join("mods/a.jar")));
        assert!(safe_path(base, "config\\x.toml").is_some());
        for bad in ["../fuori.jar", "mods/../../x", "/etc/passwd", "C:/Windows/x", "C:\\x", ""] {
            assert!(safe_path(base, bad).is_none(), "{}", bad);
        }
    }
}
