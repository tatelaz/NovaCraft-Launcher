//! I mondi di un'isola: elenco (leggendo `level.dat`) e copie di sicurezza.

use flate2::read::GzDecoder;
use serde::Serialize;
use std::io::{Read, Write};
use std::path::Path;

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
