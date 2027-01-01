//! Comandi, lingua, volume e visuale uguali su tutte le isole.
//!
//! Minecraft tiene le impostazioni nella cartella di gioco, quindi ogni isola nuova
//! ripartirebbe da zero, in inglese. Qui c'è un foglio comune: prima di giocare si
//! copia nell'isola, dopo si segna ciò che è stato cambiato giocando.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::downloader::write_atomic;
use super::loader::version_key;
use crate::store::Profile;
use crate::utils;

type Values = BTreeMap<String, String>;

/// Quello che è di chi gioca, e non dell'isola. La distanza di visuale e la grafica
/// restano fuori: dipendono da quanto pesano le mod.
const SHARED: [&str; 34] = [
    "lang", "fov", "mouseSensitivity", "invertYMouse", "invertXMouse", "autoJump", "toggleCrouch", "toggleSprint", "toggleAttack",
    "toggleUse", "sprintWindow", "mainHand", "guiScale", "gamma", "bobView", "fovEffectScale", "screenEffectScale", "rawMouseInput",
    "mouseWheelSensitivity", "discrete_mouse_scroll", "attackIndicator", "showSubtitles", "directionalAudio", "hideLightningFlash",
    "chatScale", "chatOpacity", "chatVisibility", "chatWidth", "narrator", "tutorialStep", "skipMultiplayerWarning",
    "joinedFirstServer", "onboardAccessibility", "darkMojangStudiosBackground",
];
const FAMILIES: [&str; 2] = ["key_", "soundCategory_"];

fn is_shared(key: &str) -> bool {
    SHARED.contains(&key) || FAMILIES.iter().any(|f| key.starts_with(f))
}

/// Dalla 1.13 i tasti si scrivono in un altro modo: le due epoche non si mescolano.
#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(default)]
struct Sheet {
    modern: Values,
    /// La versione dei dati con cui sono stati scritti i valori moderni.
    modern_version: String,
    old: Values,
}

fn path() -> PathBuf {
    utils::get_novacraft_dir().join("impostazioni-comuni.json")
}

fn is_modern(version: &str) -> bool {
    version_key(version) >= version_key("1.13")
}

fn parse(text: &str) -> Values {
    text.lines().filter_map(|l| l.split_once(':')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

pub fn read(game_dir: &Path) -> Values {
    std::fs::read(game_dir.join("options.txt")).map(|d| parse(&String::from_utf8_lossy(&d))).unwrap_or_default()
}

/// Fino alla 1.10 la lingua si scriveva "it_IT".
fn lang_for(lang: &str, version: &str) -> String {
    match lang.split_once('_') {
        Some((a, b)) if version_key(version) < version_key("1.11") => format!("{}_{}", a, b.to_uppercase()),
        _ => lang.to_lowercase(),
    }
}

/// Prepara le impostazioni di un'isola che sta per partire. Restituisce com'erano,
/// per capire dopo che cosa si è cambiato giocando.
pub fn before_play(profile: &Profile, everyone: &[Profile]) -> Values {
    let mut sheet: Sheet = std::fs::read(path()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    if first_time(&mut sheet, everyone) {
        save(&sheet);
    }
    let dir = profile.game_dir();
    let original = std::fs::read_to_string(dir.join("options.txt")).unwrap_or_default();
    if let Some(text) = apply(&original, &sheet, &profile.version) {
        if let Err(e) = write_atomic(&dir.join("options.txt"), text.as_bytes()) {
            eprintln!("[NovaCraft] impostazioni comuni: {}", e);
        }
    }
    read(&dir)
}

/// Il file da scrivere, se cambia qualcosa.
fn apply(original: &str, sheet: &Sheet, version: &str) -> Option<String> {
    let modern = is_modern(version);
    let mut wanted = if modern { sheet.modern.clone() } else { sheet.old.clone() };
    let lang = sheet.modern.get("lang").or(sheet.old.get("lang"));
    if let Some(lang) = lang {
        wanted.insert("lang".into(), lang_for(lang, version));
    }
    let mut lines: Vec<String> = original.lines().map(String::from).collect();
    let has_version = lines.iter().any(|l| l.starts_with("version:"));
    if modern && !has_version {
        if sheet.modern_version.is_empty() {
            // Senza sapere di che epoca sono, i tasti il gioco li leggerebbe male.
            wanted.retain(|k, _| !k.starts_with("key_"));
        } else {
            lines.insert(0, format!("version:{}", sheet.modern_version));
        }
    }
    for (key, value) in &wanted {
        let line = format!("{}:{}", key, value);
        match lines.iter_mut().find(|l| l.split_once(':').is_some_and(|(k, _)| k == key)) {
            Some(old) => *old = line,
            None => lines.push(line),
        }
    }
    let text = lines.join("\n") + "\n";
    (parse(&text) != parse(original) && !wanted.is_empty()).then_some(text)
}

/// Segna sul foglio comune ciò che è cambiato mentre si giocava.
pub fn after_play(profile: &Profile, before: &Values) {
    let now = read(&profile.game_dir());
    let mut sheet: Sheet = std::fs::read(path()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    if learn(&mut sheet, before, &now, &profile.version) {
        save(&sheet);
    }
}

fn learn(sheet: &mut Sheet, before: &Values, now: &Values, version: &str) -> bool {
    let modern = is_modern(version);
    let changed: Vec<(String, String)> =
        now.iter().filter(|(k, v)| is_shared(k) && before.get(*k).is_some_and(|old| old != *v)).map(|(k, v)| (k.clone(), v.clone())).collect();
    if changed.is_empty() {
        return false;
    }
    if let Some((_, lang)) = changed.iter().find(|(k, _)| k == "lang") {
        sheet.modern.insert("lang".into(), lang.to_lowercase());
    }
    if modern {
        if let Some(v) = now.get("version") {
            sheet.modern_version = v.clone();
        }
    }
    let page = if modern { &mut sheet.modern } else { &mut sheet.old };
    for (k, v) in changed {
        if k != "lang" {
            page.insert(k, v);
        }
    }
    true
}

/// La prima volta si parte dall'isola giocata per ultima; la lingua è quella più
/// usata, e nel dubbio l'italiano, come il launcher.
fn first_time(sheet: &mut Sheet, everyone: &[Profile]) -> bool {
    if !sheet.modern.is_empty() || !sheet.old.is_empty() {
        return false;
    }
    let mut islands: Vec<&Profile> = everyone.iter().filter(|p| p.last_played.is_some() && !p.version.is_empty()).collect();
    islands.sort_by_key(|p| std::cmp::Reverse(p.last_played));
    let mut langs: BTreeMap<String, usize> = BTreeMap::new();
    for p in islands {
        let values = read(&p.game_dir());
        if let Some(l) = values.get("lang") {
            *langs.entry(l.to_lowercase()).or_default() += 1;
        }
        let modern = is_modern(&p.version);
        let page = if modern { &mut sheet.modern } else { &mut sheet.old };
        if page.is_empty() && values.len() > 10 {
            page.extend(values.iter().filter(|(k, _)| is_shared(k)).map(|(k, v)| (k.clone(), v.clone())));
            if modern {
                sheet.modern_version = values.get("version").cloned().unwrap_or_default();
            }
        }
    }
    let most = langs.values().max().copied().unwrap_or(0);
    let lang = match langs.get("it_it") {
        Some(n) if *n == most => "it_it".to_string(),
        _ => langs.into_iter().find(|(_, n)| *n == most).map_or("it_it".to_string(), |(l, _)| l),
    };
    sheet.modern.insert("lang".into(), lang);
    true
}

fn save(sheet: &Sheet) {
    if let Ok(text) = serde_json::to_vec_pretty(sheet) {
        let _ = write_atomic(&path(), &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet() -> Sheet {
        Sheet {
            modern: parse("lang:it_it\nfov:0.5\nkey_key.jump:key.keyboard.space\nsoundCategory_music:0.2"),
            modern_version: "4189".into(),
            old: parse("fov:0.1\nkey_key.jump:57"),
        }
    }

    #[test]
    fn new_islands_start_like_the_others() {
        let new = apply("", &sheet(), "1.21.4").unwrap();
        assert_eq!(new.lines().next(), Some("version:4189"));
        assert!(new.contains("lang:it_it\n") && new.contains("key_key.jump:key.keyboard.space\n"));
        // Chi ha già le sue: cambia solo ciò che è in comune
        let mine = "version:3465\nrenderDistance:8\nlang:en_us\nfov:0.0\n";
        let done = apply(mine, &sheet(), "1.20.1").unwrap();
        assert!(done.starts_with("version:3465\nrenderDistance:8\nlang:it_it\nfov:0.5\n"), "{}", done);
        assert!(apply(&done, &sheet(), "1.20.1").is_none());
        // I Minecraft antichi hanno i loro tasti, ma la stessa lingua
        let old = apply("", &sheet(), "1.8.9").unwrap();
        assert!(old.contains("lang:it_IT\n") && old.contains("key_key.jump:57\n") && !old.contains("version:"));
        // Senza sapere l'epoca, i tasti si lasciano stare
        let unsure = apply("", &Sheet { modern_version: String::new(), ..sheet() }, "1.21.4").unwrap();
        assert!(!unsure.contains("key_") && unsure.contains("lang:it_it"));
    }

    #[test]
    fn remembers_only_what_changed() {
        let mut s = sheet();
        let before = parse("version:5141\nlang:it_it\nfov:0.5\nrenderDistance:8\nkey_key.jump:key.keyboard.space");
        let now = parse("version:5141\nlang:it_it\nfov:0.9\nrenderDistance:32\nkey_key.jump:key.keyboard.x\nkey_key.nuovo:key.keyboard.g");
        assert!(learn(&mut s, &before, &now, "26.4.1"));
        assert_eq!((s.modern["fov"].as_str(), s.modern["key_key.jump"].as_str()), ("0.9", "key.keyboard.x"));
        assert!(!s.modern.contains_key("renderDistance") && !s.modern.contains_key("key_key.nuovo"));
        assert_eq!((s.modern_version.as_str(), s.old["fov"].as_str()), ("5141", "0.1"));
        assert!(!learn(&mut s, &now, &now, "26.4.1"));
        // Cambiata la lingua in un Minecraft antico vale per tutti
        assert!(learn(&mut s, &parse("lang:it_IT"), &parse("lang:en_US"), "1.8.9"));
        assert_eq!(s.modern["lang"], "en_us");
    }
}
