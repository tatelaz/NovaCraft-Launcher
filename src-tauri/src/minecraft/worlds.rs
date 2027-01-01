//! I mondi di un'isola: elenco (leggendo `level.dat`) e copie di sicurezza.

use flate2::read::GzDecoder;
use serde::Serialize;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::utils;

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct World {
    /// Nome della cartella (serve per entrarci direttamente).
    pub folder: String,
    pub name: String,
    /// 0 sopravvivenza, 1 creativa, 2 avventura, 3 spettatore.
    pub mode: Option<i64>,
    pub hardcore: bool,
    pub last_played: u64,
    pub version: Option<String>,
    pub icon: bool,
    pub size: u64,
    /// Dalla 1.18 in poi: se ne può vedere un pezzo come isola, e la mappa.
    pub readable: bool,
}

/// `sizes` calcola anche lo spazio occupato (lento sui mondi grandi).
pub fn list(game_dir: &Path, sizes: bool) -> Vec<World> {
    let mut worlds: Vec<World> = std::fs::read_dir(game_dir.join("saves"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("level.dat").is_file())
        .map(|e| read_world(&e.path(), sizes))
        .collect();
    worlds.sort_by_key(|w| std::cmp::Reverse(w.last_played));
    worlds
}

fn read_world(dir: &Path, sizes: bool) -> World {
    let folder = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let level = dir.join("level.dat");
    let mut world = World {
        name: folder.clone(),
        folder,
        icon: dir.join("icon.png").is_file(),
        size: if sizes { utils::dir_size(dir) } else { 0 },
        last_played: std::fs::metadata(&level).map(|m| utils::modified_ms(&m)).unwrap_or(0),
        ..World::default()
    };
    let mut data = Vec::new();
    let read = std::fs::File::open(&level).and_then(|f| GzDecoder::new(f).take(32 << 20).read_to_end(&mut data));
    if read.is_ok() {
        if let Some(tags) = Nbt::new(&data).root() {
            for (path, value) in tags {
                match (path.as_str(), value) {
                    ("Data.LevelName", Tag::Text(s)) if !s.trim().is_empty() => world.name = s,
                    ("Data.GameType", Tag::Int(n)) => world.mode = Some(n),
                    ("Data.hardcore", Tag::Int(n)) | ("Data.difficulty_settings.hardcore", Tag::Int(n)) => {
                        world.hardcore = n == 1
                    }
                    ("Data.LastPlayed", Tag::Int(n)) if n > 0 => world.last_played = n as u64,
                    ("Data.Version.Name", Tag::Text(s)) => world.version = Some(s),
                    ("Data.DataVersion", Tag::Int(n)) => world.readable = n >= super::anvil::FIRST_DATA,
                    _ => {}
                }
            }
        }
    }
    world
}

// ---------- Portare i mondi in giro ----------

/// Al posto dell'isola, per i mondi del Minecraft ufficiale.
pub const OFFICIAL: &str = "minecraft";

/// Dove tiene i suoi file il launcher di Mojang.
pub fn official_dir() -> PathBuf {
    let name = if cfg!(target_os = "macos") { "minecraft" } else { ".minecraft" };
    let base = if cfg!(any(windows, target_os = "macos")) { utils::get_novacraft_dir().parent().map(Path::to_path_buf) } else { dirs::home_dir() };
    base.unwrap_or_default().join(name)
}

/// Un mondo che si può portare su un'isola.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    /// L'isola in cui sta, oppure `OFFICIAL`.
    pub from: String,
    pub from_name: String,
    pub folder: String,
    pub name: String,
    pub version: Option<String>,
    pub last_played: u64,
}

pub fn offers(islands: Vec<(String, String, PathBuf)>) -> Vec<Offer> {
    let official = (OFFICIAL.to_string(), "Minecraft ufficiale".to_string(), official_dir());
    let mut all: Vec<Offer> = std::iter::once(official)
        .chain(islands)
        .flat_map(|(from, from_name, dir)| {
            list(&dir, false).into_iter().map(move |w| Offer {
                from: from.clone(),
                from_name: from_name.clone(),
                folder: w.folder,
                name: w.name,
                version: w.version,
                last_played: w.last_played,
            })
        })
        .collect();
    // Prima quelli del gioco ufficiale: di solito è per loro che si viene qui.
    all.sort_by_key(|o| (o.from != OFFICIAL, std::cmp::Reverse(o.last_played)));
    all
}

/// La cartella di un mondo, se nessuno ci sta giocando: mentre è aperto cambia di continuo,
/// e una copia verrebbe rotta.
pub fn closed(game_dir: &Path, folder: &str) -> Result<PathBuf, String> {
    let world = game_dir.join("saves").join(utils::bare_file_name(folder)?);
    if !world.join("level.dat").is_file() {
        return Err("Mondo non trovato".to_string());
    }
    let lock = world.join("session.lock");
    // Il gioco tiene questo file tutto per sé: se non si legge, il mondo è aperto.
    if lock.is_file() && std::fs::read(&lock).is_err() {
        return Err("Questo mondo è aperto in Minecraft: chiudi il gioco e riprova".to_string());
    }
    Ok(world)
}

/// Un posto libero fra i mondi: mai sopra uno che c'è già.
pub fn free_place(saves: &Path, name: &str) -> PathBuf {
    let mut target = saves.join(name);
    let mut n = 2;
    while target.exists() {
        target = saves.join(format!("{} ({})", name, n));
        n += 1;
    }
    target
}

/// Copia la cartella di un mondo fra quelli di un'isola.
pub fn bring(world: &Path, game_dir: &Path) -> Result<(), String> {
    let name = world.file_name().map(|n| utils::safe_world_name(&n.to_string_lossy())).unwrap_or_default();
    let saves = game_dir.join("saves");
    let _ = std::fs::create_dir_all(&saves);
    if utils::free_space(&saves).is_some_and(|free| free < utils::dir_size(world) + (512 << 20)) {
        return Err("Sul disco non c'è abbastanza spazio per questo mondo".to_string());
    }
    let target = free_place(&saves, &name);
    crate::server::setup::copy_folder(world, &target).inspect_err(|_| drop(std::fs::remove_dir_all(&target)))
}

/// Chiude un mondo in un file zip, dentro `dir`. Restituisce il file.
pub fn zip(world: &Path, dir: &Path) -> Result<PathBuf, String> {
    let fail = |e: &dyn std::fmt::Display| format!("Non riesco a preparare il file: {}", e);
    let info = read_world(world, false);
    let name = utils::safe_world_name(&info.name);
    let mut file = dir.join(format!("{}.zip", name));
    let mut n = 2;
    while file.exists() {
        file = dir.join(format!("{} ({}).zip", name, n));
        n += 1;
    }
    let partial = file.with_extension("zip.part");
    let write = || -> Result<(), String> {
        let out = std::fs::File::create(&partial).map_err(|e| fail(&e))?;
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(out));
        add_folder(&mut zip, world, &name).map_err(|e| fail(&e))?;
        zip.finish().map_err(|e| fail(&e))?.flush().map_err(|e| fail(&e))?;
        std::fs::rename(&partial, &file).map_err(|e| fail(&e))
    };
    write().inspect_err(|_| drop(std::fs::remove_file(&partial)))?;
    Ok(file)
}

/// Le copie in zip delle versioni prima della 1.0.6: servono solo a provare che si rileggono.
/// `label` è la data scelta dall'interfaccia (ora locale).
#[cfg(test)]
pub fn backup(game_dir: &Path, folder: &str, label: &str) -> Result<String, String> {
    let folder = utils::bare_file_name(folder)?;
    let source = game_dir.join("saves").join(&folder);
    if !source.join("level.dat").is_file() {
        return Err("Mondo non trovato".to_string());
    }
    let dir = game_dir.join("backups");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Impossibile creare la cartella dei backup: {}", e))?;
    let name = format!("{}_{}.zip", folder, utils::safe_file_name(label));
    let partial = dir.join(format!("{}.part", name));

    let write = || -> Result<(), String> {
        let fail = |e: &dyn std::fmt::Display| format!("Backup non riuscito: {}", e);
        let file = std::fs::File::create(&partial).map_err(|e| fail(&e))?;
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
        add_folder(&mut zip, &source, &folder).map_err(|e| fail(&e))?;
        zip.finish().map_err(|e| fail(&e))?.flush().map_err(|e| fail(&e))?;
        std::fs::rename(&partial, dir.join(&name)).map_err(|e| fail(&e))
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&partial);
    })?;
    Ok(name)
}

pub fn add_folder<W: Write + std::io::Seek>(zip: &mut zip::ZipWriter<W>, dir: &Path, inside: &str) -> Result<(), String> {
    let options = zip::write::SimpleFileOptions::default().large_file(true);
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let name = format!("{}/{}", inside, entry.file_name().to_string_lossy());
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            add_folder(zip, &entry.path(), &name)?;
        } else if kind.is_file() && entry.file_name() != "session.lock" {
            // `session.lock` è bloccato dal gioco se il mondo è aperto, e non serve.
            let mut file = std::fs::File::open(entry.path()).map_err(|e| e.to_string())?;
            zip.start_file(name, options).map_err(|e| e.to_string())?;
            std::io::copy(&mut file, zip).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// ---------- NBT ----------

enum Tag {
    Int(i64),
    Text(String),
}

/// Lettore minimo del formato NBT di Minecraft: tiene numeri interi e testi,
/// col loro percorso ("Data.Version.Name"), e salta tutto il resto.
struct Nbt<'a> {
    data: &'a [u8],
    out: Vec<(String, Tag)>,
    /// Quanti elenchi siamo scesi: quello che c'è dentro non interessa, ma va attraversato.
    inside_lists: usize,
}

impl<'a> Nbt<'a> {
    fn new(data: &'a [u8]) -> Nbt<'a> {
        Nbt { data, out: Vec::new(), inside_lists: 0 }
    }

    fn root(mut self) -> Option<Vec<(String, Tag)>> {
        if self.take(1)?[0] != 10 {
            return None;
        }
        self.text()?;
        // Anche se il file è rovinato a metà, quello che abbiamo letto serve.
        let _ = self.compound("", 0);
        Some(self.out)
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.data.len() {
            return None;
        }
        let (head, rest) = self.data.split_at(n);
        self.data = rest;
        Some(head)
    }

    fn int(&mut self, bytes: usize) -> Option<i64> {
        let raw = self.take(bytes)?;
        let value = raw.iter().fold(0u64, |v, b| (v << 8) | u64::from(*b));
        let shift = 64 - bytes * 8;
        Some(((value << shift) as i64) >> shift)
    }

    fn text(&mut self) -> Option<String> {
        let len = self.int(2)? as u16 as usize;
        Some(String::from_utf8_lossy(self.take(len)?).to_string())
    }

    fn compound(&mut self, path: &str, depth: usize) -> Option<()> {
        loop {
            let kind = self.take(1)?[0];
            if kind == 0 {
                return Some(());
            }
            let name = self.text()?;
            let full = if path.is_empty() { name } else { format!("{}.{}", path, name) };
            self.value(kind, &full, depth + 1)?;
        }
    }

    fn value(&mut self, kind: u8, path: &str, depth: usize) -> Option<()> {
        // Le mod scrivono elenchi dentro elenchi: il limite serve solo contro i file rovinati.
        if depth > 200 {
            return None;
        }
        let keep = depth <= 4 && self.inside_lists == 0;
        match kind {
            1..=4 => {
                let v = self.int([1, 2, 4, 8][kind as usize - 1])?;
                if keep {
                    self.out.push((path.to_string(), Tag::Int(v)));
                }
            }
            5 => drop(self.take(4)?),
            6 => drop(self.take(8)?),
            7 | 11 | 12 => {
                let n = usize::try_from(self.int(4)?).ok()?;
                let size = match kind {
                    7 => 1,
                    11 => 4,
                    _ => 8,
                };
                self.take(n.checked_mul(size)?)?;
            }
            8 => {
                let v = self.text()?;
                if keep {
                    self.out.push((path.to_string(), Tag::Text(v)));
                }
            }
            9 => {
                let item = self.take(1)?[0];
                self.inside_lists += 1;
                for _ in 0..self.int(4)?.max(0) {
                    self.value(item, "", depth + 1)?;
                }
                self.inside_lists -= 1;
            }
            10 => self.compound(path, depth)?,
            _ => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(kind: u8, name: &str, body: &[u8]) -> Vec<u8> {
        let mut v = vec![kind, 0, name.len() as u8];
        v.extend(name.as_bytes());
        v.extend(body);
        v
    }

    fn sample() -> Vec<u8> {
        let mut data = tag(8, "LevelName", b"\x00\x09Il mio qui");
        data.truncate(data.len() - 1); // "Il mio qu" = 9 byte
        data.extend(tag(4, "LastPlayed", &1_700_000_000_000u64.to_be_bytes()));
        data.extend(tag(3, "GameType", &1i32.to_be_bytes()));
        data.extend(tag(9, "Lista", &[3, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 2]));
        data.extend(tag(7, "Byte", &[0, 0, 0, 3, 1, 2, 3]));
        let mut version = tag(8, "Name", b"\x00\x0426.3");
        version.push(0);
        data.extend(tag(10, "Version", &version));
        data.extend(tag(1, "hardcore", &[1]));
        data.push(0);
        let mut root = tag(10, "", &tag(10, "Data", &data));
        root.push(0);
        root
    }

    #[test]
    fn reads_world_info_and_makes_backups() {
        let dir = std::env::temp_dir().join(format!("novacraft-worlds-{}", std::process::id()));
        let world = dir.join("saves").join("Mondo");
        std::fs::create_dir_all(world.join("region")).unwrap();
        std::fs::write(world.join("region").join("r.mca"), vec![7u8; 1000]).unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&sample()).unwrap();
        std::fs::write(world.join("level.dat"), gz.finish().unwrap()).unwrap();

        let worlds = list(&dir, true);
        assert_eq!(worlds.len(), 1);
        let w = &worlds[0];
        assert_eq!((w.folder.as_str(), w.name.as_str()), ("Mondo", "Il mio qu"));
        assert_eq!((w.mode, w.hardcore, w.last_played), (Some(1), true, 1_700_000_000_000));
        assert_eq!(w.version.as_deref(), Some("26.3"));

        let zip = dir.join("backups").join(backup(&dir, "Mondo", "2026-12-27_21-05").unwrap());
        let mut archive = zip::ZipArchive::new(std::fs::File::open(zip).unwrap()).unwrap();
        assert_eq!(archive.len(), 2);
        assert!(archive.by_name("Mondo/region/r.mca").is_ok());
        assert!(backup(&dir, "../fuori", "x").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn worlds_move_without_covering_others() {
        let dir = std::env::temp_dir().join(format!("novacraft-porta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (a, b) = (dir.join("a"), dir.join("b"));
        for (game, text) in [(&a, "uno"), (&b, "due")] {
            std::fs::create_dir_all(game.join("saves/Mondo/region")).unwrap();
            std::fs::write(game.join("saves/Mondo/level.dat"), text).unwrap();
            std::fs::write(game.join("saves/Mondo/session.lock"), "x").unwrap();
        }
        bring(&closed(&a, "Mondo").unwrap(), &b).unwrap();
        assert_eq!(std::fs::read_to_string(b.join("saves/Mondo/level.dat")).unwrap(), "due");
        assert_eq!(std::fs::read_to_string(b.join("saves/Mondo (2)/level.dat")).unwrap(), "uno");
        assert!(!b.join("saves/Mondo (2)/session.lock").exists());
        assert!(closed(&a, "../b").is_err() && closed(&a, "Altro").is_err());
        // Lo zip da mandare a un amico contiene il mondo in una cartella, e non ne copre un altro
        let first = zip(&a.join("saves/Mondo"), &dir).unwrap();
        assert_ne!(zip(&a.join("saves/Mondo"), &dir).unwrap(), first);
        let mut inside = zip::ZipArchive::new(std::fs::File::open(first).unwrap()).unwrap();
        assert!(inside.len() == 1 && inside.by_name("Mondo/level.dat").is_ok());
        let all = offers(vec![("i".into(), "Isola".into(), b.clone())]);
        assert_eq!(all.iter().filter(|o| o.from == "i").count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Un mondo Forge vero ha elenchi annidati prima della versione, e la versione si perdeva.
    #[test]
    fn nested_lists_do_not_hide_the_rest() {
        let mut deep = vec![3, 0, 0, 0, 1, 0, 0, 0, 7];
        for _ in 0..12 {
            deep = [vec![9, 0, 0, 0, 1], deep].concat();
        }
        let mut version = tag(8, "Name", b"\x00\x061.20.1");
        version.push(0);
        let mut data = tag(9, "ModData", &deep);
        data.extend(tag(10, "Version", &version));
        data.extend(tag(3, "DataVersion", &3465i32.to_be_bytes()));
        data.push(0);
        let mut root = tag(10, "", &tag(10, "Data", &data));
        root.push(0);
        let found = Nbt::new(&root).root().unwrap();
        assert!(found.iter().any(|(k, v)| k == "Data.Version.Name" && matches!(v, Tag::Text(t) if t == "1.20.1")));
        assert!(found.iter().any(|(k, v)| k == "Data.DataVersion" && matches!(v, Tag::Int(3465))));
    }

    #[test]
    fn broken_files_do_not_panic() {
        let full = sample();
        for n in 0..full.len() {
            let _ = Nbt::new(&full[..n]).root();
        }
    }
}
