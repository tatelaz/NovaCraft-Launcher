//! Le skin di chi gioca insieme.
//!
//! Senza accesso Microsoft Minecraft non le manda agli altri giocatori, quindi se
//! le scambiano i launcher: chi bussa porta la sua, chi ospita le tiene e le dà a
//! chi entra. In gioco le mostra `skinpack`, con qualsiasi versione e senza mod.

use base64::{engine::general_purpose::STANDARD, Engine};
use std::path::PathBuf;

use super::store::Server;
use crate::minecraft::{downloader, skinpack};
use crate::{files, utils};

/// Un nome e il PNG della sua skin.
pub type Worn = (String, Vec<u8>);
/// Come viaggiano: il PNG diventa testo.
pub type Sent = (String, String);

/// Quanto possono occupare tutte insieme in un messaggio.
const MAX_TOTAL: usize = 256 * 1024;

fn file(server: &Server, name: &str) -> PathBuf {
    server.path().join("novacraft-skins").join(format!("{}.png", utils::safe_file_stem(name)))
}

/// La skin di questo launcher, pronta da mandare, e se è stata caricata a mano.
pub async fn mine(name: &str) -> Option<(String, bool)> {
    let (png, custom) = files::skin_png(name).await?;
    skinpack::tidy(&png).ok().map(|p| (STANDARD.encode(p), custom))
}

/// Le aggiunte che mettono le skin sul server conoscono solo quelle degli account,
/// e coprirebbero quelle caricate a mano. Quando uno entra si dice loro cosa fare:
/// questo è il comando per la console.
pub fn on_join(server: &Server, name: &str, custom: bool) -> Option<String> {
    if !has_addon(server) {
        return None;
    }
    match (server.software().has_plugins(), custom) {
        // SkinsRestorer da solo non fa niente: gliel'ha detto `setup::skins_config`.
        (true, true) => None,
        (true, false) => Some(format!("skin set {0} {0}", name)),
        (false, true) => Some(format!("skin clear {}", name)),
        (false, false) => Some(format!("skin set mojang {0} {0}", name)),
    }
}

/// C'è l'aggiunta messa dall'interruttore?
pub fn has_addon(server: &Server) -> bool {
    server.addons.iter().any(|(option, files)| option == "skins" && !files.is_empty())
}

/// Chi è appena entrato porta una skin caricata a mano?
pub async fn is_custom(server: &Server, host: &str, name: &str) -> bool {
    if name == host {
        return files::skin_png(host).await.is_some_and(|(_, custom)| custom);
    }
    server.friends.iter().any(|f| f.allowed && f.custom && f.name == name)
}

/// Tiene da parte la skin di chi è entrato. Arriva da un altro computer: si
/// salva solo se è davvero una skin, e ridisegnata da noi.
pub fn keep(server: &Server, name: &str, sent: Option<&str>) {
    let path = file(server, name);
    let png = sent.and_then(|s| STANDARD.decode(s).ok()).and_then(|d| skinpack::tidy(&d).ok());
    match png {
        Some(png) => drop(downloader::write_atomic(&path, &png)),
        None => drop(std::fs::remove_file(path)),
    }
}

/// Le skin degli amici che possono entrare: prima chi si è visto da poco.
pub fn friends(server: &Server) -> Vec<Worn> {
    if !server.options.skins {
        return Vec::new();
    }
    let mut friends: Vec<_> = server.friends.iter().filter(|f| f.allowed).collect();
    friends.sort_by_key(|f| std::cmp::Reverse(f.last_seen));
    friends.into_iter().filter_map(|f| Some((f.name.clone(), std::fs::read(file(server, &f.name)).ok()?))).collect()
}

/// Tutto quello che serve a chi entra: la skin di chi ospita e quelle degli amici.
pub async fn for_guest(server: &Server, host: &str, guest: &str) -> Vec<Sent> {
    if !server.options.skins {
        return Vec::new();
    }
    let mut all: Vec<Sent> = mine(host).await.map(|(s, _)| (host.to_string(), s)).into_iter().collect();
    all.extend(friends(server).into_iter().filter(|(n, _)| n != guest).map(|(n, png)| (n, STANDARD.encode(png))));
    let mut room = MAX_TOTAL;
    all.retain(|(_, s)| match room.checked_sub(s.len()) {
        Some(left) => {
            room = left;
            true
        }
        None => false,
    });
    all
}

pub fn unpack(sent: Vec<Sent>) -> Vec<Worn> {
    sent.into_iter().filter_map(|(n, s)| Some((n, STANDARD.decode(s).ok()?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::store::Friend;

    #[test]
    fn addons_leave_custom_skins_alone() {
        let mut server = Server { software: "paper".into(), ..Server::default() };
        assert_eq!(on_join(&server, "CR7", false), None); // nessuna aggiunta, nessun comando
        server.addons = vec![("skins".into(), vec!["x.jar".into()])];
        assert_eq!(on_join(&server, "CR7", true), None);
        assert_eq!(on_join(&server, "CR7", false).as_deref(), Some("skin set CR7 CR7"));
        server.software = "fabric".into();
        assert_eq!(on_join(&server, "CR7", true).as_deref(), Some("skin clear CR7"));
        assert_eq!(on_join(&server, "CR7", false).as_deref(), Some("skin set mojang CR7 CR7"));
    }

    #[test]
    fn friends_bring_their_skin() {
        let dir = std::env::temp_dir().join(format!("novacraft-skins-{}", std::process::id()));
        let f = |name: &str, allowed, last_seen| Friend { key: name.into(), name: name.into(), allowed, last_seen, custom: false };
        let mut server = Server {
            dir: dir.to_string_lossy().to_string(),
            friends: vec![f("Ricky", true, 1), f("Sofi", true, 2), f("Teo", false, 3)],
            ..Server::default()
        };
        let skin = STANDARD.encode(skinpack::tests::sample(64, true));
        for name in ["Ricky", "Sofi", "Teo"] {
            keep(&server, name, Some(&skin));
        }
        let names = |s: &Server| friends(s).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(names(&server), ["Sofi", "Ricky"]); // Teo non può entrare
        // Una cosa che non è una skin non si salva, e senza skin si toglie la vecchia
        keep(&server, "Sofi", Some(&STANDARD.encode(b"MZ un programma")));
        assert_eq!(names(&server), ["Ricky"]);
        keep(&server, "Ricky", None);
        assert!(names(&server).is_empty());
        keep(&server, "Ricky", Some(&skin));
        server.options.skins = false;
        assert!(names(&server).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
