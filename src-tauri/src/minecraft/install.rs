//! Prepara un'isola per giocare: controlla cosa c'è già e scarica solo quello che manca.
//!
//! Se è tutto a posto non serve nemmeno internet e ci vuole una frazione di
//! secondo; con `thorough` ogni file viene ricontrollato a fondo (il pulsante "Ripara").

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::downloader::{self, DownloadItem, Tracker};
use super::launch::VersionJson;
use super::libraries::{get_native_libraries, get_required_libraries, LibraryArtifact};
use super::{assets, java, loader, manifest, natives};
use crate::store::Profile;
use crate::utils;

/// Tutto pronto per lanciare il gioco.
pub struct Ready {
    pub vanilla: VersionJson,
    /// Il caricatore di mod, se si gioca con le mod.
    pub loader: Option<VersionJson>,
    pub java: String,
}

fn item((artifact, path): (LibraryArtifact, PathBuf)) -> DownloadItem {
    DownloadItem { url: artifact.url, path, sha1: Some(artifact.sha1), size: artifact.size }
}

pub async fn prepare(profile: &Profile, tracker: &Arc<Tracker>, thorough: bool) -> Result<Ready, String> {
    let base = utils::get_novacraft_dir();
    if profile.version.is_empty() {
        return Err("Scegli prima una versione di Minecraft per quest'isola".to_string());
    }
    let vanilla = version_json(&base, &profile.version, thorough).await?;

    // 1. L'elenco completo dei file necessari.
    let mut items: Vec<DownloadItem> = Vec::new();
    let version_dir = base.join("versions").join(&vanilla.id);
    if let Some(d) = &vanilla.downloads {
        items.push(DownloadItem {
            url: d.client.url.clone(),
            path: version_dir.join(format!("{}.jar", vanilla.id)),
            sha1: Some(d.client.sha1.clone()),
            size: d.client.size,
        });
    }
    items.extend(vanilla.log_config(&base));
    items.extend(get_required_libraries(&vanilla.libraries, &base).into_iter().map(item));
    let native_items: Vec<DownloadItem> =
        get_native_libraries(&vanilla.libraries, &base).into_iter().map(item).collect();
    let native_paths: Vec<PathBuf> = native_items.iter().map(|i| i.path.clone()).collect();
    items.extend(native_items);
    if let Some(index) = &vanilla.asset_index {
        items.extend(assets::plan(index, &base).await?);
    }
    let loader_plan = loader::plan(profile, thorough).await?;
    if let Some(plan) = &loader_plan {
        items.extend(plan.items.iter().cloned());
    }

    // 2. Cosa manca davvero? Java compreso.
    let missing = downloader::missing(items, thorough).await;
    let java_major = java::required_major(&vanilla);
    let java_ready = java::find(java_major, profile.loader().needs_exact_java()).await;
    let java_download = match &java_ready {
        Some(_) => None,
        None => Some(java::request(java_major, tracker).await?),
    };

    // 3. Scarica tutto insieme, con un solo contatore.
    let natives_dir = version_dir.join("natives");
    let must_extract = !native_paths.is_empty()
        && (thorough || is_empty_dir(&natives_dir) || missing.iter().any(|i| native_paths.contains(&i.path)));
    if !missing.is_empty() || java_download.is_some() {
        tracker.phase("download");
    }
    let (_, downloaded_java) = tokio::try_join!(downloader::download_all(missing, tracker), async {
        match java_download {
            Some(d) => d.install(tracker).await.map(Some),
            None => Ok(None),
        }
    })?;
    let java = java_ready.or(downloaded_java).ok_or("Java non trovato")?;

    // 4. Ultimi ritocchi. Forge e NeoForge la prima volta hanno bisogno di qualche secondo in più.
    tracker.phase(if loader_plan.as_ref().is_some_and(|p| p.has_steps()) { "loader" } else { "finish" });
    if must_extract {
        tauri::async_runtime::spawn_blocking(move || natives::extract_natives(&native_paths, &natives_dir))
            .await
            .map_err(|e| e.to_string())??;
    } else {
        let _ = std::fs::create_dir_all(&natives_dir);
    }
    let loader = match loader_plan {
        Some(plan) => {
            let done = plan.finish(&java, &version_dir.join(format!("{}.jar", vanilla.id))).await;
            Some(done.or_else(|e| if thorough { Err(e) } else { loader::fallback(profile).ok_or(e) })?)
        }
        None => None,
    };
    tracker.phase("finish");
    Ok(Ready { vanilla, loader, java })
}

/// Il file che descrive la versione: quello sul disco se c'è, altrimenti da Mojang.
pub async fn version_json(base: &Path, id: &str, refresh: bool) -> Result<VersionJson, String> {
    let id = utils::bare_file_name(id)?;
    if !refresh {
        if let Ok(json) = VersionJson::load(base, &id) {
            return Ok(json);
        }
    }
    let path = VersionJson::path(base, &id);
    let fetched = async {
        let entry = manifest::find(&id).await?;
        downloader::download_file(&entry.url, &path, entry.sha1.as_deref()).await
    }
    .await;
    match (fetched, VersionJson::load(base, &id)) {
        (_, Ok(json)) => Ok(json), // aggiornato, oppure offline ma già presente
        (Err(e), Err(_)) => Err(e),
        (Ok(()), Err(e)) => Err(e),
    }
}

fn is_empty_dir(dir: &Path) -> bool {
    std::fs::read_dir(dir).map_or(true, |mut d| d.next().is_none())
}
