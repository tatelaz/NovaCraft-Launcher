//! Mod, shader e texture già presenti in un'isola, con nome, icona e
//! descrizione letti dai file stessi.

use serde::Serialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use super::downloader::file_sha1;
use super::forge::manifest_value;
use super::loader::Loader;
use super::skinpack::PACK_DIR;
use crate::utils;

/// Un'icona più grande di così non è un'icona.
const MAX_ICON: u64 = 4 * 1024 * 1024;

pub fn folder_for(kind: &str) -> &'static str {
    match kind {
        "shader" => "shaderpacks",
        "plugin" => "plugins",
        "resourcepack" => "resourcepacks",
        _ => "mods",
    }
}

/// Mod e plugin si trattano allo stesso modo.
pub fn is_mod_kind(kind: &str) -> bool {
    matches!(kind, "mod" | "plugin")
}

/// Una mod accesa: un .jar (o uno .zip, come usava ai tempi dei primi Forge).
pub fn is_mod_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".jar") || lower.ends_with(".zip")
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub file: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub icon: bool,
    pub enabled: bool,
    pub size: u64,
    /// Per quali caricatori è fatta una mod; vuoto se non si capisce.
    pub loaders: Vec<Loader>,
}

/// Cosa c'è scritto dentro un file; resta in memoria finché il file non cambia.
#[derive(Clone, Default)]
struct Meta {
    name: String,
    version: String,
    description: String,
    icon: Option<String>,
    loaders: Vec<Loader>,
}

type Key = (PathBuf, u64, u64);

fn key_of(path: &Path) -> Option<Key> {
    let meta = std::fs::metadata(path).ok()?;
    Some((path.to_path_buf(), meta.len(), utils::modified_ms(&meta)))
}

/// Ricorda il risultato di un calcolo lento per ogni file.
fn cached<T: Clone>(cache: &Mutex<HashMap<Key, T>>, path: &Path, compute: impl FnOnce() -> T) -> T {
    let Some(key) = key_of(path) else { return compute() };
    if let Some(v) = cache.lock().ok().and_then(|c| c.get(&key).cloned()) {
        return v;
    }
    let value = compute();
    if let Ok(mut c) = cache.lock() {
        c.insert(key, value.clone());
    }
    value
}

pub fn list(game_dir: &Path, kind: &str) -> Vec<Item> {
    static METAS: OnceLock<Mutex<HashMap<Key, Meta>>> = OnceLock::new();
    let mut items: Vec<Item> = std::fs::read_dir(game_dir.join(folder_for(kind)))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let file = entry.file_name().to_string_lossy().to_string();
            let base = file.strip_suffix(".disabled").unwrap_or(&file).to_string();
            let wanted = match kind {
                "mod" | "plugin" => path.is_file() && is_mod_file(&base),
                _ => file != PACK_DIR && (path.is_dir() || base.to_lowercase().ends_with(".zip")),
            };
            if !wanted {
                return None;
            }
            let meta = cached(METAS.get_or_init(Mutex::default), &path, || read_meta(&path, kind));
            Some(Item {
                name: if meta.name.is_empty() { pretty_name(&base) } else { meta.name },
                version: meta.version,
                description: meta.description,
                icon: meta.icon.is_some(),
                enabled: base == file,
                loaders: meta.loaders,
                size: entry.metadata().map(|m| if m.is_file() { m.len() } else { 0 }).unwrap_or(0),
                file,
            })
        })
        .collect();
    items.sort_by_key(|i| i.name.to_lowercase());
    items
}

/// "sodium-fabric-0.9.3+mc26.3.jar" -> "sodium fabric 0.9.3+mc26.3"
fn pretty_name(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    stem.replace(['_', '-'], " ")
}

pub fn read_inside(path: &Path, name: &str, limit: u64) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    if path.is_dir() {
        std::fs::File::open(path.join(name)).ok()?.take(limit).read_to_end(&mut data).ok()?;
    } else {
        let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
        let mut zip = zip::ZipArchive::new(file).ok()?;
        zip.by_name(name).ok()?.take(limit).read_to_end(&mut data).ok()?;
    }
    Some(data)
}

fn read_meta(path: &Path, kind: &str) -> Meta {
    if !is_mod_kind(kind) {
        let icon = read_inside(path, "pack.png", 16).map(|_| "pack.png".to_string());
        return Meta { icon, ..Meta::default() };
    }
    read_mod(path).unwrap_or_default()
}

/// Per quali caricatori è una mod, guardando dentro il file.
pub fn mod_loaders(path: &Path) -> Vec<Loader> {
    read_mod(path).map(|m| m.loaders).unwrap_or_default()
}

/// Una mod che dice da sola di servire solo a chi gioca.
pub fn is_client_only(path: &Path) -> bool {
    let text = |name: &str| read_inside(path, name, 1 << 20).map(|d| String::from_utf8_lossy(&d).to_string());
    let fabric = text("fabric.mod.json").and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    fabric.is_some_and(|j| j["environment"].as_str() == Some("client"))
        || ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"]
            .iter()
            .filter_map(|n| text(n))
            .any(|t| t.lines().any(|l| l.replace(' ', "").starts_with("clientSideOnly=true")))
}

/// Ogni caricatore ha la sua carta d'identità per le mod; un file può averne più d'una.
fn read_mod(path: &Path) -> Option<Meta> {
    let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let mut zip = zip::ZipArchive::new(file).ok()?;
    let mut read = |name: &str| {
        let mut data = Vec::new();
        zip.by_name(name).ok()?.take(1 << 20).read_to_end(&mut data).ok()?;
        Some(String::from_utf8_lossy(&data).to_string())
    };
    let manifest = read("META-INF/MANIFEST.MF").unwrap_or_default();
    let mut found: Vec<Meta> = Vec::new();
    if let Some(text) = read("fabric.mod.json") {
        found.push(Meta { loaders: vec![Loader::Fabric], ..from_json(&text, |j| j) });
    }
    if let Some(text) = read("quilt.mod.json") {
        let meta = from_json(&text, |j| {
            let mut own = j["quilt_loader"]["metadata"].clone();
            own["version"] = j["quilt_loader"]["version"].clone();
            own
        });
        found.push(Meta { loaders: vec![Loader::Quilt], ..meta });
    }
    if let Some(text) = read("META-INF/neoforge.mods.toml") {
        found.push(Meta { loaders: vec![Loader::NeoForge], ..from_toml(&text, &manifest) });
    }
    if let Some(text) = read("META-INF/mods.toml") {
        // Fino alla 1.20.4 NeoForge usava lo stesso file di Forge: lo dicono le dipendenze.
        let needs = |id: &str| text.contains(&format!("\"{}\"", id));
        let mut loaders = Vec::new();
        if needs("neoforge") {
            loaders.push(Loader::NeoForge);
        }
        if loaders.is_empty() || needs("forge") {
            loaders.push(Loader::Forge);
        }
        found.push(Meta { loaders, ..from_toml(&text, &manifest) });
    }
    if let Some(text) = read("mcmod.info") {
        let meta = from_json(&text, |j| if j.is_array() { j[0].clone() } else { j["modList"][0].clone() });
        found.push(Meta { loaders: vec![Loader::Forge], ..meta });
    } else if found.is_empty() && ["FMLCorePlugin", "TweakClass"].iter().any(|k| manifest_value(&manifest, k).is_some()) {
        found.push(Meta { loaders: vec![Loader::Forge], ..Meta::default() }); // come OptiFine
    }

    if found.is_empty() {
        if let Some(text) = read("paper-plugin.yml").or_else(|| read("plugin.yml")) {
            found.push(Meta { loaders: vec![Loader::Paper], ..from_plugin(&text) });
        }
    }

    let mut loaders: Vec<Loader> = Vec::new();
    for l in found.iter().flat_map(|m| m.loaders.iter().copied()) {
        if !loaders.contains(&l) {
            loaders.push(l);
        }
    }
    let first = found.into_iter().max_by_key(|m| !m.name.is_empty())?;
    Some(Meta { loaders, ..first })
}

/// Certe mod vanno a capo dentro i testi, che in JSON non si può: rimediamo.
pub fn loose_json(text: &str) -> Option<serde_json::Value> {
    let text: String = text.trim_start_matches('\u{feff}').chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    serde_json::from_str(&text).ok()
}

fn from_json(text: &str, pick: impl Fn(serde_json::Value) -> serde_json::Value) -> Meta {
    let Some(json) = loose_json(text).map(pick) else { return Meta::default() };
    let string = |key: &str| known(json[key].as_str().unwrap_or_default());
    let icon = match &json["icon"] {
        serde_json::Value::String(s) => Some(s.clone()),
        // Più misure: la più grande.
        serde_json::Value::Object(sizes) => sizes
            .iter()
            .max_by_key(|(size, _)| size.parse::<u32>().unwrap_or(0))
            .and_then(|(_, v)| v.as_str().map(String::from)),
        _ => json["logoFile"].as_str().map(String::from),
    };
    Meta {
        name: string("name"),
        version: string("version"),
        description: string("description"),
        icon: icon.and_then(clean_icon),
        loaders: Vec::new(),
    }
}

fn from_toml(text: &str, manifest: &str) -> Meta {
    let fields = toml_fields(text);
    let get = |key: &str| known(fields.get(key).map(String::as_str).unwrap_or_default());
    let version = match get("version") {
        // Spesso c'è scritto solo "guarda nel manifesto".
        v if v.is_empty() => manifest_value(manifest, "Implementation-Version").map(|v| known(&v)).unwrap_or_default(),
        v => v,
    };
    Meta {
        name: get("displayName"),
        version,
        description: get("description"),
        icon: fields.get("logoFile").cloned().and_then(clean_icon),
        loaders: Vec::new(),
    }
}

/// I plugin si presentano con righe tipo `name: EssentialsX`.
fn from_plugin(text: &str) -> Meta {
    let field = |key: &str| {
        let line = text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':'));
        known(line.unwrap_or_default().trim().trim_matches(['"', '\'']))
    };
    Meta { name: field("name"), version: field("version"), description: field("description"), ..Meta::default() }
}

/// Un testo pulito; vuoto se è rimasto un segnaposto come `${version}`.
fn known(text: &str) -> String {
    if text.contains("${") || text.contains("@VERSION@") {
        return String::new();
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_icon(path: String) -> Option<String> {
    let clean = path.trim().trim_start_matches("./").trim_start_matches('/').to_string();
    (!clean.is_empty()).then_some(clean)
}

/// I campi della prima mod in un mods.toml: solo testi semplici, non serve altro.
fn toml_fields(text: &str) -> HashMap<String, String> {
    let mut fields = HashMap::new();
    let mut in_mod = false;
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if line.starts_with('[') {
            if in_mod {
                break;
            }
            in_mod = line.replace(' ', "").starts_with("[[mods]]");
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| !line.starts_with('#')) else { continue };
        let value = value.trim();
        let quote = ["'''", "\"\"\"", "'", "\""].into_iter().find(|q| value.starts_with(q));
        let Some(quote) = quote else { continue };
        let mut body = value[quote.len()..].to_string();
        while quote.len() == 3 && !body.contains(quote) {
            let Some(next) = lines.next() else { break };
            body.push('\n');
            body.push_str(next);
        }
        let end = body.find(quote).unwrap_or(body.len());
        let clean = body[..end].replace("\\n", " ").replace("\\\"", "\"");
        fields.insert(key.trim().trim_matches('"').to_string(), clean);
    }
    fields
}

/// Il caricatore adatto alle mod già nella cartella di un'isola.
pub fn wanted_loader(game_dir: &Path, game_version: &str) -> Loader {
    let mods: Vec<_> = list(game_dir, "mod").into_iter().filter(|m| m.enabled).map(|m| m.loaders).collect();
    best_loader(&mods, game_version)
}

/// Il caricatore che fa funzionare più mod fra quelle date (vanilla se nessuna).
pub fn best_loader(mods: &[Vec<Loader>], game_version: &str) -> Loader {
    let score = |l: Loader| {
        let runs = l.runs(game_version);
        let works = mods.iter().filter(|m| m.iter().any(|x| runs.contains(x))).count();
        (works, mods.iter().filter(|m| m.contains(&l)).count())
    };
    let mut best = (Loader::Vanilla, (0, 0));
    for l in Loader::ALL {
        if score(l) > best.1 {
            best = (l, score(l));
        }
    }
    best.0
}

pub fn icon(game_dir: &Path, kind: &str, file: &str) -> Option<Vec<u8>> {
    let file = utils::bare_file_name(file).ok()?;
    let path = game_dir.join(folder_for(kind)).join(file);
    let name = read_meta(&path, kind).icon?;
    if name.split(['/', '\\']).any(|p| p == "..") {
        return None;
    }
    read_inside(&path, &name, MAX_ICON)
}

/// Impronte dei file di una cartella: impronta -> nome.
pub async fn hashes(dir: &Path) -> HashMap<String, String> {
    static HASHES: OnceLock<Mutex<HashMap<Key, String>>> = OnceLock::new();
    let dir = dir.to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_file())
            .filter_map(|e| {
                let path = e.path();
                let hash = cached(HASHES.get_or_init(Mutex::default), &path, || file_sha1(&path).unwrap_or_default());
                (!hash.is_empty()).then(|| (hash, e.file_name().to_string_lossy().to_string()))
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// Accende o spegne una mod rinominandola in ".disabled". Restituisce il nuovo nome.
pub fn toggle(game_dir: &Path, kind: &str, file: &str) -> Result<String, String> {
    let file = utils::bare_file_name(file)?;
    let dir = game_dir.join(folder_for(kind));
    if !dir.join(&file).exists() {
        return Err("File non trovato".to_string());
    }
    let renamed = match file.strip_suffix(".disabled") {
        Some(on) => on.to_string(),
        None => format!("{}.disabled", file),
    };
    if dir.join(&renamed).exists() {
        return Err(format!("Esiste già un file chiamato {}", renamed));
    }
    std::fs::rename(dir.join(&file), dir.join(&renamed))
        .map_err(|e| format!("Impossibile modificare la mod (il gioco è aperto?): {}", e))?;
    Ok(renamed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_mod_details_and_toggles() {
        let dir = std::env::temp_dir().join(format!("novacraft-content-{}", std::process::id()));
        let mods = dir.join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(mods.join("bella-1.0.jar")).unwrap());
        let opt = zip::write::SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", opt).unwrap();
        // Con un a capo vero dentro il testo, come fanno certe mod
        zip.write_all(b"{\"name\":\"Bella Mod\",\"version\":\"1.0\",\"description\":\"Riga\nuno\",\"icon\":{\"16\":\"a.png\",\"128\":\"assets/b.png\"}}").unwrap();
        zip.start_file("assets/b.png", opt).unwrap();
        zip.write_all(b"PNG").unwrap();
        zip.finish().unwrap();
        std::fs::write(mods.join("rotta.jar"), b"non e' uno zip").unwrap();
        std::fs::write(mods.join("leggimi.txt"), b"x").unwrap();

        let items = list(&dir, "mod");
        assert_eq!(items.len(), 2);
        assert_eq!((items[0].name.as_str(), items[0].description.as_str()), ("Bella Mod", "Riga uno"));
        assert!(items[0].icon && items[0].enabled);
        assert_eq!(items[1].name, "rotta");
        assert_eq!(items[0].loaders, [Loader::Fabric]);
        assert!(items[1].loaders.is_empty());
        assert_eq!(icon(&dir, "mod", "bella-1.0.jar").unwrap(), b"PNG");
        assert!(icon(&dir, "mod", "../mods/bella-1.0.jar").is_none());

        assert_eq!(toggle(&dir, "mod", "bella-1.0.jar").unwrap(), "bella-1.0.jar.disabled");
        let off = list(&dir, "mod");
        assert!(!off[0].enabled && off[0].name == "Bella Mod");
        assert_eq!(toggle(&dir, "mod", "bella-1.0.jar.disabled").unwrap(), "bella-1.0.jar");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_forge_mods() {
        let toml = r#"
modLoader="javafml" # commento
logoFile = "logo.png"
[[mods]]
modId="jei"
version="${file.jarVersion}"
displayName="Just Enough Items" #obbligatorio
description='''
Ricette e
oggetti
'''
[[dependencies.jei]]
modId="forge"
displayName="non questo"
"#;
        let meta = from_toml(toml, "Implementation-Version: 15.2.0\n");
        assert_eq!((meta.name.as_str(), meta.version.as_str()), ("Just Enough Items", "15.2.0"));
        assert_eq!((meta.description.as_str(), meta.icon.as_deref()), ("Ricette e oggetti", Some("logo.png")));

        let old = from_json(r#"{"modListVersion":2,"modList":[{"name":"Vecchia","version":"${version}","logoFile":""}]}"#, |j| j["modList"][0].clone());
        assert_eq!((old.name.as_str(), old.version.as_str(), old.icon), ("Vecchia", "", None));
    }

    #[test]
    fn reads_plugins() {
        let meta = from_plugin("name: EssentialsX\nversion: '2.21'\ncommands:\n  name: no\ndescription: \"Comandi utili\"\n");
        assert_eq!((meta.name.as_str(), meta.version.as_str(), meta.description.as_str()), ("EssentialsX", "2.21", "Comandi utili"));
    }

    #[test]
    fn picks_the_loader_that_runs_most_mods() {
        use Loader::*;
        assert_eq!(best_loader(&[vec![Forge]], "1.20.1"), Forge);
        assert_eq!(best_loader(&[vec![Fabric, NeoForge]], "1.21.1"), Fabric);
        assert_eq!(best_loader(&[vec![Fabric, NeoForge], vec![NeoForge]], "1.21.1"), NeoForge);
        assert_eq!(best_loader(&[vec![Quilt], vec![Fabric]], "1.20.1"), Quilt);
        assert_eq!(best_loader(&[vec![]], "1.20.1"), Vanilla);
    }
}
