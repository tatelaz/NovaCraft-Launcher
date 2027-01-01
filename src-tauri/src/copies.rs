//! Copie di cartelle fatte a pezzi: di ogni copia si salva solo ciò che è cambiato.
//!
//! Un mondo di Minecraft è fatto di tanti file, e giocando un'ora ne cambiano pochi.
//! Ogni file si conserva una volta sola, col suo contenuto come nome; una "copia" è
//! soltanto l'elenco dei file che c'erano in quel momento. Così dieci copie occupano
//! poco più di una, farne un'altra è questione di un attimo, e fra due computer
//! basta mandarsi i pezzi che mancano (`server/relay.rs`).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::minecraft::downloader::write_atomic;
use crate::minecraft::session::lock;
use crate::store::now_ms;
use crate::utils;

/// Dove stanno i pezzi, dentro la cartella delle copie.
const PIECES: &str = "pezzi";
/// Un file toccato da così poco potrebbe cambiare ancora nello stesso istante.
const FRESH_MS: u64 = 2500;
const DAY: u64 = 24 * 60 * 60 * 1000;
/// Un pezzo messo da parte da così poco può essere di una copia non ancora finita.
const BUSY_MS: u64 = 60 * 60 * 1000;
/// Sotto questo spazio libero non si fanno copie da soli.
const SPARE: u64 = 4 << 30;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Piece {
    /// Il percorso dentro la cartella, sempre con le barre dritte.
    pub path: String,
    pub size: u64,
    /// Quando è stato modificato; 0 = da ricontrollare la prossima volta.
    #[serde(default)]
    pub time: u64,
    pub hash: String,
}

/// Una copia: che cosa c'era e quando.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Copy {
    pub time: u64,
    /// "auto", "mano" (chiesta da chi gioca) o "prima" (prima di qualcosa di delicato).
    pub why: String,
    pub files: Vec<Piece>,
}

impl Copy {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Un posto dove si tengono le copie di una cartella.
#[derive(Clone)]
pub struct Shelf(pub PathBuf);

pub fn hash_of(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}

fn is_hash(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Shelf {
    pub fn piece(&self, hash: &str) -> PathBuf {
        self.0.join(PIECES).join(&hash[..2]).join(hash)
    }

    pub fn has(&self, hash: &str) -> bool {
        is_hash(hash) && self.piece(hash).is_file()
    }

    /// Tutte le copie, dalla più nuova.
    pub fn list(&self) -> Vec<Copy> {
        let mut all: Vec<Copy> = std::fs::read_dir(&self.0)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
            .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
            .collect();
        all.sort_by_key(|c| std::cmp::Reverse(c.time));
        all
    }

    pub fn latest(&self) -> Option<Copy> {
        self.list().into_iter().next()
    }

    pub fn get(&self, time: u64) -> Option<Copy> {
        serde_json::from_slice(&std::fs::read(self.0.join(format!("{}.json", time))).ok()?).ok()
    }

    pub fn save(&self, copy: &Copy) -> Result<(), String> {
        let text = serde_json::to_vec(copy).map_err(|e| e.to_string())?;
        write_atomic(&self.0.join(format!("{}.json", copy.time)), &text)
    }

    /// Mette un pezzo da parte, se non c'è già. Il nome lo decide il contenuto.
    pub fn store(&self, data: &[u8]) -> Result<String, String> {
        let hash = hash_of(data);
        let path = self.piece(&hash);
        if !path.is_file() {
            write_atomic(&path, data)?;
        }
        Ok(hash)
    }

    /// Fa una copia di una cartella. `skip` dice quali percorsi lasciare fuori e `stop`
    /// se bisogna smettere (il gioco si sta riaprendo): in quel caso non resta niente a metà.
    pub fn take(&self, from: &Path, why: &str, skip: &dyn Fn(&str) -> bool, stop: &dyn Fn() -> bool) -> Result<Copy, String> {
        let before: HashMap<String, Piece> = self.latest().map(|c| c.files.into_iter().map(|f| (f.path.clone(), f)).collect()).unwrap_or_default();
        let started = now_ms();
        let mut found = Vec::new();
        walk(from, "", skip, &mut found)?;
        let known = |path: &str, size: u64, time: u64| {
            before.get(path).filter(|p| p.size == size && p.time == time && time != 0 && self.has(&p.hash)).map(|p| p.hash.clone())
        };
        let fresh: u64 = found.iter().filter(|(p, s, t)| known(p, *s, *t).is_none()).map(|(_, s, _)| s).sum();
        if utils::free_space(from).is_some_and(|free| free < fresh + if why == "auto" { SPARE } else { SPARE / 8 }) {
            return Err("Sul disco non c'è abbastanza spazio per una copia".to_string());
        }
        let mut files = Vec::with_capacity(found.len());
        for (path, size, time) in found {
            if stop() {
                return Err("interrotta".to_string());
            }
            let hash = match known(&path, size, time) {
                Some(h) => h,
                None => match std::fs::read(from.join(&path)) {
                    Ok(data) => self.store(&data)?,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue, // sparito nel frattempo
                    Err(e) => return Err(format!("Impossibile leggere {}: {}", path, e)),
                },
            };
            let settled = time + FRESH_MS < started;
            files.push(Piece { path, size, time: if settled { time } else { 0 }, hash });
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        // Niente di nuovo dall'ultima volta: basta quella che c'è.
        if let Some(last) = self.latest() {
            let same = last.files.len() == files.len() && last.files.iter().zip(&files).all(|(a, b)| a.path == b.path && a.hash == b.hash);
            if same && why == "auto" {
                return Ok(last);
            }
        }
        let mut copy = Copy { time: started, why: why.to_string(), files };
        while self.0.join(format!("{}.json", copy.time)).exists() {
            copy.time += 1;
        }
        self.save(&copy)?;
        Ok(copy)
    }

    /// Ricostruisce una copia in una cartella nuova. Ogni pezzo si ricontrolla.
    pub fn rebuild(&self, copy: &Copy, to: &Path) -> Result<(), String> {
        for f in &copy.files {
            if !utils::is_inside(&f.path) || !is_hash(&f.hash) {
                return Err("Questa copia è danneggiata".to_string());
            }
            let data = std::fs::read(self.piece(&f.hash)).map_err(|_| "A questa copia manca un pezzo".to_string())?;
            if hash_of(&data) != f.hash {
                let _ = std::fs::remove_file(self.piece(&f.hash)); // rovinato: meglio non averlo
                return Err("Un pezzo di questa copia si è rovinato".to_string());
            }
            let path = to.join(&f.path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::File::create(&path)
                .and_then(|mut out| out.write_all(&data))
                .map_err(|e| format!("Impossibile scrivere {}: {}", f.path, e))?;
        }
        Ok(())
    }

    /// Porta una cartella allo stato di una copia toccando solo ciò che è diverso.
    /// Quello che c'era e non serve più finisce via; `skip` protegge ciò che non è della copia.
    pub fn bring(&self, copy: &Copy, to: &Path, skip: &dyn Fn(&str) -> bool) -> Result<(), String> {
        // Prima si controlla che ci sia tutto: a metà strada non ci si può fermare.
        if let Some(lost) = copy.files.iter().find(|f| !self.has(&f.hash) || !utils::is_inside(&f.path)) {
            return Err(format!("Manca un pezzo del mondo ({})", lost.path));
        }
        let mut here = Vec::new();
        if to.is_dir() {
            walk(to, "", skip, &mut here)?;
        }
        let here: HashMap<String, u64> = here.into_iter().map(|(p, s, _)| (p, s)).collect();
        for f in &copy.files {
            let path = to.join(&f.path);
            let same = here.get(&f.path) == Some(&f.size) && std::fs::read(&path).is_ok_and(|d| hash_of(&d) == f.hash);
            if same {
                continue;
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let data = std::fs::read(self.piece(&f.hash)).map_err(|e| e.to_string())?;
            if hash_of(&data) != f.hash {
                return Err(format!("Un pezzo del mondo si è rovinato ({})", f.path));
            }
            write_atomic(&path, &data)?;
        }
        let wanted: HashSet<&str> = copy.files.iter().map(|f| f.path.as_str()).collect();
        for gone in here.keys().filter(|p| !wanted.contains(p.as_str())) {
            let _ = std::fs::remove_file(to.join(gone));
        }
        Ok(())
    }

    /// Tiene le copie che servono e butta i pezzi che non usa più nessuna:
    /// le ultime 3, una al giorno per una settimana, una a settimana per un mese.
    /// Quelle chieste da una persona restano (le ultime 10).
    pub fn tidy(&self) {
        self.tidy_settled(BUSY_MS);
    }

    fn tidy_settled(&self, settled: u64) {
        let all = self.list();
        let now = now_ms();
        let mut keep: HashSet<u64> = all.iter().take(3).map(|c| c.time).collect();
        keep.extend(all.iter().filter(|c| c.why != "auto").take(10).map(|c| c.time));
        let mut slots: HashSet<(u8, u64)> = HashSet::new();
        for c in &all {
            let age = now.saturating_sub(c.time);
            let slot = match age {
                a if a < 8 * DAY => (0, c.time / DAY),
                a if a < 35 * DAY => (1, c.time / (7 * DAY)),
                _ => continue,
            };
            if slots.insert(slot) {
                keep.insert(c.time);
            }
        }
        for old in all.iter().filter(|c| !keep.contains(&c.time)) {
            let _ = std::fs::remove_file(self.0.join(format!("{}.json", old.time)));
        }
        let used: HashSet<&str> = all.iter().filter(|c| keep.contains(&c.time)).flat_map(|c| c.files.iter().map(|f| f.hash.as_str())).collect();
        for folder in std::fs::read_dir(self.0.join(PIECES)).into_iter().flatten().flatten() {
            for piece in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                let old = || piece.metadata().is_ok_and(|m| utils::modified_ms(&m) + settled <= now);
                if !used.contains(piece.file_name().to_string_lossy().as_ref()) && old() {
                    let _ = std::fs::remove_file(piece.path());
                }
            }
        }
    }
}

/// I file di una cartella: percorso, grandezza, data.
fn walk(root: &Path, inside: &str, skip: &dyn Fn(&str) -> bool, out: &mut Vec<(String, u64, u64)>) -> Result<(), String> {
    let dir = if inside.is_empty() { root.to_path_buf() } else { root.join(inside) };
    for entry in std::fs::read_dir(&dir).map_err(|e| format!("Impossibile leggere {}: {}", dir.display(), e))?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = if inside.is_empty() { name } else { format!("{}/{}", inside, name) };
        if skip(&path) {
            continue;
        }
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            walk(root, &path, skip, out)?;
        } else if kind.is_file() {
            let meta = entry.metadata().map_err(|e| e.to_string())?;
            out.push((path, meta.len(), utils::modified_ms(&meta)));
        }
    }
    Ok(())
}

// ---------- I mondi delle isole ----------

/// Dove si tengono le copie di un mondo.
pub fn shelf(game_dir: &Path, folder: &str) -> Shelf {
    Shelf(game_dir.join("backups").join("copie").join(folder))
}

/// `session.lock` è del gioco aperto, e non serve.
fn not_world(path: &str) -> bool {
    path == "session.lock"
}

/// Un lavoro alla volta sulle copie dei mondi: chi fa ordine butta i pezzi che nessuna
/// copia nomina, e toglierebbe quelli di un'altra ancora a metà.
static ONE: Mutex<()> = Mutex::new(());

pub fn take_world(game_dir: &Path, folder: &str, why: &str, stop: &dyn Fn() -> bool) -> Result<Copy, String> {
    let folder = utils::bare_file_name(folder)?;
    let world = game_dir.join("saves").join(&folder);
    if !world.join("level.dat").is_file() {
        return Err("Mondo non trovato".to_string());
    }
    let _alone = lock(&ONE);
    let shelf = shelf(game_dir, &folder);
    let copy = shelf.take(&world, why, &not_world, stop)?;
    shelf.tidy();
    Ok(copy)
}

/// Copia i mondi giocati dopo la loro ultima copia. È veloce: di quelli fermi guarda solo la data.
pub fn catch_up(game_dir: &Path, stop: &dyn Fn() -> bool) {
    for entry in std::fs::read_dir(game_dir.join("saves")).into_iter().flatten().flatten() {
        if stop() {
            return;
        }
        let folder = entry.file_name().to_string_lossy().to_string();
        let Ok(level) = std::fs::metadata(entry.path().join("level.dat")) else { continue };
        let last = shelf(game_dir, &folder).latest().map_or(0, |c| c.time);
        if utils::modified_ms(&level) > last {
            if let Err(e) = take_world(game_dir, &folder, "auto", stop) {
                eprintln!("[NovaCraft] copia di {}: {}", folder, e);
            }
        }
    }
}

/// Una copia da mostrare. Quelle vecchie in zip hanno il nome del file al posto dell'ora.
#[derive(Serialize, Debug)]
pub struct Shown {
    pub id: String,
    pub time: u64,
    pub why: String,
    pub size: u64,
}

pub fn list_world(game_dir: &Path, folder: &str) -> Result<Vec<Shown>, String> {
    let folder = utils::bare_file_name(folder)?;
    let mut all: Vec<Shown> =
        shelf(game_dir, &folder).list().into_iter().map(|c| Shown { id: c.time.to_string(), time: c.time, size: c.size(), why: c.why }).collect();
    for entry in std::fs::read_dir(game_dir.join("backups")).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        // "Mondo_2026-12-27_21-05.zip": dopo il nome del mondo c'è solo la data.
        let mine = name.strip_prefix(&format!("{}_", folder)).and_then(|r| r.strip_suffix(".zip"));
        if mine.is_some_and(|date| date.chars().all(|c| c.is_ascii_digit() || "-_".contains(c))) {
            if let Ok(meta) = entry.metadata() {
                all.push(Shown { id: name, time: utils::modified_ms(&meta), why: "zip".into(), size: meta.len() });
            }
        }
    }
    all.sort_by_key(|c| std::cmp::Reverse(c.time));
    Ok(all)
}

/// Torna a una copia. Il mondo di adesso va nel cestino del launcher: restituisce il
/// codice per ripensarci.
pub fn restore_world(game_dir: &Path, folder: &str, id: &str) -> Result<String, String> {
    let folder = utils::bare_file_name(folder)?;
    let world = game_dir.join("saves").join(&folder);
    let fresh = game_dir.join("saves").join(format!("{}.ripristino", folder));
    let _alone = lock(&ONE);
    let _ = std::fs::remove_dir_all(&fresh);
    let build = || match id.strip_suffix(".zip") {
        Some(_) => unzip(&game_dir.join("backups").join(utils::bare_file_name(id)?), &folder, &fresh),
        None => {
            let shelf = shelf(game_dir, &folder);
            let copy = id.parse().ok().and_then(|t| shelf.get(t)).ok_or("Questa copia non c'è più")?;
            shelf.rebuild(&copy, &fresh)
        }
    };
    // Prima si ricostruisce a parte: se qualcosa va storto il mondo resta com'è.
    let ready = build().and_then(|_| if fresh.join("level.dat").is_file() { Ok(()) } else { Err("Questa copia non contiene un mondo".to_string()) });
    if let Err(e) = ready {
        let _ = std::fs::remove_dir_all(&fresh);
        return Err(e);
    }
    let token = if world.exists() { crate::files::trash(&world)? } else { String::new() };
    if let Err(e) = std::fs::rename(&fresh, &world) {
        if !token.is_empty() {
            let _ = crate::files::restore(&token);
        }
        return Err(format!("Impossibile rimettere il mondo al suo posto: {}", e));
    }
    Ok(token)
}

/// Ci ha ripensato: rimette il mondo di prima, che stava nel cestino.
pub fn undo_restore(game_dir: &Path, folder: &str, token: &str) -> Result<(), String> {
    let world = game_dir.join("saves").join(utils::bare_file_name(folder)?);
    let restored = crate::files::trash(&world)?;
    crate::files::restore(token).inspect_err(|_| drop(crate::files::restore(&restored)))
}

fn unzip(path: &Path, folder: &str, to: &Path) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|_| "Questa copia non c'è più".to_string())?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|_| "Copia danneggiata".to_string())?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let Some(inside) = entry.enclosed_name() else { continue };
        let Ok(relative) = inside.strip_prefix(folder) else { continue };
        if entry.is_dir() {
            continue;
        }
        let out = to.join(relative);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut data = Vec::new();
        entry.read_to_end(&mut data).map_err(|_| "Copia danneggiata".to_string())?;
        std::fs::write(&out, data).map_err(|e| format!("Impossibile scrivere {}: {}", out.display(), e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("novacraft-copie-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: PathBuf, data: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    fn pieces(shelf: &Shelf) -> usize {
        std::fs::read_dir(shelf.0.join(PIECES)).into_iter().flatten().flatten().flat_map(|d| std::fs::read_dir(d.path()).unwrap()).count()
    }

    #[test]
    fn only_changes_are_kept() {
        let dir = temp("cambi");
        let world = dir.join("saves/Mondo");
        write(world.join("level.dat"), b"uno");
        write(world.join("region/r.0.0.mca"), &[1; 5000]);
        write(world.join("region/r.0.1.mca"), &[2; 5000]);
        write(world.join("session.lock"), b"x");
        let go = || false;
        let first = take_world(&dir, "Mondo", "auto", &go).unwrap();
        assert_eq!(first.files.len(), 3);
        // Niente è cambiato: nessuna copia nuova, a meno che la chieda una persona
        assert_eq!(take_world(&dir, "Mondo", "auto", &go).unwrap().time, first.time);
        assert_ne!(take_world(&dir, "Mondo", "mano", &go).unwrap().time, first.time);

        write(world.join("region/r.0.0.mca"), &[9; 5000]);
        std::fs::remove_file(world.join("region/r.0.1.mca")).unwrap();
        write(world.join("level.dat"), b"due");
        take_world(&dir, "Mondo", "auto", &go).unwrap();
        let shelf = shelf(&dir, "Mondo");
        assert_eq!((shelf.list().len(), pieces(&shelf)), (3, 5));

        // Si torna alla prima, e poi ci si ripensa
        let token = restore_world(&dir, "Mondo", &first.time.to_string()).unwrap();
        assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), b"uno");
        assert_eq!(std::fs::read(world.join("region/r.0.1.mca")).unwrap(), [2; 5000]);
        undo_restore(&dir, "Mondo", &token).unwrap();
        assert!(undo_restore(&dir, "Mondo", "mai-visto").is_err() && world.join("level.dat").is_file());
        assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), b"due");

        // Un pezzo rovinato non finisce mai nel mondo
        let bad = shelf.piece(&first.files.iter().find(|f| f.path.ends_with("r.0.1.mca")).unwrap().hash);
        std::fs::write(&bad, b"rovinato").unwrap();
        assert!(restore_world(&dir, "Mondo", &first.time.to_string()).is_err());
        assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), b"due");
        assert!(restore_world(&dir, "Mondo", "123").is_err() && restore_world(&dir, "../x", "1").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stopping_leaves_nothing_half_done() {
        let dir = temp("stop");
        write(dir.join("saves/M/level.dat"), b"x");
        assert!(take_world(&dir, "M", "auto", &|| true).is_err());
        assert!(shelf(&dir, "M").list().is_empty());
        catch_up(&dir, &|| false);
        assert_eq!(shelf(&dir, "M").list().len(), 1);
        catch_up(&dir, &|| false);
        assert_eq!(shelf(&dir, "M").list().len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn old_copies_leave_room() {
        let dir = temp("vecchie");
        let shelf = Shelf(dir.clone());
        let now = now_ms();
        let add = |ago: u64, why: &str| {
            let hash = shelf.store(ago.to_string().as_bytes()).unwrap();
            shelf.save(&Copy { time: now - ago, why: why.into(), files: vec![Piece { path: "level.dat".into(), size: 1, time: 1, hash }] }).unwrap();
        };
        (0..12).for_each(|i| add(i * 60_000 + 1, "auto")); // dodici oggi
        (1..40).for_each(|d| add(d * DAY + 5, "auto"));
        add(100 * DAY, "mano");
        shelf.tidy(); // appena messi: non si sa di chi sono
        assert!(pieces(&shelf) > shelf.list().len());
        shelf.tidy_settled(0);
        let left = shelf.list();
        assert!((12..=17).contains(&left.len()), "{}", left.len());
        assert!(left.iter().any(|c| c.why == "mano"));
        assert_eq!(pieces(&shelf), left.len());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folders_catch_up_with_a_copy() {
        let dir = temp("porta");
        let (from, to, shelf) = (dir.join("a"), dir.join("b"), Shelf(dir.join("s")));
        write(from.join("world/level.dat"), b"nuovo");
        write(from.join("config/x.toml"), b"uguale");
        write(to.join("world/level.dat"), b"vecchio");
        write(to.join("world/region/via.mca"), b"via");
        write(to.join("config/x.toml"), b"uguale");
        write(to.join("logs/mio.log"), b"resta");
        let skip = |p: &str| p.starts_with("logs");
        let copy = shelf.take(&from, "auto", &skip, &|| false).unwrap();
        shelf.bring(&copy, &to, &skip).unwrap();
        assert_eq!(std::fs::read(to.join("world/level.dat")).unwrap(), b"nuovo");
        assert!(!to.join("world/region/via.mca").exists() && to.join("logs/mio.log").exists());
        let evil = Copy { files: vec![Piece { path: "../fuori".into(), size: 1, time: 0, hash: copy.files[0].hash.clone() }], ..Copy::default() };
        assert!(shelf.bring(&evil, &to, &skip).is_err() && shelf.rebuild(&evil, &to).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn old_zips_come_back_too() {
        let dir = temp("zip");
        write(dir.join("saves/Mondo/level.dat"), b"prima");
        crate::minecraft::worlds::backup(&dir, "Mondo", "2026-12-27_21-05").unwrap();
        crate::minecraft::worlds::backup(&dir, "Mondo", "nota").unwrap_or_default();
        write(dir.join("saves/Mondo/level.dat"), b"dopo");
        let list = list_world(&dir, "Mondo").unwrap();
        assert_eq!(list.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["Mondo_2026-12-27_21-05.zip"]);
        restore_world(&dir, "Mondo", &list[0].id).unwrap();
        assert_eq!(std::fs::read(dir.join("saves/Mondo/level.dat")).unwrap(), b"prima");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
