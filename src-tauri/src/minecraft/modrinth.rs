//! Modrinth: cerca e installa mod, shader, texture e modpack.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use super::content::{self, folder_for};
use super::downloader::{self, get_json, http_client};
use super::loader::{self, Loader};
use crate::utils;

const API: &str = "https://api.modrinth.com/v2";
const WHO: &str = "Modrinth";

#[derive(Deserialize, Serialize, Clone)]
pub struct SearchHit {
    pub project_id: String,
    #[serde(default)]
    pub slug: String,
    pub title: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub author: Option<String>,
    /// Fra le altre cose dice per quali caricatori esiste.
    #[serde(default)]
    pub categories: Vec<String>,
}

#[derive(Deserialize, Serialize)]
pub struct SearchResult {
    pub hits: Vec<SearchHit>,
    pub total_hits: u64,
}

#[derive(Deserialize, Clone)]
pub struct Version {
    pub project_id: String,
    #[serde(default)]
    pub version_number: String,
    #[serde(default)]
    version_type: String,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    game_versions: Vec<String>,
    files: Vec<VersionFile>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize, Clone)]
pub struct VersionFile {
    pub url: String,
    pub filename: String,
    primary: bool,
    #[serde(default)]
    hashes: HashMap<String, String>,
}

#[derive(Deserialize, Clone)]
struct Dependency {
    version_id: Option<String>,
    project_id: Option<String>,
    dependency_type: String,
}

/// Cosa ha fatto un'installazione, da raccontare all'utente.
#[derive(Serialize, Default)]
pub struct InstallReport {
    /// File scaricati: il contenuto richiesto e tutto ciò che gli serve.
    pub installed: Vec<String>,
    pub already_installed: bool,
    /// Il caricatore che serve; può essere nuovo, se l'isola era ancora senza mod.
    pub loader: Option<Loader>,
    /// L'isola usava il caricatore fissato da un modpack, e ora usa l'ultimo.
    pub unpinned: bool,
    /// Problemi non gravi (es. una dipendenza che non esiste per questa versione).
    pub warnings: Vec<String>,
}

#[derive(Serialize)]
pub struct Update {
    pub file: String,
    pub version: String,
}

impl Version {
    pub fn main_file(&self) -> Option<&VersionFile> {
        self.files.iter().find(|f| f.primary).or_else(|| self.files.first())
    }
}

impl VersionFile {
    fn sha1(&self) -> Option<&str> {
        self.hashes.get("sha1").map(String::as_str)
    }
}

/// I caricatori accettati, dal più adatto: per le mod quelli dell'isola (o tutti,
/// se non ne ha ancora uno), per gli shader Iris, che legge anche quelli di OptiFine.
fn loaders_for(kind: &str, loader: Loader, game_version: &str) -> Vec<&'static str> {
    let ids = |list: &[Loader]| list.iter().map(|l| l.id()).collect();
    match (kind, loader) {
        ("mod" | "plugin", Loader::Paper) => vec!["paper", "purpur", "spigot", "bukkit"],
        ("modpack", _) | ("mod", Loader::Vanilla) => ids(&Loader::ALL),
        ("mod", l) => ids(l.runs(game_version)),
        ("shader", _) => vec!["iris", "optifine"],
        _ => Vec::new(),
    }
}

/// Cerca su Modrinth, mostrando solo ciò che NovaCraft può far funzionare.
pub async fn search(
    kind: &str,
    query: &str,
    loader: Loader,
    game_version: Option<&str>,
    sort: &str,
    offset: u32,
    for_server: bool,
) -> Result<SearchResult, String> {
    let mut facets: Vec<Vec<String>> = vec![vec![format!("project_type:{}", kind)]];
    let loaders = loaders_for(kind, loader, game_version.unwrap_or_default());
    if !loaders.is_empty() {
        facets.push(loaders.iter().map(|l| format!("categories:{}", l)).collect()); // dentro la lista = "oppure"
    }
    if let Some(v) = game_version.filter(|v| !v.is_empty()) {
        facets.push(vec![format!("versions:{}", v)]);
    }
    if kind == "mod" {
        // Niente mod che servono solo dall'altra parte.
        let side = if for_server { "server_side" } else { "client_side" };
        facets.push(["required", "optional", "unknown"].iter().map(|v| format!("{}:{}", side, v)).collect());
    }
    let sort = if ["relevance", "downloads", "newest", "updated"].contains(&sort) { sort } else { "relevance" };
    let url = format!(
        "{}/search?query={}&facets={}&index={}&limit=24&offset={}",
        API,
        urlencoding::encode(query),
        urlencoding::encode(&serde_json::to_string(&facets).unwrap_or_default()),
        sort,
        offset
    );
    get_json(&url, WHO).await
}

/// Le versioni di un progetto adatte a caricatore e versione di Minecraft.
async fn project_versions(project: &str, loaders: &[&str], game_version: Option<&str>) -> Result<Vec<Version>, String> {
    let list = |values: &[&str]| {
        let json = serde_json::to_string(values).unwrap_or_default();
        urlencoding::encode(&json).into_owned()
    };
    let mut params = Vec::new();
    if !loaders.is_empty() {
        params.push(format!("loaders={}", list(loaders)));
    }
    if let Some(v) = game_version.filter(|v| !v.is_empty()) {
        params.push(format!("game_versions={}", list(&[v])));
    }
    let url = format!("{}/project/{}/version?{}", API, urlencoding::encode(project), params.join("&"));
    let mut versions: Vec<Version> = get_json(&url, WHO).await?;
    versions.retain(|v| fits(v, loaders));
    Ok(versions)
}

/// È davvero per uno di questi caricatori? Alcuni progetti etichettano male le
/// loro versioni: se il nome del file dice un'altra cosa, vince il nome.
fn fits(v: &Version, loaders: &[&str]) -> bool {
    let name = v.main_file().map(|f| f.filename.to_lowercase()).unwrap_or_default();
    loaders.is_empty()
        || loaders.iter().any(|wanted| {
            let (own, other): (&[&str], &str) = match *wanted {
                "fabric" | "quilt" => (&["fabric", "quilt"], "forge"),
                "forge" | "neoforge" => (&["forg"], "fabric"), // anche "forgified-fabric-api"
                _ => return v.loaders.iter().any(|l| l.eq_ignore_ascii_case(wanted)),
            };
            v.loaders.iter().any(|l| l.eq_ignore_ascii_case(wanted))
                && (!name.contains(other) || own.iter().any(|o| name.contains(o)))
        })
}

fn newest(versions: &[Version]) -> Option<&Version> {
    versions.iter().find(|v| v.version_type == "release").or(versions.first())
}

/// La versione migliore: l'ultima stabile (o l'ultima e basta). Se il caricatore
/// è ancora da decidere, si guarda prima al preferito fra quelli possibili.
pub async fn best_version(project: &str, kind: &str, loader: Loader, game_version: Option<&str>) -> Result<Version, String> {
    let loaders = loaders_for(kind, loader, game_version.unwrap_or_default());
    let mut versions = project_versions(project, &loaders, game_version).await?;
    if versions.is_empty() && kind == "shader" {
        // Certi shader non dichiarano nessun caricatore: accettiamoli lo stesso.
        versions = project_versions(project, &[], game_version).await?;
    }
    if kind == "modpack" {
        // Prima si sceglie la versione più nuova, poi per quel Minecraft il caricatore preferito.
        if let Some(games) = newest(&versions).map(|v| v.game_versions.clone()) {
            versions.retain(|v| v.game_versions == games);
        }
    }
    if loader == Loader::Vanilla && kind != "shader" {
        for l in &loaders {
            let own: Vec<Version> = versions.iter().filter(|v| fits(v, &[*l])).cloned().collect();
            if let Some(v) = newest(&own) {
                return Ok(v.clone());
            }
        }
    }
    newest(&versions).cloned().ok_or_else(|| match (game_version, loader) {
        (Some(v), Loader::Vanilla) => format!("Non c'è ancora una versione compatibile con Minecraft {}", v),
        (Some(v), l) if kind == "mod" => format!("Non c'è ancora una versione per {} e Minecraft {}", l.name(), v),
        (Some(v), _) => format!("Non c'è ancora una versione compatibile con Minecraft {}", v),
        (None, _) => "Non c'è nessuna versione che NovaCraft possa far funzionare".to_string(),
    })
}

/// Scarica il file principale di una versione in `dir`.
pub async fn download_version(version: &Version, dir: &Path) -> Result<String, String> {
    let file = version.main_file().ok_or("Questa versione non contiene file")?;
    // Il nome arriva da internet: non deve poter uscire dalla cartella.
    let filename = utils::bare_file_name(&file.filename)?;
    downloader::download_file(&file.url, &dir.join(&filename), file.sha1()).await?;
    Ok(filename)
}

async fn post<T: serde::de::DeserializeOwned>(path: &str, body: serde_json::Value) -> Result<T, String> {
    let resp = http_client()
        .post(format!("{}/{}", API, path))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Errore di rete con Modrinth: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Modrinth: HTTP {}", resp.status()));
    }
    resp.json().await.map_err(|e| format!("Risposta di Modrinth non valida: {}", e))
}

/// Quali progetti ci sono già in una cartella: li riconosce dall'impronta dei
/// file, qualunque nome abbiano. Senza internet la lista è vuota.
async fn installed_projects(dir: &Path) -> HashMap<String, String> {
    let hashes = content::hashes(dir).await;
    if hashes.is_empty() {
        return HashMap::new();
    }
    let body = serde_json::json!({ "hashes": hashes.keys().collect::<Vec<_>>(), "algorithm": "sha1" });
    let found: HashMap<String, Version> = post("version_files", body).await.unwrap_or_default();
    found
        .into_iter()
        .filter_map(|(hash, v)| hashes.get(&hash).map(|name| (v.project_id, name.clone())))
        .collect()
}

/// Quello che Modrinth sa di un file.
pub struct Known {
    pub url: String,
    /// Serve (o può servire) a chi gioca.
    pub client: bool,
    /// Serve (o può servire) al server.
    pub server: bool,
}

/// Riconosce dei file dalla loro impronta. Quelli sconosciuti mancano dal risultato.
pub async fn identify(hashes: Vec<String>) -> HashMap<String, Known> {
    #[derive(Deserialize)]
    struct Sides {
        id: String,
        #[serde(default)]
        client_side: String,
        #[serde(default)]
        server_side: String,
    }
    if hashes.is_empty() {
        return HashMap::new();
    }
    let body = serde_json::json!({ "hashes": hashes, "algorithm": "sha1" });
    let versions: HashMap<String, Version> = post("version_files", body).await.unwrap_or_default();
    let ids: HashSet<&str> = versions.values().map(|v| v.project_id.as_str()).collect();
    let mut sides: HashMap<String, (bool, bool)> = HashMap::new();
    let ids: Vec<&str> = ids.into_iter().collect();
    for part in ids.chunks(100) {
        let list = serde_json::to_string(part).unwrap_or_default();
        let url = format!("{}/projects?ids={}", API, urlencoding::encode(&list));
        for p in get_json::<Vec<Sides>>(&url, WHO).await.unwrap_or_default() {
            sides.insert(p.id, (p.client_side != "unsupported", p.server_side != "unsupported"));
        }
    }
    versions
        .into_iter()
        .filter_map(|(sha1, v)| {
            let file = v.files.iter().find(|f| f.sha1().is_some_and(|s| s.eq_ignore_ascii_case(&sha1)))?;
            let (client, server) = sides.get(&v.project_id).copied().unwrap_or((true, true));
            Some((sha1, Known { url: file.url.clone(), client, server }))
        })
        .collect()
}

pub async fn installed_project_ids(game_dir: &Path, kind: &str) -> Vec<String> {
    installed_projects(&game_dir.join(folder_for(kind))).await.into_keys().collect()
}

pub fn count_enabled_mods(game_dir: &Path) -> usize {
    std::fs::read_dir(game_dir.join("mods"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| content::is_mod_file(&e.file_name().to_string_lossy()))
        .count()
}

enum Wanted {
    Project(String),
    Version(String),
}

/// Il nome di una mod che non si è trovata, da dire all'utente.
async fn missing_message(wanted: &Wanted, loader: Loader, game_version: &str) -> String {
    #[derive(Deserialize)]
    struct Project {
        title: String,
    }
    let name = match wanted {
        Wanted::Project(id) => get_json::<Project>(&format!("{}/project/{}", API, urlencoding::encode(id)), WHO).await.ok(),
        Wanted::Version(_) => None,
    };
    let name = name.map_or("un'altra mod".to_string(), |p| p.title);
    format!("Serve anche {}, che però non esiste per {} e Minecraft {}.", name, loader.name(), game_version)
}

/// Trova la versione giusta di una mod che serve a un'altra.
async fn find_wanted(wanted: &Wanted, loader: Loader, game_version: &str) -> Result<Version, String> {
    let project = match wanted {
        Wanted::Project(id) => id.clone(),
        Wanted::Version(id) => {
            let version: Version = get_json(&format!("{}/version/{}", API, urlencoding::encode(id)), WHO).await?;
            if fits(&version, &loaders_for("mod", loader, game_version)) {
                return Ok(version);
            }
            version.project_id
        }
    };
    best_version(&project, "mod", loader, Some(game_version)).await
}

/// Installa una mod e, a catena, tutte quelle che le servono (es. Fabric API),
/// saltando ciò che c'è già.
async fn install_mod_tree(
    root: &str,
    loader: Loader,
    game_version: &str,
    mods_dir: &Path,
    installed: &mut HashMap<String, String>,
    report: &mut InstallReport,
    is_main: bool,
) -> Result<(), String> {
    let runs = loaders_for("mod", loader, game_version);
    // Insieme a ogni mod: se non si trova, va detto?
    let mut queue = VecDeque::from([(Wanted::Project(root.to_string()), true)]);
    let mut visited: HashSet<String> = HashSet::new();
    let mut is_root = true;

    while let Some((wanted, important)) = queue.pop_front() {
        let result = find_wanted(&wanted, loader, game_version).await;
        let root_now = std::mem::replace(&mut is_root, false);
        let version = match result {
            Ok(v) => v,
            Err(e) if root_now => return Err(e),
            Err(_) => {
                if important {
                    report.warnings.push(missing_message(&wanted, loader, game_version).await);
                }
                continue;
            }
        };
        if !visited.insert(version.project_id.clone()) {
            continue;
        }
        if installed.contains_key(&version.project_id) {
            report.already_installed |= root_now && is_main;
            continue;
        }

        let filename = download_version(&version, mods_dir).await?;
        installed.insert(version.project_id.clone(), filename.clone());
        report.installed.push(filename);

        // Un file solo per più caricatori elenca anche ciò che serve agli altri
        // (Fabric API su NeoForge, per esempio): se non c'è, qui non serve.
        let only_ours = version.loaders.iter().all(|l| runs.contains(&l.as_str()));
        for dep in version.dependencies.iter().filter(|d| d.dependency_type == "required") {
            match (&dep.project_id, &dep.version_id) {
                // Meglio il progetto: scegliamo noi la versione giusta per *questo* Minecraft.
                (Some(pid), _) if !installed.contains_key(pid) && !visited.contains(pid) => {
                    queue.push_back((Wanted::Project(pid.clone()), only_ours))
                }
                (None, Some(vid)) => queue.push_back((Wanted::Version(vid.clone()), only_ours)),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Le mod che mostrano gli shader: Iris con Sodium, o i loro gemelli per Forge.
const SHADER_MODS: [[&str; 2]; 2] = [["iris", "sodium"], ["oculus", "embeddium"]];

/// Installa un contenuto in un'isola. Le mod portano con sé le loro
/// dipendenze; gli shader portano le mod che servono per vederli. Se l'isola è
/// ancora senza mod, il caricatore lo decide la prima che arriva.
pub async fn install(
    game_dir: &Path,
    kind: &str,
    project: &str,
    loader: Loader,
    game_version: &str,
) -> Result<InstallReport, String> {
    let mods_dir = game_dir.join(if kind == "plugin" { "plugins" } else { "mods" });
    let mut report = InstallReport::default();

    if content::is_mod_kind(kind) {
        let mut loader = loader;
        if loader == Loader::Vanilla {
            let version = best_version(project, "mod", loader, Some(game_version)).await?;
            loader = Loader::ALL.into_iter().find(|l| fits(&version, &[l.id()])).unwrap_or(Loader::Fabric);
        }
        report.loader = Some(loader);
        loader::mods_changed(loader, game_version);
        let mut installed = installed_projects(&mods_dir).await;
        install_mod_tree(project, loader, game_version, &mods_dir, &mut installed, &mut report, true).await?;
        return Ok(report);
    }

    let dir = game_dir.join(folder_for(kind));
    let version = best_version(project, kind, loader, Some(game_version)).await?;
    if installed_projects(&dir).await.contains_key(&version.project_id) {
        report.already_installed = true;
    } else {
        report.installed.push(download_version(&version, &dir).await?);
    }
    if kind == "shader" {
        let loader = if loader == Loader::Vanilla { Loader::Fabric } else { loader };
        report.loader = Some(loader);
        loader::mods_changed(loader, game_version);
        let mut installed = installed_projects(&mods_dir).await;
        for pair in SHADER_MODS {
            if best_version(pair[0], "mod", loader, Some(game_version)).await.is_err() {
                continue;
            }
            for needed in pair {
                let done = install_mod_tree(needed, loader, game_version, &mods_dir, &mut installed, &mut report, false);
                if let Err(e) = done.await {
                    report.warnings.push(format!("{} non installato: {}.", needed, e));
                }
            }
            return Ok(report);
        }
        report.warnings.push(match loader {
            Loader::Forge => format!(
                "Per vedere gli shader con Forge sulla {} serve OptiFine: scaricalo dal suo sito e trascinalo qui.",
                game_version
            ),
            l => format!("Sulla {} non c'è ancora una mod che mostri gli shader con {}.", game_version, l.name()),
        });
    }
    Ok(report)
}

fn mods_folder(loader: Loader) -> &'static str {
    folder_for(if loader == Loader::Paper { "plugin" } else { "mod" })
}

/// Le mod per cui esiste una versione più nuova adatta a questo Minecraft.
async fn newer_versions(game_dir: &Path, loader: Loader, game_version: &str) -> Result<Vec<(String, Version)>, String> {
    let hashes = content::hashes(&game_dir.join(mods_folder(loader))).await;
    let loaders = loaders_for("mod", loader, game_version);
    if hashes.is_empty() || loader == Loader::Vanilla {
        return Ok(Vec::new());
    }
    let body = serde_json::json!({
        "hashes": hashes.keys().collect::<Vec<_>>(),
        "algorithm": "sha1",
        "loaders": loaders,
        "game_versions": [game_version],
    });
    let latest: HashMap<String, Version> = post("version_files/update", body).await?;
    Ok(latest
        .into_iter()
        .filter(|(hash, v)| {
            fits(v, &loaders)
                && v.main_file().and_then(VersionFile::sha1).is_some_and(|new| !new.eq_ignore_ascii_case(hash))
        })
        .filter_map(|(hash, v)| hashes.get(&hash).map(|file| (file.clone(), v)))
        .collect())
}

pub async fn updates(game_dir: &Path, loader: Loader, game_version: &str) -> Result<Vec<Update>, String> {
    let found = newer_versions(game_dir, loader, game_version).await?;
    Ok(found
        .into_iter()
        .map(|(file, v)| Update { file, version: v.version_number })
        .collect())
}

/// Aggiorna le mod indicate. La versione vecchia finisce nel cestino del launcher.
pub async fn apply_updates(
    game_dir: &Path,
    loader: Loader,
    game_version: &str,
    files: &[String],
) -> Result<usize, String> {
    let mods_dir = game_dir.join(mods_folder(loader));
    let mut done = 0;
    for (file, version) in newer_versions(game_dir, loader, game_version).await? {
        if !files.contains(&file) {
            continue;
        }
        let new_name = download_version(&version, &mods_dir).await?;
        if new_name != file {
            crate::files::trash(&mods_dir.join(&file))?;
        }
        if file.ends_with(".disabled") {
            content::toggle(game_dir, if loader == Loader::Paper { "plugin" } else { "mod" }, &new_name)?; // era spenta: resta spenta
        }
        done += 1;
    }
    if done > 0 {
        loader::mods_changed(loader, game_version);
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mislabelled_files_are_ignored() {
        let v = |file: &str, loaders: &[&str]| Version {
            project_id: "p".into(),
            version_number: "1".into(),
            version_type: "release".into(),
            loaders: loaders.iter().map(|s| s.to_string()).collect(),
            game_versions: Vec::new(),
            files: vec![VersionFile { url: String::new(), filename: file.into(), primary: true, hashes: HashMap::new() }],
            dependencies: Vec::new(),
        };
        assert!(fits(&v("sodium-fabric-1.jar", &["fabric", "quilt"]), &["fabric"]));
        assert!(!fits(&v("cosa-forge-1.jar", &["fabric"]), &["fabric"]));
        assert!(!fits(&v("cosa-neoforge-1.jar", &["fabric"]), &["quilt", "fabric"]));
        assert!(fits(&v("jei-1.20.1-forge-15.jar", &["forge"]), &["forge"]));
        assert!(!fits(&v("cosa-fabric-1.jar", &["neoforge"]), &["neoforge"]));
        assert!(fits(&v("cosa-forge-fabric.jar", &["forge", "fabric"]), &["forge"]));
        assert!(fits(&v("forgified-fabric-api-1.jar", &["neoforge"]), &["neoforge"]));
        assert!(!fits(&v("jei-neoforge.jar", &["neoforge"]), &["forge"]));
        assert!(fits(&v("bello.zip", &["iris"]), &["iris", "optifine"]));
    }

    #[test]
    fn loaders_by_island() {
        assert_eq!(loaders_for("mod", Loader::Quilt, "1.20.1"), ["quilt", "fabric"]);
        assert_eq!(loaders_for("mod", Loader::Vanilla, "1.20.1").len(), 4);
        assert_eq!(loaders_for("modpack", Loader::Forge, "").len(), 4);
        assert!(loaders_for("resourcepack", Loader::Forge, "1.20.1").is_empty());
    }
}
