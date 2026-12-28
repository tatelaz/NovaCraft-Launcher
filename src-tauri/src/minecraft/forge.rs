//! Forge e NeoForge: i caricatori delle mod più grosse.
//!
//! A differenza di Fabric arrivano come un installer, cioè un archivio con
//! dentro le istruzioni. Fino alla 1.12.2 basta tirarne fuori un file; dopo
//! bisogna anche modificare il gioco, eseguendo in ordine alcuni piccoli
//! programmi Java elencati dall'installer. Qui si fa tutto in silenzio, senza
//! mai aprire la loro finestra, e una volta sola per versione.

use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::downloader::{self, file_sha1, get_json, http_client, TempFile};
use super::libraries::maven_to_path;
use super::loader::{self, version_key, Loader, MadeFile, Plan};
use crate::store::now_ms;
use crate::utils;

const FORGE_LIST: &str = "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json";
const FORGE_FILES: &str = "https://maven.minecraftforge.net/net/minecraftforge";
const NEO_LISTS: &str = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged";
const NEO_FILES: &str = "https://maven.neoforged.net/releases/net/neoforged";
/// Per quanto riusare un elenco di versioni già scaricato.
const LIST_LIFE: Duration = Duration::from_secs(10 * 60);

type Zip = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

// ---------- Quali versioni esistono ----------

/// Scarica un elenco di versioni, tenendolo in memoria per un po'.
async fn list(url: &str, loader: Loader) -> Result<Arc<Value>, String> {
    type Lists = HashMap<String, (Instant, Arc<Value>)>;
    static LISTS: OnceLock<Mutex<Lists>> = OnceLock::new();
    let lists = LISTS.get_or_init(Mutex::default);
    let known = lists.lock().ok().and_then(|l| l.get(url).cloned());
    if let Some((when, value)) = known {
        if when.elapsed() < LIST_LIFE {
            return Ok(value);
        }
    }
    let value: Arc<Value> = Arc::new(get_json(url, loader.name()).await?);
    if let Ok(mut l) = lists.lock() {
        l.insert(url.to_string(), (Instant::now(), value.clone()));
    }
    Ok(value)
}

/// Le versioni del caricatore per un Minecraft, dalla più vecchia alla più nuova.
pub async fn builds(loader: Loader, game_version: &str) -> Result<Vec<String>, String> {
    let texts = |v: &Value| -> Vec<String> {
        v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
    };
    let own = format!("{}-", game_version);
    let mut found: Vec<String> = if loader == Loader::Forge {
        if is_too_old(game_version) {
            return Ok(Vec::new());
        }
        let all = list(FORGE_LIST, loader).await?;
        texts(&all[game_version]).iter().filter_map(|v| v.strip_prefix(&own).map(String::from)).collect()
    } else if game_version == "1.20.1" {
        let all = list(&format!("{}/forge", NEO_LISTS), loader).await?;
        texts(&all["versions"]).iter().filter_map(|v| v.strip_prefix(&own).map(String::from)).collect()
    } else {
        let Some(prefix) = neoforge_prefix(game_version) else { return Ok(Vec::new()) };
        let all = list(&format!("{}/neoforge", NEO_LISTS), loader).await?;
        // Col "+" sono quelle per le anteprime di Minecraft.
        texts(&all["versions"]).into_iter().filter(|v| v.starts_with(&prefix) && !v.contains('+')).collect()
    };
    found.sort_by_key(|v| version_key(v));
    Ok(found)
}

/// I primi Forge non si propongono: non partono col Java di oggi, oppure
/// ignorano l'isola e scrivono nella cartella del launcher ufficiale. La 1.6.4 si salva.
fn is_too_old(game_version: &str) -> bool {
    version_key(game_version) < version_key("1.7.10") && game_version != "1.6.4"
}

/// NeoForge prende il numero da Minecraft: 1.21.1 -> "21.1.", 26.3 -> "26.3.0."
fn neoforge_prefix(game_version: &str) -> Option<String> {
    let numbers: Vec<u32> = game_version.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
    match numbers[..] {
        [1, minor] if minor > 20 => Some(format!("{}.0.", minor)),
        [1, minor, patch] if minor > 20 || (minor == 20 && patch > 1) => Some(format!("{}.{}.", minor, patch)),
        [year, drop] if year >= 26 => Some(format!("{}.{}.0.", year, drop)),
        [year, drop, patch] if year >= 26 => Some(format!("{}.{}.{}.", year, drop, patch)),
        _ => None,
    }
}

/// L'ultima finita, altrimenti l'ultima di prova.
fn best(builds: &[String]) -> Option<&String> {
    builds.iter().rev().find(|b| version_key(b).1).or(builds.last())
}

fn installer_url(loader: Loader, game_version: &str, build: &str) -> String {
    let (site, name, full) = match loader {
        Loader::NeoForge if game_version != "1.20.1" => (NEO_FILES, "neoforge", build.to_string()),
        Loader::NeoForge => (NEO_FILES, "forge", format!("{}-{}", game_version, build)),
        _ => (FORGE_FILES, "forge", format!("{}-{}", game_version, build)),
    };
    format!("{site}/{name}/{full}/{name}-{full}-installer.jar")
}

/// Quale versione usare: quella voluta da un modpack se c'è ancora, altrimenti l'ultima.
pub async fn pick(loader: Loader, game_version: &str, wanted: &str) -> Result<String, String> {
    let found = builds(loader, game_version).await?;
    let pinned = Some(wanted).filter(|w| !w.is_empty() && !must_be_newest(game_version));
    pinned
        .and_then(|w| found.iter().find(|b| loader::same_build(b, w)))
        .or(best(&found))
        .cloned()
        .ok_or_else(|| loader::not_available(loader, game_version))
}

/// Dalla 1.13 alla 1.16.5 i Forge vecchi non partono più col Java 8 di oggi:
/// lì vale sempre l'ultimo, anche se un modpack ne chiede uno precedente.
fn must_be_newest(game_version: &str) -> bool {
    loader::is_modern(game_version) && version_key(game_version) <= version_key("1.16.5")
}

pub async fn plan(loader: Loader, game_version: &str, wanted: &str, force_check: bool) -> Result<Plan, String> {
    let pinned = Some(wanted).filter(|w| !w.is_empty() && !must_be_newest(game_version));
    let installed = loader::installed(loader, game_version, pinned);
    if !force_check && (pinned.is_some() || !loader::check_due(loader, game_version)) {
        if let Some(plan) = installed {
            return Ok(plan);
        }
    }
    let found = match builds(loader, game_version).await {
        Ok(b) => b,
        Err(e) => return installed.ok_or(e),
    };
    if found.is_empty() {
        return Err(loader::not_available(loader, game_version));
    }
    let build = &pick(loader, game_version, wanted).await?;
    if !force_check {
        if let Some(plan) = installed.as_ref().filter(|p| p.folder == loader.folder(game_version, build)) {
            loader::remember_check(loader, game_version, Some(now_ms()));
            return loader::from_profile(loader, game_version, plan.folder.clone(), plan.profile.clone());
        }
    }
    let file = match download_installer(loader, game_version, build).await {
        Ok(f) => f,
        Err(e) => return installed.ok_or(e),
    };
    let (game_version, build) = (game_version.to_string(), build.clone());
    let mut plan = tauri::async_runtime::spawn_blocking(move || open(loader, &game_version, &build, file))
        .await
        .map_err(|e| e.to_string())??;
    plan.is_newest = pinned.is_none();
    Ok(plan)
}

pub async fn download_installer(loader: Loader, game_version: &str, build: &str) -> Result<TempFile, String> {
    let url = installer_url(loader, game_version, build);
    // Accanto a ogni file il sito ne pubblica l'impronta.
    let sha1 = async {
        let resp = http_client().get(format!("{}.sha1", url)).send().await.ok()?.error_for_status().ok()?;
        let text = resp.text().await.ok()?.trim().to_string();
        (text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit())).then_some(text)
    }
    .await;
    let temp = TempFile::new()?;
    downloader::download_file(&url, &temp.0, sha1.as_deref()).await?;
    Ok(temp)
}

// ---------- Leggere l'installer ----------

/// Un passo dell'installazione: un programmino Java con i suoi argomenti.
#[derive(Deserialize)]
struct Step {
    sides: Option<Vec<String>>,
    jar: String,
    #[serde(default)]
    classpath: Vec<String>,
    #[serde(default)]
    args: Vec<String>,
    /// File prodotti e la loro impronta: se ci sono già il passo si salta.
    #[serde(default)]
    outputs: HashMap<String, String>,
}

pub struct Installer {
    file: TempFile,
    /// File già pronti: nome nell'archivio e posto in `libraries`.
    bundled: Vec<(String, String)>,
    steps: Vec<Step>,
    data: HashMap<String, String>,
}

fn open_zip(path: &Path) -> Result<Zip, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Installer non leggibile: {}", e))?;
    zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| format!("Installer danneggiato: {}", e))
}

fn read_json(zip: &mut Zip, name: &str) -> Result<Value, String> {
    let mut text = String::new();
    zip.by_name(name.trim_start_matches('/'))
        .map_err(|_| format!("Installer senza {}", name))?
        .read_to_string(&mut text)
        .map_err(|e| format!("Installer non leggibile: {}", e))?;
    serde_json::from_str(&text).map_err(|e| format!("Installer non valido: {}", e))
}

fn open(loader: Loader, game_version: &str, build: &str, file: TempFile) -> Result<Plan, String> {
    let mut zip = open_zip(&file.0)?;
    let install = read_json(&mut zip, "install_profile.json")?;
    let folder = loader.folder(game_version, build);

    let mut extra = Vec::new();
    let mut installer = Installer { file, bundled: Vec::new(), steps: Vec::new(), data: HashMap::new() };
    let profile = if install["install"].is_object() {
        let (profile, bundled) = read_old(&install)?;
        installer.bundled.push(bundled);
        profile
    } else {
        extra = loader::library_items(&install["libraries"])?;
        installer.bundled = zip
            .file_names()
            .filter(|n| !n.ends_with('/'))
            .filter_map(|n| n.strip_prefix("maven/").map(|p| (n.to_string(), p.to_string())))
            .filter(|(_, p)| utils::is_inside(p))
            .collect();
        let steps: Vec<Step> = serde_json::from_value(install["processors"].clone())
            .map_err(|e| format!("Installer non valido: {}", e))?;
        installer.steps =
            steps.into_iter().filter(|s| s.sides.as_ref().is_none_or(|l| l.iter().any(|x| x == "client"))).collect();
        for (key, value) in install["data"].as_object().into_iter().flatten() {
            if let Some(v) = value["client"].as_str() {
                installer.data.insert(key.clone(), v.to_string());
            }
        }
        read_json(&mut zip, install["json"].as_str().unwrap_or("version.json"))?
    };

    let mut plan = loader::from_profile(loader, game_version, folder, profile)?;
    plan.items.extend(extra);
    let libraries = utils::get_novacraft_dir().join("libraries");
    let here: HashSet<PathBuf> = installer.bundled.iter().map(|(_, p)| libraries.join(p)).collect();
    plan.items.retain(|i| !here.contains(&i.path));
    plan.installer = Some(installer);
    Ok(plan)
}

/// Gli installer fino alla 1.12.2: il profilo e l'unico file da tirare fuori.
fn read_old(install: &Value) -> Result<(Value, (String, String)), String> {
    let invalid = || "Installer di Forge non valido".to_string();
    let name = install["install"]["path"].as_str().ok_or_else(invalid)?;
    let inside = install["install"]["filePath"].as_str().ok_or_else(invalid)?;
    let path = maven_to_path(name).ok_or_else(invalid)?;

    let mut profile = install["versionInfo"].clone();
    let list = profile["libraries"].as_array_mut().ok_or_else(invalid)?;
    // I componenti di sistema (finestra, tastiera, joystick) li porta già Minecraft.
    const SYSTEM: [&str; 3] = ["org.lwjgl.lwjgl:", "net.java.jinput:", "net.java.jutils:"];
    list.retain(|lib| {
        let lib_name = lib["name"].as_str().unwrap_or_default();
        lib_name != name && lib["clientreq"] != json!(false) && !SYSTEM.iter().any(|s| lib_name.starts_with(s))
    });
    list.insert(0, json!({ "name": name, "downloads": { "artifact": { "path": path, "url": "", "sha1": "" } } }));
    Ok((profile, (inside.to_string(), path)))
}

// ---------- Eseguire l'installazione ----------

/// Cartella di lavoro che sparisce da sola, anche se si annulla a metà.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Result<WorkDir, String> {
        // Il nome lo prende da un file temporaneo, che è già unico.
        let dir = TempFile::new()?.0.with_extension("lavoro");
        std::fs::create_dir_all(&dir).map_err(|e| format!("Impossibile creare {}: {}", dir.display(), e))?;
        Ok(WorkDir(dir))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Installer {
    pub fn has_steps(&self) -> bool {
        !self.steps.is_empty()
    }

    /// Mette a posto i file dell'installer ed esegue i suoi passi. Restituisce
    /// i file nati qui, da ricontrollare ai prossimi avvii.
    pub(super) async fn run(
        self,
        loader: Loader,
        java: &str,
        client_jar: &Path,
        profile: &Value,
    ) -> Result<Vec<MadeFile>, String> {
        let base = utils::get_novacraft_dir();
        let libraries = base.join("libraries");
        let work = WorkDir::new()?;
        let Installer { file, bundled, steps, data } = self;

        let (zip_path, lib_dir, work_dir) = (file.0.clone(), libraries.clone(), work.0.clone());
        let mut vars = tauri::async_runtime::spawn_blocking(move || {
            let mut zip = open_zip(&zip_path)?;
            for (name, path) in &bundled {
                extract(&mut zip, name, &lib_dir.join(path))?;
            }
            prepare_data(&mut zip, data, &lib_dir, &work_dir)
        })
        .await
        .map_err(|e| e.to_string())??;
        let text = |p: &Path| p.to_string_lossy().to_string();
        vars.extend([
            ("SIDE".to_string(), "client".to_string()),
            ("MINECRAFT_JAR".into(), text(client_jar)),
            ("ROOT".into(), text(&base)),
            ("INSTALLER".into(), text(&file.0)),
            ("LIBRARY_DIR".into(), text(&libraries)),
        ]);

        for step in &steps {
            run_step(step, loader, java, &vars, &libraries, &work.0).await?;
        }
        made_files(profile, &vars, &libraries).map_err(|missing| {
            format!("L'installazione di {} non è completa: manca {}. Riprova", loader.name(), missing)
        })
    }
}

fn extract(zip: &mut Zip, name: &str, target: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Impossibile scrivere {}: {}", target.display(), e);
    let mut entry = zip.by_name(name.trim_start_matches('/')).map_err(|_| format!("Installer senza {}", name))?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    let mut out = std::fs::File::create(target).map_err(fail)?;
    std::io::copy(&mut entry, &mut out).map(|_| ()).map_err(fail)
}

/// I dati dell'installer: `[a:b:c]` è una libreria, `'testo'` è testo, il resto
/// è un file dentro l'archivio, da tirare fuori.
fn prepare_data(
    zip: &mut Zip,
    data: HashMap<String, String>,
    libraries: &Path,
    work: &Path,
) -> Result<HashMap<String, String>, String> {
    let mut vars = HashMap::new();
    for (i, (key, value)) in data.into_iter().enumerate() {
        let ready = if let Some(path) = library_path(&value, libraries) {
            path.to_string_lossy().to_string()
        } else if let Some(literal) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
            literal.to_string()
        } else {
            let name = utils::safe_file_name(value.rsplit('/').next().unwrap_or_default());
            let target = work.join(format!("{}-{}", i, name));
            extract(zip, &value, &target)?;
            target.to_string_lossy().to_string()
        };
        vars.insert(key, ready);
    }
    Ok(vars)
}

/// `[gruppo:nome:versione]` -> il file nella cartella delle librerie.
fn library_path(text: &str, libraries: &Path) -> Option<PathBuf> {
    let coord = text.strip_prefix('[')?.strip_suffix(']')?;
    maven_to_path(coord).filter(|p| utils::is_inside(p)).map(|p| libraries.join(p))
}

/// Completa un argomento: una libreria oppure un testo con dei `{NOMI}` da sostituire.
fn resolve(arg: &str, vars: &HashMap<String, String>, libraries: &Path) -> String {
    if let Some(path) = library_path(arg, libraries) {
        return path.to_string_lossy().to_string();
    }
    let mut out = String::new();
    let mut rest = arg;
    while let Some(start) = rest.find('{') {
        let Some(len) = rest[start..].find('}') else { break };
        out.push_str(&rest[..start]);
        match vars.get(&rest[start + 1..start + len]) {
            Some(v) => out.push_str(v),
            None => out.push_str(&rest[start..=start + len]),
        }
        rest = &rest[start + len + 1..];
    }
    out + rest
}

async fn run_step(
    step: &Step,
    loader: Loader,
    java: &str,
    vars: &HashMap<String, String>,
    libraries: &Path,
    work: &Path,
) -> Result<(), String> {
    let expected: Vec<(PathBuf, String)> = step
        .outputs
        .iter()
        .map(|(file, sha1)| {
            (PathBuf::from(resolve(file, vars, libraries)), resolve(sha1, vars, libraries).trim_matches('\'').to_string())
        })
        .collect();
    let all_good = |files: Vec<(PathBuf, String)>| async move {
        tauri::async_runtime::spawn_blocking(move || {
            files.iter().all(|(p, sha1)| file_sha1(p).is_ok_and(|h| h.eq_ignore_ascii_case(sha1)))
        })
        .await
        .unwrap_or(false)
    };
    if !expected.is_empty() && all_good(expected.clone()).await {
        return Ok(());
    }

    let broken = |what: &str| format!("L'installer di {} non è valido ({})", loader.name(), what);
    let jars: Vec<PathBuf> = std::iter::once(&step.jar)
        .chain(&step.classpath)
        .map(|c| maven_to_path(c).filter(|p| utils::is_inside(p)).map(|p| libraries.join(p)))
        .collect::<Option<_>>()
        .ok_or_else(|| broken(&step.jar))?;
    let main_class = main_class(&jars[0]).ok_or_else(|| broken(&step.jar))?;
    let separator = if cfg!(windows) { ";" } else { ":" };
    let classpath = jars.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join(separator);

    let mut cmd = tokio::process::Command::new(java);
    cmd.arg("-cp")
        .arg(classpath)
        .arg(main_class)
        .args(step.args.iter().map(|a| resolve(a, vars, libraries)))
        .current_dir(work)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true); // se si annulla, si ferma anche lui
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let output = cmd.output().await.map_err(|e| format!("Impossibile installare {}: {}", loader.name(), e))?;

    if !output.status.success() {
        let log = [output.stdout, output.stderr].map(|b| String::from_utf8_lossy(&b).to_string()).join("\n");
        return Err(format!("Installazione di {} non riuscita: {}", loader.name(), reason(&log)));
    }
    if !expected.is_empty() && !all_good(expected).await {
        return Err(format!("Un file di {} è uscito danneggiato. Riprova", loader.name()));
    }
    Ok(())
}

/// La riga che spiega perché un passo è fallito.
pub fn reason(log: &str) -> String {
    let lines: Vec<&str> = log.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.iter().any(|l| l.contains("UnknownHostException") || l.contains("ConnectException") || l.contains("SocketTimeout")) {
        return "errore di rete".to_string();
    }
    let line = lines.iter().find(|l| l.contains("Exception") || l.contains("Error")).or(lines.last());
    line.map_or("errore sconosciuto".to_string(), |l| l.chars().take(200).collect())
}

/// Il programma da avviare dentro un .jar, scritto nel suo manifesto.
fn main_class(jar: &Path) -> Option<String> {
    let mut text = String::new();
    open_zip(jar).ok()?.by_name("META-INF/MANIFEST.MF").ok()?.read_to_string(&mut text).ok()?;
    manifest_value(&text, "Main-Class")
}

/// Legge una voce di un MANIFEST.MF, dove le righe lunghe vanno a capo con uno spazio.
pub(super) fn manifest_value(manifest: &str, key: &str) -> Option<String> {
    let joined = manifest.replace("\r\n", "\n").replace("\n ", "");
    joined.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':').map(|v| v.trim().to_string()))
}

/// I file nati dall'installazione: quelli dichiarati nei dati e le librerie senza indirizzo.
fn made_files(profile: &Value, vars: &HashMap<String, String>, libraries: &Path) -> Result<Vec<MadeFile>, String> {
    let mut made = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |path: PathBuf| {
        let Ok(relative) = path.strip_prefix(libraries) else { return true };
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if size > 0 && seen.insert(relative.to_path_buf()) {
            made.push(MadeFile { path: relative.to_string_lossy().replace('\\', "/"), size });
        }
        size > 0
    };
    for value in vars.values() {
        let path = PathBuf::from(value);
        if path.is_file() {
            add(path);
        }
    }
    for lib in profile["libraries"].as_array().into_iter().flatten() {
        let file = &lib["downloads"]["artifact"];
        if file["url"].as_str() == Some("") {
            let path = file["path"].as_str().unwrap_or_default();
            if !add(libraries.join(path)) {
                return Err(path.to_string());
            }
        }
    }
    Ok(made)
}

/// Le cartelle in `libraries` dei file fatti apposta per una versione: servono a
/// liberare spazio quando quella versione non si usa più.
pub fn own_folders(loader: Loader, game_version: &str, build: &str) -> Vec<PathBuf> {
    let libraries = utils::get_novacraft_dir().join("libraries");
    let old_style = format!("{}-{}", game_version, build);
    match loader {
        Loader::Forge => vec![libraries.join("net/minecraftforge/forge").join(old_style)],
        Loader::NeoForge => vec![
            libraries.join("net/neoforged/forge").join(old_style),
            libraries.join("net/neoforged/neoforge").join(build),
            libraries.join("net/neoforged/minecraft-client-patched").join(build),
        ],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neoforge_numbers() {
        let cases = [
            ("1.20.2", Some("20.2.")),
            ("1.21", Some("21.0.")),
            ("1.21.10", Some("21.10.")),
            ("26.3", Some("26.3.0.")),
            ("26.4.1", Some("26.4.1.")),
            ("1.20", None),
            ("1.20.1", None), // questa ha un elenco tutto suo
            ("1.8.9", None),
            ("26w14a", None),
        ];
        for (game, prefix) in cases {
            assert_eq!(neoforge_prefix(game).as_deref(), prefix, "{}", game);
        }
    }

    #[test]
    fn prefers_finished_versions() {
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(best(&list(&["21.0.1-beta", "21.0.2", "21.0.3-beta"])).unwrap(), "21.0.2");
        assert_eq!(best(&list(&["26.4.0.1-beta", "26.4.0.2-beta"])).unwrap(), "26.4.0.2-beta");
        assert!(best(&[]).is_none());
        assert!(is_too_old("1.5.2") && is_too_old("1.7.2") && is_too_old("b1.7.3"));
        assert!(!is_too_old("1.6.4") && !is_too_old("1.7.10") && !is_too_old("26.3"));
        assert!(must_be_newest("1.16.5") && must_be_newest("1.13.2"));
        assert!(!must_be_newest("1.12.2") && !must_be_newest("1.20.1"));
    }

    #[test]
    fn installer_addresses() {
        assert!(installer_url(Loader::Forge, "1.20.1", "47.4.32").ends_with("/forge/1.20.1-47.4.32/forge-1.20.1-47.4.32-installer.jar"));
        assert!(installer_url(Loader::NeoForge, "1.20.1", "47.1.106").ends_with("/neoforged/forge/1.20.1-47.1.106/forge-1.20.1-47.1.106-installer.jar"));
        assert!(installer_url(Loader::NeoForge, "1.21.1", "21.1.269").ends_with("/neoforge/21.1.269/neoforge-21.1.269-installer.jar"));
    }

    #[test]
    fn arguments_and_manifest() {
        let libs = Path::new("lib");
        let vars = HashMap::from([("A".to_string(), "uno".to_string()), ("ROOT".into(), "R".into())]);
        assert_eq!(resolve("{A}", &vars, libs), "uno");
        assert_eq!(resolve("{ROOT}/libraries/{A}/{BOH}", &vars, libs), "R/libraries/uno/{BOH}");
        assert_eq!(resolve("[a.b:c:1:x@zip]", &vars, libs), libs.join("a/b/c/1/c-1-x.zip").to_string_lossy());
        let manifest = "Manifest-Version: 1.0\r\nMain-Class: net.molto.lungo.No\r\n me\r\nAltro: x\r\n";
        assert_eq!(manifest_value(manifest, "Main-Class").as_deref(), Some("net.molto.lungo.Nome"));
        assert_eq!(manifest_value(manifest, "Main"), None);
    }

    #[test]
    fn old_installers_leave_system_parts_to_minecraft() {
        let install = json!({
            "install": {"path": "net.minecraftforge:forge:1.7.10-1", "filePath": "forge-universal.jar"},
            "versionInfo": {"id": "x", "libraries": [
                {"name": "net.minecraftforge:forge:1.7.10-1", "url": "https://x/"},
                {"name": "org.lwjgl.lwjgl:lwjgl:2.9.0"},
                {"name": "solo:server:1", "clientreq": false},
                {"name": "com.google.guava:guava:17.0"}
            ]}
        });
        let (profile, (inside, path)) = read_old(&install).unwrap();
        assert_eq!((inside.as_str(), path.as_str()), ("forge-universal.jar", "net/minecraftforge/forge/1.7.10-1/forge-1.7.10-1.jar"));
        let names: Vec<&str> = profile["libraries"].as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["net.minecraftforge:forge:1.7.10-1", "com.google.guava:guava:17.0"]);
    }
}
