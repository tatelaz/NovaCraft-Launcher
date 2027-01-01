//! Aggiornamenti automatici del launcher.
//!
//! Le versioni nuove stanno nelle "release" del progetto su GitHub, gratis. Ogni
//! file è firmato: il launcher installa solo ciò che è stato pubblicato con la
//! chiave di NovaCraft, anche se qualcuno riuscisse a mettere le mani sul sito.

use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::Manager;
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::minecraft::session::Session;
use crate::server::run::Servers;

/// Un aggiornamento già scaricato e verificato, pronto da installare.
struct Ready {
    update: Update,
    installer: Vec<u8>,
}

#[derive(Default)]
pub struct Updates(Mutex<Option<Ready>>);

impl Updates {
    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Ready>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub notes: String,
    /// Si può installare subito da solo: l'utente lo vuole, e non ci abbiamo già
    /// provato senza riuscirci (altrimenti si finirebbe in un giro infinito).
    pub auto: bool,
}

/// Aggiornarsi vuol dire chiudersi: perché adesso non si può, se c'è un motivo.
/// Il server muore insieme al launcher, senza salvare e con gli amici dentro.
fn busy(app: &tauri::AppHandle) -> Option<&'static str> {
    if app.state::<Session>().game().status != "idle" {
        return Some("Prima chiudi il gioco");
    }
    (!app.state::<Servers>().is_off()).then_some("Prima spegni il server: aggiornandomi lo chiuderei di colpo")
}

/// Cerca una versione nuova e, se c'è, la scarica (sono pochi MB).
pub async fn check(app: &tauri::AppHandle) -> Result<Option<UpdateInfo>, String> {
    let updater = app
        .updater_builder()
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|e| e.to_string())?;
    let found = tokio::time::timeout(Duration::from_secs(15), updater.check())
        .await
        .map_err(|_| "Il sito degli aggiornamenti non risponde".to_string())?
        .map_err(|e| e.to_string())?;
    let Some(update) = found else { return Ok(None) };

    let updates = app.state::<Updates>();
    let have = updates.slot().as_ref().is_some_and(|r| r.update.version == update.version);
    if !have {
        let installer = update.download(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
        *updates.slot() = Some(Ready { update: update.clone(), installer });
    }
    let session = app.state::<Session>();
    let auto = {
        let store = session.store();
        store.settings.auto_update && store.update_tried != update.version
    };
    Ok(Some(UpdateInfo {
        auto: auto && busy(app).is_none(),
        notes: update.body.clone().unwrap_or_default(),
        version: update.version,
    }))
}

/// Installa l'aggiornamento pronto. Su Windows il programma si chiude qui: al
/// suo posto riparte quello nuovo (se `restart`).
pub fn install(app: &tauri::AppHandle, restart: bool) -> Result<(), String> {
    if let Some(why) = busy(app) {
        return Err(why.to_string());
    }
    let session = app.state::<Session>();
    let ready = app
        .state::<Updates>()
        .slot()
        .take()
        .ok_or("Nessun aggiornamento pronto")?;
    {
        let mut store = session.store();
        store.update_tried = ready.update.version.clone();
        store.update_notes = ready.update.body.clone().unwrap_or_default();
        store.save()?;
    }
    ready
        .update
        .restart_after_install(restart)
        .install(&ready.installer)
        .map_err(|e| format!("Aggiornamento non riuscito: {}", e))?;
    // Qui si arriva solo su Mac e Linux, dove bisogna ripartire a mano.
    if restart {
        app.restart();
    }
    Ok(())
}

/// Chiudendo il launcher con un aggiornamento pronto, lo si installa in silenzio:
/// alla prossima apertura è già tutto nuovo.
pub fn install_on_exit(app: &tauri::AppHandle) {
    let wanted = {
        let session = app.state::<Session>();
        let store = session.store();
        let updates = app.state::<Updates>();
        let slot = updates.slot();
        store.settings.auto_update && slot.as_ref().is_some_and(|r| r.update.version != store.update_tried)
    };
    if wanted {
        if let Err(e) = install(app, false) {
            eprintln!("[NovaCraft] {}", e);
        }
    }
}
