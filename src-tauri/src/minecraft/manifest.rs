//! L'elenco delle versioni di Minecraft pubblicato da Mojang.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;

use super::downloader::{self, http_client};
use crate::utils;

#[derive(Deserialize, Clone)]
pub struct VersionEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub sha1: Option<String>,
    #[serde(rename = "releaseTime", default)]
    pub time: String,
}

#[derive(Deserialize)]
struct VersionManifest {
    versions: Vec<VersionEntry>,
}

/// Una riga dell'elenco versioni mostrato dal launcher.
#[derive(Serialize)]
pub struct VersionInfo {
    pub id: String,
    /// "release", "snapshot", "old_beta" o "old_alpha".
    pub kind: String,
    pub time: String,
    pub installed: bool,
}

const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

fn cache_path() -> PathBuf {
    utils::get_novacraft_dir().join("versions").join("version_manifest_v2.json")
}

fn cached() -> Option<Vec<VersionEntry>> {
    let text = std::fs::read_to_string(cache_path()).ok()?;
    serde_json::from_str::<VersionManifest>(&text).ok().map(|m| m.versions)
}

/// L'elenco delle versioni. Con `refresh` lo chiede a Mojang; altrimenti usa
/// subito la copia salvata, così il launcher si apre all'istante. Senza internet
/// si ripiega sulla copia, e se non c'è nemmeno quella sulle versioni installate.
pub async fn fetch(refresh: bool) -> Result<Vec<VersionEntry>, String> {
    if !refresh {
        if let Some(list) = cached() {
            return Ok(list);
        }
    }
    match fetch_online().await {
        Ok(text) => {
            let manifest: VersionManifest =
                serde_json::from_str(&text).map_err(|e| format!("Lista versioni di Mojang non valida: {}", e))?;
            let _ = downloader::write_atomic(&cache_path(), text.as_bytes());
            Ok(manifest.versions)
        }
        Err(online_err) => {
            let list = cached().unwrap_or_else(installed_entries);
            if list.is_empty() {
                Err(online_err)
            } else {
                Ok(list)
            }
        }
    }
}

async fn fetch_online() -> Result<String, String> {
    let response = http_client()
        .get(MANIFEST_URL)
        .send()
        .await
        .map_err(|e| format!("Impossibile scaricare la lista versioni: {}", e))?;
    if !response.status().is_success() {
        return Err(format!("Lista versioni: HTTP {}", response.status()));
    }
    response
        .text()
        .await
        .map_err(|e| format!("Impossibile leggere la lista versioni: {}", e))
}

/// Trova una versione, chiedendo a Mojang se la copia salvata è troppo vecchia per conoscerla.
pub async fn find(id: &str) -> Result<VersionEntry, String> {
    for refresh in [false, true] {
        if let Some(entry) = fetch(refresh).await?.into_iter().find(|v| v.id == id && !v.url.is_empty()) {
            return Ok(entry);
        }
    }
    Err(format!("La versione {} non esiste nella lista di Mojang", id))
}

pub async fn list(refresh: bool) -> Result<Vec<VersionInfo>, String> {
    let entries = fetch(refresh).await?;
    let installed: HashSet<String> = installed_ids().into_iter().collect();
    Ok(entries
        .into_iter()
        .map(|v| VersionInfo {
            installed: installed.contains(&v.id),
            id: v.id,
            kind: v.kind,
            time: v.time,
        })
        .collect())
}

/// Le versioni già scaricate (quelle col file del gioco).
pub fn installed_ids() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(utils::get_novacraft_dir().join("versions")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| {
            let dir = utils::get_novacraft_dir().join("versions").join(name);
            dir.join(format!("{}.jar", name)).exists() && dir.join(format!("{}.json", name)).exists()
        })
        .collect()
}

/// Senza internet e senza copia dell'elenco: ricostruiscilo da ciò che è installato.
fn installed_entries() -> Vec<VersionEntry> {
    let versions_dir = utils::get_novacraft_dir().join("versions");
    let mut found: Vec<VersionEntry> = installed_ids()
        .into_iter()
        .filter_map(|id| {
            let text = std::fs::read_to_string(versions_dir.join(&id).join(format!("{}.json", id))).ok()?;
            let json: serde_json::Value = serde_json::from_str(&text).ok()?;
            Some(VersionEntry {
                kind: json["type"].as_str().unwrap_or("release").to_string(),
                time: json["releaseTime"].as_str().unwrap_or_default().to_string(),
                url: String::new(),
                sha1: None,
                id,
            })
        })
        .collect();
    found.sort_by(|a, b| b.time.cmp(&a.time));
    found
}
