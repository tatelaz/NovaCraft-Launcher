//! Modrinth: cerca e installa mod, shader, texture e modpack.

use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use super::content::{self, folder_for};
use super::downloader::{self, get_json, http_client, Tracker};
use super::loader::{self, Loader};
use super::needs::{self, Card};
use crate::{copies, files, utils};

const API: &str = "https://api.modrinth.com/v2";
const WHO: &str = "Modrinth";
/// Quante versioni di una mod provare, prima di arrendersi, per trovarne una che vada d'accordo con le altre.
const TRIES: usize = 8;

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
    #[serde(default)]
    id: String,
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
    installed_versions(dir).await.into_iter().map(|(file, v)| (v.project_id, file)).collect()
}

/// Che versione è ogni file di una cartella, per quelli che Modrinth conosce.
async fn installed_versions(dir: &Path) -> HashMap<String, Version> {
    let hashes = content::hashes(dir).await;
    if hashes.is_empty() {
        return HashMap::new();
    }
    let body = serde_json::json!({ "hashes": hashes.keys().collect::<Vec<_>>(), "algorithm": "sha1" });
    let found: HashMap<String, Version> = post("version_files", body).await.unwrap_or_default();
    found.into_iter().filter_map(|(hash, v)| hashes.get(&hash).map(|name| (name.clone(), v))).collect()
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

/// Una mod che serve a un'altra.
enum Wanted {
    /// Il progetto e, se la dice, la versione con cui è stata provata.
    Project(String, Option<String>),
    Version(String),
}

/// Il nome di una mod che non si è trovata, da dire all'utente.
async fn missing_message(wanted: &Wanted, loader: Loader, game_version: &str) -> String {
    #[derive(Deserialize)]
    struct Project {
        title: String,
    }
    let name = match wanted {
        Wanted::Project(id, _) => get_json::<Project>(&format!("{}/project/{}", API, urlencoding::encode(id)), WHO).await.ok(),
        Wanted::Version(_) => None,
    };
    let name = name.map_or("un'altra mod".to_string(), |p| p.title);
    format!("Serve anche {}, che però non esiste per {} e Minecraft {}.", name, loader.name(), game_version)
}

/// Trova la versione giusta di una mod che serve a un'altra.
async fn find_wanted(wanted: &Wanted, loader: Loader, game_version: &str) -> Result<Version, String> {
    let project = match wanted {
        // Meglio il progetto: scegliamo noi la versione giusta per *questo* Minecraft.
        Wanted::Project(id, _) => id.clone(),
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

/// Le altre versioni da provare se la migliore non va d'accordo con le mod che ci
/// sono: prima quella consigliata, poi le stabili dalla più nuova, poi le altre.
async fn other_versions(best: &Version, advised: Option<&str>, loader: Loader, game_version: &str) -> Vec<Version> {
    let loaders = loaders_for("mod", loader, game_version);
    let mut all = project_versions(&best.project_id, &loaders, Some(game_version)).await.unwrap_or_default();
    all.retain(|v| v.id != best.id);
    all.sort_by_key(|v| (Some(v.id.as_str()) != advised, v.version_type != "release"));
    all.truncate(TRIES - 1);
    all
}

/// Dove aspettano le mod scaricate finché non si sa che vanno bene insieme.
struct Waiting(PathBuf);

impl Waiting {
    fn new() -> Waiting {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        Waiting(utils::cache_dir().join("tmp").join(format!("mod-{}-{}", std::process::id(), n)))
    }

    /// Scarica una versione (una volta sola) e legge che cosa vuole dalle altre.
    async fn fetch(&self, version: &Version) -> Result<Picked, String> {
        let file = download_version(version, &self.0).await?;
        let card = needs::read(&self.0.join(&file));
        Ok(Picked { version: version.clone(), file, card })
    }

    /// Mette una mod al suo posto.
    fn place(&self, file: &str, mods_dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(mods_dir)
            .and_then(|_| files::move_path(&self.0.join(file), &mods_dir.join(file)))
            .map_err(|e| format!("Impossibile salvare {} (il gioco è aperto?): {}", file, e))
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Picked {
    version: Version,
    file: String,
    card: Option<Card>,
}

/// Perché una mod nuova non può stare con quelle che ci sono e quelle già scelte.
fn trouble(here: &[Card], picked: &[Picked], new: &Picked) -> Option<String> {
    let mut cards: Vec<&Card> = here.iter().chain(picked.iter().filter_map(|p| p.card.as_ref())).collect();
    let fresh = cards.len();
    cards.push(new.card.as_ref()?);
    needs::clash(&cards, fresh).map(|c| c.why)
}

/// Una mod e tutto ciò che le serve, pronti da mettere al loro posto.
#[derive(Default)]
struct Plan {
    picked: Vec<Picked>,
    warnings: Vec<String>,
}

/// Sceglie, a catena, tutte le mod che servono a `root` (es. Fabric API), saltando
/// ciò che c'è già. Se due non possono stare insieme restituisce `None`, oppure con
/// `anyway` va avanti lo stesso e lo dice.
async fn plan(
    root: &Version,
    loader: Loader,
    game_version: &str,
    here: &[Card],
    installed: &HashMap<String, String>,
    waiting: &Waiting,
    anyway: bool,
) -> Result<Option<Plan>, String> {
    let runs = loaders_for("mod", loader, game_version);
    let mut plan = Plan::default();
    let first = waiting.fetch(root).await?;
    if let Some(why) = trouble(here, &[], &first) {
        if !anyway {
            return Ok(None);
        }
        plan.warnings.push(format!("Attenzione: {}.", why));
    }
    let mut visited: HashSet<String> = HashSet::from([root.project_id.clone()]);
    // Insieme a ogni mod: se non si trova, va detto?
    let mut queue: VecDeque<(Wanted, bool)> = VecDeque::new();
    let mut last = first;
    loop {
        // Un file solo per più caricatori elenca anche ciò che serve agli altri
        // (Fabric API su NeoForge, per esempio): se non c'è, qui non serve.
        let only_ours = last.version.loaders.iter().all(|l| runs.contains(&l.as_str()));
        for dep in last.version.dependencies.iter().filter(|d| d.dependency_type == "required") {
            match (&dep.project_id, &dep.version_id) {
                (Some(pid), advised) if !installed.contains_key(pid) && !visited.contains(pid) => {
                    queue.push_back((Wanted::Project(pid.clone(), advised.clone()), only_ours))
                }
                (None, Some(vid)) => queue.push_back((Wanted::Version(vid.clone()), only_ours)),
                _ => {}
            }
        }
        plan.picked.push(last);

        last = loop {
            let Some((wanted, important)) = queue.pop_front() else { return Ok(Some(plan)) };
            let Ok(best) = find_wanted(&wanted, loader, game_version).await else {
                if important {
                    plan.warnings.push(missing_message(&wanted, loader, game_version).await);
                }
                continue;
            };
            if !visited.insert(best.project_id.clone()) || installed.contains_key(&best.project_id) {
                continue;
            }
            let chosen = waiting.fetch(&best).await?;
            let Some(why) = trouble(here, &plan.picked, &chosen) else { break chosen };
            let advised = match &wanted {
                Wanted::Project(_, v) => v.as_deref(),
                Wanted::Version(v) => Some(v.as_str()),
            };
            let mut better = None;
            for v in other_versions(&best, advised, loader, game_version).await {
                let other = waiting.fetch(&v).await?;
                if trouble(here, &plan.picked, &other).is_none() {
                    better = Some(other);
                    break;
                }
            }
            match better {
                Some(other) => break other,
                None if !anyway => return Ok(None),
                None => {
                    plan.warnings.push(format!("Attenzione: {}.", why));
                    break chosen;
                }
            }
        };
    }
}

/// Installa una mod con tutte quelle che le servono. Se l'ultima versione non può
/// stare con le altre ne prova una precedente; se non va bene nessuna mette
/// l'ultima e lo dice.
async fn install_mod_tree(
    root: &str,
    loader: Loader,
    game_version: &str,
    mods_dir: &Path,
    installed: &mut HashMap<String, String>,
    report: &mut InstallReport,
    is_main: bool,
) -> Result<(), String> {
    let best = best_version(root, "mod", loader, Some(game_version)).await?;
    if installed.contains_key(&best.project_id) {
        report.already_installed |= is_main;
        return Ok(());
    }
    let here: Vec<Card> = needs::in_folder(mods_dir).into_iter().map(|(_, card)| card).collect();
    let waiting = Waiting::new();
    let mut found = plan(&best, loader, game_version, &here, installed, &waiting, false).await?;
    if found.is_none() {
        for v in other_versions(&best, None, loader, game_version).await {
            found = plan(&v, loader, game_version, &here, installed, &waiting, false).await?;
            if found.is_some() {
                break;
            }
        }
    }
    let plan = match found {
        Some(p) => p,
        None => plan(&best, loader, game_version, &here, installed, &waiting, true).await?.unwrap_or_default(),
    };
    for p in plan.picked {
        waiting.place(&p.file, mods_dir)?;
        installed.insert(p.version.project_id, p.file.clone());
        report.installed.push(p.file);
    }
    report.warnings.extend(plan.warnings);
    Ok(())
}

/// Modrinth risponde? Senza, una mod "introvabile" potrebbe solo essere irraggiungibile.
pub async fn is_reachable() -> bool {
    for wait in [0, 2, 5] {
        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
        let asked = http_client().get(format!("{}/tag/loader", API)).timeout(std::time::Duration::from_secs(10)).send().await;
        if asked.is_ok_and(|r| r.status().is_success()) {
            return true;
        }
    }
    false
}

/// Un cambio di versione fatto per rimettere d'accordo le mod.
pub struct Swap {
    /// Che cosa è cambiato, da raccontare: "Iris 1.6.4 al posto della 1.6.11".
    pub said: String,
    /// Il file vecchio nel cestino del launcher.
    pub old: String,
    /// I file arrivati al suo posto (la mod e ciò che le serve).
    pub new: Vec<PathBuf>,
}

/// Le coppie di mod che insieme non partono si sistemano cambiando versione a una
/// delle due. Serve ai modpack pubblicati con mod incompatibili, e dopo un crash.
///
/// `sure` tiene solo i conti di Fabric e Quilt, che sono esatti: su un modpack per
/// Forge che funziona già non si tocca niente per un dubbio.
pub async fn make_peace(game_dir: &Path, loader: Loader, game_version: &str, sure: bool) -> Vec<Swap> {
    let mods_dir = game_dir.join("mods");
    let waiting = Waiting::new();
    let mut swaps = Vec::new();
    let mut hopeless: HashSet<(String, String)> = HashSet::new();
    let mut versions: Option<HashMap<String, Version>> = None;
    for _ in 0..16 {
        let here = needs::in_folder(&mods_dir);
        let cards: Vec<&Card> = here.iter().map(|(_, c)| c).collect();
        let pair = |c: &needs::Clash| (cards[c.who].id().to_string(), cards[c.about].id().to_string());
        let found = needs::clashes(&cards, 0);
        let Some(clash) = found.iter().find(|c| !(sure && cards[c.who].is_forge()) && !hopeless.contains(&pair(c))) else { break };
        if versions.is_none() {
            versions = Some(installed_versions(&mods_dir).await);
        }
        let known = versions.as_ref().expect("appena lette");
        // Prima si prova a cambiare chi si lamenta, poi l'altra.
        let mut done = None;
        'search: for i in [clash.who, clash.about] {
            let (file, card) = &here[i];
            let Some(now) = known.get(file) else { continue };
            let others: Vec<Card> = here.iter().filter(|(f, _)| f != file).map(|(_, c)| c.clone()).collect();
            let installed: HashMap<String, String> =
                known.iter().filter(|(f, _)| *f != file).map(|(f, v)| (v.project_id.clone(), f.clone())).collect();
            for v in other_versions(now, None, loader, game_version).await {
                if let Ok(Some(plan)) = plan(&v, loader, game_version, &others, &installed, &waiting, false).await {
                    done = Some((file.clone(), card.title(), plan));
                    break 'search;
                }
            }
        }
        let placed = done.and_then(|(file, before, plan)| {
            let first = plan.picked.first()?;
            let after = first.card.as_ref().map_or(first.version.version_number.clone(), Card::title);
            let old = files::trash(&mods_dir.join(&file)).ok()?;
            let new: Vec<PathBuf> = plan.picked.iter().filter(|p| waiting.place(&p.file, &mods_dir).is_ok()).map(|p| mods_dir.join(&p.file)).collect();
            Some(Swap { said: format!("{} al posto di {}", after, before), old, new })
        });
        match placed {
            Some(swap) => {
                swaps.push(swap);
                versions = None; // sono cambiati i file
            }
            None => drop(hopeless.insert(pair(clash))),
        }
    }
    if !swaps.is_empty() {
        loader::mods_changed(loader, game_version);
    }
    swaps
}

/// Il progetto di Modrinth che contiene la mod chiamata così dalle altre.
/// Quasi sempre il nome è lo stesso; se no si cerca, e poi si controlla nel file.
pub async fn install_by_mod_id(game_dir: &Path, id: &str, name: &str, loader: Loader, game_version: &str) -> Result<Vec<PathBuf>, String> {
    /// I nomi che nei messaggi d'errore sono diversi da quelli dei progetti.
    const ALIASES: [(&str, &str); 6] = [
        ("fabric", "fabric-api"),
        ("cloth-config2", "cloth-config"),
        ("cloth_config", "cloth-config"),
        ("yet_another_config_lib_v3", "yacl"),
        ("kotlinforforge", "kotlin-for-forge"),
        ("quilted_fabric_api", "qsl"),
    ];
    let clean = |s: &str| s.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect::<String>();
    let mut tries: Vec<String> = Vec::new();
    let mut add = |s: String| {
        if !s.is_empty() && !tries.contains(&s) {
            tries.push(s);
        }
    };
    if let Some((_, slug)) = ALIASES.iter().find(|(i, _)| *i == id) {
        add(slug.to_string());
    }
    if id.starts_with("fabric-") && id.rsplit('-').next().is_some_and(|v| v.starts_with('v')) {
        add("fabric-api".into()); // un suo pezzo, come "fabric-resource-loader-v0"
    }
    add(id.to_string());
    add(id.replace('_', "-"));
    for query in [id, name] {
        let found = search("mod", query, loader, Some(game_version), "relevance", 0, false).await;
        for hit in found.map(|f| f.hits).unwrap_or_default().into_iter().take(6) {
            // Solo quelli che si chiamano allo stesso modo: mai una mod a caso.
            if [clean(&hit.slug), clean(&hit.title)].iter().any(|n| *n == clean(id) || *n == clean(name)) {
                add(hit.project_id);
            }
        }
    }
    let mods_dir = game_dir.join("mods");
    for project in tries {
        let Ok(report) = install(game_dir, "mod", &project, loader, game_version).await else { continue };
        let new: Vec<PathBuf> = report.installed.iter().map(|f| mods_dir.join(f)).collect();
        let right = new.first().is_some_and(|f| [needs::read(f), needs::read_forge(f)].into_iter().flatten().any(|c| c.answers_to(id)) || project == "fabric-api");
        if right {
            return Ok(new);
        }
        for file in new {
            let _ = files::trash(&file);
        }
    }
    Err(format!("Non trovo la mod {}", if name.is_empty() { id } else { name }))
}

/// Un'altra versione di una mod che da sola fa chiudere il gioco: prima le più
/// nuove di quella che c'è, poi le più vecchie, saltando quelle già provate.
pub async fn swap_version(game_dir: &Path, file: &str, loader: Loader, game_version: &str, tried: &mut HashSet<String>) -> Option<Swap> {
    let mods_dir = game_dir.join("mods");
    let known = installed_versions(&mods_dir).await;
    let now = known.get(file)?;
    tried.insert(now.id.clone());
    let here = needs::in_folder(&mods_dir);
    let before = here.iter().find(|(f, _)| f == file).map_or(file.to_string(), |(_, c)| c.title());
    let others: Vec<Card> = here.iter().filter(|(f, _)| f != file).map(|(_, c)| c.clone()).collect();
    let installed: HashMap<String, String> =
        known.iter().filter(|(f, _)| *f != file).map(|(f, v)| (v.project_id.clone(), f.clone())).collect();
    let waiting = Waiting::new();
    for v in other_versions(now, None, loader, game_version).await {
        if !tried.insert(v.id.clone()) {
            continue;
        }
        let Ok(Some(plan)) = plan(&v, loader, game_version, &others, &installed, &waiting, false).await else { continue };
        let first = plan.picked.first()?;
        let after = first.card.as_ref().map_or(first.version.version_number.clone(), Card::title);
        let old = files::trash(&mods_dir.join(file)).ok()?;
        let new = plan.picked.iter().filter(|p| waiting.place(&p.file, &mods_dir).is_ok()).map(|p| mods_dir.join(&p.file)).collect();
        loader::mods_changed(loader, game_version);
        return Some(Swap { said: format!("{} al posto di {}", after, before), old, new });
    }
    None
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

/// Com'è andato un aggiornamento.
#[derive(Serialize, Default)]
pub struct Updated {
    pub done: usize,
    /// Perché certe mod sono rimaste com'erano.
    pub held: Vec<String>,
}

/// Aggiorna le mod indicate. La versione vecchia finisce nel cestino del launcher.
/// Una versione nuova che non può stare con le altre mod si lascia dov'è.
pub async fn apply_updates(
    game_dir: &Path,
    loader: Loader,
    game_version: &str,
    files: &[String],
) -> Result<Updated, String> {
    let mods_dir = game_dir.join(mods_folder(loader));
    let waiting = Waiting::new();
    let mut ready: Vec<(String, Picked)> = Vec::new();
    for (file, version) in newer_versions(game_dir, loader, game_version).await? {
        if files.contains(&file) {
            ready.push((file, waiting.fetch(&version).await?));
        }
    }
    let mut result = Updated { done: 0, held: keep_working(&needs::in_folder(&mods_dir), &mut ready) };
    for (file, new) in ready {
        if new.file != file {
            crate::files::trash(&mods_dir.join(&file))?;
        }
        waiting.place(&new.file, &mods_dir)?;
        if file.ends_with(".disabled") {
            content::toggle(game_dir, if loader == Loader::Paper { "plugin" } else { "mod" }, &new.file)?; // era spenta: resta spenta
        }
        result.done += 1;
    }
    if result.done > 0 {
        loader::mods_changed(loader, game_version);
    }
    Ok(result)
}

// ---------- Quando un'isola cambia Minecraft ----------

/// Le mod ferme perché per questo Minecraft non esistono. Si segnano, così se l'isola
/// cambia ancora si riprovano: quelle spente da chi gioca invece restano spente.
const PARKED: &str = "novacraft-ferme.json";

/// Com'è andato il trasloco delle mod.
#[derive(Serialize, Default, Debug)]
pub struct Moved {
    /// Quante hanno cambiato versione, e quante andavano già bene.
    pub changed: usize,
    pub kept: usize,
    /// I nomi di quelle che qui non esistono: spente, non eliminate.
    pub off: Vec<String>,
}

/// Che cosa fare di una mod quando cambia il Minecraft dell'isola.
#[derive(Debug, PartialEq)]
enum Fate {
    Keep,
    Swap,
    Off,
}

/// `now`: la versione che c'è va bene qui (`None` se Modrinth non la conosce). `newer`: ce
/// n'è una adatta. `readable`: il file, letto da noi, dice di essere per questo caricatore.
fn fate(now: Option<bool>, newer: bool, readable: bool) -> Fate {
    match now {
        Some(true) => Fate::Keep,
        _ if newer => Fate::Swap,
        // Una mod presa altrove: nel dubbio resta, e se non parte ci pensa il dottore.
        None if readable => Fate::Keep,
        _ => Fate::Off,
    }
}

/// L'isola ha cambiato Minecraft, o tipo di mod: ogni mod prende la versione giusta, e
/// quelle che non ce l'hanno si spengono. Prima si scarica tutto, poi si tocca la cartella:
/// annullando a metà, o senza internet, resta com'era.
pub async fn follow_version(game_dir: &Path, loader: Loader, game_version: &str, tracker: &Arc<Tracker>) -> Result<Moved, String> {
    let mods_dir = game_dir.join("mods");
    let parked: Vec<String> =
        std::fs::read_to_string(game_dir.join(PARKED)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut ours = content::hashes(&mods_dir).await;
    ours.retain(|_, file| content::is_mod_file(file) || parked.contains(file));
    let mut moved = Moved::default();
    if ours.is_empty() || loader == Loader::Vanilla {
        return Ok(moved);
    }
    tracker.phase("mods");
    tracker.expect(ours.len() as u64);
    let loaders = loaders_for("mod", loader, game_version);
    let right = |v: &Version| fits(v, &loaders) && v.game_versions.iter().any(|g| g == game_version);
    let hashes: Vec<&String> = ours.keys().collect();
    let asked = serde_json::json!({ "hashes": hashes, "algorithm": "sha1" });
    let wanted = serde_json::json!({ "hashes": hashes, "algorithm": "sha1", "loaders": loaders, "game_versions": [game_version] });
    let (known, latest) = tokio::try_join!(
        post::<HashMap<String, Version>>("version_files", asked),
        post::<HashMap<String, Version>>("version_files/update", wanted)
    )?;

    let (mut swap, mut wake, mut off) = (Vec::new(), Vec::new(), Vec::new());
    for (hash, file) in &ours {
        let newer = latest.get(hash).filter(|v| right(v));
        let made_for = content::mod_loaders(&mods_dir.join(file));
        let readable = made_for.is_empty() || made_for.iter().any(|l| loader.runs(game_version).contains(l));
        match fate(known.get(hash).map(right), newer.is_some(), readable) {
            Fate::Swap => swap.push((file.clone(), newer.expect("appena vista").clone())),
            Fate::Off => off.push(file.clone()),
            Fate::Keep => {
                moved.kept += 1;
                if !content::is_mod_file(file) {
                    wake.push(file.clone()); // era ferma, e qui torna a funzionare
                }
            }
        }
    }
    tracker.add((ours.len() - swap.len()) as u64);
    let waiting = Waiting::new();
    let mut ready: Vec<(String, Picked)> = Vec::new();
    {
        let mut arriving = stream::iter(swap)
            .map(|(file, v)| {
                let waiting = &waiting;
                async move { waiting.fetch(&v).await.map(|p| (file, p)) }
            })
            .buffer_unordered(6);
        while let Some(one) = arriving.next().await {
            ready.push(one?);
            tracker.add(1);
        }
    }

    // Da qui in poi si tocca la cartella. Una mod che si spegne si porta via i suoi blocchi:
    // prima una copia dei mondi.
    if off.iter().any(|f| content::is_mod_file(f)) {
        let dir = game_dir.to_path_buf();
        let _ = tauri::async_runtime::spawn_blocking(move || copies::catch_up(&dir, &|| false)).await;
    }
    let mut needed: Vec<String> = Vec::new();
    for (file, new) in ready {
        if new.file != file {
            files::trash(&mods_dir.join(&file))?;
        }
        waiting.place(&new.file, &mods_dir)?;
        moved.changed += 1;
        // Un file solo per più caricatori elenca anche ciò che serve agli altri.
        if new.version.loaders.iter().all(|l| loaders.contains(&l.as_str())) {
            needed.extend(new.version.dependencies.iter().filter(|d| d.dependency_type == "required").filter_map(|d| d.project_id.clone()));
        }
    }
    for file in wake {
        let _ = content::toggle(game_dir, "mod", &file);
    }
    let mut still = Vec::new();
    let mut gone: Vec<Card> = Vec::new();
    for file in off {
        if !content::is_mod_file(&file) {
            still.push(file); // era già ferma
            continue;
        }
        let card = needs::read(&mods_dir.join(&file));
        if let Ok(now) = content::toggle(game_dir, "mod", &file) {
            moved.off.push(card.as_ref().map_or(file, |c| c.name().to_string()));
            still.push(now);
            gone.extend(card);
        }
    }
    // Chi aveva bisogno di una di quelle spente non partirebbe.
    while let Some(card) = gone.pop() {
        for (file, other) in needs::in_folder(&mods_dir).into_iter().filter(|(_, c)| c.needs_mod(&card)) {
            if let Ok(now) = content::toggle(game_dir, "mod", &file) {
                moved.off.push(other.name().to_string());
                still.push(now);
                gone.push(other);
            }
        }
    }
    downloader::write_atomic(&game_dir.join(PARKED), serde_json::to_string(&still).unwrap_or_default().as_bytes())?;
    loader::mods_changed(loader, game_version);

    // La versione nuova di una mod può volerne un'altra che prima non serviva.
    let mut installed = installed_projects(&mods_dir).await;
    let mut report = InstallReport::default();
    for project in needed {
        if !installed.contains_key(&project) {
            let _ = install_mod_tree(&project, loader, game_version, &mods_dir, &mut installed, &mut report, false).await;
        }
    }
    make_peace(game_dir, loader, game_version, true).await;
    Ok(moved)
}

/// Toglie dagli aggiornamenti quelli che romperebbero il gioco, e dice perché.
fn keep_working(here: &[(String, Card)], ready: &mut Vec<(String, Picked)>) -> Vec<String> {
    let mut held = Vec::new();
    loop {
        // Come sarebbe la cartella dopo: chi resta, poi chi arriva (le mod spente non contano).
        let mut cards: Vec<&Card> =
            here.iter().filter(|(file, _)| !ready.iter().any(|(old, _)| old == file)).map(|(_, card)| card).collect();
        let fresh = cards.len();
        let arriving: Vec<usize> =
            (0..ready.len()).filter(|i| !ready[*i].0.ends_with(".disabled") && ready[*i].1.card.is_some()).collect();
        cards.extend(arriving.iter().filter_map(|i| ready[*i].1.card.as_ref()));
        let Some(clash) = needs::clash(&cards, fresh) else { return held };
        // Se sono nuove tutte e due, aspetta quella che l'altra non è ancora pronta a usare.
        let waits = if clash.about >= fresh { clash.about } else { clash.who };
        held.push(clash.why);
        ready.remove(arriving[waits - fresh]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mislabelled_files_are_ignored() {
        let v = |file: &str, loaders: &[&str]| Version {
            id: String::new(),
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
    fn mods_follow_their_island() {
        assert_eq!(fate(Some(true), true, true), Fate::Keep); // va già bene: non si tocca
        assert_eq!(fate(Some(false), true, true), Fate::Swap);
        assert_eq!(fate(Some(false), false, true), Fate::Off);
        // Sconosciuta a Modrinth: decide quello che c'è scritto nel file
        assert_eq!(fate(None, false, true), Fate::Keep);
        assert_eq!(fate(None, false, false), Fate::Off);
    }

    /// Un'isola vera che cambia Minecraft due volte:
    /// `NOVACRAFT_DATA=C:/prova cargo test --lib island_moves -- --ignored --nocapture`
    #[test]
    #[ignore = "scarica mod vere da Modrinth"]
    fn island_moves_and_comes_back() {
        assert!(option_env!("NOVACRAFT_DATA").is_some(), "serve NOVACRAFT_DATA, per non toccare i dati veri");
        tauri::async_runtime::block_on(async {
            let dir = utils::get_novacraft_dir().join("prove-trasloco");
            let _ = std::fs::remove_dir_all(&dir);
            for slug in ["sodium", "iris", "lithium", "modmenu"] {
                install(&dir, "mod", slug, Loader::Fabric, "1.20.1").await.unwrap();
            }
            let on = || needs::in_folder(&dir.join("mods")).into_iter().map(|(f, _)| f).collect::<std::collections::BTreeSet<_>>();
            let first = on();
            println!("1.20.1 {:?}", first);
            content::toggle(&dir, "mod", first.iter().find(|f| f.contains("modmenu")).unwrap()).unwrap(); // spenta da chi gioca
            for (version, loader) in [("1.21.1", Loader::Fabric), ("1.21.1", Loader::NeoForge), ("1.20.1", Loader::Fabric)] {
                let moved = follow_version(&dir, loader, version, &Tracker::new()).await.unwrap();
                println!("{} {}: {:?}\n   {:?}", loader.name(), version, moved, on());
                let here = needs::in_folder(&dir.join("mods"));
                assert!(needs::clash(&here.iter().map(|(_, c)| c).collect::<Vec<_>>(), 0).is_none());
                assert!(!on().iter().any(|f| f.contains("modmenu")), "quella spenta a mano resta spenta");
            }
            let again = follow_version(&dir, Loader::Fabric, "1.20.1", &Tracker::new()).await.unwrap();
            assert_eq!((again.changed, again.off.len()), (0, 0), "se va già tutto bene non si tocca niente");
        });
    }

    #[test]
    fn loaders_by_island() {
        assert_eq!(loaders_for("mod", Loader::Quilt, "1.20.1"), ["quilt", "fabric"]);
        assert_eq!(loaders_for("mod", Loader::Vanilla, "1.20.1").len(), 4);
        assert_eq!(loaders_for("modpack", Loader::Forge, "").len(), 4);
        assert!(loaders_for("resourcepack", Loader::Forge, "1.20.1").is_empty());
    }

    #[test]
    fn updates_that_break_the_game_wait() {
        let card = |id: &str, version: &str, sodium: &str| {
            let dir = std::env::temp_dir().join(format!("novacraft-needs-{}-{}-{}", std::process::id(), id, version));
            std::fs::create_dir_all(&dir).unwrap();
            let wants = if sodium.is_empty() { String::new() } else { format!(r#","depends":{{"sodium":"{}"}}"#, sodium) };
            let text = format!(r#"{{"id":"{}","version":"{}"{}}}"#, id, version, wants);
            std::fs::write(dir.join("fabric.mod.json"), text).unwrap();
            let card = needs::read(&dir).unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            card
        };
        let version: Version = serde_json::from_value(serde_json::json!({"project_id": "p", "files": []})).unwrap();
        let new = |file: &str, c: Card| (file.to_string(), Picked { version: version.clone(), file: format!("nuovo-{}", file), card: Some(c) });
        let left = |r: &[(String, Picked)]| r.iter().map(|(f, _)| f.clone()).collect::<Vec<_>>();
        let here = vec![("iris.jar".to_string(), card("iris", "1.6.4", "")), ("sodium.jar".to_string(), card("sodium", "0.4.10", ""))];

        // Iris nuova vuole un Sodium che non c'è: resta quella di prima, il resto si aggiorna.
        let mut ready = vec![new("iris.jar", card("iris", "1.6.11", "0.5.3")), new("altra.jar", card("altra", "2", ""))];
        assert_eq!(keep_working(&here, &mut ready), ["iris vuole sodium 0.5.3, ma qui c'è la 0.4.10"]);
        assert_eq!(left(&ready), ["altra.jar"]);
        // Se arriva anche il Sodium giusto, si aggiornano insieme.
        let mut ready = vec![new("iris.jar", card("iris", "1.6.11", "0.5.3")), new("sodium.jar", card("sodium", "0.5.3", ""))];
        assert!(keep_working(&here, &mut ready).is_empty());
        assert_eq!(ready.len(), 2);
        // Un Sodium troppo nuovo per Iris aspetta lui, anche se Iris non cambia.
        let here = vec![("iris.jar".to_string(), card("iris", "1.8", "0.6.x")), ("sodium.jar".to_string(), card("sodium", "0.6.1", ""))];
        let mut ready = vec![new("sodium.jar", card("sodium", "0.7", ""))];
        assert_eq!(keep_working(&here, &mut ready).len(), 1);
        assert!(ready.is_empty());
        // Una mod spenta non conta.
        let mut ready = vec![new("sodium.jar.disabled", card("sodium", "0.7", ""))];
        assert!(keep_working(&here, &mut ready).is_empty());
    }

    /// Le raccolte del launcher, su versioni e caricatori diversi, con le mod vere:
    /// `NOVACRAFT_DATA=C:/prova cargo test --lib real_mods -- --ignored --nocapture`
    #[test]
    #[ignore = "scarica mod vere da Modrinth"]
    fn real_mods_start_together() {
        assert!(option_env!("NOVACRAFT_DATA").is_some(), "serve NOVACRAFT_DATA, per non toccare i dati veri");
        const KITS: [(&str, &str); 12] = [
            ("mod", "sodium"), ("mod", "lithium"), ("mod", "ferrite-core"), ("mod", "entityculling"), ("mod", "immediatelyfast"),
            ("shader", "complementary-reimagined"), ("mod", "lambdynamiclights"), ("mod", "continuity"),
            ("mod", "xaeros-minimap"), ("mod", "appleskin"), ("mod", "mouse-tweaks"), ("mod", "modmenu"),
        ];
        const FEW: [(&str, &str); 1] = [("mod", "iris")];
        async fn check(name: &'static str, version: &'static str, loader: Loader, what: &'static [(&'static str, &'static str)]) -> Vec<String> {
            let dir = utils::get_novacraft_dir().join("prove-mod").join(name);
            let _ = std::fs::remove_dir_all(&dir);
            for (kind, slug) in what {
                match install(&dir, kind, slug, loader, version).await {
                    Ok(r) => println!("{} {}: {:?} {:?}", name, slug, r.installed, r.warnings),
                    Err(e) => println!("{} {}: NO, {}", name, slug, e),
                }
            }
            let mods = needs::in_folder(&dir.join("mods"));
            let cards: Vec<&Card> = mods.iter().map(|(_, c)| c).collect();
            let clash = needs::clash(&cards, 0).map(|c| c.why);
            assert!(clash.is_none(), "{}: {:?}", name, clash);
            let updated = async {
                let files: Vec<String> = updates(&dir, loader, version).await?.into_iter().map(|u| u.file).collect();
                apply_updates(&dir, loader, version, &files).await
            };
            let r = updated.await.unwrap();
            println!("{} aggiornate {} ferme {:?}", name, r.done, r.held);
            let mods = needs::in_folder(&dir.join("mods"));
            assert!(needs::clash(&mods.iter().map(|(_, c)| c).collect::<Vec<_>>(), 0).is_none(), "{} dopo gli aggiornamenti", name);
            mods.into_iter().map(|(f, _)| f).collect()
        }
        tauri::async_runtime::block_on(async {
            // Come sceglieva prima: l'ultima di ognuna, e il gioco non partiva.
            let waiting = Waiting::new();
            let mut old = Vec::new();
            for slug in ["sodium", "iris"] {
                old.push(waiting.fetch(&best_version(slug, "mod", Loader::Fabric, Some("1.20")).await.unwrap()).await.unwrap());
            }
            println!("PRIMA {:?}", old.iter().map(|p| &p.file).collect::<Vec<_>>());
            println!("PRIMA {:?}", trouble(&[], &old[..1], &old[1]).expect("il problema non c'è più"));

            let (a, b, _, _, _, _, _) = tokio::join!(
                check("iris-1.20", "1.20", Loader::Fabric, &FEW),
                check("raccolte-1.20", "1.20", Loader::Fabric, &KITS),
                check("raccolte-1.20.1", "1.20.1", Loader::Fabric, &KITS),
                check("raccolte-1.21.4", "1.21.4", Loader::Fabric, &KITS),
                check("raccolte-26.4.1", "26.4.1", Loader::Fabric, &KITS),
                check("quilt-1.21.1", "1.21.1", Loader::Quilt, &KITS),
                check("neoforge-1.21.1", "1.21.1", Loader::NeoForge, &KITS),
            );
            for files in [a, b] {
                assert!(files.iter().any(|f| f == "iris-mc1.20-1.6.4.jar"), "{:?}", files);
                assert!(files.iter().any(|f| f.starts_with("sodium-fabric-mc1.20-0.4.10")), "{:?}", files);
            }
        });
    }
}
