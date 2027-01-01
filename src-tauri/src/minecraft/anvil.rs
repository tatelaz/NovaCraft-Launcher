//! Guarda dentro i mondi di Minecraft (dalla 1.18 in poi) senza aprire il gioco:
//! dove si è vissuto di più, il pezzo di mondo da mostrare come isola e la mappa
//! vista dall'alto. Legge e basta: un mondo da qui non si può modificare.

use flate2::read::{GzDecoder, ZlibDecoder};
use serde::Serialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Dalla 1.18 i pezzi di mondo sono scritti così (numero dei dati di quella versione).
pub const FIRST_DATA: i64 = 2860;
const SIDE: i32 = 32; // pezzi per lato di un file
const MAX_DEPTH: u32 = 64;

// ---------- Il formato NBT, letto al volo ----------

enum Tag {
    Int(i64),
    Text(String),
    Longs(Vec<i64>),
    List(Vec<Tag>),
    Map(Vec<(String, Tag)>),
    Other,
}

impl Tag {
    fn get(&self, key: &str) -> Option<&Tag> {
        match self {
            Tag::Map(all) => all.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn text(&self) -> Option<&str> {
        if let Tag::Text(s) = self { Some(s) } else { None }
    }
    fn int(&self) -> Option<i64> {
        if let Tag::Int(n) = self { Some(*n) } else { None }
    }
    fn list(&self) -> &[Tag] {
        if let Tag::List(l) = self { l } else { &[] }
    }
}

struct Nbt<R: Read>(R);

impl<R: Read> Nbt<R> {
    fn bytes<const K: usize>(&mut self) -> Option<[u8; K]> {
        let mut b = [0; K];
        self.0.read_exact(&mut b).ok()?;
        Some(b)
    }
    fn byte(&mut self) -> Option<u8> {
        self.bytes::<1>().map(|b| b[0])
    }
    fn len(&mut self) -> Option<usize> {
        usize::try_from(i32::from_be_bytes(self.bytes()?)).ok()
    }
    fn text(&mut self) -> Option<String> {
        let n = u16::from_be_bytes(self.bytes()?) as usize;
        let mut b = vec![0; n];
        self.0.read_exact(&mut b).ok()?;
        Some(String::from_utf8_lossy(&b).into_owned())
    }
    fn pass(&mut self, n: u64) -> Option<()> {
        let done = std::io::copy(&mut (&mut self.0).take(n), &mut std::io::sink()).ok()?;
        (done == n).then_some(())
    }
    fn skip(&mut self, kind: u8, depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        match kind {
            1 => self.pass(1),
            2 => self.pass(2),
            3 | 5 => self.pass(4),
            4 | 6 => self.pass(8),
            7 => self.len().and_then(|n| self.pass(n as u64)),
            8 => u16::from_be_bytes(self.bytes()?).try_into().ok().and_then(|n: u64| self.pass(n)),
            9 => {
                let item = self.byte()?;
                for _ in 0..self.len()? {
                    self.skip(item, depth + 1)?;
                }
                Some(())
            }
            10 => loop {
                match self.byte()? {
                    0 => return Some(()),
                    k => {
                        self.text()?;
                        self.skip(k, depth + 1)?;
                    }
                }
            },
            11 => self.len().and_then(|n| self.pass(n as u64 * 4)),
            12 => self.len().and_then(|n| self.pass(n as u64 * 8)),
            _ => None,
        }
    }
    fn value(&mut self, kind: u8, depth: u32) -> Option<Tag> {
        if depth > MAX_DEPTH {
            return None;
        }
        Some(match kind {
            1 => Tag::Int(self.byte()? as i8 as i64),
            2 => Tag::Int(i16::from_be_bytes(self.bytes()?) as i64),
            3 => Tag::Int(i32::from_be_bytes(self.bytes()?) as i64),
            4 => Tag::Int(i64::from_be_bytes(self.bytes()?)),
            8 => Tag::Text(self.text()?),
            9 => {
                let item = self.byte()?;
                let n = self.len()?;
                let mut all = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    all.push(self.value(item, depth + 1)?);
                }
                Tag::List(all)
            }
            10 => {
                let mut all = Vec::new();
                loop {
                    match self.byte()? {
                        0 => break Tag::Map(all),
                        k => {
                            let name = self.text()?;
                            // Luce e biomi pesano tanto e qui non servono.
                            if ["biomes", "BlockLight", "SkyLight"].contains(&name.as_str()) {
                                self.skip(k, depth + 1)?;
                            } else {
                                let v = self.value(k, depth + 1)?;
                                all.push((name, v));
                            }
                        }
                    }
                }
            }
            12 => {
                let n = self.len()?;
                let mut raw = vec![0; n.checked_mul(8).filter(|b| *b <= 1 << 20)?];
                self.0.read_exact(&mut raw).ok()?;
                Tag::Longs(raw.chunks_exact(8).map(|b| i64::from_be_bytes(b.try_into().expect("sono 8"))).collect())
            }
            k => {
                self.skip(k, depth)?;
                Tag::Other
            }
        })
    }
}

// ---------- I file del mondo ----------

/// Un file di 32x32 pezzi.
struct Region {
    rx: i32,
    rz: i32,
    path: PathBuf,
}

/// La cartella dei pezzi della superficie: dalla 26 ha cambiato posto.
fn region_dir(world: &Path) -> PathBuf {
    let new = world.join("dimensions").join("minecraft").join("overworld").join("region");
    if new.is_dir() { new } else { world.join("region") }
}

fn regions(world: &Path) -> Vec<Region> {
    std::fs::read_dir(region_dir(world))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let (rx, rz) = name.strip_prefix("r.")?.strip_suffix(".mca")?.split_once('.')?;
            Some(Region { rx: rx.parse().ok()?, rz: rz.parse().ok()?, path: e.path() })
        })
        .collect()
}

/// I dati compressi di un pezzo dentro al suo file.
fn raw_chunk(file: &[u8], index: usize) -> Option<(u8, &[u8])> {
    let entry = file.get(index * 4..index * 4 + 4)?;
    let at = (u32::from_be_bytes([0, entry[0], entry[1], entry[2]]) as usize) * 4096;
    if at < 8192 {
        return None; // mai generato
    }
    let size = u32::from_be_bytes(file.get(at..at + 4)?.try_into().ok()?) as usize;
    let kind = *file.get(at + 4)?;
    Some((kind, file.get(at + 5..(at + 4 + size).min(file.len()))?))
}

fn unpack<'a>(kind: u8, data: &'a [u8]) -> Option<Box<dyn Read + 'a>> {
    Some(match kind {
        1 => Box::new(GzDecoder::new(data)),
        2 => Box::new(std::io::BufReader::new(ZlibDecoder::new(data))),
        3 => Box::new(data),
        _ => return None, // 4 = LZ4, che nessuno accende
    })
}

/// Quanto tempo ci si è passato accanto, senza leggere tutto il pezzo.
fn lived(kind: u8, data: &[u8]) -> Option<i64> {
    let mut nbt = Nbt(unpack(kind, data)?);
    if nbt.byte()? != 10 {
        return None;
    }
    nbt.text()?;
    loop {
        let k = nbt.byte()?;
        if k == 0 {
            return None;
        }
        if nbt.text()? == "InhabitedTime" {
            return nbt.value(k, 0)?.int();
        }
        nbt.skip(k, 0)?;
    }
}

/// Un pezzo di mondo di 16x16, coi suoi blocchi.
struct Chunk {
    /// Dal basso: quota (a gruppi di 16), nomi e indici dei blocchi.
    sections: Vec<(i32, Vec<String>, Vec<i64>)>,
}

/// Il nome di un blocco com'è scritto nelle diverse versioni: `{Name, Properties}`
/// fino alla 26.2, poi il testo da solo oppure `{id, properties}`.
fn block_name(tag: &Tag) -> String {
    let plain = tag.text().or_else(|| ["Name", "id", ""].iter().find_map(|k| tag.get(k)?.text()));
    let Some(name) = plain else { return "air".into() };
    let mut out = name.strip_prefix("minecraft:").unwrap_or(name).to_string();
    // Solo le proprietà che cambiano la forma.
    const SHAPE: [&str; 11] = ["axis", "east", "facing", "face", "half", "layers", "north", "open", "south", "type", "west"];
    if let Some(Tag::Map(all)) = tag.get("Properties").or_else(|| tag.get("properties")) {
        let mut parts: Vec<String> = all.iter().filter(|(k, _)| SHAPE.contains(&k.as_str())).filter_map(|(k, v)| Some(format!("{}={}", k, v.text()?))).collect();
        parts.sort();
        if !parts.is_empty() {
            out.push_str(&format!("[{}]", parts.join(",")));
        }
    }
    out
}

fn is_air(name: &str) -> bool {
    matches!(name, "air" | "cave_air" | "void_air" | "light" | "structure_void" | "barrier")
}

fn parse_chunk(kind: u8, data: &[u8]) -> Option<Chunk> {
    let mut nbt = Nbt(unpack(kind, data)?);
    if nbt.byte()? != 10 {
        return None;
    }
    nbt.text()?;
    let (mut sections, mut version, mut full) = (None, 0, true);
    loop {
        let k = nbt.byte()?;
        if k == 0 {
            break;
        }
        match nbt.text()?.as_str() {
            "sections" => sections = nbt.value(k, 0),
            "DataVersion" => version = nbt.value(k, 0)?.int()?,
            "Status" | "status" => full = nbt.value(k, 0)?.text()?.ends_with("full"),
            _ => nbt.skip(k, 0)?,
        }
    }
    if version < FIRST_DATA || !full {
        return None;
    }
    let mut out = Vec::new();
    for s in sections?.list() {
        let (Some(y), Some(states)) = (s.get("Y").and_then(Tag::int), s.get("block_states")) else { continue };
        let palette: Vec<String> = states.get("palette").map(|p| p.list().iter().map(block_name).collect()).unwrap_or_default();
        if palette.iter().all(|n| is_air(n)) {
            continue;
        }
        let data = match states.get("data") {
            Some(Tag::Longs(l)) => l.clone(),
            _ => Vec::new(),
        };
        out.push((y as i32, palette, data));
    }
    out.sort_by_key(|(y, _, _)| *y);
    Some(Chunk { sections: out })
}

/// L'indice nella tavolozza di un blocco (coordinate da 0 a 15).
fn index_at(palette: usize, data: &[i64], x: usize, y: usize, z: usize) -> usize {
    if data.is_empty() || palette < 2 {
        return 0;
    }
    let bits = (usize::BITS - (palette - 1).leading_zeros()).max(4) as usize;
    let each = 64 / bits;
    let i = (y * 16 + z) * 16 + x;
    let word = data.get(i / each).copied().unwrap_or(0) as u64;
    ((word >> ((i % each) * bits)) & ((1 << bits) - 1)) as usize
}

impl Chunk {
    fn block(&self, x: usize, y: i32, z: usize) -> &str {
        let (section, inside) = (y.div_euclid(16), y.rem_euclid(16) as usize);
        let Ok(i) = self.sections.binary_search_by_key(&section, |(y, _, _)| *y) else { return "air" };
        let (_, palette, data) = &self.sections[i];
        palette.get(index_at(palette.len(), data, x, inside, z)).map_or("air", String::as_str)
    }
}

/// Legge i pezzi quando servono, tenendo da parte quelli già aperti.
struct World {
    dir: PathBuf,
    files: HashMap<(i32, i32), Option<Vec<u8>>>,
    chunks: HashMap<(i32, i32), Option<Chunk>>,
}

impl World {
    fn open(world: &Path) -> World {
        World { dir: region_dir(world), files: HashMap::new(), chunks: HashMap::new() }
    }

    fn chunk(&mut self, cx: i32, cz: i32) -> Option<&Chunk> {
        let (rx, rz) = (cx.div_euclid(SIDE), cz.div_euclid(SIDE));
        let (dir, files) = (&self.dir, &mut self.files);
        self.chunks
            .entry((cx, cz))
            .or_insert_with(|| {
                let file = files.entry((rx, rz)).or_insert_with(|| std::fs::read(dir.join(format!("r.{}.{}.mca", rx, rz))).ok());
                let (kind, data) = raw_chunk(file.as_ref()?, (cx.rem_euclid(SIDE) + cz.rem_euclid(SIDE) * SIDE) as usize)?;
                parse_chunk(kind, data)
            })
            .as_ref()
    }

    fn block(&mut self, x: i32, y: i32, z: i32) -> &str {
        self.chunk(x.div_euclid(16), z.div_euclid(16)).map_or("air", |c| c.block(x.rem_euclid(16) as usize, y, z.rem_euclid(16) as usize))
    }
}

// ---------- Dove si è vissuto ----------

/// Lavora su più file insieme, senza prendersi tutto il computer.
fn spread<T: Sync, U: Send>(items: &[T], job: impl Fn(&T) -> U + Sync) -> Vec<U> {
    let workers = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 6));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (next, job) = (&next, &job);
    let mut done: Vec<(usize, U)> = std::thread::scope(|s| {
        let all: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(move || {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else { return mine };
                        mine.push((i, job(item)));
                    }
                })
            })
            .collect();
        all.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, u)| u).collect()
}

/// Un blocco che in natura non c'è: qualcuno ha costruito qui.
fn is_made(name: &str) -> bool {
    const SIGNS: [&str; 34] = [
        "planks", "stairs", "slab", "fence", "door", "glass", "torch", "wool", "carpet", "bed[", "_bed", "chest", "crafting_table", "furnace",
        "bricks", "concrete", "lantern", "ladder", "bookshelf", "sign", "wall", "barrel", "anvil", "farmland", "wheat", "polished", "smooth_",
        "chiseled", "quartz", "rail", "campfire", "painting", "stripped", "banner",
    ];
    // Questi hanno un nome simile ma crescono da soli.
    !name.starts_with("smooth_basalt") && !name.starts_with("sandstone") && SIGNS.iter().any(|s| name.contains(s)) && !name.starts_with("wall_fern")
}

/// Il posto più vissuto e più costruito di un mondo.
pub fn home(world: &Path) -> Option<(i32, i32)> {
    let all = spread(&regions(world), |r| {
        let Ok(file) = std::fs::read(&r.path) else { return Vec::new() };
        (0..(SIDE * SIDE) as usize)
            .filter_map(|i| {
                let (kind, data) = raw_chunk(&file, i)?;
                let time = lived(kind, data).filter(|t| *t > 0)?;
                Some(((r.rx * SIDE + i as i32 % SIDE, r.rz * SIDE + i as i32 / SIDE), time))
            })
            .collect()
    });
    let times: HashMap<(i32, i32), i64> = all.into_iter().flatten().collect();
    if times.is_empty() {
        return None;
    }
    // Si guarda un quadrato di 3x3 pezzi: una casa non sta mai in uno solo.
    let around = |(x, z): (i32, i32)| -> i64 { (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (x + dx, z + dz))).filter_map(|p| times.get(&p)).sum() };
    let mut best: Vec<((i32, i32), i64)> = times.keys().map(|p| (*p, around(*p))).collect();
    best.sort_by_key(|(p, t)| (std::cmp::Reverse(*t), *p));
    let top = best[0].1.max(1) as f64;
    // Fra i posti più vissuti vince quello dove si è costruito di più.
    let mut places: Vec<(i32, i32)> = Vec::new();
    for (p, _) in &best {
        if places.len() == 14 {
            break;
        }
        if !places.iter().any(|q| (q.0 - p.0).abs() < 2 && (q.1 - p.1).abs() < 2) {
            places.push(*p);
        }
    }
    let mut open = World::open(world);
    let scored = places.into_iter().map(|(cx, cz)| {
        let mut spots: Vec<(i32, i32)> = Vec::new(); // un punto per ogni blocco costruito
        for z in (cz - 1) * 16..(cz + 2) * 16 {
            for x in (cx - 1) * 16..(cx + 2) * 16 {
                let Some(top) = surface(&mut open, x, z) else { continue };
                // Dal tetto in giù, dentro casa compresa.
                for y in (top - 7..=top).rev() {
                    if is_made(open.block(x, y, z)) {
                        spots.push((x, z));
                    }
                }
            }
        }
        let centre = if spots.len() >= 24 { densest(&spots) } else { (cx * 16 + 8, cz * 16 + 8) };
        let score = around((cx, cz)) as f64 / top + (spots.len() as f64 / 250.0).min(1.6);
        (centre, score)
    });
    scored.max_by(|a, b| a.1.total_cmp(&b.1)).map(|(c, _)| c)
}

/// Il centro della costruzione più fitta: una torcia lontana non deve spostare la casa.
fn densest(spots: &[(i32, i32)]) -> (i32, i32) {
    const REACH: i32 = 9;
    let near = |c: (i32, i32)| spots.iter().filter(move |p| (p.0 - c.0).abs() <= REACH && (p.1 - c.1).abs() <= REACH);
    let (x0, z0) = (spots.iter().map(|p| p.0).min().unwrap_or(0), spots.iter().map(|p| p.1).min().unwrap_or(0));
    let tries = (0..=12).flat_map(|i| (0..=12).map(move |j| (x0 + i * 4, z0 + j * 4)));
    let best = tries.max_by_key(|c| near(*c).count()).unwrap_or((x0, z0));
    let (n, sum) = near(best).fold((0i64, (0i64, 0i64)), |(n, s), p| (n + 1, (s.0 + p.0 as i64, s.1 + p.1 as i64)));
    ((sum.0 / n.max(1)) as i32, (sum.1 / n.max(1)) as i32)
}

/// La quota del primo blocco dall'alto.
fn surface(world: &mut World, x: i32, z: i32) -> Option<i32> {
    let chunk = world.chunk(x.div_euclid(16), z.div_euclid(16))?;
    let (ix, iz) = (x.rem_euclid(16) as usize, z.rem_euclid(16) as usize);
    column(chunk, ix, iz).map(|(y, _)| y)
}

fn column(chunk: &Chunk, x: usize, z: usize) -> Option<(i32, &str)> {
    chunk.sections.iter().rev().find_map(|(sy, palette, data)| {
        (0..16).rev().find_map(|y| {
            let name = palette.get(index_at(palette.len(), data, x, y, z)).map_or("air", String::as_str);
            (!is_air(name)).then_some((sy * 16 + y as i32, name))
        })
    })
}

// ---------- Il pezzo per l'isola ----------

/// Un blocco di mondo, da far galleggiare.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cut {
    /// Il centro, nel mondo.
    pub x: i32,
    pub z: i32,
    /// La quota del terreno, nel mondo e dentro al pezzo.
    pub ground: i32,
    pub level: usize,
    pub n: usize,
    pub h: usize,
    /// I nomi dei blocchi; il primo è l'aria.
    pub names: Vec<String>,
    /// Un numero di due byte per blocco (x, poi z, poi y), in base64.
    pub grid: String,
}

/// Quanti blocchi tenere sotto e sopra il terreno.
const BELOW: i32 = 15;
const ABOVE: i32 = 32;

/// Taglia un quadrato di mondo di lato `n`, intorno al punto dato o a casa.
pub fn cut(world: &Path, centre: Option<(i32, i32)>, n: usize) -> Result<Cut, String> {
    let n = n.clamp(9, 65);
    let old = || "Questo mondo è di un Minecraft più vecchio della 1.18: non riesco a leggerlo".to_string();
    let (x, z) = centre.or_else(|| home(world)).ok_or_else(old)?;
    let mut open = World::open(world);
    let (x0, z0) = (x - n as i32 / 2, z - n as i32 / 2);
    let mut heights: Vec<i32> = Vec::new();
    for dz in 0..n as i32 {
        for dx in 0..n as i32 {
            // Il terreno, non le chiome degli alberi né i tetti.
            let Some(mut y) = surface(&mut open, x0 + dx, z0 + dz) else { continue };
            for _ in 0..40 {
                let name = open.block(x0 + dx, y, z0 + dz);
                if !(is_air(name) || ["leaves", "log", "vine", "grass", "flower", "mushroom"].iter().any(|t| name.contains(t) && name != "grass_block") || is_made(name)) {
                    break;
                }
                y -= 1;
            }
            heights.push(y);
        }
    }
    if heights.len() < n * n / 4 {
        return Err("In quel punto il mondo non è ancora stato esplorato".to_string());
    }
    heights.sort_unstable();
    let ground = heights[heights.len() / 2];
    let h = (BELOW + ABOVE + 1) as usize;
    let mut names = vec!["air".to_string()];
    let mut ids: HashMap<String, u16> = HashMap::from([("air".to_string(), 0)]);
    let mut grid: Vec<u8> = Vec::with_capacity(n * n * h * 2);
    let mut top = 0;
    for dy in 0..h as i32 {
        for dz in 0..n as i32 {
            for dx in 0..n as i32 {
                let name = open.block(x0 + dx, ground - BELOW + dy, z0 + dz);
                let id = if is_air(name) {
                    0
                } else {
                    top = top.max(dy as usize);
                    match ids.get(name) {
                        Some(id) => *id,
                        None => {
                            let id = names.len() as u16;
                            names.push(name.to_string());
                            ids.insert(name.to_string(), id);
                            id
                        }
                    }
                };
                grid.extend(id.to_le_bytes());
            }
        }
    }
    let h = (top + 2).min(h);
    grid.truncate(n * n * h * 2);
    use base64::Engine;
    let grid = base64::engine::general_purpose::STANDARD.encode(grid);
    Ok(Cut { x, z, ground, level: BELOW as usize, n, h, names, grid })
}

// ---------- La mappa dall'alto ----------

/// I quadrati esplorati (di 512 blocchi per lato) e dove cominciare a guardare.
#[derive(Serialize)]
pub struct Atlas {
    pub tiles: Vec<(i32, i32)>,
    pub home: Option<(i32, i32)>,
}

pub fn atlas(world: &Path) -> Atlas {
    Atlas { tiles: regions(world).into_iter().map(|r| (r.rx, r.rz)).collect(), home: home(world) }
}

/// Un quadrato della mappa: per ogni colonna il blocco più in alto e la sua quota,
/// più la profondità dell'acqua. La pagina ci mette i colori.
///
/// In ordine: quanti nomi (2 byte), i nomi separati da a capo (4 byte di lunghezza),
/// poi 512x512 volte nome (2), quota (2), profondità (1).
pub fn tile(world: &Path, rx: i32, rz: i32) -> Option<Vec<u8>> {
    const LINE: usize = (SIDE * 16) as usize;
    let file = std::fs::read(region_dir(world).join(format!("r.{}.{}.mca", rx, rz))).ok()?;
    let rows: Vec<usize> = (0..SIDE as usize).collect();
    // Ogni riga di pezzi per conto suo, coi nomi ancora scritti per esteso.
    type Row = (Vec<String>, Vec<(u16, i16, u8)>);
    let rows: Vec<Row> = spread(&rows, |cz| {
        let mut names: Vec<String> = vec![String::new()];
        let mut ids: HashMap<String, u16> = HashMap::new();
        let mut cells = vec![(0u16, 0i16, 0u8); LINE * 16];
        for cx in 0..SIDE as usize {
            let Some(chunk) = raw_chunk(&file, cx + cz * SIDE as usize).and_then(|(k, d)| parse_chunk(k, d)) else { continue };
            for z in 0..16 {
                for x in 0..16 {
                    let Some((y, name)) = column(&chunk, x, z) else { continue };
                    let short = name.split('[').next().unwrap_or(name);
                    let mut deep = 0u8;
                    if short == "water" || short.contains("kelp") || short.contains("seagrass") {
                        while deep < 40 && ["water", "kelp", "seagrass"].iter().any(|w| chunk.block(x, y - 1 - deep as i32, z).contains(w)) {
                            deep += 1;
                        }
                        deep += 1;
                    }
                    let short = if deep > 0 { "water" } else { short };
                    let id = *ids.entry(short.to_string()).or_insert_with(|| {
                        names.push(short.to_string());
                        (names.len() - 1) as u16
                    });
                    cells[(z * LINE) + cx * 16 + x] = (id, y as i16, deep);
                }
            }
        }
        (names, cells)
    });
    let mut names: Vec<String> = vec![String::new()];
    let mut ids: HashMap<String, u16> = HashMap::new();
    let mut cells: Vec<u8> = Vec::with_capacity(LINE * LINE * 5);
    for (own, row) in rows {
        let to: Vec<u16> = own
            .into_iter()
            .map(|n| {
                if n.is_empty() {
                    return 0;
                }
                *ids.entry(n.clone()).or_insert_with(|| {
                    names.push(n);
                    (names.len() - 1) as u16
                })
            })
            .collect();
        for (id, y, deep) in row {
            cells.extend(to[id as usize].to_le_bytes());
            cells.extend(y.to_le_bytes());
            cells.push(deep);
        }
    }
    let list = names.join("\n").into_bytes();
    let mut out = (list.len() as u32).to_le_bytes().to_vec();
    out.extend(list);
    out.extend(cells);
    Some(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    fn tag(kind: u8, name: &str, body: Vec<u8>) -> Vec<u8> {
        let mut v = vec![kind];
        v.extend((name.len() as u16).to_be_bytes());
        v.extend(name.as_bytes());
        v.extend(body);
        v
    }
    fn text(s: &str) -> Vec<u8> {
        [(s.len() as u16).to_be_bytes().to_vec(), s.as_bytes().to_vec()].concat()
    }
    fn list(kind: u8, items: Vec<Vec<u8>>) -> Vec<u8> {
        [vec![kind], (items.len() as i32).to_be_bytes().to_vec(), items.concat()].concat()
    }
    fn map(items: Vec<Vec<u8>>) -> Vec<u8> {
        [items.concat(), vec![0]].concat()
    }

    /// Una sezione di 16x16x16 con i blocchi scelti da `pick`.
    fn section(y: i8, palette: Vec<u8>, names: usize, pick: impl Fn(usize, usize, usize) -> usize) -> Vec<u8> {
        let bits = (usize::BITS - (names - 1).leading_zeros()).max(4) as usize;
        let each = 64 / bits;
        let mut data = vec![0u64; 4096usize.div_ceil(each)];
        for i in 0..4096 {
            data[i / each] |= (pick(i % 16, i / 256, (i / 16) % 16) as u64) << ((i % each) * bits);
        }
        let longs = [(data.len() as i32).to_be_bytes().to_vec(), data.iter().flat_map(|d| d.to_be_bytes()).collect()].concat();
        map(vec![
            tag(7, "SkyLight", [4i32.to_be_bytes().to_vec(), vec![0; 4]].concat()),
            tag(10, "block_states", map(vec![tag(12, "data", longs), tag(9, "palette", palette)])),
            tag(1, "Y", vec![y as u8]),
        ])
    }

    /// Un mondo finto: prato alla quota 64 con una casetta di assi, vissuta, nel pezzo (2, 1).
    pub fn fake_world(dir: &Path, new_style: bool) {
        let folder = if new_style { "dimensions/minecraft/overworld/region" } else { "region" };
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        let names = ["minecraft:air", "minecraft:grass_block", "minecraft:oak_planks", "minecraft:oak_stairs"];
        let entry = |n: &str| {
            if !new_style {
                let mut parts = vec![tag(8, "Name", text(n))];
                if n.ends_with("stairs") {
                    parts.push(tag(10, "Properties", map(vec![tag(8, "facing", text("north")), tag(8, "waterlogged", text("false"))])));
                }
                return map(parts);
            }
            if n.ends_with("stairs") {
                return map(vec![tag(8, "id", text(n)), tag(10, "properties", map(vec![tag(8, "facing", text("north"))]))]);
            }
            map(vec![tag(8, "", text(n))])
        };
        let mut file = vec![0u8; 8192];
        for (cx, cz, time) in [(0, 0, 10i64), (1, 1, 50), (2, 1, 900), (3, 1, 40), (2, 0, 30), (2, 2, 20)] {
            let house = (cx, cz) == (2, 1);
            let palette = list(10, names.iter().map(|n| entry(n)).collect());
            let low = section(3, list(10, vec![entry("minecraft:stone")]), 1, |_, _, _| 0);
            let high = section(4, palette, 4, |x, y, z| match y {
                0 => 1,
                1..=4 if house && (4..12).contains(&x) && (6..12).contains(&z) => 2,
                5 if house && (4..12).contains(&x) && (6..12).contains(&z) => 3,
                _ => 0,
            });
            let status = if new_style { "status" } else { "Status" };
            let root = [
                tag(3, "DataVersion", 3465i32.to_be_bytes().to_vec()),
                tag(9, "structures", list(0, vec![])),
                tag(4, "InhabitedTime", time.to_be_bytes().to_vec()),
                tag(8, status, text("minecraft:full")),
                tag(9, "sections", list(10, vec![low, high])),
            ];
            let nbt = tag(10, "", map(root.to_vec()));
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
            z.write_all(&nbt).unwrap();
            let packed = z.finish().unwrap();
            let at = file.len() / 4096;
            let i = (cx + cz * 32) as usize * 4;
            file[i..i + 4].copy_from_slice(&[(at >> 16) as u8, (at >> 8) as u8, at as u8, 1]);
            file.extend(((packed.len() + 1) as u32).to_be_bytes());
            file.push(2);
            file.extend(packed);
            file.resize(file.len().div_ceil(4096) * 4096, 0);
        }
        std::fs::write(dir.join(folder).join("r.0.0.mca"), file).unwrap();
    }

    #[test]
    fn finds_home_and_cuts_it() {
        for new_style in [false, true] {
            let dir = std::env::temp_dir().join(format!("novacraft-anvil-{}-{}", new_style, std::process::id()));
            fake_world(&dir, new_style);
            let (x, z) = home(&dir).unwrap();
            assert!((38..=41).contains(&x) && (23..=26).contains(&z), "casa a {} {}", x, z);
            let c = cut(&dir, None, 17).unwrap();
            assert_eq!((c.x, c.z, c.ground, c.n), (x, z, 64, 17));
            assert!(c.names.contains(&"oak_planks".to_string()) && c.names.contains(&"oak_stairs[facing=north]".to_string()), "{:?}", c.names);
            use base64::Engine;
            let raw = base64::engine::general_purpose::STANDARD.decode(&c.grid).unwrap();
            assert_eq!(raw.len(), 17 * 17 * c.h * 2);
            let at = |x: usize, y: usize, z: usize| {
                let i = ((y * 17 + z) * 17 + x) * 2;
                c.names[u16::from_le_bytes([raw[i], raw[i + 1]]) as usize].as_str()
            };
            assert_eq!((at(8, c.level, 8), at(8, c.level + 1, 8), at(8, c.level - 1, 8)), ("grass_block", "oak_planks", "stone"));
            assert_eq!(at(8, c.level + 5, 8), "oak_stairs[facing=north]");
            assert!(cut(&dir, Some((9000, 9000)), 17).is_err());

            let t = tile(&dir, 0, 0).unwrap();
            let len = u32::from_le_bytes(t[..4].try_into().unwrap()) as usize;
            let names: Vec<&str> = std::str::from_utf8(&t[4..4 + len]).unwrap().split('\n').collect();
            assert_eq!(t.len(), 4 + len + 512 * 512 * 5);
            let cell = |x: usize, z: usize| {
                let i = 4 + len + (z * 512 + x) * 5;
                (names[u16::from_le_bytes([t[i], t[i + 1]]) as usize], i16::from_le_bytes([t[i + 2], t[i + 3]]))
            };
            assert_eq!((cell(38, 24), cell(3, 3), cell(500, 500)), (("oak_stairs", 69), ("grass_block", 64), ("", 0)));
            assert_eq!(atlas(&dir).tiles, [(0, 0)]);
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn broken_worlds_do_not_panic() {
        let dir = std::env::temp_dir().join(format!("novacraft-anvil-rotto-{}", std::process::id()));
        fake_world(&dir, false);
        let path = dir.join("region/r.0.0.mca");
        let whole = std::fs::read(&path).unwrap();
        for n in (0..whole.len()).step_by(611) {
            std::fs::write(&path, &whole[..n]).unwrap();
            let _ = (home(&dir), cut(&dir, Some((40, 24)), 17), tile(&dir, 0, 0));
        }
        for seed in 0..40usize {
            let mut bad = whole.clone();
            (0..200).for_each(|i| {
                let at = 8192 + (seed * 7919 + i * 104_729) % (bad.len() - 8192);
                bad[at] ^= (seed + i) as u8 | 1;
            });
            std::fs::write(&path, &bad).unwrap();
            let _ = (home(&dir), cut(&dir, Some((40, 24)), 17));
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(home(&dir).is_none() && cut(&dir, None, 17).is_err() && tile(&dir, 0, 0).is_none());
    }

    /// Prepara i campioni che usa la pagina aperta nel browser (`src/js/mock.js`).
    #[test]
    #[ignore = "legge un mondo vero"]
    fn samples_for_the_page() {
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/campioni");
        std::fs::create_dir_all(&out).unwrap();
        let worlds = std::env::var("NOVACRAFT_CAMPIONE").expect("manca NOVACRAFT_CAMPIONE");
        for (world, name) in worlds.split(';').map(PathBuf::from).zip(["a", "b", "c"]) {
            let at = home(&world);
            for n in (21..=45).step_by(4) {
                std::fs::write(out.join(format!("cut-{}-{}.json", name, n)), serde_json::to_vec(&cut(&world, at, n).unwrap()).unwrap()).unwrap();
            }
            if name == "a" {
                let all = atlas(&world);
                for (rx, rz) in &all.tiles {
                    if let Some(t) = tile(&world, *rx, *rz) {
                        std::fs::write(out.join(format!("tile-{}.{}.bin", rx, rz)), t).unwrap();
                    }
                }
                std::fs::write(out.join("atlas.json"), serde_json::to_vec(&all).unwrap()).unwrap();
            }
        }
    }

    /// Quanto ci mette su un mondo vero: `NOVACRAFT_MONDO=<cartella> cargo test --release --lib times_real -- --ignored --nocapture`
    #[test]
    #[ignore = "legge un mondo vero"]
    fn times_real_worlds() {
        let world = PathBuf::from(std::env::var("NOVACRAFT_MONDO").expect("manca NOVACRAFT_MONDO"));
        let t = std::time::Instant::now();
        let at = home(&world);
        println!("CASA {:?} in {:?}", at, t.elapsed());
        let t = std::time::Instant::now();
        let c = cut(&world, at, 41);
        println!("TAGLIO {:?} in {:?}", c.as_ref().map(|c| (c.ground, c.h, c.names.len())), t.elapsed());
        println!("{:?}", c.map(|c| c.names));
        for (rx, rz) in atlas(&world).tiles.into_iter().take(3) {
            let t = std::time::Instant::now();
            println!("MAPPA {} {} {:?} in {:?}", rx, rz, tile(&world, rx, rz).map(|t| t.len()), t.elapsed());
        }
    }
}
