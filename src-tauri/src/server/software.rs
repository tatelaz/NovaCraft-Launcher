//! Scarica il programma del server e prepara il comando per accenderlo.
//!
//! I file uguali per tutti i server stanno una volta sola in `server-files`;
//! Forge e NeoForge invece vogliono la loro copia dentro ogni server.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::store::{Server, Software};
use crate::minecraft::downloader::{self, get_json, DownloadItem, Tracker};
use crate::minecraft::launch::VersionJson;
use crate::minecraft::loader::{self, Loader};
use crate::minecraft::{fabric, forge, install, java};
use crate::utils;

const PAPER: &str = "https://fill.papermc.io/v3/projects/paper/versions";
const PURPUR: &str = "https://api.purpurmc.org/v2/purpur";

/// Tutto pronto per accendere il server.
pub struct Ready {
    pub java: String,
    /// Cosa far eseguire a Java, memoria esclusa.
    pub args: Vec<String>,
}

fn shared() -> PathBuf {
    utils::get_novacraft_dir().join("server-files")
}

/// Quali programmi esistono per una versione di Minecraft. Chi manca non si è potuto controllare.
pub async fn available(version: &str) -> HashMap<&'static str, bool> {
    let paper = async { exists(&format!("{}/{}", PAPER, urlencoding::encode(version))).await };
    let purpur = async { exists(&format!("{}/{}", PURPUR, urlencoding::encode(version))).await };
    let vanilla = async {
        let base = utils::get_novacraft_dir();
        install::version_json(&base, version, false).await.ok().map(|v| server_download(&v).is_some())
    };
    let (mods, paper, purpur, vanilla) = tokio::join!(loader::available(version), paper, purpur, vanilla);
    let mut found = mods;
    for (id, yes) in [("paper", paper), ("purpur", purpur), ("vanilla", vanilla)] {
        if let Some(yes) = yes {
            found.insert(id, yes);
        }
    }
    found
}

async fn exists(url: &str) -> Option<bool> {
    let resp = downloader::http_client().get(url).timeout(std::time::Duration::from_secs(12)).send().await.ok()?;
    match resp.status() {
        s if s.is_success() => Some(true),
        s if s.is_client_error() => Some(false),
        _ => None,
    }
}

fn server_download(v: &VersionJson) -> Option<&crate::minecraft::launch::DownloadInfo> {
    v.downloads.as_ref()?.server.as_ref()
}

fn not_available(server: &Server) -> String {
    format!("{} non esiste per Minecraft {}. Scegli un'altra versione o un altro tipo di server", server.software().name(), server.version)
}

pub async fn prepare(server: &Server, tracker: &Arc<Tracker>) -> Result<Ready, String> {
    let base = utils::get_novacraft_dir();
    let vanilla = install::version_json(&base, &server.version, false).await?;
    let exact = server.software().client_loader().needs_exact_java();
    let java = async { java::ensure(java::required_major(&vanilla), exact, tracker).await };
    tracker.phase("download");
    let args = match server.software() {
        Software::Vanilla => {
            let (jar, java) = tokio::try_join!(vanilla_jar(&vanilla, server, tracker), java)?;
            return Ok(Ready { java, args: jar_args(&jar) });
        }
        Software::Paper | Software::Purpur => {
            let (jar, java) = tokio::try_join!(plugin_jar(server, tracker), java)?;
            return Ok(Ready { java, args: jar_args(&jar) });
        }
        Software::Modded(l @ (Loader::Fabric | Loader::Quilt)) => {
            let (jar, args) = tokio::try_join!(vanilla_jar(&vanilla, server, tracker), knot(l, server, tracker))?;
            let which = if l == Loader::Quilt { "loader" } else { "fabric" };
            let mut all = vec![format!("-D{}.gameJarPath={}", which, jar.to_string_lossy())];
            all.extend(args);
            all
        }
        Software::Modded(l) => {
            let java = java.await?;
            let args = forge_server(l, server, &java, tracker).await?;
            return Ok(Ready { java, args });
        }
    };
    Ok(Ready { java: java.await?, args })
}

fn jar_args(jar: &Path) -> Vec<String> {
    // Le librerie comuni si estraggono una volta sola, non in ogni server.
    vec![
        format!("-DbundlerRepoDir={}", shared().join("bundle").to_string_lossy()),
        "-jar".into(),
        jar.to_string_lossy().to_string(),
    ]
}

async fn vanilla_jar(v: &VersionJson, server: &Server, tracker: &Arc<Tracker>) -> Result<PathBuf, String> {
    let d = server_download(v).ok_or_else(|| not_available(server))?;
    let path = shared().join(format!("vanilla-{}.jar", utils::safe_file_name(&v.id)));
    let item = DownloadItem { url: d.url.clone(), path: path.clone(), sha1: Some(d.sha1.clone()), size: d.size };
    downloader::download_all(downloader::missing(vec![item], false).await, tracker).await?;
    Ok(path)
}

/// L'ultimo Paper o Purpur per quella versione; senza internet, quello che c'è.
async fn plugin_jar(server: &Server, tracker: &Arc<Tracker>) -> Result<PathBuf, String> {
    let kind = server.software();
    let prefix = format!("{}-{}-", kind.id(), utils::safe_file_name(&server.version));
    let newest_here = || {
        let mut found: Vec<PathBuf> = std::fs::read_dir(shared())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&prefix)))
            .collect();
        found.sort_by_key(|p| loader::version_key(&p.to_string_lossy()));
        found.pop()
    };
    // Una volta trovato, un nuovo controllo al giorno basta e avanza.
    if let Some(jar) = newest_here() {
        let age = std::fs::metadata(&jar).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok());
        if age.is_some_and(|a| a.as_secs() < 24 * 3600) {
            return Ok(jar);
        }
    }
    let version = urlencoding::encode(&server.version).into_owned();
    let found = async {
        if kind == Software::Paper {
            let latest: Value = get_json(&format!("{}/{}/builds/latest", PAPER, version), "Paper").await?;
            let file = &latest["downloads"]["server:default"];
            let url = file["url"].as_str().ok_or_else(|| not_available(server))?.to_string();
            let sha = file["checksums"]["sha256"].as_str().map(String::from);
            Ok::<_, String>((latest["id"].as_u64().unwrap_or(0).to_string(), url, sha, file["size"].as_u64()))
        } else {
            let latest: Value = get_json(&format!("{}/{}/latest", PURPUR, version), "Purpur").await?;
            let build = latest["build"].as_str().ok_or_else(|| not_available(server))?.to_string();
            Ok((build.clone(), format!("{}/{}/{}/download", PURPUR, version, build), None, None))
        }
    }
    .await;
    let (build, url, sha256, size) = match (found, newest_here()) {
        (Ok(f), _) => f,
        (Err(_), Some(jar)) => return Ok(jar),
        (Err(e), None) if e.contains("404") => return Err(not_available(server) + &format!(" ({})", e)),
        (Err(e), None) => return Err(e),
    };
    let path = shared().join(format!("{}{}.jar", prefix, utils::safe_file_name(&build)));
    let item = DownloadItem { url, path: path.clone(), sha1: None, size };
    if !item.is_ready(false) {
        downloader::download_all(vec![item], tracker).await?;
        if let Some(wanted) = sha256 {
            let data = std::fs::read(&path).map_err(|e| e.to_string())?;
            if !format!("{:x}", Sha256::digest(&data)).eq_ignore_ascii_case(&wanted) {
                let _ = std::fs::remove_file(&path);
                return Err("Il server è arrivato danneggiato".to_string());
            }
        }
    } else if let Ok(f) = std::fs::File::options().append(true).open(&path) {
        let _ = f.set_modified(std::time::SystemTime::now()); // controllato oggi
    }
    Ok(path)
}

/// Fabric e Quilt: si avviano con le loro librerie più il server di Mojang.
async fn knot(l: Loader, server: &Server, tracker: &Arc<Tracker>) -> Result<Vec<String>, String> {
    let cached = |build: &str| shared().join(format!("{}-{}-{}.json", l.id(), utils::safe_file_name(&server.version), build));
    let marker = shared().join(format!("{}-{}.txt", l.id(), utils::safe_file_name(&server.version)));
    let known = std::fs::read_to_string(&marker).ok().map(|b| b.trim().to_string()).filter(|b| cached(b).is_file());
    let build = match fabric::newest(l, &server.version).await {
        Ok(Some(b)) => b,
        Ok(None) => return Err(not_available(server)),
        Err(e) => known.ok_or(e)?,
    };
    let path = cached(&utils::safe_file_name(&build));
    let profile: Value = match std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()) {
        Some(v) => v,
        None => {
            let url = fabric::server_profile_url(l, &server.version, &build);
            let profile: Value = get_json(&url, l.name()).await?;
            downloader::write_atomic(&path, profile.to_string().as_bytes())?;
            profile
        }
    };
    let items = loader::library_items(&profile["libraries"])?;
    let classpath: Vec<String> = items.iter().map(|i| i.path.to_string_lossy().to_string()).collect();
    downloader::download_all(downloader::missing(items, false).await, tracker).await?;
    downloader::write_atomic(&marker, utils::safe_file_name(&build).as_bytes())?;
    let main = profile["mainClass"].as_str().ok_or("Profilo del server non valido")?;
    let mut args: Vec<String> =
        profile["arguments"]["jvm"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(String::from)).collect();
    args.extend(["-cp".into(), classpath.join(if cfg!(windows) { ";" } else { ":" }), main.to_string()]);
    Ok(args)
}

/// Forge e NeoForge: il loro installer prepara la cartella del server, una volta per versione.
async fn forge_server(l: Loader, server: &Server, java: &str, tracker: &Arc<Tracker>) -> Result<Vec<String>, String> {
    let dir = server.path();
    let marker = dir.join("novacraft-installato.txt");
    let installed = std::fs::read_to_string(&marker).unwrap_or_default();
    let installed = installed.trim().strip_prefix(&format!("{} {} ", l.id(), server.version)).map(String::from);
    let wanted = match (&installed, server.loader_version.as_str()) {
        // Un server che funziona non si aggiorna da solo: rischierebbe il mondo.
        (Some(b), "") => b.clone(),
        (_, pinned) => match forge::pick(l, &server.version, pinned).await {
            Ok(b) => b,
            Err(e) => installed.clone().ok_or(e)?,
        },
    };
    if installed.as_deref() != Some(wanted.as_str()) {
        tracker.phase("loader");
        let installer = forge::download_installer(l, &server.version, &wanted).await?;
        run_installer(l, java, &installer.0, &dir).await?;
        std::fs::write(&marker, format!("{} {} {}", l.id(), server.version, wanted)).map_err(|e| e.to_string())?;
    }

    let list = if cfg!(windows) { "win_args.txt" } else { "unix_args.txt" };
    let own = format!("{}-{}", server.version, wanted);
    let places = [
        format!("libraries/net/minecraftforge/forge/{}/{}", own, list),
        format!("libraries/net/neoforged/forge/{}/{}", own, list),
        format!("libraries/net/neoforged/neoforge/{}/{}", wanted, list),
    ];
    if let Some(found) = places.iter().find(|p| dir.join(p).is_file()) {
        return Ok(vec![format!("@{}", found)]);
    }
    // Prima della 1.17: un solo .jar da avviare, accanto a quello di Mojang.
    let jar = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .find(|n| n.ends_with(".jar") && n.contains("forge") && n.contains(&wanted) && !n.contains("installer"))
        .ok_or_else(|| format!("L'installazione di {} non è completa. Riprova", l.name()))?;
    Ok(vec!["-jar".into(), jar])
}

async fn run_installer(l: Loader, java: &str, installer: &Path, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut cmd = tokio::process::Command::new(java);
    cmd.arg("-jar")
        .arg(installer)
        .arg("--installServer")
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let output = cmd.output().await.map_err(|e| format!("Impossibile installare {}: {}", l.name(), e))?;
    if output.status.success() {
        return Ok(());
    }
    let log = [output.stdout, output.stderr].map(|b| String::from_utf8_lossy(&b).to_string()).join("\n");
    Err(format!("Installazione di {} non riuscita: {}", l.name(), forge::reason(&log)))
}

/// Quanta memoria dare al server in automatico, lasciandone al gioco di chi ospita.
pub fn auto_ram_mb(system_mb: u64, software: Software, mods: usize) -> u32 {
    let wanted: u64 = match (software, mods) {
        (Software::Modded(_), 0..=20) => 3072,
        (Software::Modded(_), 21..=80) => 4096,
        (Software::Modded(_), 81..=180) => 6144,
        (Software::Modded(_), _) => 8192,
        _ => 2560,
    };
    let limit = if system_mb == 0 { 2560 } else { system_mb * 3 / 8 };
    (wanted.min(limit).max(1024) / 256 * 256) as u32
}

pub fn memory_args(ram_mb: u32) -> Vec<String> {
    [
        format!("-Xms{}M", ram_mb.min(1024)),
        format!("-Xmx{}M", ram_mb),
        "-XX:+UseG1GC".into(),
        "-XX:+ParallelRefProcEnabled".into(),
        "-XX:MaxGCPauseMillis=130".into(),
        "-XX:+UnlockExperimentalVMOptions".into(),
        "-XX:+DisableExplicitGC".into(),
        "-XX:G1NewSizePercent=28".into(),
        "-XX:G1ReservePercent=20".into(),
        "-XX:G1HeapRegionSize=8M".into(),
        "-Dlog4j2.formatMsgNoLookups=true".into(),
        "-Dterminal.jline=false".into(),
        "-Dterminal.ansi=false".into(),
        "-Dfile.encoding=UTF-8".into(),
        "-Dstdout.encoding=UTF-8".into(),
        "-Djava.awt.headless=true".into(),
    ]
    .to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_memory_for_the_game() {
        assert_eq!(auto_ram_mb(16232, Software::Paper, 0), 2560);
        assert_eq!(auto_ram_mb(16232, Software::Modded(Loader::Forge), 200), 5888);
        assert_eq!(auto_ram_mb(4096, Software::Paper, 0), 1536);
        assert_eq!(auto_ram_mb(0, Software::Vanilla, 0), 2560);
    }
}
