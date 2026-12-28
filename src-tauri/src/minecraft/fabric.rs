//! Fabric e Quilt: due caricatori parenti stretti, che si installano allo stesso modo.

use serde::Deserialize;
use std::time::Duration;

use super::downloader::{get_json, http_client};
use super::loader::{self, version_key, Loader, Plan};
use crate::store::now_ms;

const FABRIC_META: &str = "https://meta.fabricmc.net/v2";
const QUILT_META: &str = "https://meta.quiltmc.org/v3";

fn meta(loader: Loader) -> &'static str {
    if loader == Loader::Quilt {
        QUILT_META
    } else {
        FABRIC_META
    }
}

#[derive(Deserialize)]
struct LoaderInfo {
    loader: LoaderDetails,
}

#[derive(Deserialize)]
struct LoaderDetails {
    version: String,
    /// Quilt non lo dice: lì le versioni di prova si riconoscono dal nome.
    stable: Option<bool>,
}

impl LoaderDetails {
    fn is_stable(&self) -> bool {
        self.stable.unwrap_or(!self.version.contains('-'))
    }
}

/// Il caricatore più recente (stabile se possibile), o `None` se la versione non è supportata.
pub async fn newest(loader: Loader, game_version: &str) -> Result<Option<String>, String> {
    let name = loader.name();
    let url = format!("{}/versions/loader/{}", meta(loader), urlencoding::encode(game_version));
    let resp = http_client()
        .get(&url)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .map_err(|e| format!("Errore di rete con {}: {}", name, e))?;
    if resp.status().is_client_error() {
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Err(format!("{}: HTTP {}", name, resp.status()));
    }
    let list: Vec<LoaderInfo> = resp.json().await.map_err(|e| format!("Risposta di {} non valida: {}", name, e))?;
    // L'ordine dell'elenco non è garantito: conta il numero di versione.
    Ok(list
        .into_iter()
        .map(|l| l.loader)
        .max_by_key(|l| (l.is_stable(), version_key(&l.version)))
        .map(|l| l.version))
}

/// Come si avvia il lato server.
pub fn server_profile_url(loader: Loader, game_version: &str, build: &str) -> String {
    format!(
        "{}/versions/loader/{}/{}/server/json",
        meta(loader),
        urlencoding::encode(game_version),
        urlencoding::encode(build)
    )
}

pub async fn plan(loader: Loader, game_version: &str, force_check: bool) -> Result<Plan, String> {
    let installed = loader::installed(loader, game_version, None);
    if !force_check && !loader::check_due(loader, game_version) {
        if let Some(plan) = installed {
            return Ok(plan);
        }
    }
    let build = match newest(loader, game_version).await {
        Ok(Some(b)) => b,
        Ok(None) => return Err(loader::not_available(loader, game_version)),
        Err(e) => return installed.ok_or(e),
    };
    let folder = loader.folder(game_version, &build);
    if let Some(plan) = installed.as_ref().filter(|p| p.folder == folder) {
        loader::remember_check(loader, game_version, Some(now_ms()));
        return loader::from_profile(loader, game_version, folder, plan.profile.clone());
    }
    let url = format!(
        "{}/versions/loader/{}/{}/profile/json",
        meta(loader),
        urlencoding::encode(game_version),
        urlencoding::encode(&build)
    );
    match get_json(&url, loader.name()).await {
        Ok(profile) => loader::from_profile(loader, game_version, folder, profile),
        Err(e) => installed.ok_or(e),
    }
}
