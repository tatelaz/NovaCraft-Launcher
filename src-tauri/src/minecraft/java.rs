//! Il Java giusto per ogni versione di Minecraft, scaricato da solo se manca.

use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use super::downloader::{self, http_client, TempFile, Tracker};
use super::launch::VersionJson;
use crate::utils;

/// La versione di Java che serve (Mojang la dichiara; le più vecchie vogliono la 8).
pub fn required_major(version_json: &VersionJson) -> u32 {
    version_json
        .java_version
        .as_ref()
        .and_then(|j| j.major_version)
        .unwrap_or(8)
}

/// La versione di Java davvero distribuita da Adoptium che copre quella richiesta.
fn adoptium_version(required: u32) -> u32 {
    match required {
        0..=8 => 8,
        9..=17 => 17,
        18..=21 => 21,
        other => other,
    }
}

/// Un Java `found` va bene per un gioco che vuole `required`?
/// I Minecraft vecchi vogliono proprio la 8; quelli moderni accettano anche i più nuovi.
fn is_compatible(found: u32, required: u32) -> bool {
    if required <= 8 {
        found == 8
    } else {
        found >= required
    }
}

/// Il Java da usare, se è già sul computer: prima quelli scaricati da
/// NovaCraft, poi quelli installati dall'utente. Con `exact` uno più nuovo non va bene.
pub async fn find(required: u32, exact: bool) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(p) = find_managed_java(adoptium_version(required)) {
            return Some(p);
        }
        let mut known = KnownJava::load();
        let found = utils::find_java_candidates()
            .into_iter()
            .find(|p| {
                known.major(p).is_some_and(|m| if exact { m == adoptium_version(required) } else { is_compatible(m, required) })
            });
        known.save();
        found
    })
    .await
    .ok()
    .flatten()
}

/// Il Java giusto, scaricandolo se manca.
pub async fn ensure(required: u32, exact: bool, tracker: &Arc<Tracker>) -> Result<String, String> {
    match find(required, exact).await {
        Some(java) => Ok(java),
        None => request(required, tracker).await?.install(tracker).await,
    }
}

/// Chiedere la versione a ogni Java del PC costa: ci ricordiamo la risposta
/// finché il file non cambia.
struct KnownJava {
    entries: HashMap<String, (u64, Option<u32>)>,
    dirty: bool,
}

impl KnownJava {
    fn path() -> PathBuf {
        utils::cache_dir().join("java.json")
    }

    fn load() -> KnownJava {
        let entries = std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        KnownJava { entries, dirty: false }
    }

    fn major(&mut self, path: &str) -> Option<u32> {
        let stamp = std::fs::metadata(path).map(|m| utils::modified_ms(&m)).unwrap_or(0);
        if let Some((seen, major)) = self.entries.get(path) {
            if *seen == stamp {
                return *major;
            }
        }
        let major = system_java_major(path);
        self.entries.insert(path.to_string(), (stamp, major));
        self.dirty = true;
        major
    }

    fn save(&self) {
        if self.dirty {
            if let Ok(text) = serde_json::to_string(&self.entries) {
                let _ = downloader::write_atomic(&Self::path(), text.as_bytes());
            }
        }
    }
}

/// Quello che le Impostazioni mostrano su Java.
#[derive(Serialize)]
pub struct JavaStatus {
    /// Versioni già scaricate da NovaCraft, es. [8, 21].
    pub managed: Vec<u32>,
    /// Versioni trovate sul computer.
    pub system: Vec<u32>,
}

pub fn java_status() -> JavaStatus {
    let mut known = KnownJava::load();
    let mut system: Vec<u32> = utils::find_java_candidates().iter().filter_map(|p| known.major(p)).collect();
    known.save();
    system.sort_unstable();
    system.dedup();

    let mut managed: Vec<u32> = std::fs::read_dir(utils::get_novacraft_dir().join("runtimes"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| find_java_binary(&e.path()).is_some())
        .filter_map(|e| e.file_name().to_string_lossy().strip_prefix("java-")?.parse().ok())
        .collect();
    managed.sort_unstable();
    JavaStatus { managed, system }
}

fn managed_dir(target: u32) -> PathBuf {
    utils::get_novacraft_dir()
        .join("runtimes")
        .join(format!("java-{}", target))
}

/// Cerca l'eseguibile in un Java già scaricato da NovaCraft.
fn find_managed_java(target: u32) -> Option<String> {
    let runtime_dir = managed_dir(target);
    if !runtime_dir.exists() {
        return None;
    }
    find_java_binary(&runtime_dir)
}

/// Cerca l'eseguibile di Java in una cartella e nelle sue sottocartelle
/// (`bin/javaw.exe` su Windows, `bin/java` altrove).
fn find_java_binary(dir: &Path) -> Option<String> {
    let wanted = if cfg!(windows) { "javaw.exe" } else { "java" };
    let entries = std::fs::read_dir(dir).ok()?;
    let mut sub_dirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            sub_dirs.push(path);
        } else if path.file_name().and_then(|n| n.to_str()) == Some(wanted)
            && path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some("bin")
        {
            return Some(path.to_string_lossy().to_string());
        }
    }
    sub_dirs.iter().find_map(|d| find_java_binary(d))
}

/// Esegue `java -version` e ne ricava il numero di versione.
fn system_java_major(java_path: &str) -> Option<u32> {
    // Su Windows java.exe (non javaw) scrive la versione dove possiamo leggerla.
    let java_exe = if cfg!(windows) {
        java_path.replace("javaw.exe", "java.exe")
    } else {
        java_path.to_string()
    };

    let mut cmd = std::process::Command::new(&java_exe);
    cmd.arg("-version");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: nessuna finestra nera che lampeggia

    let output = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&output.stderr);
    parse_java_major(&text)
}

/// Ricava la versione dal testo di `-version`: `"1.8.0_401"` -> 8, `"21.0.10"` -> 21.
fn parse_java_major(text: &str) -> Option<u32> {
    let start = text.find('"')?;
    let rest = &text[start + 1..];
    let end = rest.find('"')?;
    let ver = &rest[..end];

    let mut parts = ver.split(['.', '-', '+', '_']);
    let first = parts.next()?;
    if first == "1" {
        parts.next()?.parse::<u32>().ok()
    } else {
        first.parse::<u32>().ok()
    }
}

/// Sistema e processore, coi nomi che usa Adoptium.
fn adoptium_platform() -> (&'static str, &'static str) {
    let os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x64" };
    (os, arch)
}

/// Un Java in arrivo: la richiesta è già partita, quindi sappiamo quanto pesa
/// e la barra di avanzamento può tenerne conto da subito.
pub struct JavaDownload {
    target: u32,
    response: reqwest::Response,
}

/// Chiede ad Adoptium il Java giusto (prima la versione ridotta, poi quella completa).
pub async fn request(required: u32, tracker: &Tracker) -> Result<JavaDownload, String> {
    let target = adoptium_version(required);
    let (os, arch) = adoptium_platform();
    let mut attempts = vec![(arch, "jre"), (arch, "jdk")];
    // Sui Mac con Apple Silicon il vecchio Java 8 esiste solo per Intel (gira con Rosetta).
    if arch == "aarch64" && os == "mac" {
        attempts.extend([("x64", "jre"), ("x64", "jdk")]);
    }

    let mut last_status = String::new();
    for (arch, image) in attempts {
        let url = format!(
            "https://api.adoptium.net/v3/binary/latest/{}/ga/{}/{}/{}/hotspot/normal/eclipse",
            target, os, arch, image
        );
        let response = http_client()
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Download fallito (Java {}): {}", target, e))?;
        if response.status().is_success() {
            tracker.expect(response.content_length().unwrap_or(0));
            return Ok(JavaDownload { target, response });
        }
        last_status = response.status().to_string();
    }
    Err(format!("Nessun Java {} disponibile su Adoptium (HTTP {})", target, last_status))
}

impl JavaDownload {
    /// Scarica su disco (non in memoria: sono ~50 MB), estrae e mette al suo posto.
    pub async fn install(mut self, tracker: &Arc<Tracker>) -> Result<String, String> {
        let temp = TempFile::new()?;
        let disk = |e: std::io::Error| format!("Impossibile salvare Java: {}", e);
        let mut file = tokio::fs::File::create(&temp.0).await.map_err(disk)?;
        while let Some(chunk) = self
            .response
            .chunk()
            .await
            .map_err(|e| format!("Download interrotto (Java): {}", e))?
        {
            tracker.add(chunk.len() as u64);
            file.write_all(&chunk).await.map_err(disk)?;
        }
        file.flush().await.map_err(disk)?;
        drop(file);

        let target = self.target;
        tauri::async_runtime::spawn_blocking(move || {
            // Si estrae a parte e si sposta solo alla fine: un'interruzione non
            // lascia mai un Java a metà.
            let final_dir = managed_dir(target);
            let tmp_dir = final_dir.with_file_name(format!("java-{}.tmp", target));
            let _ = std::fs::remove_dir_all(&tmp_dir);
            std::fs::create_dir_all(&tmp_dir).map_err(disk)?;
            if let Err(e) = extract_archive(&temp.0, &tmp_dir) {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Err(e);
            }
            let _ = std::fs::remove_dir_all(&final_dir);
            std::fs::rename(&tmp_dir, &final_dir).map_err(disk)?;
            find_managed_java(target).ok_or_else(|| "Java scaricato ma non utilizzabile".to_string())
        })
        .await
        .map_err(|e| format!("Errore nell'estrazione di Java: {}", e))?
    }
}

/// Adoptium distribuisce .zip per Windows e .tar.gz per Mac e Linux.
fn extract_archive(archive: &Path, dest: &Path) -> Result<(), String> {
    use std::io::{BufReader, Read, Seek};
    let fail = |e: &dyn std::fmt::Display| format!("Errore nell'estrazione di Java: {}", e);
    let mut file = std::fs::File::open(archive).map_err(|e| fail(&e))?;
    let mut magic = [0u8; 2];
    file.read_exact(&mut magic).map_err(|e| fail(&e))?;
    file.rewind().map_err(|e| fail(&e))?;
    let reader = BufReader::new(file);
    if magic == [0x1f, 0x8b] {
        tar::Archive::new(flate2::read::GzDecoder::new(reader))
            .unpack(dest)
            .map_err(|e| fail(&e))
    } else {
        zip::ZipArchive::new(reader)
            .map_err(|e| fail(&e))?
            .extract(dest)
            .map_err(|e| fail(&e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_java_versions() {
        assert_eq!(parse_java_major(r#"java version "1.8.0_401""#), Some(8));
        assert_eq!(parse_java_major(r#"openjdk version "21.0.10" 2026-01-20"#), Some(21));
        assert_eq!(parse_java_major(r#"openjdk version "25" 2025-09-16"#), Some(25));
        assert_eq!(parse_java_major(r#"openjdk version "17-ea""#), Some(17));
        assert_eq!(parse_java_major("garbage"), None);
    }

    #[test]
    fn java_compatibility() {
        assert!(is_compatible(8, 8));
        assert!(!is_compatible(17, 8));
        assert!(is_compatible(21, 17));
        assert!(!is_compatible(17, 21));
    }
}
