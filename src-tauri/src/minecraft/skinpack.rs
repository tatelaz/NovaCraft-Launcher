//! Makes your skin visible *in game* (offline / single player).
//!
//! In offline mode Minecraft can't download your skin, so it picks one of its
//! default characters (Steve, Alex, Zuri...) from your name. We generate a tiny
//! resource pack that replaces that one character with your skin, and switch it
//! on in options.txt. Without a skin the pack is removed again.
//!
//! Only the characters of people we know are replaced: you, and on a NovaCraft
//! server your friends. Everybody else would otherwise show up wearing your face.

use std::io::Cursor;
use std::path::Path;

use crate::utils;

/// Folder name of the generated pack inside `resourcepacks/`.
pub const PACK_DIR: &str = "NovaCraft-Skin";

/// Default characters since 1.19.3, in the game's own order: all of them with
/// slim arms first, then all of them with wide arms.
const CHARACTERS: [&str; 9] = [
    "alex", "ari", "efe", "kai", "makena", "noor", "steve", "sunny", "zuri",
];

const ENTITY: &str = "assets/minecraft/textures/entity";

/// Puts the skins of these players (name and PNG) in the pack of a game folder, or
/// removes the pack if there are none. Two names may get the same character: the
/// first one wins, so you come before the others.
/// `client_jar` tells which characters this version of the game has.
/// `legacy` = Minecraft 1.12.2 or older, which names packs differently in options.txt.
pub fn apply(
    game_dir: &Path,
    client_jar: &Path,
    players: &[(String, Vec<u8>)],
    legacy: bool,
) -> Result<(), String> {
    let pack_dir = game_dir.join("resourcepacks").join(PACK_DIR);
    let option_name = if legacy {
        PACK_DIR.to_string()
    } else {
        format!("file/{}", PACK_DIR)
    };

    // Always start clean: the previous pack may be for another name or version.
    if pack_dir.exists() {
        let _ = std::fs::remove_dir_all(&pack_dir);
    }
    let written = if players.is_empty() { Ok(()) } else { write_pack(&pack_dir, client_jar, players) };
    update_options(game_dir, &option_name, pack_dir.join("pack.mcmeta").exists())?;
    written
}

/// Writes nothing if this version is too old for resource packs (before 1.6).
/// An unreadable skin is skipped, and reported at the end.
fn write_pack(pack_dir: &Path, client_jar: &Path, players: &[(String, Vec<u8>)]) -> Result<(), String> {
    let write = |path: &Path, data: &[u8]| {
        std::fs::create_dir_all(path.parent().unwrap_or(pack_dir))
            .and_then(|_| std::fs::write(path, data))
            .map_err(|e| format!("Impossibile scrivere il pacchetto skin: {}", e))
    };
    let era = Era::of(client_jar)?;
    let mut outcome = Ok(());
    let mut any = false;
    for (name, png) in players {
        let Some(character) = Character::of(name, era) else { return Ok(()) };
        let target = pack_dir.join(&character.path);
        if target.exists() {
            continue;
        }
        match Texture::decode(png).and_then(|t| t.fit(&character).encode(character.height)) {
            Ok(texture) => {
                write(&target, &texture)?;
                any = true;
            }
            Err(e) => outcome = Err(format!("{}: {}", name, e)),
        }
    }
    if !any {
        return outcome;
    }
    // The pack is accepted by every version thanks to the
    // "incompatibleResourcePacks" entry written in options.txt below.
    let meta = r#"{"pack":{"pack_format":15,"description":"La tua skin NovaCraft"}}"#;
    write(&pack_dir.join("pack.mcmeta"), meta.as_bytes())?;
    outcome
}

/// The same skin as a clean 64×64 PNG: small, and safe to pass on to others.
pub fn tidy(png: &[u8]) -> Result<Vec<u8>, String> {
    Texture::decode(png)?.encode(SIDE)
}

/// How a version of the game chooses the default character.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Era {
    /// Before 1.6: no resource packs.
    Ancient,
    /// 1.6 - 1.7.10: only Steve, on a 64×32 texture.
    OnlySteve,
    /// 1.8 - 1.19.2: Steve or Alex.
    SteveOrAlex,
    /// Since 1.19.3: nine characters, each with wide or slim arms.
    Nine,
}

impl Era {
    /// Looks inside the game instead of comparing version numbers: this way
    /// snapshots work too.
    fn of(client_jar: &Path) -> Result<Era, String> {
        let unreadable = |e: String| format!("File del gioco non leggibile: {}", e);
        let file = std::fs::File::open(client_jar).map_err(|e| unreadable(e.to_string()))?;
        let jar = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| unreadable(e.to_string()))?;
        let has = |name: &str| jar.index_for_name(&format!("{}/{}.png", ENTITY, name)).is_some();
        Ok(if has("player/wide/steve") {
            Era::Nine
        } else if has("alex") {
            Era::SteveOrAlex
        } else if has("steve") {
            Era::OnlySteve
        } else {
            Era::Ancient
        })
    }
}

/// The default character the game gives to a player.
#[derive(PartialEq, Debug)]
struct Character {
    path: String,
    slim: bool,
    height: usize,
}

impl Character {
    fn of(username: &str, era: Era) -> Option<Character> {
        let hash = utils::java_uuid_hash(&utils::offline_uuid(username));
        let (name, slim) = match era {
            Era::Ancient => return None,
            Era::OnlySteve => ("steve".to_string(), false),
            Era::SteveOrAlex if hash & 1 == 1 => ("alex".to_string(), true),
            Era::SteveOrAlex => ("steve".to_string(), false),
            Era::Nine => {
                let index = hash.rem_euclid(2 * CHARACTERS.len() as i32) as usize;
                let slim = index < CHARACTERS.len();
                let arms = if slim { "slim" } else { "wide" };
                (format!("player/{}/{}", arms, CHARACTERS[index % CHARACTERS.len()]), slim)
            }
        };
        let height = if era == Era::OnlySteve { SIDE / 2 } else { SIDE };
        Some(Character { path: format!("{}/{}.png", ENTITY, name), slim, height })
    }
}

const SIDE: usize = 64;
const CLEAR: [u8; 4] = [0; 4];
/// Top left corner of the arms in the texture: right, right sleeve, left, left sleeve.
const ARMS: [(usize, usize); 4] = [(40, 16), (40, 32), (32, 48), (48, 48)];

/// A skin as 64×64 RGBA pixels.
#[derive(Clone)]
struct Texture {
    pixels: Vec<[u8; 4]>,
    slim: bool,
}

impl Texture {
    /// Reads any skin the launcher accepts, including the old 64×32 ones, and
    /// tidies it up like Minecraft does with the skins it downloads.
    fn decode(data: &[u8]) -> Result<Texture, String> {
        let broken = |e: png::DecodingError| format!("Skin non leggibile: {}", e);
        let mut decoder = png::Decoder::new(Cursor::new(data));
        decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut reader = decoder.read_info().map_err(broken)?;
        let (width, height) = (reader.info().width as usize, reader.info().height as usize);
        let old = width == height * 2;
        if width < SIDE || width > 1024 || width % SIDE != 0 || !(old || width == height) {
            return Err(format!("La skin è {}×{}: dovrebbe essere 64×64", width, height));
        }
        let mut raw = vec![0; reader.output_buffer_size().ok_or("Skin troppo grande")?];
        let frame = reader.next_frame(&mut raw).map_err(broken)?;
        let samples = frame.color_type.samples();

        let scale = width / SIDE;
        let mut pixels = vec![CLEAR; SIDE * SIDE];
        for y in 0..height / scale {
            for x in 0..SIDE {
                let at = y * scale * frame.line_size + x * scale * samples;
                pixels[y * SIDE + x] = match raw[at..at + samples] {
                    [r, g, b, a] => [r, g, b, a],
                    [grey, a] => [grey, grey, grey, a],
                    _ => return Err("Skin in un formato sconosciuto".to_string()),
                };
            }
        }
        // Same rule as `isSlim` in skin.js: slim arms leave this column empty.
        let slim = !old && pixels[20 * SIDE + 54][3] == 0;
        let mut texture = Texture { pixels, slim };
        if old {
            texture.mirror_limbs();
            // Old skins often had a solid hat layer, which was never drawn.
            if texture.area(32, 0, 32, 32).all(|i| texture.pixels[i][3] >= 128) {
                texture.set_alpha(32, 0, 32, 32, 0);
            }
        }
        // The body itself can't have holes: only the outer layer can.
        for (x, y, w, h) in [(0, 0, 32, 16), (0, 16, 64, 16), (16, 48, 32, 16)] {
            texture.set_alpha(x, y, w, h, 255);
        }
        if slim {
            texture.set_alpha(54, 20, 2, 12, 0); // still recognisable once saved again
        }
        Ok(texture)
    }

    fn area(&self, x: usize, y: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
        (y..y + h).flat_map(move |row| (x..x + w).map(move |col| row * SIDE + col))
    }

    fn set_alpha(&mut self, x: usize, y: usize, w: usize, h: usize, alpha: u8) {
        for i in self.area(x, y, w, h) {
            self.pixels[i][3] = alpha;
        }
    }

    /// 64×32 skins have one arm and one leg: the left ones are their mirror image.
    fn mirror_limbs(&mut self) {
        // From x, y to x, y, then width and height.
        const COPIES: [(usize, usize, usize, usize, usize, usize); 12] = [
            (4, 16, 20, 48, 4, 4), (8, 16, 24, 48, 4, 4), (0, 20, 24, 52, 4, 12), (4, 20, 20, 52, 4, 12),
            (8, 20, 16, 52, 4, 12), (12, 20, 28, 52, 4, 12), (44, 16, 36, 48, 4, 4), (48, 16, 40, 48, 4, 4),
            (40, 20, 40, 52, 4, 12), (44, 20, 36, 52, 4, 12), (48, 20, 32, 52, 4, 12), (52, 20, 44, 52, 4, 12),
        ];
        for (x, y, to_x, to_y, w, h) in COPIES {
            for row in 0..h {
                for col in 0..w {
                    self.pixels[(to_y + row) * SIDE + to_x + w - 1 - col] = self.pixels[(y + row) * SIDE + x + col];
                }
            }
        }
    }

    /// The arms of the character are decided by the name, not by the skin: when
    /// they differ, redraw them one pixel narrower or wider.
    fn fit(mut self, character: &Character) -> Texture {
        if self.slim == character.slim {
            return self;
        }
        const SAME: &[usize] = &[0, 1, 2, 3];
        let (from, to, resized): (usize, usize, &[usize]) =
            if character.slim { (4, 3, &[0, 1, 3]) } else { (3, 4, &[0, 1, 1, 2]) };
        let before = self.pixels.clone();
        for (u, v) in ARMS {
            for i in self.area(u, v, 16, 16) {
                self.pixels[i] = CLEAR;
            }
            let faces = [
                (4, 4, 0, 4, resized),                // top
                (4 + from, 4 + to, 0, 4, resized),    // bottom
                (0, 0, 4, 12, SAME),                  // outer side
                (4, 4, 4, 12, resized),               // front
                (4 + from, 4 + to, 4, 12, SAME),      // inner side
                (8 + from, 8 + to, 4, 12, resized),   // back
            ];
            for (old_x, new_x, y, h, columns) in faces {
                for row in v + y..v + y + h {
                    for (i, col) in columns.iter().enumerate() {
                        self.pixels[row * SIDE + u + new_x + i] = before[row * SIDE + u + old_x + col];
                    }
                }
            }
        }
        self.slim = character.slim;
        self
    }

    fn encode(&self, height: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, SIDE as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut w| w.write_image_data(&self.pixels[..SIDE * height].concat()))
            .map_err(|e| format!("Impossibile preparare la skin: {}", e))?;
        Ok(out)
    }
}

/// Add or remove our pack from `resourcePacks` and `incompatibleResourcePacks`
/// in options.txt, leaving every other setting untouched.
fn update_options(game_dir: &Path, entry: &str, enable: bool) -> Result<(), String> {
    let path = game_dir.join("options.txt");
    let original = std::fs::read_to_string(&path).unwrap_or_default();
    if original.is_empty() && !enable {
        return Ok(());
    }
    let updated = edit_options(&original, entry, enable);
    if updated != original {
        std::fs::write(&path, updated).map_err(|e| format!("Impossibile aggiornare options.txt: {}", e))?;
    }
    Ok(())
}

fn edit_options(original: &str, entry: &str, enable: bool) -> String {
    let mut lines: Vec<String> = original.lines().map(String::from).collect();

    for key in ["resourcePacks", "incompatibleResourcePacks"] {
        let prefix = format!("{}:", key);
        match lines.iter().position(|l| l.starts_with(&prefix)) {
            Some(idx) => {
                // Don't touch a line we can't understand.
                let Ok(mut packs) = serde_json::from_str::<Vec<String>>(&lines[idx][prefix.len()..]) else {
                    continue;
                };
                let had = packs.iter().any(|p| p == entry);
                if enable && !had {
                    packs.push(entry.to_string()); // last = highest priority
                } else if !enable && had {
                    packs.retain(|p| p != entry);
                } else {
                    continue;
                }
                lines[idx] = format!("{}{}", prefix, serde_json::to_string(&packs).unwrap_or_default());
            }
            None if enable => {
                let value = if key == "resourcePacks" && !entry.starts_with("file/") {
                    vec![entry.to_string()]
                } else if key == "resourcePacks" {
                    vec!["vanilla".to_string(), entry.to_string()]
                } else {
                    vec![entry.to_string()]
                };
                lines.push(format!("{}{}", prefix, serde_json::to_string(&value).unwrap_or_default()));
            }
            None => {}
        }
    }

    // Keep the file's own line endings (Minecraft writes CRLF on Windows).
    let newline = if original.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = lines.join(newline);
    out.push_str(newline);
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A skin where every pixel tells where it comes from.
    pub fn sample(height: u32, slim: bool) -> Vec<u8> {
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..64u32 {
                let gap = slim && (54..56).contains(&x) && (20..32).contains(&y);
                data.extend([x as u8, y as u8, 7, if gap { 0 } else { 255 }]);
            }
        }
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, 64, height);
        e.set_color(png::ColorType::Rgba);
        e.write_header().unwrap().write_image_data(&data).unwrap();
        out
    }

    fn at(t: &Texture, x: usize, y: usize) -> (u8, u8, u8) {
        let p = t.pixels[y * SIDE + x];
        (p[0], p[1], p[3])
    }

    #[test]
    fn finds_the_character_of_a_name() {
        // "neymar" gets Zuri, as seen in a real game.
        let c = Character::of("neymar", Era::Nine).unwrap();
        assert_eq!((c.path.as_str(), c.slim), ("assets/minecraft/textures/entity/player/wide/zuri.png", false));
        let c = Character::of("oraziofidone", Era::Nine).unwrap();
        assert_eq!((c.path.as_str(), c.slim), ("assets/minecraft/textures/entity/player/slim/steve.png", true));
        assert!(Character::of("neymar", Era::SteveOrAlex).unwrap().path.ends_with("/alex.png"));
        let c = Character::of("neymar", Era::OnlySteve).unwrap();
        assert_eq!((c.path.as_str(), c.height), ("assets/minecraft/textures/entity/steve.png", 32));
        assert_eq!(Character::of("neymar", Era::Ancient), None);
    }

    #[test]
    fn arms_follow_the_character() {
        let slim = Character { path: String::new(), slim: true, height: 64 };
        let wide = Character { path: String::new(), slim: false, height: 64 };

        let t = Texture::decode(&sample(64, false)).unwrap();
        assert!(!t.slim);
        assert_eq!(at(&t.clone().fit(&wide), 47, 25), (47, 25, 255)); // nothing to do
        let t = t.fit(&slim);
        assert_eq!(at(&t, 40, 25), (40, 25, 255)); // outer side: same place
        assert_eq!(at(&t, 46, 25), (47, 25, 255)); // front: keeps its last column
        assert_eq!(at(&t, 47, 25), (48, 25, 255)); // inner side: moved by one
        assert_eq!(at(&t, 53, 25), (55, 25, 255)); // back
        assert_eq!(at(&t, 54, 25).2, 0);

        let t = Texture::decode(&sample(64, true)).unwrap();
        assert!(t.slim && Texture::decode(&t.encode(64).unwrap()).unwrap().slim);
        let t = t.fit(&wide);
        assert_eq!(at(&t, 47, 25), (46, 25, 255));
        assert_eq!(at(&t, 48, 25), (47, 25, 255));
        assert_eq!(at(&t, 55, 25), (53, 25, 255));
    }

    #[test]
    fn old_skins_get_a_left_side() {
        let t = Texture::decode(&sample(32, false)).unwrap();
        assert!(!t.slim);
        assert_eq!(at(&t, 20, 52), (7, 20, 255)); // front of the leg, mirrored
        assert_eq!(at(&t, 39, 52), (44, 20, 255)); // front of the arm, mirrored
        assert_eq!(at(&t, 40, 8).2, 0); // a solid hat was never drawn
        assert_eq!(at(&t, 8, 8), (8, 8, 255));
        assert_eq!(Texture::decode(&t.encode(64).unwrap()).unwrap().pixels, t.pixels);
        assert!(Texture::decode(b"not a png").is_err());
    }

    #[test]
    fn replaces_only_your_character() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("novacraft-skin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let jar = dir.join("game.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        zip.start_file(format!("{}/player/wide/steve.png", ENTITY), zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();

        let players = dir.join("resourcepacks").join(PACK_DIR).join(ENTITY).join("player");
        let wearing = |names: &[&str]| names.iter().map(|n| (n.to_string(), sample(64, false))).collect::<Vec<_>>();
        apply(&dir, &jar, &wearing(&["neymar"]), false).unwrap();
        assert!(players.join("wide/zuri.png").exists());
        assert!(!players.join("wide/steve.png").exists());
        apply(&dir, &jar, &wearing(&["oraziofidone"]), false).unwrap();
        assert!(players.join("slim/steve.png").exists());
        assert!(!players.join("wide").exists()); // nothing left of the previous name
        assert!(std::fs::read_to_string(dir.join("options.txt")).unwrap().contains("file/NovaCraft-Skin"));

        // A broken skin must not leave a broken pack switched on.
        let broken = ("neymar".to_string(), b"broken".to_vec());
        assert!(apply(&dir, &jar, &[broken.clone()], false).is_err());
        assert!(!players.exists());
        assert!(!std::fs::read_to_string(dir.join("options.txt")).unwrap().contains("NovaCraft-Skin"));

        // With friends everyone has their own, and a broken one doesn't spoil the rest.
        let mut all = wearing(&["oraziofidone", "neymar"]);
        apply(&dir, &jar, &all, false).unwrap();
        assert!(players.join("slim/steve.png").exists() && players.join("wide/zuri.png").exists());
        all[1] = broken;
        assert!(apply(&dir, &jar, &all, false).is_err());
        assert!(players.join("slim/steve.png").exists() && !players.join("wide").exists());
        // Same character for two names: the first one keeps it.
        let mut twice = wearing(&["neymar", "neymar"]);
        twice[1].1 = sample(64, true);
        apply(&dir, &jar, &twice, false).unwrap();
        assert!(!Texture::decode(&std::fs::read(players.join("wide/zuri.png")).unwrap()).unwrap().slim);
        apply(&dir, &jar, &[], false).unwrap();
        assert!(!players.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn adds_and_removes_pack() {
        let original = "version:3953\nresourcePacks:[\"vanilla\"]\nincompatibleResourcePacks:[]\nfov:0.0\n";
        let on = edit_options(original, "file/NovaCraft-Skin", true);
        assert!(on.contains("resourcePacks:[\"vanilla\",\"file/NovaCraft-Skin\"]"));
        assert!(on.contains("incompatibleResourcePacks:[\"file/NovaCraft-Skin\"]"));
        assert!(on.contains("fov:0.0"));
        // Applying twice changes nothing
        assert_eq!(edit_options(&on, "file/NovaCraft-Skin", true), on);
        let off = edit_options(&on, "file/NovaCraft-Skin", false);
        assert_eq!(off, original);
    }

    #[test]
    fn creates_options_when_missing() {
        let on = edit_options("", "file/NovaCraft-Skin", true);
        assert!(on.contains("resourcePacks:[\"vanilla\",\"file/NovaCraft-Skin\"]"));
        let legacy = edit_options("", "NovaCraft-Skin", true);
        assert!(legacy.contains("resourcePacks:[\"NovaCraft-Skin\"]"));
    }
}
