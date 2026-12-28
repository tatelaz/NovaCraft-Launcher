//! I caricatori di mod: Fabric, Quilt, Forge e NeoForge.
//!
//! Qui c'è quello che hanno in comune. Per il resto del launcher un caricatore
//! è solo un `Plan`: file da scaricare, più eventuali passi da fare alla fine.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::downloader::{self, DownloadItem};
use super::launch::VersionJson;
use super::libraries::maven_to_path;
use super::{fabric, forge};
use crate::store::{now_ms, Profile};
use crate::utils;

const HOUR_MS: u64 = 60 * 60 * 1000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    NeoForge,
    /// Solo per i server: i plugin di Paper e Purpur.
    Paper,
}

impl Loader {
    /// Quelli veri, in ordine di preferenza quando una mod esiste per più d'uno.
    pub const ALL: [Loader; 4] = [Loader::Fabric, Loader::NeoForge, Loader::Forge, Loader::Quilt];

    pub fn parse(id: &str) -> Loader {
        Self::ALL.into_iter().find(|l| l.id() == id).unwrap_or(Loader::Vanilla)
    }

    /// Il nome usato nei profili, nelle cartelle e su Modrinth.
    pub fn id(self) -> &'static str {
        match self {
            Loader::Vanilla => "vanilla",
            Loader::Fabric => "fabric",
            Loader::Quilt => "quilt",
            Loader::Forge => "forge",
            Loader::NeoForge => "neoforge",
            Loader::Paper => "paper",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Loader::Vanilla => "Vanilla",
            Loader::Fabric => "Fabric",
            Loader::Quilt => "Quilt",
            Loader::Forge => "Forge",
            Loader::NeoForge => "NeoForge",
            Loader::Paper => "Paper",
        }
    }

    /// I caricatori le cui mod funzionano qui.
    pub fn runs(self, game_version: &str) -> &'static [Loader] {
        match self {
            Loader::Vanilla => &[],
            Loader::Fabric => &[Loader::Fabric],
            // Quilt nasce da Fabric e ne carica le mod.
            Loader::Quilt => &[Loader::Quilt, Loader::Fabric],
            Loader::Forge => &[Loader::Forge],
            // Sulla 1.20.1 NeoForge era ancora uguale a Forge.
            Loader::NeoForge if game_version == "1.20.1" => &[Loader::NeoForge, Loader::Forge],
            Loader::NeoForge => &[Loader::NeoForge],
            Loader::Paper => &[Loader::Paper],
        }
    }

    /// Forge e NeoForge vogliono il Java esatto di quella versione: con uno più
    /// nuovo spesso non partono.
    pub fn needs_exact_java(self) -> bool {
        matches!(self, Loader::Forge | Loader::NeoForge)
    }

    /// Ogni quanto cercarne una versione nuova. Aggiornare Fabric e Quilt è un
    /// attimo; Forge e NeoForge vanno reinstallati, e ne esce uno ogni pochi giorni.
    fn check_every_ms(self) -> u64 {
        match self {
            Loader::Forge | Loader::NeoForge => 14 * 24 * HOUR_MS,
            _ => 24 * HOUR_MS,
        }
    }

    /// L'inizio e la fine dei nomi delle sue cartelle per una versione di Minecraft.
    fn folder_shape(self, game_version: &str) -> (String, String) {
        match self {
            Loader::Fabric | Loader::Quilt => (self.folder_prefix(), format!("-{}", game_version)),
            _ => (format!("{}{}-", self.folder_prefix(), game_version), String::new()),
        }
    }

    /// Come cominciano i nomi di tutte le sue cartelle.
    pub fn folder_prefix(self) -> String {
        match self {
            Loader::Fabric | Loader::Quilt => format!("{}-loader-", self.id()),
            _ => format!("{}-", self.id()),
        }
    }

    /// La cartella dentro `versions` per una certa versione del caricatore.
    pub fn folder(self, game_version: &str, build: &str) -> String {
        let (start, end) = self.folder_shape(game_version);
        format!("{}{}{}", start, build, end)
    }

    /// Il contrario di `folder`: la versione del caricatore, se la cartella è sua.
    pub fn build_of<'a>(self, folder: &'a str, game_version: &str) -> Option<&'a str> {
        let (start, end) = self.folder_shape(game_version);
        let build = folder.strip_prefix(&start)?.strip_suffix(&end)?;
        // "0.16.9-1.20" non deve passare per la 1.20 di "…-pre-1.20"
        let mixed = matches!(self, Loader::Fabric | Loader::Quilt) && build.contains('-');
        (!build.is_empty() && !mixed).then_some(build)
    }
}

/// Un caricatore pronto da scaricare.
pub struct Plan {
    pub items: Vec<DownloadItem>,
    pub(super) loader: Loader,
    pub(super) game_version: String,
    /// Nome della cartella in `versions`.
    pub(super) folder: String,
    /// Il file che descrive come avviarlo, nello stesso formato di Mojang.
    pub(super) profile: Value,
    /// È la più recente (e non una precisa, voluta da un modpack).
    pub(super) is_newest: bool,
    /// Solo Forge e NeoForge, e solo la prima volta: i passi da fare dopo i download.
    pub(super) installer: Option<forge::Installer>,
}

impl Plan {
    pub fn has_steps(&self) -> bool {
        self.installer.as_ref().is_some_and(forge::Installer::has_steps)
    }

    /// Da chiamare solo quando tutti i file sono sul disco: il profilo si salva
    /// alla fine, così uno presente è sempre uno che funziona.
    pub async fn finish(mut self, java: &str, client_jar: &Path) -> Result<VersionJson, String> {
        if let Some(installer) = self.installer.take() {
            let made = installer.run(self.loader, java, client_jar, &self.profile).await?;
            self.profile["novacraft"] = json!({ "files": made });
        }
        let text = serde_json::to_string_pretty(&self.profile).map_err(|e| e.to_string())?;
        downloader::write_atomic(&json_path(&self.folder), text.as_bytes())?;
        if self.is_newest {
            remember_check(self.loader, &self.game_version, Some(now_ms()));
        }
        serde_json::from_value(self.profile).map_err(|e| format!("Profilo di {} non valido: {}", self.loader.name(), e))
    }
}

/// Prepara il caricatore di un'isola.
///
/// Se è già installato e controllato da poco non serve internet; altrimenti
/// cerca la versione più recente, e offline usa quella che c'è.
pub async fn plan(profile: &Profile, force_check: bool) -> Result<Option<Plan>, String> {
    let game = profile.version.as_str();
    match profile.loader() {
        Loader::Vanilla | Loader::Paper => Ok(None),
        l @ (Loader::Fabric | Loader::Quilt) => fabric::plan(l, game, force_check).await.map(Some),
        l => forge::plan(l, game, &profile.loader_version, force_check).await.map(Some),
    }
}

/// Una versione nuova non si è installata: se ce n'era già una che funziona, si
/// gioca con quella.
pub fn fallback(profile: &Profile) -> Option<VersionJson> {
    let plan = installed(profile.loader(), &profile.version, None)?;
    remember_check(plan.loader, &plan.game_version, Some(now_ms()));
    serde_json::from_value(plan.profile).ok()
}

/// Quali caricatori esistono per una versione. Chi manca dall'elenco non si è
/// potuto controllare (di solito perché non c'è internet).
pub async fn available(game_version: &str) -> HashMap<&'static str, bool> {
    let check = |l: Loader| async move {
        let found = match l {
            Loader::Fabric | Loader::Quilt => fabric::newest(l, game_version).await.map(|b| b.is_some()),
            _ => forge::builds(l, game_version).await.map(|b| !b.is_empty()),
        };
        found.ok().or_else(|| (!installed_folders(l, game_version).is_empty()).then_some(true)).map(|yes| (l.id(), yes))
    };
    let [a, b, c, d] = Loader::ALL;
    let (a, b, c, d) = tokio::join!(check(a), check(b), check(c), check(d));
    [a, b, c, d].into_iter().flatten().collect()
}

pub(super) fn not_available(loader: Loader, game_version: &str) -> String {
    format!("{} non esiste per Minecraft {}. Scegli un'altra versione o un altro tipo di mod", loader.name(), game_version)
}

// ---------- Quello che c'è sul disco ----------

pub(super) fn json_path(folder: &str) -> PathBuf {
    utils::get_novacraft_dir().join("versions").join(folder).join(format!("{}.json", folder))
}

/// Ordine numerico: la 0.16.10 viene dopo la 0.16.9, e una beta prima della versione finita.
pub fn version_key(version: &str) -> (Vec<u64>, bool, Vec<u64>) {
    let numbers = |s: &str| s.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    let (main, extra) = version.split_once('-').unwrap_or((version, ""));
    (numbers(main), !["alpha", "beta", "pre", "rc"].iter().any(|t| extra.contains(t)), numbers(extra))
}

/// Dalla 1.13 in poi: Forge è cambiato da cima a fondo.
pub fn is_modern(game_version: &str) -> bool {
    version_key(game_version) >= version_key("1.13")
}

/// Le cartelle di un caricatore per una versione di Minecraft, dalla più vecchia alla più nuova.
pub fn installed_folders(loader: Loader, game_version: &str) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(utils::get_novacraft_dir().join("versions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| loader.build_of(name, game_version).is_some())
        .collect();
    found.sort_by_key(|name| version_key(loader.build_of(name, game_version).unwrap_or_default()));
    found
}

/// Il caricatore più recente già installato e completo di tutti i suoi file;
/// con `build` solo quella versione precisa.
pub(super) fn installed(loader: Loader, game_version: &str, build: Option<&str>) -> Option<Plan> {
    installed_folders(loader, game_version)
        .into_iter()
        .rev()
        .filter(|f| build.is_none_or(|b| loader.build_of(f, game_version).is_some_and(|x| same_build(x, b))))
        .find_map(|folder| {
            let text = std::fs::read_to_string(json_path(&folder)).ok()?;
            let plan = from_profile(loader, game_version, folder, serde_json::from_str(&text).ok()?).ok()?;
            (plan.items.iter().all(|i| i.is_ready(false)) && made_files_ready(&plan.profile)).then_some(plan)
        })
}

/// Certe versioni vecchie di Forge hanno un'aggiunta in coda ("10.13.4.1614-1.7.10").
pub fn same_build(full: &str, wanted: &str) -> bool {
    full == wanted || full.strip_prefix(wanted).is_some_and(|rest| rest.starts_with('-') && !rest.contains("beta"))
}

pub(super) fn from_profile(loader: Loader, game_version: &str, folder: String, profile: Value) -> Result<Plan, String> {
    utils::bare_file_name(&folder)?;
    let items = library_items(&profile["libraries"])?;
    Ok(Plan { items, loader, game_version: game_version.to_string(), folder, profile, is_newest: true, installer: None })
}

/// Un file nato durante l'installazione: non si può riscaricare, ma si può controllare che ci sia.
#[derive(Serialize, Deserialize)]
pub(super) struct MadeFile {
    /// Percorso dentro `libraries`.
    pub path: String,
    pub size: u64,
}

fn made_files_ready(profile: &Value) -> bool {
    let files: Vec<MadeFile> = serde_json::from_value(profile["novacraft"]["files"].clone()).unwrap_or_default();
    let libraries = utils::get_novacraft_dir().join("libraries");
    files.iter().all(|f| std::fs::metadata(libraries.join(&f.path)).is_ok_and(|m| m.len() == f.size))
}

/// Le librerie da scaricare. Ce ne sono di due tipi: con tutti i dettagli (come
/// quelle di Mojang) oppure solo nome e sito. Quelle senza indirizzo nascono
/// durante l'installazione.
pub fn library_items(list: &Value) -> Result<Vec<DownloadItem>, String> {
    let libraries_dir = utils::get_novacraft_dir().join("libraries");
    let mut items = Vec::new();
    for lib in list.as_array().ok_or("Elenco delle librerie mancante")? {
        let name = lib["name"].as_str().unwrap_or_default();
        let file = &lib["downloads"]["artifact"];
        let (path, url, source) = if file.is_object() {
            let path = file["path"].as_str().map(String::from).or_else(|| maven_to_path(name));
            (path, file["url"].as_str().map(String::from), file)
        } else {
            let path = maven_to_path(name);
            let site = lib["url"].as_str().unwrap_or("https://libraries.minecraft.net/").trim_end_matches('/');
            let url = path.as_ref().map(|p| format!("{}/{}", site, p));
            (path, url, lib)
        };
        let path = path.filter(|p| utils::is_inside(p)).ok_or_else(|| format!("Libreria non valida: {}", name))?;
        let Some(url) = url.filter(|u| !u.is_empty()) else { continue };
        items.push(DownloadItem {
            url,
            path: libraries_dir.join(path),
            sha1: source["sha1"].as_str().map(String::from),
            size: source["size"].as_u64(),
        });
    }
    Ok(items)
}

// ---------- Memoria dell'ultimo controllo ----------

fn checks_path() -> PathBuf {
    utils::cache_dir().join("loaders.json")
}

fn load_checks() -> HashMap<String, u64> {
    std::fs::read_to_string(checks_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn check_key(loader: Loader, game_version: &str) -> String {
    format!("{} {}", loader.id(), game_version)
}

pub(super) fn check_due(loader: Loader, game_version: &str) -> bool {
    load_checks()
        .get(&check_key(loader, game_version))
        .is_none_or(|t| now_ms().saturating_sub(*t) > loader.check_every_ms())
}

pub(super) fn remember_check(loader: Loader, game_version: &str, when: Option<u64>) {
    let mut checks = load_checks();
    let key = check_key(loader, game_version);
    match when {
        Some(t) => checks.insert(key, t),
        None => checks.remove(&key),
    };
    if let Ok(text) = serde_json::to_string(&checks) {
        let _ = downloader::write_atomic(&checks_path(), text.as_bytes());
    }
}

/// È arrivata una mod nuova, che potrebbe volere un caricatore più nuovo:
/// ricontrolla al prossimo avvio (al massimo una volta al giorno, perché
/// reinstallare Forge non è istantaneo).
pub fn mods_changed(loader: Loader, game_version: &str) {
    let recent = load_checks()
        .get(&check_key(loader, game_version))
        .is_some_and(|t| now_ms().saturating_sub(*t) < 24 * HOUR_MS);
    if !(loader.needs_exact_java() && recent) {
        remember_check(loader, game_version, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_and_builds() {
        let cases = [
            (Loader::Fabric, "1.20", "0.16.9", "fabric-loader-0.16.9-1.20"),
            (Loader::Quilt, "26.3", "0.30.2", "quilt-loader-0.30.2-26.3"),
            (Loader::Forge, "1.7.10", "10.13.4.1614-1.7.10", "forge-1.7.10-10.13.4.1614-1.7.10"),
            (Loader::NeoForge, "1.21.1", "21.1.269", "neoforge-1.21.1-21.1.269"),
        ];
        for (loader, game, build, folder) in cases {
            assert_eq!(loader.folder(game, build), folder);
            assert_eq!(loader.build_of(folder, game), Some(build));
        }
        assert_eq!(Loader::Forge.build_of("forge-1.20.1-47.4.32", "1.20"), None);
        assert_eq!(Loader::Forge.build_of("neoforge-1.20.1-47.1.106", "1.20.1"), None);
        assert_eq!(Loader::Fabric.build_of("fabric-loader-0.16.9-1.20-pre-1.20", "1.20"), None);
    }

    #[test]
    fn versions_in_order() {
        let mut v = ["21.0.10-beta", "21.0.9", "21.0.100", "21.0.99-beta", "47.1.106", "0.16.10", "0.16.9"];
        v.sort_by_key(|x| version_key(x));
        assert_eq!(v, ["0.16.9", "0.16.10", "21.0.9", "21.0.10-beta", "21.0.99-beta", "21.0.100", "47.1.106"]);
        assert!(same_build("10.13.4.1614-1.7.10", "10.13.4.1614"));
        assert!(!same_build("47.4.32", "47.4.3"));
    }

    #[test]
    fn who_runs_what() {
        assert_eq!(Loader::parse("neoforge"), Loader::NeoForge);
        assert_eq!(Loader::parse("boh"), Loader::Vanilla);
        assert!(Loader::NeoForge.runs("1.20.1").contains(&Loader::Forge));
        assert!(!Loader::NeoForge.runs("1.21.1").contains(&Loader::Forge));
        assert!(Loader::Quilt.runs("26.3").contains(&Loader::Fabric));
    }

    #[test]
    fn libraries_of_both_kinds() {
        let list = json!([
            {"name": "a.b:c:1", "url": "https://sito.it/"},
            {"name": "a.b:d:1"},
            {"name": "x:y:2", "downloads": {"artifact": {"path": "x/y/2/y-2.jar", "url": "https://z/y.jar", "sha1": "ff", "size": 3}}},
            {"name": "x:fatta-in-casa:2", "downloads": {"artifact": {"path": "x/k.jar", "url": ""}}}
        ]);
        let items = library_items(&list).unwrap();
        let urls: Vec<&str> = items.iter().map(|i| i.url.as_str()).collect();
        assert_eq!(urls, ["https://sito.it/a/b/c/1/c-1.jar", "https://libraries.minecraft.net/a/b/d/1/d-1.jar", "https://z/y.jar"]);
        assert_eq!(items[2].size, Some(3));
        let bad = json!([{"name": "a:b:1", "downloads": {"artifact": {"path": "../../fuori.jar", "url": "u"}}}]);
        assert!(library_items(&bad).is_err());
    }
}
