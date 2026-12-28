//! Mette a posto la cartella di un server prima di accenderlo: impostazioni,
//! permessi, aggiunte dei preset e mod prese da un'isola.

use serde_json::json;
use std::collections::HashSet;
use std::path::Path;

use super::store::{Options, Server, Software};
use crate::minecraft::content;
use crate::minecraft::loader::{version_key, Loader};
use crate::minecraft::modrinth;
use crate::minecraft::worlds;
use crate::utils;

/// La cartella del mondo dentro al server.
pub const WORLD: &str = "world";
/// Le mod che servono solo a chi gioca (grafica, minimappe…): il server non le carica.
pub const CLIENT_MODS: &str = "mods-amici";

// ---------- server.properties ----------

/// Cambia solo le righe che ci interessano: il resto lo decide chi ospita.
fn edit_properties(original: &str, changes: &[(&str, String)]) -> String {
    let mut lines: Vec<String> = original.lines().map(String::from).collect();
    for (key, value) in changes {
        let line = format!("{}={}", key, value);
        match lines.iter_mut().find(|l| l.split('=').next().is_some_and(|k| k.trim() == *key)) {
            Some(old) => *old = line,
            None => lines.push(line),
        }
    }
    lines.join("\n") + "\n"
}

/// Il formato di questo file vuole gli accenti scritti in codice.
fn escaped(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            if c.is_ascii() && c != '\\' {
                vec![c]
            } else {
                let mut units = [0; 2];
                c.encode_utf16(&mut units).iter().flat_map(|u| format!("\\u{:04x}", u).chars().collect::<Vec<_>>()).collect()
            }
        })
        .collect()
}

fn properties(server: &Server, port: u16) -> Vec<(&'static str, String)> {
    let r = &server.rules;
    // Prima della 1.14 modalità e difficoltà erano numeri.
    let old = version_key(&server.version) < version_key("1.14");
    let index = |list: [&str; 4], v: &str| list.iter().position(|x| *x == v).unwrap_or(0).to_string();
    let mode = if old { index(["survival", "creative", "adventure", ""], &r.mode) } else { r.mode.clone() };
    let difficulty = if old { index(["peaceful", "easy", "normal", "hard"], &r.difficulty) } else { r.difficulty.clone() };
    vec![
        // Il server ascolta solo questo computer: da fuori si passa dal nostro
        // collegamento, che sa chi sta entrando. Per questo può fidarsi dei nomi.
        ("server-ip", "127.0.0.1".into()),
        ("server-port", port.to_string()),
        ("online-mode", "false".into()),
        ("enforce-secure-profile", "false".into()),
        ("white-list", "false".into()),
        ("enable-query", "false".into()),
        ("enable-rcon", "false".into()),
        ("level-name", WORLD.into()),
        ("motd", escaped(&server.name)),
        ("max-players", r.max_players.to_string()),
        ("gamemode", mode),
        ("difficulty", if r.hardcore && !old { "hard".into() } else { difficulty }),
        ("hardcore", r.hardcore.to_string()),
        ("pvp", r.pvp.to_string()),
        ("view-distance", r.view.to_string()),
        ("simulation-distance", if server.options.smooth { r.view.min(8) } else { r.view }.to_string()),
        ("spawn-protection", "0".into()),
        // Certe mod e un po' di ritardo sembrano "volare": meglio non cacciare nessuno.
        ("allow-flight", "true".into()),
        ("sync-chunk-writes", (!server.options.smooth).to_string()),
    ]
}

/// Scrive tutto ciò che il server legge quando parte.
pub fn write_config(server: &Server, port: u16, host: &str) -> Result<(), String> {
    let dir = server.path();
    let fail = |e: std::io::Error| format!("Impossibile preparare il server: {}", e);
    std::fs::create_dir_all(&dir).map_err(fail)?;
    std::fs::write(dir.join("eula.txt"), "# Accettate nel launcher: https://aka.ms/MinecraftEULA\neula=true\n").map_err(fail)?;
    let path = dir.join("server.properties");
    let original = std::fs::read_to_string(&path).unwrap_or_default();
    std::fs::write(&path, edit_properties(&original, &properties(server, port))).map_err(fail)?;
    add_operator(&dir, &server.version, host).map_err(fail)?;
    if server.software().has_plugins() {
        paper_config(&dir).map_err(fail)?;
        if super::skins::has_addon(server) {
            skins_config(&dir).map_err(fail)?;
        }
    }
    if server.options.voice {
        voice_config(server).map_err(fail)?;
    }
    Ok(())
}

/// Chi ospita può usare tutti i comandi.
fn add_operator(dir: &Path, version: &str, name: &str) -> std::io::Result<()> {
    if version_key(version) < version_key("1.7.6") {
        return std::fs::write(dir.join("ops.txt"), format!("{}\n", name.to_lowercase()));
    }
    let path = dir.join("ops.json");
    let mut list: Vec<serde_json::Value> =
        std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let uuid = utils::offline_uuid(name);
    if !list.iter().any(|o| o["uuid"].as_str() == Some(&uuid)) {
        list.push(json!({ "uuid": uuid, "name": name, "level": 4, "bypassesPlayerLimit": true }));
        std::fs::write(&path, serde_json::to_string_pretty(&list)?)?;
    }
    Ok(())
}

/// Paper non deve raccontare in giro che questo server esiste.
fn paper_config(dir: &Path) -> std::io::Result<()> {
    let bstats = dir.join("plugins").join("bStats");
    std::fs::create_dir_all(&bstats)?;
    let path = bstats.join("config.yml");
    if !path.exists() {
        std::fs::write(path, "enabled: false\nserverUuid: 00000000-0000-0000-0000-000000000000\nlogFailedRequests: false\n")?;
    }
    Ok(())
}

/// SkinsRestorer non deve mettere le skin da solo: a chi entra pensa `skins::on_join`.
fn skins_config(dir: &Path) -> std::io::Result<()> {
    let folder = dir.join("plugins").join("SkinsRestorer");
    std::fs::create_dir_all(&folder)?;
    let path = folder.join("config.yml");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let new = no_join_skins(&text);
    if new == text { Ok(()) } else { std::fs::write(path, new) }
}

/// Cambia solo quell'opzione; quello che manca nel file lo aggiunge il plugin.
fn no_join_skins(text: &str) -> String {
    const ON: &str = "disableOnJoinSkins: true";
    if text.contains("disableOnJoinSkins:") {
        return text.replace("disableOnJoinSkins: false", ON);
    }
    match text.lines().position(|l| l.trim_end() == "advanced:") {
        Some(at) => {
            let mut lines: Vec<&str> = text.lines().collect();
            let option = format!("    {}", ON);
            lines.insert(at + 1, &option);
            lines.join("\n") + "\n"
        }
        None => format!("{}\nadvanced:\n    {}\n", text.trim_end(), ON).trim_start().to_string(),
    }
}

/// Anche la chat vocale passa dal nostro collegamento, quindi ascolta solo qui.
fn voice_config(server: &Server) -> std::io::Result<()> {
    let folder = if server.software().has_plugins() { "plugins/voicechat" } else { "config/voicechat" };
    let dir = server.path().join(folder);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("voicechat-server.properties");
    let original = std::fs::read_to_string(&path).unwrap_or_default();
    let port = super::link::VOICE_PORT.to_string();
    std::fs::write(path, edit_properties(&original, &[("port", port), ("bind_address", "127.0.0.1".into())]))
}

// ---------- Aggiunte dei preset ----------

/// Quale progetto di Modrinth realizza un interruttore, per quel tipo di server.
/// Vuoto = non serve niente; `None` = su quel tipo di server non si può.
pub fn addon_projects(option: &str, software: Software) -> Option<&'static [&'static str]> {
    use Loader::*;
    let plugins = software.has_plugins();
    let loader = software.client_loader();
    let knot = matches!(loader, Fabric | Quilt) && !plugins;
    let modded = matches!(software, Software::Modded(_));
    match option {
        "undo" if plugins => Some(&["coreprotect"]),
        "undo" if knot => Some(&["ledger"]),
        "noCheats" if plugins || knot => Some(&["grimac"]),
        "smooth" => Some(match software {
            Software::Modded(Fabric | Quilt) => &["lithium", "ferrite-core", "krypton"],
            Software::Modded(NeoForge) => &["lithium", "ferrite-core"],
            Software::Modded(_) => &["ferrite-core"],
            _ => &[],
        }),
        "pregen" if plugins || modded => Some(&["chunky"]),
        "homes" if plugins => Some(&["essentialsx"]),
        "homes" if knot => Some(&["essential-commands"]),
        "voice" if plugins || modded => Some(&["simple-voice-chat"]),
        "skins" if plugins => Some(&["skinsrestorer"]),
        // Quasi lo stesso nome, ma è un'altra mod: SkinsRestorer su Fabric e NeoForge
        // tiene fermo per 40 secondi chi entra la prima volta, e il gioco rinuncia a 30.
        "skins" if modded => Some(&["skinrestorer"]),
        // Le skin se le scambiano già i launcher (`skins.rs`): quelle aggiunte servono
        // in più, per chi arriva mentre gli altri stanno già giocando.
        "skins" | "approve" | "autoStop" | "backups" => Some(&[]),
        _ => None,
    }
}

/// Tutti gli interruttori, col nome che usa la pagina.
fn switches(o: &Options) -> [(&'static str, bool); 10] {
    [
        ("approve", o.approve),
        ("undo", o.undo),
        ("noCheats", o.no_cheats),
        ("smooth", o.smooth),
        ("pregen", o.pregen),
        ("autoStop", o.auto_stop),
        ("homes", o.homes),
        ("voice", o.voice),
        ("skins", o.skins),
        ("backups", o.backups),
    ]
}

/// Quali interruttori hanno senso su quel tipo di server.
pub fn possible_options(software: Software) -> Vec<&'static str> {
    switches(&Options::default()).into_iter().map(|(k, _)| k).filter(|k| addon_projects(k, software).is_some()).collect()
}

/// Installa le aggiunte degli interruttori accesi e toglie quelle degli spenti.
/// Restituisce le nuove aggiunte e gli interruttori che non si sono potuti accontentare.
pub async fn sync_addons(server: &Server) -> (Vec<(String, Vec<String>)>, Vec<String>) {
    let software = server.software();
    let Some((kind, loader)) = software.addons() else { return (Vec::new(), Vec::new()) };
    let folder = server.path().join(content::folder_for(kind));
    let mut kept = Vec::new();
    let mut problems = Vec::new();
    for (option, on) in switches(&server.options) {
        let before = server.addons.iter().find(|(o, _)| o == option);
        let projects = addon_projects(option, software).unwrap_or_default();
        if !on || projects.is_empty() {
            for file in before.map(|(_, f)| f.as_slice()).unwrap_or_default() {
                let used_elsewhere = server.addons.iter().any(|(o, f)| o != option && f.contains(file));
                if let (false, Ok(name)) = (used_elsewhere, utils::bare_file_name(file)) {
                    let _ = std::fs::remove_file(folder.join(name));
                }
            }
            continue;
        }
        if let Some((_, files)) = before {
            if files.iter().all(|f| folder.join(f).is_file()) {
                kept.push((option.to_string(), files.clone()));
                continue;
            }
        }
        let mut files = Vec::new();
        for project in projects {
            match modrinth::install(&server.path(), kind, project, loader, &server.version).await {
                Ok(report) => files.extend(report.installed),
                Err(e) => {
                    eprintln!("[NovaCraft] {}: {}", project, e);
                    if option != "skins" && !problems.iter().any(|p| p == option) {
                        problems.push(option.to_string());
                    }
                }
            }
        }
        if !files.is_empty() {
            kept.push((option.to_string(), files));
        }
    }
    (kept, problems)
}

// ---------- Mod e mondi presi da un'isola ----------

/// Copia sul server le mod di un'isola, separando quelle che servono solo a chi gioca.
pub async fn copy_mods(island: &Path, server: &Path, client_only: &HashSet<String>) -> Result<(usize, usize), String> {
    let mods = island.join("mods");
    let hashes = content::hashes(&mods).await;
    let known = modrinth::identify(hashes.keys().cloned().collect()).await;
    let (mut shared, mut only_client) = (0, 0);
    for (sha1, file) in &hashes {
        if !content::is_mod_file(file) {
            continue; // spente
        }
        let from = mods.join(file);
        let client = client_only.contains(sha1)
            || known.get(sha1).map_or_else(|| content::is_client_only(&from), |k| !k.server);
        let to = server.join(if client { CLIENT_MODS } else { "mods" });
        std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        std::fs::copy(&from, to.join(file)).map_err(|e| format!("Impossibile copiare {}: {}", file, e))?;
        if client {
            only_client += 1;
        } else {
            shared += 1;
        }
    }
    // Le impostazioni delle mod devono essere uguali da tutte e due le parti.
    for folder in ["config", "defaultconfigs", "kubejs", "scripts", "global_packs"] {
        copy_folder(&island.join(folder), &server.join(folder))?;
    }
    Ok((shared, only_client))
}

pub fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(from) else { return Ok(()) };
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let target = to.join(entry.file_name());
        match entry.file_type() {
            Ok(t) if t.is_dir() => copy_folder(&entry.path(), &target)?,
            // Un gioco aperto tiene occupato questo file: il server ne fa uno suo.
            Ok(t) if t.is_file() && entry.file_name() != "session.lock" => {
                std::fs::copy(entry.path(), &target)
                    .map_err(|e| format!("Impossibile copiare {}: {}", entry.path().display(), e))?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Mette nel server una copia di un mondo: l'originale non si tocca.
pub fn copy_world(island: &Path, folder: &str, server: &Path) -> Result<(), String> {
    let from = island.join("saves").join(utils::bare_file_name(folder)?);
    if !from.join("level.dat").is_file() {
        return Err("Mondo non trovato".to_string());
    }
    copy_folder(&from, &server.join(WORLD))
}

// ---------- Copie di sicurezza ----------

const KEEP_BACKUPS: usize = 7;

/// Una copia del mondo del server. Le più vecchie lasciano il posto alle nuove.
pub fn backup(server: &Server, label: &str) -> Result<String, String> {
    use std::io::Write;
    let dir = server.path();
    let backups = dir.join("backups");
    let fail = |e: std::io::Error| format!("Copia non riuscita: {}", e);
    std::fs::create_dir_all(&backups).map_err(fail)?;
    let name = format!("mondo_{}.zip", utils::safe_file_name(label));
    let partial = backups.join("copia.part");
    let write = || -> std::io::Result<()> {
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(std::fs::File::create(&partial)?));
        for folder in world_folders(&dir) {
            worlds::add_folder(&mut zip, &dir.join(&folder), &folder).map_err(std::io::Error::other)?;
        }
        zip.finish()?.flush()?;
        std::fs::rename(&partial, backups.join(&name))
    };
    write().inspect_err(|_| drop(std::fs::remove_file(&partial))).map_err(fail)?;
    for old in list_backups(server).into_iter().skip(KEEP_BACKUPS) {
        let _ = std::fs::remove_file(backups.join(old.file));
    }
    Ok(name)
}

/// Paper mette Nether ed End in cartelle a parte.
fn world_folders(dir: &Path) -> Vec<String> {
    [WORLD.to_string(), format!("{}_nether", WORLD), format!("{}_the_end", WORLD)]
        .into_iter()
        .filter(|f| dir.join(f).is_dir())
        .collect()
}

#[derive(serde::Serialize)]
pub struct Backup {
    pub file: String,
    pub time: u64,
    pub size: u64,
}

pub fn list_backups(server: &Server) -> Vec<Backup> {
    let mut list: Vec<Backup> = std::fs::read_dir(server.path().join("backups"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".zip"))
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some(Backup { file: e.file_name().to_string_lossy().to_string(), time: utils::modified_ms(&meta), size: meta.len() })
        })
        .collect();
    list.sort_by_key(|b| std::cmp::Reverse(b.time));
    list
}

/// Torna a una copia. Il mondo di adesso finisce nel cestino del launcher.
pub fn restore_backup(server: &Server, file: &str) -> Result<(), String> {
    let dir = server.path();
    let path = dir.join("backups").join(utils::bare_file_name(file)?);
    let reader = std::io::BufReader::new(std::fs::File::open(&path).map_err(|e| format!("Copia non leggibile: {}", e))?);
    let mut zip = zip::ZipArchive::new(reader).map_err(|e| format!("Copia danneggiata: {}", e))?;
    // Prima si estrae a parte: se la copia fosse rovinata, il mondo resta com'è.
    let fresh = dir.join("ripristino.tmp");
    let _ = std::fs::remove_dir_all(&fresh);
    zip.extract(&fresh).map_err(|e| format!("Copia danneggiata: {}", e))?;
    if !fresh.join(WORLD).join("level.dat").is_file() {
        let _ = std::fs::remove_dir_all(&fresh);
        return Err("Questa copia non contiene un mondo".to_string());
    }
    for folder in world_folders(&dir) {
        crate::files::trash(&dir.join(folder))?;
    }
    for entry in std::fs::read_dir(&fresh).map_err(|e| e.to_string())?.flatten() {
        std::fs::rename(entry.path(), dir.join(entry.file_name())).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_dir_all(&fresh);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skins_plugin_waits_for_us() {
        assert_eq!(no_join_skins(""), "advanced:\n    disableOnJoinSkins: true\n");
        let on = no_join_skins("a: 1\nadvanced:\n    disableOnJoinSkins: false\n    b: 2\n");
        assert_eq!(on, "a: 1\nadvanced:\n    disableOnJoinSkins: true\n    b: 2\n");
        assert_eq!(no_join_skins(&on), on);
        assert_eq!(no_join_skins("advanced:\n    b: 2\n"), "advanced:\n    disableOnJoinSkins: true\n    b: 2\n");
        assert_eq!(no_join_skins("a: 1\n"), "a: 1\nadvanced:\n    disableOnJoinSkins: true\n");
    }

    #[test]
    fn properties_keep_what_we_do_not_know() {
        let old = "#Minecraft server properties\nmotd=Vecchio\nlevel-seed=42\nserver-port=25565\n";
        let mut server = Server { name: "Città".into(), version: "26.3".into(), ..Server::default() };
        let new = edit_properties(old, &properties(&server, 41000));
        assert!(new.contains("level-seed=42") && new.contains("motd=Citt\\u00e0\n") && new.contains("server-port=41000"));
        assert!(new.contains("server-ip=127.0.0.1") && new.contains("online-mode=false") && new.contains("gamemode=survival"));
        assert_eq!(new.matches("motd=").count(), 1);
        server.version = "1.8.8".into();
        let ancient = edit_properties("", &properties(&server, 1));
        assert!(ancient.contains("gamemode=0\n") && ancient.contains("difficulty=2\n"));
    }

    #[test]
    fn presets_know_their_limits() {
        assert_eq!(addon_projects("undo", Software::Paper).unwrap(), ["coreprotect"]);
        assert!(addon_projects("undo", Software::Modded(Loader::Forge)).is_none());
        assert!(addon_projects("homes", Software::Vanilla).is_none());
        assert!(possible_options(Software::Vanilla).contains(&"approve"));
        assert!(!possible_options(Software::Vanilla).contains(&"voice"));
        assert!(possible_options(Software::Modded(Loader::NeoForge)).contains(&"pregen"));
    }

    #[test]
    fn backups_go_and_come_back() {
        let dir = std::env::temp_dir().join(format!("novacraft-server-{}", std::process::id()));
        let server = Server { dir: dir.to_string_lossy().to_string(), ..Server::default() };
        std::fs::create_dir_all(dir.join("world/region")).unwrap();
        std::fs::create_dir_all(dir.join("world_nether")).unwrap();
        std::fs::write(dir.join("world/level.dat"), b"prima").unwrap();
        std::fs::write(dir.join("world_nether/x"), b"n").unwrap();
        for i in 0..9 {
            backup(&server, &format!("{}", i)).unwrap();
        }
        assert_eq!(list_backups(&server).len(), KEEP_BACKUPS);
        std::fs::write(dir.join("backups/finta.zip"), b"no").unwrap();
        assert!(restore_backup(&server, "finta.zip").is_err());
        assert!(restore_backup(&server, "../x").is_err());
        assert_eq!(std::fs::read(dir.join("world/level.dat")).unwrap(), b"prima");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
