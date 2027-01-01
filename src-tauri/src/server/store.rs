//! I server creati e chi ci può entrare: tutto in `servers.json`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

use super::names::{self, Claim};
use super::relay::Relay;
use crate::minecraft::downloader::write_atomic;
use crate::minecraft::loader::Loader;
use crate::store::{clean_username, now_ms, BIOMES};
use crate::utils;

/// Il programma che fa da server.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Software {
    Vanilla,
    /// Come Vanilla ma molto più veloce, e accetta i plugin.
    Paper,
    Purpur,
    /// Con le mod: Fabric, Quilt, Forge o NeoForge.
    Modded(Loader),
}

impl Software {
    pub const ALL: [Software; 7] = [
        Software::Paper,
        Software::Vanilla,
        Software::Purpur,
        Software::Modded(Loader::Fabric),
        Software::Modded(Loader::NeoForge),
        Software::Modded(Loader::Forge),
        Software::Modded(Loader::Quilt),
    ];

    pub fn parse(id: &str) -> Software {
        Self::ALL.into_iter().find(|s| s.id() == id).unwrap_or(Software::Paper)
    }

    pub fn id(self) -> &'static str {
        match self {
            Software::Vanilla => "vanilla",
            Software::Paper => "paper",
            Software::Purpur => "purpur",
            Software::Modded(l) => l.id(),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Software::Vanilla => "Vanilla",
            Software::Paper => "Paper",
            Software::Purpur => "Purpur",
            Software::Modded(l) => l.name(),
        }
    }

    pub fn has_plugins(self) -> bool {
        matches!(self, Software::Paper | Software::Purpur)
    }

    /// Il tipo di aggiunte che accetta, col nome della loro cartella e di Modrinth.
    pub fn addons(self) -> Option<(&'static str, Loader)> {
        match self {
            Software::Vanilla => None,
            Software::Paper | Software::Purpur => Some(("plugin", Loader::Paper)),
            Software::Modded(l) => Some(("mod", l)),
        }
    }

    /// Il caricatore che serve a chi entra.
    pub fn client_loader(self) -> Loader {
        match self {
            Software::Modded(l) => l,
            _ => Loader::Vanilla,
        }
    }
}

/// Gli interruttori dei preset.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Options {
    /// Chi entra la prima volta va approvato.
    pub approve: bool,
    /// Annullare i danni di qualcuno.
    pub undo: bool,
    pub no_cheats: bool,
    /// Aggiunte e impostazioni contro il lag.
    pub smooth: bool,
    /// Preparare il terreno prima che ci arrivino i giocatori.
    pub pregen: bool,
    pub auto_stop: bool,
    pub homes: bool,
    pub voice: bool,
    pub skins: bool,
    pub backups: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            approve: true,
            undo: true,
            no_cheats: false,
            smooth: true,
            pregen: true,
            auto_stop: true,
            homes: true,
            voice: false,
            skins: true,
            backups: true,
        }
    }
}

/// Le regole del mondo.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Rules {
    pub mode: String,
    pub difficulty: String,
    pub hardcore: bool,
    pub pvp: bool,
    /// Quanti blocchi (a gruppi di 16) si vedono in ogni direzione.
    pub view: u32,
    pub max_players: u32,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { mode: "survival".into(), difficulty: "normal".into(), hardcore: false, pvp: true, view: 10, max_players: 10 }
    }
}

/// Qualcuno che ha bussato almeno una volta.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Friend {
    /// La chiave del suo launcher: quella non si può copiare, il nome sì.
    pub key: String,
    pub name: String,
    pub allowed: bool,
    pub last_seen: u64,
    /// Porta una skin caricata a mano.
    pub custom: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Server {
    pub id: String,
    pub name: String,
    pub biome: String,
    pub seed: u32,
    pub software: String,
    pub version: String,
    /// Versione precisa di Forge o NeoForge, se la vuole un modpack.
    pub loader_version: String,
    /// Memoria in MB; 0 = automatica.
    pub ram_mb: u32,
    pub dir: String,
    pub options: Options,
    pub rules: Rules,
    pub friends: Vec<Friend>,
    /// Tutti i nomi usati qui, e di chi sono.
    pub names: Vec<Claim>,
    /// Il segreto dentro al link: rifacendolo, i vecchi inviti non valgono più.
    pub token: String,
    /// L'isola con cui chi ospita entra nel suo server.
    pub island: String,
    /// Il file del modpack da cui è nato.
    pub pack: Option<String>,
    /// Aggiunte messe dai preset: quale interruttore, e i file.
    pub addons: Vec<(String, Vec<String>)>,
    pub created: u64,
    pub last_on: Option<u64>,
    pub last_backup: Option<u64>,
    /// Il terreno intorno alla partenza è già pronto.
    pub pregenerated: bool,
    /// Se può passare di mano: la sua chiave e a chi è affidato.
    pub relay: Option<Relay>,
}

impl Default for Server {
    fn default() -> Self {
        Server {
            id: String::new(),
            name: "Il mio server".into(),
            biome: BIOMES[0].into(),
            seed: 1,
            software: "paper".into(),
            version: String::new(),
            loader_version: String::new(),
            ram_mb: 0,
            dir: String::new(),
            options: Options::default(),
            rules: Rules::default(),
            friends: Vec::new(),
            names: Vec::new(),
            token: String::new(),
            island: String::new(),
            pack: None,
            addons: Vec::new(),
            created: 0,
            last_on: None,
            last_backup: None,
            pregenerated: false,
            relay: None,
        }
    }
}

impl Server {
    pub fn software(&self) -> Software {
        Software::parse(&self.software)
    }

    pub fn path(&self) -> PathBuf {
        utils::get_novacraft_dir().join(&self.dir)
    }

    pub fn token_bytes(&self) -> [u8; 8] {
        let mut out = [0; 8];
        for (i, b) in out.iter_mut().enumerate() {
            *b = self.token.get(i * 2..i * 2 + 2).and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(0);
        }
        out
    }

    pub fn new_token(&mut self) {
        self.token = random_hex(8);
    }

    fn sanitize(&mut self) {
        self.name = crate::store::clean_name(&self.name);
        if !BIOMES.contains(&self.biome.as_str()) {
            self.biome = BIOMES[0].into();
        }
        self.software = self.software().id().into();
        self.loader_version = crate::store::clean_build(&self.loader_version);
        if self.ram_mb != 0 {
            self.ram_mb = self.ram_mb.clamp(1024, 65536);
        }
        let r = &mut self.rules;
        r.view = r.view.clamp(4, 24);
        r.max_players = r.max_players.clamp(1, 60);
        if !["survival", "creative", "adventure"].contains(&r.mode.as_str()) {
            r.mode = "survival".into();
        }
        if !["peaceful", "easy", "normal", "hard"].contains(&r.difficulty.as_str()) {
            r.difficulty = "normal".into();
        }
        if self.token.len() != 16 {
            self.new_token();
        }
        for f in &mut self.friends {
            f.name = clean_username(&f.name);
            if f.allowed {
                names::claim(&mut self.names, &f.name, &f.key);
            }
        }
    }
}

pub fn random_hex(bytes: usize) -> String {
    let mut out = vec![0; bytes];
    // Senza numeri casuali non si può fare un segreto: meglio fermarsi che inventarlo.
    getrandom::fill(&mut out).expect("numeri casuali non disponibili");
    out.iter().map(|b| format!("{:02x}", b)).collect()
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ServerStore {
    /// Le regole di Minecraft per i server (EULA) sono state accettate, da una persona.
    pub eula: bool,
    pub active: String,
    pub servers: Vec<Server>,
}

fn store_path() -> PathBuf {
    utils::get_novacraft_dir().join("servers.json")
}

impl ServerStore {
    pub fn load() -> ServerStore {
        let path = store_path();
        let mut store = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<ServerStore>(&text).unwrap_or_else(|e| {
                eprintln!("[NovaCraft] servers.json non leggibile: {}", e);
                let _ = std::fs::rename(&path, path.with_extension("json.rotto"));
                ServerStore::default()
            }),
            Err(_) => ServerStore::default(),
        };
        store.servers.iter_mut().for_each(Server::sanitize);
        store
    }

    pub fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&store_path(), text.as_bytes())
    }

    pub fn get(&self, id: &str) -> Result<&Server, String> {
        self.servers.iter().find(|s| s.id == id).ok_or_else(|| "Questo server non esiste più".to_string())
    }

    pub fn get_mut(&mut self, id: &str) -> Result<&mut Server, String> {
        self.servers.iter_mut().find(|s| s.id == id).ok_or_else(|| "Questo server non esiste più".to_string())
    }

    pub fn create(&mut self, draft: Server) -> Result<Server, String> {
        let id = format!("server_{:x}", now_ms());
        let mut server = Server {
            dir: format!("servers/{}", id),
            id,
            created: now_ms(),
            friends: Vec::new(),
            names: Vec::new(),
            token: String::new(),
            addons: Vec::new(),
            last_on: None,
            last_backup: None,
            pregenerated: false,
            relay: None,
            ..draft
        };
        server.sanitize();
        std::fs::create_dir_all(server.path()).map_err(|e| format!("Impossibile creare la cartella del server: {}", e))?;
        self.active = server.id.clone();
        self.servers.push(server.clone());
        Ok(server)
    }

    /// Applica le modifiche della pagina; amici, segreto e cartella si cambiano solo coi loro comandi.
    pub fn update(&mut self, id: &str, patch: Value) -> Result<Server, String> {
        let current = self.get_mut(id)?;
        let mut merged = serde_json::to_value(&*current).map_err(|e| e.to_string())?;
        for key in ["name", "biome", "seed", "software", "version", "ramMb", "options", "rules"] {
            match patch.get(key) {
                // Interruttori e regole: si cambia solo quello indicato.
                Some(Value::Object(part)) => part.iter().for_each(|(k, v)| merged[key][k] = v.clone()),
                Some(v) => merged[key] = v.clone(),
                None => {}
            }
        }
        let mut updated: Server = serde_json::from_value(merged).map_err(|e| format!("Modifica non valida: {}", e))?;
        if updated.software != current.software || updated.version != current.version {
            updated.loader_version.clear();
        }
        updated.sanitize();
        *current = updated.clone();
        Ok(updated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> ServerStore {
        let mut server = Server { id: "s".into(), software: "neoforge".into(), version: "1.21.1".into(), loader_version: "21.1.73".into(), ..Server::default() };
        server.sanitize();
        ServerStore { servers: vec![server], ..ServerStore::default() }
    }

    #[test]
    fn updates_only_what_is_allowed() {
        let mut s = sample();
        let token = s.servers[0].token.clone();
        assert_eq!(token.len(), 16);
        let patch = json!({"name": " Nuovo ", "token": "x", "dir": "C:/", "friends": [], "options": {"voice": true}, "rules": {"view": 99, "mode": "boh"}});
        let u = s.update("s", patch).unwrap();
        assert_eq!((u.name.as_str(), u.token.as_str(), u.dir.as_str()), ("Nuovo", token.as_str(), ""));
        assert!(u.options.voice && u.options.approve);
        assert_eq!((u.rules.view, u.rules.mode.as_str(), u.rules.max_players), (24, "survival", 10));
        assert_eq!(u.loader_version, "21.1.73");
        assert_eq!(s.update("s", json!({"version": "26.3"})).unwrap().loader_version, "");
    }

    #[test]
    fn tokens_become_bytes() {
        let mut s = Server { token: "00ff10a1b2c3d4e5".into(), ..Server::default() };
        assert_eq!(s.token_bytes(), [0, 255, 16, 161, 178, 195, 212, 229]);
        s.new_token();
        assert_ne!(s.token, "00ff10a1b2c3d4e5");
    }

    #[test]
    fn software_names() {
        for s in Software::ALL {
            assert_eq!(Software::parse(s.id()), s);
        }
        assert_eq!(Software::parse("forge").client_loader(), Loader::Forge);
        assert_eq!(Software::parse("purpur").client_loader(), Loader::Vanilla);
    }
}
