//! Download dei file: in parallelo, con ripetizione automatica, scrivendo su
//! disco man mano (la memoria usata resta bassa anche per file enormi) e con un
//! unico contatore di byte per tutta l'installazione.

use futures_util::stream::{self, StreamExt};
use serde::Serialize;
use sha1::{Digest, Sha1};
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::Emitter;
use tokio::io::AsyncWriteExt;

use crate::utils;

pub const USER_AGENT: &str = concat!("NovaCraft-Launcher/", env!("CARGO_PKG_VERSION"));

/// Tentativi per ogni file prima di arrendersi.
const MAX_ATTEMPTS: u32 = 3;
/// File scaricati insieme (la maggior parte sono minuscoli).
const CONCURRENCY: usize = 24;
/// Sotto questa misura un file passa dalla memoria: una scrittura sola è più veloce.
const SMALL_FILE: u64 = 512 * 1024;

/// Client HTTP condiviso, con limiti di tempo: una rete morta non blocca mai il launcher.
pub fn http_client() -> reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent(USER_AGENT)
                .connect_timeout(Duration::from_secs(10))
                .read_timeout(Duration::from_secs(40))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new())
        })
        .clone()
}

// ---------- Avanzamento ----------

/// Quello che vede l'interfaccia mentre si scarica.
#[derive(Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// "check" (controllo), "download", "java" (estrazione), "mods" (qui `done` e `total`
    /// contano le mod) o "finish".
    pub phase: &'static str,
    pub done: u64,
    pub total: u64,
    /// Byte al secondo.
    pub speed: u64,
}

/// Contatore unico di un'installazione: tutti i download ci sommano i loro byte
/// e un solo segnale ogni 120 ms aggiorna l'interfaccia (prima erano migliaia).
pub struct Tracker {
    phase: Mutex<&'static str>,
    done: AtomicU64,
    total: AtomicU64,
}

impl Tracker {
    pub fn new() -> Arc<Tracker> {
        Arc::new(Tracker {
            phase: Mutex::new("check"),
            done: AtomicU64::new(0),
            total: AtomicU64::new(0),
        })
    }

    pub fn phase(&self, name: &'static str) {
        if let Ok(mut p) = self.phase.lock() {
            *p = name;
        }
    }

    pub fn expect(&self, bytes: u64) {
        self.total.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn add(&self, bytes: u64) {
        self.done.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Un tentativo fallito: i suoi byte non contano più.
    fn undo(&self, bytes: u64) {
        self.done.fetch_sub(bytes, Ordering::Relaxed);
    }

    fn snapshot(&self) -> (&'static str, u64, u64) {
        let phase = self.phase.lock().map(|p| *p).unwrap_or("download");
        let done = self.done.load(Ordering::Relaxed);
        (phase, done, self.total.load(Ordering::Relaxed).max(done))
    }
}

/// Manda gli aggiornamenti all'interfaccia finché non viene eliminato.
pub struct Reporter(tauri::async_runtime::JoinHandle<()>);

impl Reporter {
    pub fn start(
        app: tauri::AppHandle,
        event: &'static str,
        tracker: Arc<Tracker>,
        last: Arc<Mutex<Progress>>,
    ) -> Reporter {
        Reporter(tauri::async_runtime::spawn(async move {
            // Velocità media sugli ultimi 3 secondi: un numero che non balla.
            let mut window: VecDeque<(Instant, u64)> = VecDeque::new();
            loop {
                let (phase, done, total) = tracker.snapshot();
                let now = Instant::now();
                window.push_back((now, done));
                while window.len() > 2 && now - window[0].0 > Duration::from_secs(3) {
                    window.pop_front();
                }
                let (t0, d0) = window[0];
                let secs = (now - t0).as_secs_f64();
                let speed = if secs > 0.3 { (done.saturating_sub(d0) as f64 / secs) as u64 } else { 0 };
                let progress = Progress { phase, done, total, speed };
                if let Ok(mut l) = last.lock() {
                    *l = progress.clone();
                }
                let _ = app.emit(event, progress);
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
        }))
    }
}

impl Drop for Reporter {
    fn drop(&mut self) {
        self.0.abort();
    }
}

// ---------- File ----------

/// Un file che deve esserci perché il gioco parta.
#[derive(Clone, Debug)]
pub struct DownloadItem {
    pub url: String,
    pub path: PathBuf,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}

impl DownloadItem {
    /// È già a posto? Di norma basta la dimensione (migliaia di file in un attimo);
    /// con `thorough` si ricalcola anche l'impronta, per riparare file rovinati.
    pub fn is_ready(&self, thorough: bool) -> bool {
        let Ok(meta) = std::fs::metadata(&self.path) else { return false };
        if !meta.is_file() || self.size.is_some_and(|s| s != meta.len()) {
            return false;
        }
        match &self.sha1 {
            Some(expected) if thorough => file_sha1(&self.path).is_ok_and(|h| h.eq_ignore_ascii_case(expected)),
            _ => meta.len() > 0 || self.size == Some(0),
        }
    }
}

/// Tieni solo i file che mancano o sono rovinati.
pub async fn missing(items: Vec<DownloadItem>, thorough: bool) -> Vec<DownloadItem> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut seen = std::collections::HashSet::new();
        items
            .into_iter()
            .filter(|i| seen.insert(i.path.clone()) && !i.is_ready(thorough))
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// Scarica tutti i file indicati, tanti alla volta. Si ferma al primo errore vero.
pub async fn download_all(items: Vec<DownloadItem>, tracker: &Arc<Tracker>) -> Result<(), String> {
    tracker.expect(items.iter().filter_map(|i| i.size).sum());
    let mut running = stream::iter(items)
        .map(|item| async move { download(&item, Some(tracker)).await })
        .buffer_unordered(CONCURRENCY);
    while let Some(result) = running.next().await {
        result?;
    }
    Ok(())
}

/// Scarica un file singolo se non è già a posto.
pub async fn download_file(url: &str, path: &Path, sha1: Option<&str>) -> Result<(), String> {
    let item = DownloadItem {
        url: url.to_string(),
        path: path.to_path_buf(),
        sha1: sha1.map(String::from),
        size: None,
    };
    let check = item.clone();
    let has_hash = sha1.is_some();
    let ready = tauri::async_runtime::spawn_blocking(move || check.is_ready(has_hash))
        .await
        .unwrap_or(false);
    if ready {
        return Ok(());
    }
    download(&item, None).await
}

async fn download(item: &DownloadItem, tracker: Option<&Arc<Tracker>>) -> Result<(), String> {
    if let Some(parent) = item.path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Impossibile creare la cartella {}: {}", parent.display(), e))?;
    }
    let mut last_err = String::new();
    for attempt in 1..=MAX_ATTEMPTS {
        let mut counted = 0;
        match try_download(item, tracker, &mut counted).await {
            Ok(()) => return Ok(()),
            Err(Attempt::Fatal(e)) => return Err(e),
            Err(Attempt::Retry(e)) => {
                if let Some(t) = tracker {
                    t.undo(counted);
                }
                last_err = e;
                if attempt < MAX_ATTEMPTS {
                    // Mezzo secondo, poi due: il tempo che una rete ballerina si riprenda.
                    tokio::time::sleep(Duration::from_millis(500 * u64::from(attempt * attempt))).await;
                }
            }
        }
    }
    Err(last_err)
}

enum Attempt {
    /// Vale la pena riprovare (rete, errore del server, file arrivato rovinato).
    Retry(String),
    /// Inutile riprovare (404, disco pieno…).
    Fatal(String),
}

async fn try_download(item: &DownloadItem, tracker: Option<&Arc<Tracker>>, counted: &mut u64) -> Result<(), Attempt> {
    let url = &item.url;
    let mut response = http_client()
        .get(url)
        .send()
        .await
        .map_err(|e| Attempt::Retry(format!("Download fallito ({}): {}", url, e)))?;

    let status = response.status();
    if !status.is_success() {
        let msg = format!("HTTP {} per {}", status, url);
        let retryable = status.is_server_error()
            || status == reqwest::StatusCode::TOO_MANY_REQUESTS
            || status == reqwest::StatusCode::REQUEST_TIMEOUT;
        return Err(if retryable { Attempt::Retry(msg) } else { Attempt::Fatal(msg) });
    }

    let mut count = |n: usize| {
        *counted += n as u64;
        if let Some(t) = tracker {
            t.add(n as u64);
        }
    };
    let broken = |e: reqwest::Error| Attempt::Retry(format!("Download interrotto ({}): {}", url, e));
    let disk = |e: std::io::Error| Attempt::Fatal(format!("Impossibile scrivere {}: {}", item.path.display(), e));
    let expected_size = item.size.or(response.content_length());

    let temp = TempFile::new().map_err(Attempt::Fatal)?;
    let mut hasher = Sha1::new();

    if expected_size.is_some_and(|s| s <= SMALL_FILE) {
        let mut data = Vec::with_capacity(expected_size.unwrap_or(0) as usize);
        while let Some(chunk) = response.chunk().await.map_err(broken)? {
            count(chunk.len());
            data.extend_from_slice(&chunk);
        }
        hasher.update(&data);
        tokio::fs::write(&temp.0, &data).await.map_err(disk)?;
    } else {
        let mut file = tokio::fs::File::create(&temp.0).await.map_err(disk)?;
        while let Some(chunk) = response.chunk().await.map_err(broken)? {
            count(chunk.len());
            hasher.update(&chunk);
            file.write_all(&chunk).await.map_err(disk)?;
        }
        file.flush().await.map_err(disk)?;
    }

    if let Some(expected) = &item.sha1 {
        if !format!("{:x}", hasher.finalize()).eq_ignore_ascii_case(expected) {
            return Err(Attempt::Retry(format!("File danneggiato durante il download ({})", url)));
        }
    }
    // Il file finale compare solo quando è completo e verificato.
    if tokio::fs::rename(&temp.0, &item.path).await.is_ok() {
        return Ok(());
    }
    // Isola su un altro disco: lì "rinominare" non basta, bisogna copiare.
    tokio::fs::copy(&temp.0, &item.path).await.map(|_| ()).map_err(disk)
}

/// File temporaneo che si cancella da solo se qualcosa va storto o si annulla.
pub struct TempFile(pub PathBuf);

impl TempFile {
    pub fn new() -> Result<TempFile, String> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = utils::cache_dir().join("tmp");
        std::fs::create_dir_all(&dir).map_err(|e| format!("Impossibile creare {}: {}", dir.display(), e))?;
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        Ok(TempFile(dir.join(format!("{}-{}", std::process::id(), n))))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Scrive un file in modo atomico: o c'è tutto, o resta quello di prima.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Impossibile creare {}: {}", parent.display(), e))?;
    }
    let temp = TempFile::new()?;
    std::fs::write(&temp.0, data).map_err(|e| format!("Impossibile scrivere {}: {}", path.display(), e))?;
    std::fs::rename(&temp.0, path)
        .or_else(|_| std::fs::copy(&temp.0, path).map(|_| ()))
        .map_err(|e| format!("Impossibile salvare {}: {}", path.display(), e))
}

/// Impronta SHA-1 di un file, letto a pezzi.
pub fn file_sha1(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(format!("{:x}", hasher.finalize()));
        }
        hasher.update(&buf[..n]);
    }
}

/// Scarica e interpreta una risposta JSON.
pub async fn get_json<T: serde::de::DeserializeOwned>(url: &str, who: &str) -> Result<T, String> {
    let resp = http_client()
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Errore di rete con {}: {}", who, e))?;
    if !resp.status().is_success() {
        return Err(format!("{}: HTTP {}", who, resp.status()));
    }
    resp.json::<T>()
        .await
        .map_err(|e| format!("Risposta di {} non valida: {}", who, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_missing_and_wrong_size() {
        let dir = std::env::temp_dir().join(format!("novacraft-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, b"ciao").unwrap();
        let item = |size, sha1: Option<&str>| DownloadItem {
            url: String::new(),
            path: path.clone(),
            sha1: sha1.map(String::from),
            size,
        };
        let good = "1e4e888ac66f8dd41e00c5a7ac36a32a9950d271"; // sha1("ciao")
        assert_eq!(file_sha1(&path).unwrap(), good);
        assert!(item(Some(4), None).is_ready(false));
        assert!(!item(Some(5), None).is_ready(false));
        assert!(item(Some(4), Some("sbagliato")).is_ready(false)); // controllo veloce
        assert!(!item(Some(4), Some("sbagliato")).is_ready(true)); // controllo completo
        assert!(item(None, Some(good)).is_ready(true));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!item(None, None).is_ready(false));
    }

    #[test]
    fn failed_attempts_are_not_counted() {
        let t = Tracker::new();
        t.expect(100);
        t.add(40);
        t.undo(40);
        t.add(100);
        assert_eq!(t.snapshot(), ("check", 100, 100));
    }
}
