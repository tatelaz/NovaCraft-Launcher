//! Suoni, lingue e texture di Minecraft: migliaia di file identificati dalla loro impronta.

use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::downloader::{download_file, DownloadItem};
use super::launch::AssetIndexInfo;

#[derive(Deserialize)]
pub struct AssetIndex {
    pub objects: HashMap<String, AssetObject>,
    /// 1.6 – 1.7.2: il gioco legge i file per nome da assets/virtual/<id>/.
    #[serde(rename = "virtual", default)]
    pub is_virtual: bool,
    /// Prima della 1.6: il gioco legge da <cartella di gioco>/resources/.
    #[serde(default)]
    pub map_to_resources: bool,
}

#[derive(Deserialize)]
pub struct AssetObject {
    pub hash: String,
    pub size: Option<u64>,
}

const ASSET_BASE_URL: &str = "https://resources.download.minecraft.net";

/// L'elenco dei file necessari (scarica solo l'indice, se manca).
pub async fn plan(index: &AssetIndexInfo, base_dir: &Path) -> Result<Vec<DownloadItem>, String> {
    let assets_dir = base_dir.join("assets");
    let index_path = assets_dir.join("indexes").join(format!("{}.json", index.id));
    if let Err(e) = download_file(&index.url, &index_path, index.sha1.as_deref()).await {
        // Senza internet ma con un indice già presente si va avanti con quello.
        if !index_path.exists() {
            return Err(e);
        }
        eprintln!("[NovaCraft] Uso l'indice risorse già presente: {}", e);
    }

    let text = std::fs::read_to_string(&index_path)
        .map_err(|e| format!("Impossibile leggere l'indice delle risorse: {}", e))?;
    let parsed: AssetIndex =
        serde_json::from_str(&text).map_err(|e| format!("Indice delle risorse non valido: {}", e))?;

    let objects = assets_dir.join("objects");
    Ok(parsed
        .objects
        .into_values()
        .filter(|o| o.hash.len() > 2 && o.hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|o| {
            let prefix = &o.hash[..2];
            DownloadItem {
                url: format!("{}/{}/{}", ASSET_BASE_URL, prefix, o.hash),
                path: objects.join(prefix).join(&o.hash),
                size: o.size,
                sha1: Some(o.hash),
            }
        })
        .collect())
}

/// Le versioni antichissime (fino alla 1.7.2) leggono suoni e texture per *nome*
/// e non per impronta. Li copia dove se li aspettano e restituisce la cartella
/// da passare come `${game_assets}`. `None` per le versioni moderne.
pub fn prepare_legacy_assets(base_dir: &Path, index_id: &str, game_dir: &Path) -> Option<PathBuf> {
    let assets_dir = base_dir.join("assets");
    let index_path = assets_dir.join("indexes").join(format!("{}.json", index_id));
    let text = std::fs::read_to_string(&index_path).ok()?;
    let index: AssetIndex = serde_json::from_str(&text).ok()?;
    if !index.is_virtual && !index.map_to_resources {
        return None;
    }

    let target = if index.map_to_resources {
        game_dir.join("resources")
    } else {
        assets_dir.join("virtual").join(index_id)
    };

    for (name, obj) in &index.objects {
        // I nomi arrivano da Mojang, ma non devono mai uscire dalla cartella.
        if name.split(['/', '\\']).any(|part| part == "..") || obj.hash.len() < 2 {
            continue;
        }
        let src = assets_dir.join("objects").join(&obj.hash[..2]).join(&obj.hash);
        let dst = target.join(name);
        if dst.exists() || !src.exists() {
            continue;
        }
        if let Some(parent) = dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::copy(&src, &dst);
    }

    Some(target)
}
