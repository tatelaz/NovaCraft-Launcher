//! Quando la finestra non c'è ma il server è acceso: l'icona vicino
//! all'orologio, e gli avvisi per chi sta giocando.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{TrayIconBuilder, TrayIconEvent};
use tauri::Manager;

use super::run::{self, Servers};
use crate::minecraft::session::{self, Session};

const ID: &str = "server";

/// La finestra si è chiusa e il server resta acceso: si lascia un'icona per tornare.
pub fn show(app: &tauri::AppHandle) {
    if app.tray_by_id(ID).is_some() {
        return;
    }
    let make = || -> tauri::Result<()> {
        let open = MenuItem::with_id(app, "apri", "Apri NovaCraft", true, None::<&str>)?;
        let stop = MenuItem::with_id(app, "spegni", "Spegni il server ed esci", true, None::<&str>)?;
        let menu = Menu::with_items(app, &[&open, &stop])?;
        let mut tray = TrayIconBuilder::with_id(ID)
            .tooltip("NovaCraft: il server è acceso")
            .menu(&menu)
            .show_menu_on_left_click(false)
            .on_menu_event(|app, event| match event.id().as_ref() {
                "apri" => open_window(app),
                _ => drop(run::stop(app)),
            })
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click { button: tauri::tray::MouseButton::Left, .. } = event {
                    open_window(tray.app_handle());
                }
            });
        if let Some(icon) = app.default_window_icon() {
            tray = tray.icon(icon.clone());
        }
        tray.build(app).map(|_| ())
    };
    if let Err(e) = make() {
        eprintln!("[NovaCraft] icona non disponibile: {}", e);
    }
}

pub fn hide(app: &tauri::AppHandle) {
    let _ = app.remove_tray_by_id(ID);
}

fn open_window(app: &tauri::AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        session::open_window(&app);
        hide(&app);
    });
}

/// Qualcuno bussa: se la finestra c'è lampeggia, chi sta giocando lo legge in
/// chat, e se il launcher era solo un'icona la finestra torna con la domanda.
pub fn someone_knocks(app: &tauri::AppHandle, name: &str, moved: bool) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
    let host = app.state::<Session>().store().settings.username.clone();
    let servers = app.state::<Servers>();
    if servers.live().players.contains(&host) {
        let text = if moved {
            format!("Qualcuno dice di essere {}, ma da un computer nuovo. Se sei sicuro scrivi in chat: e lui. Altrimenti scrivi: no.", name)
        } else {
            format!("{} vuole entrare nel server. Scrivi in chat si oppure no.", name)
        };
        let _ = servers.command(&format!("tellraw {} {{\"text\":\"[NovaCraft] {}\",\"color\":\"yellow\"}}", host, text));
    } else if app.get_webview_window("main").is_none() && !app.state::<Session>().is_running() {
        open_window(app);
    }
}
