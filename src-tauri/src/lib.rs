mod commands;
mod copies;
mod files;
mod minecraft;
mod report;
mod server;
mod store;
mod update;
mod utils;

use minecraft::session::{self, Session};
use server::run::Servers;
use server::visit::Visits;
use std::time::Duration;
use tauri::Manager;

pub fn run() {
    if !utils::webview_ready() {
        return;
    }
    report::watch_falls();
    let app = tauri::Builder::default()
        // Un solo launcher alla volta: aprirlo di nuovo riporta davanti quello
        // già acceso (anche se la finestra era sparita per far posto al gioco).
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            let app = app.clone();
            std::thread::spawn(move || session::open_window(&app));
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Session::new())
        .manage(Servers::new())
        .manage(Visits::default())
        .manage(update::Updates::default())
        .register_asynchronous_uri_scheme_protocol("nova", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let path = urlencoding::decode(request.uri().path()).map(|p| p.into_owned()).unwrap_or_default();
                let store = app.state::<Session>().store().clone();
                let servers = app.state::<Servers>().store().clone();
                let response = match files::serve(&store, &servers, &path) {
                    Some((data, mime)) => tauri::http::Response::builder()
                        .header("Content-Type", mime)
                        .header("Cache-Control", "max-age=3600")
                        .header("Access-Control-Allow-Origin", "*")
                        .body(data),
                    None => tauri::http::Response::builder().status(404).body(Vec::new()),
                };
                if let Ok(r) = response {
                    responder.respond(r);
                }
            });
        })
        .setup(|app| {
            listen_to_links(app.handle());
            session::forget_unfinished(app.handle());
            let app = app.handle().clone();
            std::thread::spawn(move || {
                files::housekeeping();
                // Le segnalazioni rimaste in fila perché mancava internet.
                tauri::async_runtime::spawn(async {
                    tokio::time::sleep(Duration::from_secs(20)).await;
                    report::flush().await;
                });
                // I server condivisi con gli amici si tengono in pari da soli.
                let friends = app.clone();
                tauri::async_runtime::spawn(async move { server::relay::follow_all(&friends) });
                // Le copie dei mondi giocati quando non se n'era ancora fatta una.
                let quiet = app.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(15));
                    session::copy_worlds(&quiet);
                });
                // La finestra nasce nascosta e la mostra la pagina quando è pronta;
                // se la pagina avesse un problema, dopo qualche secondo si mostra comunque.
                std::thread::sleep(Duration::from_secs(5));
                if let Some(w) = app.get_webview_window("main") {
                    if !w.is_visible().unwrap_or(true) {
                        let _ = w.show();
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::boot,
            commands::store_get,
            commands::window_ready,
            commands::take_exit,
            commands::import_legacy,
            commands::save_settings,
            commands::create_profile,
            commands::update_profile,
            commands::select_profile,
            commands::remove_profile,
            commands::restore_profile,
            commands::lost_islands,
            commands::forget_island,
            commands::profile_summary,
            commands::versions,
            commands::loaders_available,
            commands::play,
            commands::repair,
            commands::cancel,
            commands::stop_game,
            commands::game_log,
            commands::content_search,
            commands::content_install,
            commands::content_installed_ids,
            commands::content_list,
            commands::content_toggle,
            commands::content_remove,
            commands::content_updates,
            commands::content_update,
            commands::content_follow,
            commands::modpack_install,
            commands::world_list,
            commands::world_remove,
            commands::world_zip,
            commands::world_offers,
            commands::world_bring,
            commands::world_backup,
            commands::world_copies,
            commands::world_restore,
            commands::world_restore_undo,
            commands::land_cut,
            commands::land_get,
            commands::land_save,
            commands::world_atlas,
            commands::shot_list,
            commands::shot_remove,
            commands::undo_remove,
            commands::import_files,
            commands::open_folder,
            commands::skin_get,
            commands::skin_set,
            commands::skin_remove,
            commands::java_status,
            commands::storage,
            commands::empty_trash,
            commands::remove_versions,
            commands::update_check,
            commands::update_install,
            commands::report_preview,
            commands::report_send,
            commands::last_fall,
            server::commands::server_boot,
            server::commands::server_accept_rules,
            server::commands::softwares_available,
            server::commands::server_create,
            server::commands::server_update,
            server::commands::server_select,
            server::commands::server_remove,
            server::commands::server_restore,
            server::commands::server_start,
            server::commands::server_stop,
            server::commands::server_keeper,
            server::commands::server_pass,
            server::commands::relay_accept,
            server::commands::server_enter,
            server::commands::server_command,
            server::commands::server_log,
            server::commands::server_link,
            server::commands::server_new_link,
            server::commands::server_answer,
            server::commands::server_forget_friend,
            server::commands::server_backups,
            server::commands::server_backup,
            server::commands::server_restore_backup,
            server::commands::server_worlds,
            server::commands::visit_open,
            server::commands::visit_read,
            server::commands::visit_leave,
            server::commands::visit_enter,
            server::commands::visit_peek,
        ])
        .build(tauri::generate_context!())
        .expect("Impossibile avviare NovaCraft");

    app.run(|app, event| {
        // Senza finestre il programma finirebbe, ma se il gioco è aperto deve
        // restare acceso (con pochissima memoria) per contare le ore giocate.
        if let tauri::RunEvent::ExitRequested { api, code: None, .. } = event {
            let hosting = !app.state::<Servers>().is_off();
            if hosting {
                server::tray::show(app);
            }
            if hosting || app.state::<Session>().is_running() {
                api.prevent_exit();
            } else {
                update::install_on_exit(app);
            }
        }
    });
}

/// Gli inviti (`novacraft://entra/…`) aperti dal browser, anche a launcher già acceso.
fn listen_to_links(app: &tauri::AppHandle) {
    use tauri::Emitter;
    use tauri_plugin_deep_link::DeepLinkExt;
    let receive = |app: &tauri::AppHandle, links: Vec<String>| {
        let Some(link) = links.into_iter().find(|l| server::invite::Invite::parse(l).is_ok()) else { return };
        *session::lock(&app.state::<Visits>().opened) = Some(link);
        let _ = app.emit("invite", ());
    };
    let texts = |urls: Vec<tauri::Url>| urls.iter().map(|u| u.to_string()).collect::<Vec<_>>();
    if let Ok(Some(urls)) = app.deep_link().get_current() {
        receive(app, texts(urls));
    }
    let handle = app.clone();
    app.deep_link().on_open_url(move |event| receive(&handle, texts(event.urls())));
    // Chi usa il programma senza installarlo deve comunque poter aprire i link.
    #[cfg(windows)]
    if option_env!("NOVACRAFT_DATA").is_none() && !app.deep_link().is_registered("novacraft").unwrap_or(true) {
        let _ = app.deep_link().register("novacraft");
    }
}
