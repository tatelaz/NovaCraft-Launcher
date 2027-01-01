//! Mette a posto la cartella di un server prima di accenderlo: impostazioni,
//! permessi, aggiunte dei preset e mod prese da un'isola.

use serde_json::json;
use std::collections::HashSet;
use std::path::Path;

use super::store::{Options, Server, Software};
use crate::minecraft::{content, needs};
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
        // Tante mappe (gare, avventure) funzionano coi blocchi comandi: nel gioco da
        // soli vanno sempre, qui no se non lo si dice. Li può mettere solo chi ospita.
        ("enable-command-block", "true".into()),
        // Per portare chi gioca nel server nuovo quando passa di mano (`relay.rs`).
        ("accepts-transfers", "true".into()),
        ("sync-chunk-writes", (!server.options.smooth).to_string()),
    ]
}

/// Le regole che da Minecraft 1.21.9 non stanno più in quel file ma nel mondo:
/// si dicono al server appena è acceso.
pub fn rule_commands(server: &Server) -> Vec<String> {
    if version_key(&server.version) < version_key("1.21.9") {
        return Vec::new();
    }
    vec![format!("gamerule pvp {}", server.rules.pvp)]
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
    // Anche gli altri a cui è affidato: domani potrebbero ospitarlo loro.
    for keeper in server.relay.iter().flat_map(|r| &r.keepers).filter(|k| k.name != host && !k.name.is_empty()) {
        add_operator(&dir, &server.version, &keeper.name).map_err(fail)?;
    }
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
        let old = std::fs::read_to_string(dir.join("ops.txt")).unwrap_or_default();
        if old.lines().any(|l| l.eq_ignore_ascii_case(name)) {
            return Ok(());
        }
        return std::fs::write(dir.join("ops.txt"), format!("{}{}\n", old, name.to_lowercase()));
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
            // Anche spenta va bene: se l'ha spenta il dottore, rimetterla la farebbe ricadere.
            if files.iter().all(|f| folder.join(f).is_file() || folder.join(format!("{}.disabled", f)).is_file()) {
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
    for folder in mod_folders(island) {
        copy_folder(&island.join(&folder), &server.join(&folder))?;
    }
    Ok((shared, only_client))
}

/// Le cartelle che si sa che servono alle mod.
const MOD_FOLDERS: [&str; 9] =
    ["config", "defaultconfigs", "kubejs", "scripts", "global_packs", "addons", "datapacks", "openloader", "tacz"];
/// Quelle del gioco, di chi gioca o del launcher: sul server non servono.
const NOT_MOD_FOLDERS: [&str; 44] = [
    "mods", "saves", "resourcepacks", "shaderpacks", "texturepacks", "screenshots", "logs", "crash-reports", "backups",
    "assets", "libraries", "versions", "natives", "runtimes", "instances", "servers", "server-files", "server-resource-packs",
    "launcher-cache", "launcher-trash", "segnalazioni", "skins", "stats", "downloads", "data", "debug", "bin", "replay_recordings",
    "replay_videos", "journeymap", "xaero", "xaerowaypoints", "xaeroworldmap", "schematics", "syncmatics", "essential", "emotes",
    "fancymenu_data", "local", "cache", "distant_horizons_server_data", "voxy", "wurst", "novacraft-skins",
];
/// Una cartella sconosciuta più grande di così non è un'impostazione.
const MAX_UNKNOWN: u64 = 64 << 20;

/// Le cartelle di un'isola da portare anche sul server. Ogni mod può inventarsi la
/// sua (i lucky block stanno in `addons`), quindi oltre a quelle note si prendono
/// anche le sconosciute, se sono piccole.
fn mod_folders(island: &Path) -> Vec<String> {
    // L'isola principale divide la cartella col launcher: lì solo quelle note.
    let shared = island == utils::get_novacraft_dir();
    let mut found: Vec<String> = std::fs::read_dir(island)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| {
            let low = name.to_lowercase();
            MOD_FOLDERS.contains(&low.as_str())
                || (!shared && !low.starts_with('.') && !NOT_MOD_FOLDERS.contains(&low.as_str()) && utils::dir_size(&island.join(name)) < MAX_UNKNOWN)
        })
        .collect();
    found.sort();
    found
}

/// L'isola da cui è nato il server intanto può essere stata aggiornata: il server
/// prende le versioni più nuove, così chi entra ne trova una sola di ogni mod.
/// Restituisce i nomi delle mod aggiornate.
pub fn catch_up(island: &Path, server: &Path) -> Vec<String> {
    let theirs = needs::in_folder(&island.join("mods"));
    let mut done = Vec::new();
    for folder in ["mods", CLIENT_MODS] {
        let dir = server.join(folder);
        for (file, new) in &theirs {
            let here = needs::in_folder(&dir);
            let Some((old, _)) = here.iter().find(|(_, c)| new.is_newer_than(c)) else { continue };
            // Se con le altre mod (del server o di chi gioca) non parte, si resta come prima.
            let other = needs::in_folder(&server.join(if folder == "mods" { CLIENT_MODS } else { "mods" }));
            let mut cards: Vec<&needs::Card> = here.iter().filter(|(f, _)| f != old).chain(&other).map(|(_, c)| c).collect();
            let fresh = cards.len();
            cards.push(new);
            if needs::clash(&cards, fresh).is_some() || std::fs::copy(island.join("mods").join(file), dir.join(format!("{}.arriva", file))).is_err() {
                continue;
            }
            let swapped = crate::files::trash(&dir.join(old)).is_ok() && std::fs::rename(dir.join(format!("{}.arriva", file)), dir.join(file)).is_ok();
            if swapped {
                done.push(new.title());
            } else {
                let _ = std::fs::remove_file(dir.join(format!("{}.arriva", file)));
            }
        }
    }
    done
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
    fn islands_lend_everything_mods_need() {
        let dir = std::env::temp_dir().join(format!("novacraft-cartelle-{}", std::process::id()));
        for f in ["config/a.toml", "addons/lucky/b.zip", "mia_mod/c.json", "saves/M/level.dat", "XaeroWaypoints/x.txt", ".fabric/y", "mods/m.jar"] {
            let path = dir.join(f);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        assert_eq!(mod_folders(&dir), ["addons", "config", "mia_mod"]);

        // Le versioni più nuove dell'isola passano al server, le altre no
        let jar = |path: std::path::PathBuf, id: &str, version: &str, wants: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
            zip.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut zip, format!(r#"{{"id":"{0}","name":"{0}","version":"{1}","depends":{{{2}}}}}"#, id, version, wants).as_bytes()).unwrap();
            zip.finish().unwrap();
        };
        let (island, server) = (dir.join("isola"), dir.join("server"));
        jar(island.join("mods/a-2.jar"), "a", "2.0", "");
        jar(island.join("mods/b-1.jar"), "b", "1.0", "");
        jar(island.join("mods/c-9.jar"), "c", "9.0", r#""base":">=5""#);
        jar(server.join("mods/a-1.jar"), "a", "1.0", "");
        jar(server.join("mods/b-2.jar"), "b", "2.0", "");
        jar(server.join("mods/base.jar"), "base", "1.0", "");
        jar(server.join("mods-amici/c-1.jar"), "c", "1.0", "");
        jar(server.join("mods/c-1.jar"), "c", "1.0", "");
        let done = catch_up(&island, &server);
        assert!(done.contains(&"a 2.0".to_string()) && !done.iter().any(|d| d.starts_with('b')), "{:?}", done);
        assert!(server.join("mods/a-2.jar").is_file() && !server.join("mods/a-1.jar").exists());
        assert!(server.join("mods/b-2.jar").is_file());
        for folder in ["mods", CLIENT_MODS] {
            assert!(server.join(folder).join("c-1.jar").is_file(), "c vuole una base che qui non c'è");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn new_versions_get_their_rules_by_command() {
        let mut server = Server { version: "1.21.8".into(), ..Server::default() };
        server.rules.pvp = false;
        assert!(rule_commands(&server).is_empty());
        server.version = "26.4.1".into();
        assert_eq!(rule_commands(&server), ["gamerule pvp false"]);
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
