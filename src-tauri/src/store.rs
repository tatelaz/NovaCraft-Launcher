//! Tutto ciò che il launcher ricorda: impostazioni e profili ("isole").
//!
//! Sta in un solo file, `launcher.json`, scritto in modo atomico. A gestirlo è
//! il backend e non la pagina, così le ore di gioco si salvano anche quando la
//! finestra è chiusa per lasciare la memoria a Minecraft.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::minecraft::downloader::write_atomic;
use crate::minecraft::loader::Loader;
use crate::utils;

pub const BIOMES: [&str; 8] = [
    "plains", "cherry", "desert", "snow", "lagoon", "mushroom", "nether", "end",
];
const MAX_NAME: usize = 32;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Aspetto dell'isola: bioma e seme del generatore.
    pub biome: String,
    pub seed: u32,
    /// Versione di Minecraft; vuota = ancora da scegliere (l'interfaccia mette l'ultima).
    pub version: String,
    /// Il caricatore di mod: "vanilla", "fabric", "quilt", "forge" o "neoforge".
    pub loader: String,
    /// Versione precisa del caricatore, quando la decide un modpack; vuota = la più recente.
    pub loader_version: String,
    /// Memoria in MB; 0 = automatica.
    pub ram_mb: u32,
    /// Cartella di gioco: vuota = cartella principale, altrimenti relativa a quella.
    pub dir: String,
    pub play_secs: u64,
    /// Ultimo avvio, in millisecondi dal 1970.
    pub last_played: Option<u64>,
    /// L'invito del server in cui entra quest'isola, se è nata per quello.
    pub invite: String,
    /// È l'isola con cui chi ospita entra nel suo server: non si mostra fra le altre.
    pub hidden: bool,
    /// Il terreno fatto da chi gioca (o preso da un suo mondo): sta in `isole/`, e
    /// questo numero cresce a ogni modifica. 0 = quello inventato da ambiente e seme.
    pub land: u32,
    /// Ci sta ancora arrivando dentro un modpack: se il launcher si chiude a metà, al
    /// prossimo avvio se ne va (`drop_unfinished`), invece di sembrare pronta.
    pub unfinished: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            id: "default".into(),
            name: "Casa".into(),
            biome: "plains".into(),
            seed: 7,
            version: String::new(),
            loader: "vanilla".into(),
            loader_version: String::new(),
            ram_mb: 0,
            dir: String::new(),
            play_secs: 0,
            last_played: None,
            invite: String::new(),
            hidden: false,
            land: 0,
            unfinished: false,
        }
    }
}

impl Profile {
    /// Dove sta il terreno costruito da chi gioca.
    pub fn land_path(&self) -> PathBuf {
        utils::get_novacraft_dir().join("isole").join(format!("{}.json", utils::safe_file_stem(&self.id)))
    }

    pub fn game_dir(&self) -> PathBuf {
        let base = utils::get_novacraft_dir();
        if self.dir.trim().is_empty() {
            return base;
        }
        // `join` con un percorso assoluto lo usa così com'è (vecchi profili).
        base.join(&self.dir)
    }

    pub fn loader(&self) -> Loader {
        Loader::parse(&self.loader)
    }

    pub fn is_modded(&self) -> bool {
        self.loader() != Loader::Vanilla
    }

    /// Rimette in riga valori strani (file modificato a mano, versioni vecchie…).
    fn sanitize(&mut self) {
        self.name = clean_name(&self.name);
        if !BIOMES.contains(&self.biome.as_str()) {
            self.biome = BIOMES[0].into();
        }
        self.loader = self.loader().id().into();
        // Finisce in nomi di file e indirizzi: solo caratteri innocui.
        self.loader_version = if self.is_modded() { clean_build(&self.loader_version) } else { String::new() };
        if self.ram_mb != 0 {
            self.ram_mb = self.ram_mb.clamp(1024, 65536);
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub username: String,
    pub recent_names: Vec<String>,
    /// "auto" (segue l'ora), "dawn", "day", "sunset" o "night".
    pub sky: String,
    /// Isola animata.
    pub motion: bool,
    /// All'avvio del gioco chiudi la finestra per liberare memoria.
    pub free_on_play: bool,
    /// Installa da solo le nuove versioni del launcher.
    pub auto_update: bool,
    /// Manda da solo le segnalazioni dei crash. Si accende solo se lo sceglie chi gioca.
    pub auto_report: bool,
    /// Se il gioco si chiude da solo, prova ad aggiustarlo e lo fa ripartire.
    pub auto_fix: bool,
    /// Tiene da sole le copie dei mondi delle isole.
    pub auto_copies: bool,
    /// Comandi, lingua, volume e visuale uguali su tutte le isole.
    pub same_options: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            username: "Steve".into(),
            recent_names: Vec::new(),
            sky: "auto".into(),
            motion: true,
            free_on_play: true,
            auto_update: true,
            auto_report: false,
            auto_fix: true,
            auto_copies: true,
            same_options: true,
        }
    }
}

impl Settings {
    pub fn sanitize(&mut self) {
        self.username = clean_username(&self.username);
        if !["auto", "dawn", "day", "sunset", "night"].contains(&self.sky.as_str()) {
            self.sky = "auto".into();
        }
        self.recent_names.truncate(8);
    }

    pub fn remember_name(&mut self) {
        let name = self.username.clone();
        self.recent_names.retain(|n| *n != name);
        self.recent_names.insert(0, name);
        self.recent_names.truncate(8);
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Store {
    /// I profili delle versioni precedenti sono già stati portati dentro.
    pub imported: bool,
    /// Ultima versione del launcher usata: se cambia, si raccontano le novità.
    pub last_version: String,
    /// Ultimo aggiornamento che si è provato a installare, e le sue novità.
    pub update_tried: String,
    pub update_notes: String,
    pub settings: Settings,
    pub active: String,
    pub profiles: Vec<Profile>,
    /// Le isole tolte dall'elenco: la loro cartella c'è ancora, e si possono rimettere.
    pub removed: Vec<Removed>,
}

/// Un'isola tolta, e quando.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Removed {
    pub profile: Profile,
    pub when: u64,
}

impl Default for Store {
    fn default() -> Self {
        Store {
            imported: false,
            last_version: String::new(),
            update_tried: String::new(),
            update_notes: String::new(),
            settings: Settings::default(),
            active: "default".into(),
            profiles: vec![Profile::default()],
            removed: Vec::new(),
        }
    }
}

fn store_path() -> PathBuf {
    utils::get_novacraft_dir().join("launcher.json")
}

impl Store {
    pub fn load() -> Store {
        let path = store_path();
        let mut store = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<Store>(&text).unwrap_or_else(|e| {
                // Mai buttare via dati che non capiamo: mettiamo da parte il file.
                eprintln!("[NovaCraft] launcher.json non leggibile: {}", e);
                let _ = std::fs::rename(&path, path.with_extension("json.rotto"));
                Store::default()
            }),
            Err(_) => Store::default(),
        };
        store.normalize();
        store
    }

    pub fn normalize(&mut self) {
        self.settings.sanitize();
        if !self.profiles.iter().any(|p| p.id == "default") {
            self.profiles.insert(0, Profile::default());
        }
        for p in &mut self.profiles {
            p.sanitize();
        }
        if !self.profiles.iter().any(|p| p.id == self.active) {
            self.active = "default".into();
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&store_path(), text.as_bytes())
    }

    /// Cambia solo le impostazioni indicate. La pagina non rimanda tutto il resto: intanto
    /// può essere cambiato qui, e tornerebbe indietro.
    pub fn change_settings(&mut self, patch: &Value) -> Result<Settings, String> {
        let mut merged = serde_json::to_value(&self.settings).map_err(|e| e.to_string())?;
        for (key, value) in patch.as_object().into_iter().flatten().filter(|(k, _)| *k != "recentNames") {
            merged[key] = value.clone();
        }
        let mut settings: Settings = serde_json::from_value(merged).map_err(|e| format!("Impostazione non valida: {}", e))?;
        settings.sanitize();
        let before = std::mem::replace(&mut self.settings, settings);
        self.save().inspect_err(|_| self.settings = before)?;
        Ok(self.settings.clone())
    }

    /// Toglie un'isola dall'elenco, ricordandosela. I suoi file non si toccano.
    pub fn remove(&mut self, id: &str) -> Result<Profile, String> {
        let profile = self.profile(id)?.clone();
        self.profiles.retain(|p| p.id != id);
        self.removed.retain(|r| r.profile.id != id);
        self.removed.push(Removed { profile: profile.clone(), when: now_ms() });
        self.normalize();
        Ok(profile)
    }

    /// Rimette un'isola tolta, com'era.
    pub fn bring_back(&mut self, id: &str) -> Option<&mut Profile> {
        let at = self.removed.iter().position(|r| r.profile.id == id)?;
        let profile = self.removed.remove(at).profile;
        self.profiles.push(profile);
        self.profiles.last_mut()
    }

    /// Le isole rimaste a metà dall'ultima volta. Le toglie e dice quali erano.
    pub fn drop_unfinished(&mut self) -> Vec<Profile> {
        let (gone, good) = std::mem::take(&mut self.profiles).into_iter().partition(|p| p.unfinished);
        self.profiles = good;
        self.normalize();
        gone
    }

    /// Le novità da raccontare, se questa è la prima apertura dopo un aggiornamento.
    pub fn take_news(&mut self, version: &str) -> Option<String> {
        if self.last_version == version {
            return None;
        }
        let before = std::mem::replace(&mut self.last_version, version.to_string());
        let notes = std::mem::take(&mut self.update_notes);
        let _ = self.save();
        (!before.is_empty()).then_some(notes)
    }

    pub fn profile(&self, id: &str) -> Result<&Profile, String> {
        self.profiles
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "Quest'isola non esiste più".to_string())
    }

    pub fn profile_mut(&mut self, id: &str) -> Result<&mut Profile, String> {
        self.profiles
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| "Quest'isola non esiste più".to_string())
    }

    /// Nuovo profilo con la sua cartella separata.
    pub fn create(&mut self, draft: Profile) -> Result<Profile, String> {
        let mut id = format!("isola_{:x}", now_ms());
        while self.profiles.iter().any(|p| p.id == id) {
            id.push('x');
        }
        let mut profile = Profile {
            dir: format!("instances/{}", id),
            id,
            play_secs: 0,
            last_played: None,
            land: 0,
            ..draft
        };
        profile.sanitize();
        std::fs::create_dir_all(profile.game_dir())
            .map_err(|e| format!("Impossibile creare la cartella dell'isola: {}", e))?;
        self.active = profile.id.clone();
        self.profiles.push(profile.clone());
        Ok(profile)
    }

    /// Applica le modifiche dell'utente; identità, cartella e ore giocate non si toccano da qui.
    pub fn update(&mut self, id: &str, patch: Value) -> Result<Profile, String> {
        let current = self.profile_mut(id)?;
        let mut merged = serde_json::to_value(&*current).map_err(|e| e.to_string())?;
        if let (Some(target), Some(changes)) = (merged.as_object_mut(), patch.as_object()) {
            for key in ["name", "biome", "seed", "version", "loader", "loaderVersion", "ramMb"] {
                if let Some(v) = changes.get(key) {
                    target.insert(key.into(), v.clone());
                }
            }
        }
        let mut updated: Profile =
            serde_json::from_value(merged).map_err(|e| format!("Modifica non valida: {}", e))?;
        // La versione scelta da un modpack vale solo per quel caricatore su quel Minecraft.
        if updated.loader != current.loader || updated.version != current.version {
            updated.loader_version.clear();
        }
        updated.sanitize();
        *current = updated.clone();
        Ok(updated)
    }

    /// Porta dentro i profili salvati dalle versioni precedenti del launcher
    /// (che li tenevano nella memoria della pagina web).
    ///
    /// Può capitare due volte (il programma e `avvia.bat` avevano memorie
    /// separate): la seconda aggiunge solo ciò che manca, senza sovrascrivere.
    pub fn import_legacy(&mut self, settings: &Value, instances: &Value) {
        let base = utils::get_novacraft_dir();
        let first = !std::mem::replace(&mut self.imported, true);
        for inst in instances.as_array().into_iter().flatten() {
            let id = inst["id"].as_str().unwrap_or_default();
            if id.is_empty() || (!first && self.profiles.iter().any(|p| p.id == id)) {
                continue;
            }
            let mut profile = match self.profiles.iter().find(|p| p.id == id) {
                Some(existing) => existing.clone(),
                None => {
                    let h = hash(id);
                    Profile {
                        id: id.to_string(),
                        biome: BIOMES[1 + (h as usize % (BIOMES.len() - 1))].into(),
                        seed: h,
                        dir: legacy_dir(id, inst["customDir"].as_str().unwrap_or_default(), &base),
                        ..Profile::default()
                    }
                }
            };
            if let Some(name) = inst["name"].as_str().filter(|n| *n != "Predefinito") {
                profile.name = name.to_string();
            }
            if let Some(v) = inst["version"].as_str() {
                profile.version = v.to_string();
            }
            if let Some(l) = inst["loader"].as_str() {
                profile.loader = l.to_string();
            }
            // 2048 era il valore di partenza, non una scelta: meglio l'automatico.
            if let Some(ram) = inst["ramMb"].as_u64().filter(|r| *r != 2048) {
                profile.ram_mb = ram as u32;
            }
            match self.profiles.iter_mut().find(|p| p.id == id) {
                Some(slot) => *slot = profile,
                None => self.profiles.push(profile),
            }
        }

        if let Some(names) = settings["usernames"].as_array() {
            let known: Vec<String> = names.iter().filter_map(|n| n.as_str().map(clean_username)).collect();
            for name in known {
                if !self.settings.recent_names.contains(&name) {
                    self.settings.recent_names.push(name);
                }
            }
        }
        if !first {
            return self.normalize();
        }

        // Ancora più indietro versione, loader e memoria stavano fuori dai profili.
        if settings["schema"].as_u64() != Some(2) {
            if let Ok(p) = self.profile_mut("default") {
                if let Some(v) = settings["version"].as_str() {
                    p.version = v.to_string();
                }
                if let Some(l) = settings["loader"].as_str() {
                    p.loader = l.to_string();
                }
                if let Some(ram) = settings["ramMb"].as_u64().filter(|r| *r != 2048) {
                    p.ram_mb = ram as u32;
                }
            }
        }
        if let Some(name) = settings["username"].as_str() {
            self.settings.username = name.to_string();
        }
        if let Some(active) = settings["activeInstanceId"].as_str() {
            self.active = active.to_string();
        }
        self.normalize();
    }
}

/// I vecchi profili salvavano il percorso assoluto: se è quello standard lo rendo relativo.
fn legacy_dir(id: &str, custom_dir: &str, base: &std::path::Path) -> String {
    let standard = format!("instances/{}", utils::safe_file_stem(id));
    if custom_dir.trim().is_empty() || PathBuf::from(custom_dir) == base.join(&standard) {
        standard
    } else {
        custom_dir.to_string()
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// FNV-1a: lo stesso id dà sempre la stessa isola.
pub fn hash(text: &str) -> u32 {
    text.bytes()
        .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619))
}

/// Minecraft accetta solo lettere, numeri e underscore, al massimo 16 caratteri.
pub fn clean_username(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(16)
        .collect();
    if clean.is_empty() {
        "Steve".into()
    } else {
        clean
    }
}

/// La versione di un caricatore, o niente se ha caratteri che non dovrebbe avere.
pub fn clean_build(build: &str) -> String {
    let odd = |c: char| !(c.is_ascii_alphanumeric() || ".-+_".contains(c));
    if build.contains(odd) || build.contains("..") {
        String::new()
    } else {
        build.to_string()
    }
}

pub fn clean_name(name: &str) -> String {
    let clean: String = name.trim().chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    if clean.is_empty() {
        "Isola".into()
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn imports_old_profiles() {
        let mut s = Store::default();
        s.import_legacy(
            &json!({"schema": 2, "username": "CR7", "usernames": ["CR7", "ricky"], "activeInstanceId": "inst_1"}),
            &json!([
                {"id": "default", "name": "Predefinito", "version": "26.3", "loader": "fabric", "ramMb": 2048, "customDir": ""},
                {"id": "inst_1", "name": "PvP", "version": "1.20.1", "loader": "vanilla", "ramMb": 4096, "customDir": ""}
            ]),
        );
        assert_eq!(s.settings.username, "CR7");
        assert_eq!(s.active, "inst_1");
        assert_eq!(s.profiles.len(), 2);
        assert_eq!(s.profiles[0].name, "Casa");
        assert_eq!(s.profiles[0].version, "26.3");
        assert_eq!(s.profiles[0].loader, "fabric");
        assert_eq!(s.profiles[0].ram_mb, 0);
        assert_eq!(s.profiles[1].ram_mb, 4096);
        assert_eq!(s.profiles[1].dir, "instances/inst_1");
        // La seconda importazione aggiunge ma non sovrascrive
        s.import_legacy(
            &json!({"username": "altro", "usernames": ["altro", "CR7"], "version": "1.8"}),
            &json!([{"id": "inst_1", "name": "Cambiato"}, {"id": "inst_2", "name": "Nuovo"}]),
        );
        assert_eq!(s.profiles.len(), 3);
        assert_eq!(s.profiles[1].name, "PvP");
        assert_eq!(s.profiles[0].version, "26.3");
        assert_eq!(s.settings.username, "CR7");
        assert_eq!(s.settings.recent_names, ["CR7", "ricky", "altro"]);
    }

    #[test]
    fn imports_very_old_settings() {
        let mut s = Store::default();
        s.import_legacy(&json!({"username": "Lucky2755", "version": "26.3", "loader": "vanilla", "ramMb": 4096}), &json!([]));
        let p = &s.profiles[0];
        assert_eq!((p.version.as_str(), p.loader.as_str(), p.ram_mb), ("26.3", "vanilla", 4096));
        assert_eq!(s.settings.username, "Lucky2755");
    }

    #[test]
    fn update_protects_identity() {
        let mut s = Store::default();
        s.profiles[0].play_secs = 99;
        let p = s
            .update("default", json!({"name": "  Nuovo ", "dir": "C:/Windows", "id": "x", "playSecs": 0, "loader": "boh"}))
            .unwrap();
        assert_eq!(p.name, "Nuovo");
        assert_eq!(p.dir, "");
        assert_eq!(p.id, "default");
        assert_eq!(p.play_secs, 99);
        assert_eq!(p.loader, "vanilla");
    }

    #[test]
    fn modpack_loader_version_follows_the_loader() {
        let mut s = Store::default();
        let p = s.update("default", json!({"loader": "neoforge", "version": "1.21.1"})).unwrap();
        assert_eq!((p.loader.as_str(), p.loader_version.as_str()), ("neoforge", ""));
        s.profiles[0].loader_version = "21.1.73".into();
        // Un'altra modifica non la tocca, cambiare Minecraft o caricatore sì
        let same = json!({"name": "Altro", "loader": "neoforge", "version": "1.21.1"});
        assert_eq!(s.update("default", same).unwrap().loader_version, "21.1.73");
        assert_eq!(s.update("default", json!({"loader": "forge"})).unwrap().loader_version, "");
        s.profiles[0].loader_version = "../../x".into();
        s.normalize();
        assert_eq!(s.profiles[0].loader_version, "");
    }

    #[test]
    fn removed_islands_can_come_back() {
        let mut s = Store::default();
        s.profiles.push(Profile { id: "a".into(), name: "PvP".into(), ..Profile::default() });
        s.profiles.push(Profile { id: "b".into(), unfinished: true, ..Profile::default() });
        s.active = "b".into();
        assert_eq!(s.drop_unfinished().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["b"]);
        assert_eq!(s.active, "default");
        s.active = "a".into();
        assert_eq!(s.remove("a").unwrap().name, "PvP");
        assert_eq!((s.active.as_str(), s.profiles.len(), s.removed.len()), ("default", 1, 1));
        assert!(s.remove("a").is_err() && s.bring_back("boh").is_none());
        assert_eq!(s.bring_back("a").unwrap().name, "PvP");
        assert_eq!((s.profiles.len(), s.removed.len()), (2, 0));
        // Un file scritto dalle versioni di prima si legge lo stesso
        assert!(serde_json::from_str::<Store>(r#"{"active":"default"}"#).unwrap().removed.is_empty());
    }

    #[test]
    fn usernames() {
        assert_eq!(clean_username("Città 1"), "Citt1");
        assert_eq!(clean_username(""), "Steve");
        assert_eq!(clean_username("abcdefghijklmnopqrstuvwxyz").len(), 16);
    }
}
