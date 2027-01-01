//! Il dottore: il gioco si è chiuso da solo, e invece di spiegare a chi gioca che
//! cosa fare lo si fa al posto suo, e si riprova.
//!
//! Regole che si è dato: una cura per volta, sempre raccontata e sempre annullabile.
//! Se alla fine non basta, tutto torna com'era. Di una mod che non funziona prova
//! prima un'altra versione: spegnerla è l'ultima cosa, perché un mondo aperto senza la
//! mod che ha fatto certi blocchi li perde. Per questo prima di riprovare chi ci chiama
//! fa una copia dei mondi (`removed`), e a chi stava già giocando non si spegne niente.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::content;
use super::loader::Loader;
use super::modrinth;
use super::needs::{self, Card};
use crate::{files, utils};

/// Dopo tanti tentativi andati male è meglio dirlo.
const MAX_TRIES: u32 = 8;
/// L'elenco delle mod dell'ultima volta che il gioco è partito.
const GOOD: &str = "novacraft-funzionava.json";
/// Il gioco per parlare di sé usa questi nomi: non sono mod.
const NOT_MODS: [&str; 9] = ["minecraft", "java", "fabricloader", "fabric-loader", "quilt_loader", "forge", "neoforge", "fml", "javafml"];
/// Tante mod si appoggiano a queste: se compaiono in un errore, di solito la colpa è di chi le usa.
const LIBRARIES: [&str; 8] = ["fabric-api", "fabric-language-kotlin", "kotlinforforge", "architectury", "cloth-config", "geckolib", "balm", "bookshelf"];

/// Che cosa è successo, e dove.
pub struct Case<'a> {
    pub dir: &'a Path,
    pub loader: Loader,
    pub version: &'a str,
    /// Le righe del registro.
    pub log: Vec<String>,
    /// Il rapporto che Minecraft scrive quando si chiude male.
    pub report: Option<String>,
    /// Era già arrivato al menu (o il server era già acceso).
    pub playing: bool,
    pub server: bool,
    pub ram_mb: u32,
    pub system_ram_mb: u64,
    /// La versione del caricatore è fissata da un modpack.
    pub pinned: bool,
}

/// Come si torna indietro da una cura.
#[derive(Debug, Clone)]
enum Undo {
    /// Un file nel cestino del launcher.
    Back(String),
    /// Un file messo da noi.
    Drop(PathBuf),
    /// Una mod spenta: il nome che ha adesso.
    TurnOn(String),
    /// Spostata fra quelle solo per chi gioca.
    Move { from: PathBuf, to: PathBuf },
}

/// La cura in corso, dal primo crash finché il gioco parte.
#[derive(Default, Debug, Clone)]
pub struct Cure {
    pub tries: u32,
    /// Che cosa è stato fatto, in parole semplici.
    pub said: Vec<String>,
    undo: Vec<Undo>,
    /// Versioni già provate, per non girare in tondo.
    tried: HashSet<String>,
    repaired: bool,
    /// Serviva internet, e non c'era.
    pub offline: bool,
    /// Ha spento qualcosa: i mondi vanno messi al sicuro prima di riaprirli.
    pub removed: bool,
    /// Memoria e versione del caricatore dell'isola prima di cominciare.
    pub before: Option<(u32, String)>,
}

/// Che cosa fare prima di riprovare, oltre a quello che è già stato sistemato.
#[derive(Debug, PartialEq, Clone)]
pub enum Next {
    Again,
    /// Ricontrollare tutti i file del gioco.
    Repair,
    /// Cambiare la memoria (in MB).
    Ram(u32),
    /// Smettere di usare la versione del caricatore scelta dal modpack.
    Unpin,
}

/// Una mod che si lamenta di un'altra.
#[derive(Debug, PartialEq, Clone)]
struct Complaint {
    who: String,
    about: String,
    /// Il nome per esteso di quella che serve, se c'è scritto.
    name: String,
    missing: bool,
}

/// Cerca una cura. `None`: non so che fare, oppure ho già provato troppe volte.
pub async fn treat(case: &Case<'_>, cure: &mut Cure) -> Option<Next> {
    if cure.tries >= MAX_TRIES {
        return None;
    }
    cure.tries += 1;
    let has = |text: &str| case.log.iter().any(|l| l.contains(text)) || case.report.as_ref().is_some_and(|r| r.contains(text));

    // 1. La memoria.
    if ["Could not reserve enough space", "insufficient memory for the Java", "Invalid maximum heap size"].iter().any(|t| has(t)) {
        let less = (case.ram_mb * 6 / 10) / 512 * 512;
        return (less >= 1024).then(|| {
            cure.said.push(format!("ho abbassato la memoria a {}: tutta quella di prima il computer non riusciva a darla", gb(less)));
            Next::Ram(less)
        });
    }
    if has("OutOfMemoryError") {
        let most = (case.system_ram_mb * 7 / 10) as u32 / 512 * 512;
        let more = (case.ram_mb * 3 / 2).div_ceil(512) * 512;
        let more = more.min(most);
        return (more > case.ram_mb).then(|| {
            cure.said.push(format!("ho dato {} di memoria al posto di {}: era finita", gb(more), gb(case.ram_mb)));
            Next::Ram(more)
        });
    }
    // I driver della scheda video li può installare solo una persona.
    if has("Pixel format not accelerated") || has("does not support OpenGL") || has("GLFW error 6554") {
        return None;
    }

    // Stava già giocando: le mod c'erano tutte e funzionavano. Cambiarle adesso, coi mondi
    // pieni dei loro blocchi, farebbe più danni del crash.
    if case.playing {
        return None;
    }
    if case.loader != Loader::Vanilla {
        // Senza internet non si può sapere se una mod manca davvero o non si raggiunge:
        // meglio non toccare niente che spegnere quella sbagliata.
        if !cfg!(test) || option_env!("NOVACRAFT_DATA").is_some() {
            cure.offline = !modrinth::is_reachable().await;
            if cure.offline {
                return None;
            }
        }
        // 2. Mod che mancano o che non vanno d'accordo: il gioco dice già quali.
        let list = complaints(&case.log);
        if !list.is_empty() {
            if let Some(next) = settle(case, cure, list).await {
                return Some(next);
            }
        }
        // 3. La stessa mod due volte.
        if case.log.iter().any(|l| l.to_lowercase().contains("duplicate mod")) && drop_doubles(case, cure) {
            return Some(Next::Again);
        }
        // 4. Un file di impostazioni rovinato: la mod se ne fa uno nuovo.
        if let Some(file) = broken_config(&case.log, case.dir) {
            let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if let Ok(token) = files::trash(&file) {
                cure.undo.push(Undo::Back(token));
                cure.said.push(format!("ho rifatto le impostazioni di una mod ({}), che erano rovinate", name));
                return Some(Next::Again);
            }
        }
        // 5. La mod che ha fatto cadere tutto, cercata nell'errore.
        for file in culprits(case) {
            if blame(case, cure, &file).await {
                return Some(Next::Again);
            }
        }
    }

    // 6. Qualche file del gioco rovinato: si ricontrollano tutti, una volta sola.
    if !cure.repaired {
        cure.repaired = true;
        cure.said.push("ho ricontrollato tutti i file di Minecraft".into());
        return Some(Next::Repair);
    }
    // 7. L'ultima volta funzionava: il problema è fra le mod arrivate dopo.
    if case.loader != Loader::Vanilla {
        if let Some(file) = newest_since_good(case.dir) {
            turn_off(case, cure, &file, "è arrivata da poco, e senza il gioco parte");
            return Some(Next::Again);
        }
    }
    None
}

impl Cure {
    /// Non è bastato: tutto torna com'era prima di cominciare.
    pub fn take_back(&mut self, dir: &Path) {
        for step in self.undo.drain(..).rev() {
            match step {
                Undo::Back(token) => drop(files::restore(&token)),
                Undo::Drop(path) => drop(std::fs::remove_file(path)),
                Undo::TurnOn(file) => drop(content::toggle(dir, "mod", &file)),
                Undo::Move { from, to } => drop(std::fs::rename(to, from)),
            }
        }
    }

    fn swapped(&mut self, swap: modrinth::Swap) {
        self.undo.push(Undo::Back(swap.old));
        self.undo.extend(swap.new.into_iter().map(Undo::Drop));
        self.said.push(format!("ho messo {}", swap.said));
    }
}

fn gb(mb: u32) -> String {
    let tenths = (mb * 10 + 512) / 1024;
    if tenths % 10 == 0 { format!("{} GB", tenths / 10) } else { format!("{},{} GB", tenths / 10, tenths % 10) }
}

// ---------- Mod che mancano o che litigano ----------

/// Le lamentele scritte da Fabric, Quilt, Forge e NeoForge.
fn complaints(log: &[String]) -> Vec<Complaint> {
    let mut found: Vec<Complaint> = Vec::new();
    for line in log {
        if let Some(c) = forge_complaint(line).or_else(|| fabric_complaint(line)) {
            if !found.contains(&c) {
                found.push(c);
            }
        }
    }
    found
}

/// "Mod ID: 'mantle', Requested by: 'tconstruct', Expected range: '[1.9,)', Actual version: '[MISSING]'"
fn forge_complaint(line: &str) -> Option<Complaint> {
    let field = |name: &str| line.split_once(&format!("{}: '", name))?.1.split_once('\'').map(|(v, _)| v.to_string());
    let about = field("Mod ID")?;
    Some(Complaint { who: field("Requested by")?, about, name: String::new(), missing: field("Actual version")?.contains("MISSING") })
}

/// "- Mod 'Iris' (iris) 1.6.11 requires version 0.5.3 of mod 'Sodium' (sodium), but only the wrong version is present: 0.4.10!"
/// "- Mod 'Sodium Extra' (sodium-extra) 0.6.0 requires any version of sodium, which is missing!"
fn fabric_complaint(line: &str) -> Option<Complaint> {
    let (who, rest) = [" requires ", " is incompatible with ", " breaks "].iter().find_map(|w| line.split_once(w))?;
    let who = who.rsplit_once('(')?.1.split_once(')')?.0.trim().to_string();
    let missing = rest.contains("which is missing") || rest.contains("which are missing");
    if !missing && !rest.contains("present") {
        return None;
    }
    let target = rest.split(", which ").next()?.split(", but ").next()?.split(", yet ").next()?;
    let target = target.rsplit_once(" of ").map_or(target, |(_, t)| t).trim().trim_start_matches("mod ");
    let (name, about) = match target.rsplit_once('(') {
        Some((name, id)) => (name.trim().trim_matches('\'').to_string(), id.trim_end_matches(')').trim().to_string()),
        None => (String::new(), target.trim_matches(['\'', '!']).to_string()),
    };
    let sane = |s: &str| !s.is_empty() && s.len() < 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c));
    (sane(&who) && sane(&about)).then_some(Complaint { who, about, name, missing })
}

fn file_of<'a>(here: &'a [(String, Card)], id: &str) -> Option<&'a (String, Card)> {
    here.iter().find(|(_, c)| c.answers_to(id))
}

/// Accontenta chi si lamenta: aggiunge, cambia versione, e se proprio non si può spegne.
async fn settle(case: &Case<'_>, cure: &mut Cure, list: Vec<Complaint>) -> Option<Next> {
    let mods = case.dir.join("mods");
    let mut done = false;
    let mut added: HashSet<String> = HashSet::new();
    let mut fights = false;
    for c in list {
        let here = in_folder(&mods, case.loader);
        let requester = file_of(&here, &c.who).cloned();
        let who = requester.as_ref().map_or(c.who.clone(), |(_, card)| card.name().to_string());
        if NOT_MODS.contains(&c.about.as_str()) {
            // Vuole un altro Minecraft o un altro caricatore.
            if case.pinned && ["forge", "neoforge"].contains(&c.about.as_str()) {
                cure.said.push(format!("ho preso l'ultima versione di {}, che serviva a {}", case.loader.name(), who));
                return Some(Next::Unpin);
            }
            if let Some((file, _)) = &requester {
                done |= other_version_or_off(case, cure, file, "è fatta per un'altra versione di Minecraft").await;
            }
        } else if c.missing {
            if !added.insert(c.about.clone()) || file_of(&here, &c.about).is_some() {
                continue;
            }
            // Magari c'è già, ma spenta.
            if let Some(file) = sleeping(&mods, &c.about) {
                if let Ok(on) = content::toggle(case.dir, "mod", &file) {
                    cure.undo.push(Undo::TurnOn(on)); // `toggle` va nei due sensi
                    cure.said.push(format!("ho riacceso una mod che serve a {}", who));
                    done = true;
                    continue;
                }
            }
            match modrinth::install_by_mod_id(case.dir, &c.about, &c.name, case.loader, case.version).await {
                Ok(new) => {
                    let name = new.first().and_then(|f| needs::read(f)).map_or(c.about.clone(), |card| card.name().to_string());
                    cure.undo.extend(new.into_iter().map(Undo::Drop));
                    cure.said.push(format!("ho aggiunto {}, che serviva a {}", name, who));
                    done = true;
                }
                Err(_) => {
                    if let Some((file, _)) = &requester {
                        let name = if c.name.is_empty() { &c.about } else { &c.name };
                        done |= other_version_or_off(case, cure, file, &format!("vuole {}, che per questa versione non esiste", name)).await;
                    }
                }
            }
        } else {
            fights = true;
        }
    }
    if fights {
        let swaps = modrinth::make_peace(case.dir, case.loader, case.version, false).await;
        done |= !swaps.is_empty();
        swaps.into_iter().for_each(|s| cure.swapped(s));
        // Quelle che nemmeno così vanno d'accordo: una delle due si spegne.
        for _ in 0..8 {
            let here = in_folder(&mods, case.loader);
            let cards: Vec<&Card> = here.iter().map(|(_, c)| c).collect();
            let Some(clash) = needs::clash(&cards, 0) else { break };
            let (file, about) = (here[clash.who].0.clone(), here[clash.about].1.name().to_string());
            turn_off(case, cure, &file, &format!("non va d'accordo con {}", about));
            done = true;
        }
    }
    done.then_some(Next::Again)
}

/// Le mod accese, con la carta che legge questo caricatore.
fn in_folder(mods: &Path, loader: Loader) -> Vec<(String, Card)> {
    let mut here = needs::in_folder(mods);
    if matches!(loader, Loader::Forge | Loader::NeoForge) {
        for (file, card) in &mut here {
            if let Some(own) = needs::read_forge(&mods.join(&*file)) {
                *card = own;
            }
        }
    }
    here
}

/// Una mod spenta che risponde a quel nome.
fn sleeping(mods: &Path, id: &str) -> Option<String> {
    std::fs::read_dir(mods).ok()?.flatten().find_map(|e| {
        let file = e.file_name().to_string_lossy().to_string();
        let off = file.strip_suffix(".disabled").is_some_and(content::is_mod_file);
        (off && needs::read(&e.path()).is_some_and(|c| c.answers_to(id))).then_some(file)
    })
}

/// Prima un'altra versione, e solo se non c'è si spegne.
async fn other_version_or_off(case: &Case<'_>, cure: &mut Cure, file: &str, why: &str) -> bool {
    if let Some(swap) = modrinth::swap_version(case.dir, file, case.loader, case.version, &mut cure.tried).await {
        cure.swapped(swap);
        return true;
    }
    turn_off(case, cure, file, why)
}

/// Spegne una mod, insieme a quelle che senza di lei non partirebbero.
fn turn_off(case: &Case<'_>, cure: &mut Cure, file: &str, why: &str) -> bool {
    let mods = case.dir.join("mods");
    let mut here = in_folder(&mods, case.loader);
    let mut off = vec![file.to_string()];
    let mut names = Vec::new();
    let mut gone: Vec<Card> = here.iter().filter(|(f, _)| f == file).map(|(_, c)| c.clone()).collect();
    here.retain(|(f, _)| f != file);
    while let Some(card) = gone.pop() {
        let (lost, stay): (Vec<_>, Vec<_>) = here.into_iter().partition(|(_, c)| c.needs_mod(&card));
        for (f, c) in lost {
            names.push(c.name().to_string());
            off.push(f);
            gone.push(c);
        }
        here = stay;
    }
    let title = needs::read(&mods.join(file)).map_or(file.to_string(), |c| c.name().to_string());
    let mut done = false;
    for f in off {
        if let Ok(now) = content::toggle(case.dir, "mod", &f) {
            cure.undo.push(Undo::TurnOn(now));
            done = true;
        }
    }
    if done {
        cure.removed = true;
        let with = if names.is_empty() { String::new() } else { format!(" (e {}, che senza non parte)", names.join(", ")) };
        cure.said.push(format!("ho spento {}{}: {}", title, with, why));
    }
    done
}

/// Due file della stessa mod: resta il più nuovo.
fn drop_doubles(case: &Case<'_>, cure: &mut Cure) -> bool {
    let mods = case.dir.join("mods");
    let here = in_folder(&mods, case.loader);
    let mut best: HashMap<&str, &(String, Card)> = HashMap::new();
    let mut extra = Vec::new();
    for item in &here {
        match best.get(item.1.id()) {
            Some(old) if item.1.is_newer_than(&old.1) => extra.push(best.insert(item.1.id(), item).expect("c'era")),
            Some(_) => extra.push(item),
            None => drop(best.insert(item.1.id(), item)),
        }
    }
    let mut done = false;
    for (file, card) in extra {
        if let Ok(token) = files::trash(&mods.join(file)) {
            cure.undo.push(Undo::Back(token));
            cure.said.push(format!("ho tolto una copia in più di {}", card.name()));
            done = true;
        }
    }
    done
}

/// Un file di impostazioni che Forge o la mod non riescono a leggere.
fn broken_config(log: &[String], dir: &Path) -> Option<PathBuf> {
    let line = log.iter().find(|l| l.contains("Failed loading config file ") || l.contains("Failed to load config file "))?;
    let name = line.split_once("config file ")?.1.split_whitespace().next()?.trim_matches(['\'', '"', ',']);
    let path = utils::is_inside(name).then(|| dir.join("config").join(name))?;
    path.is_file().then_some(path)
}

// ---------- Di chi è la colpa ----------

/// La mod indicata prova un'altra versione, si spegne o (sui server) si mette da parte.
async fn blame(case: &Case<'_>, cure: &mut Cure, file: &str) -> bool {
    let mods = case.dir.join("mods");
    let client_only = ["invalid dist DEDICATED_SERVER", "net/minecraft/client/", "net.minecraft.client."];
    if case.server && client_only.iter().any(|t| case.log.iter().any(|l| l.contains(t))) {
        // Serve solo a chi gioca (grafica, minimappe…): sul server non deve stare.
        let (from, folder) = (mods.join(file), case.dir.join(crate::server::setup::CLIENT_MODS));
        let to = folder.join(file);
        let title = needs::read(&from).map_or(file.to_string(), |c| c.name().to_string());
        if std::fs::create_dir_all(&folder).is_ok() && !to.exists() && std::fs::rename(&from, &to).is_ok() {
            cure.undo.push(Undo::Move { from, to });
            cure.said.push(format!("ho tolto {} dal server: serve solo a chi gioca, e lì resta", title));
            return true;
        }
    }
    other_version_or_off(case, cure, file, "faceva chiudere il gioco").await
}

/// I file delle mod che hanno a che fare con l'errore, dal più sospetto.
fn culprits(case: &Case<'_>) -> Vec<String> {
    let mods = case.dir.join("mods");
    let here = in_folder(&mods, case.loader);
    let mut found: Vec<String> = Vec::new();
    let mut add = |file: &str| {
        if !found.iter().any(|f| f == file) {
            found.push(file.to_string());
        }
    };
    let trace = last_words(case);
    // Il nome della mod, quando l'errore lo dice.
    for line in &trace {
        for id in named_mods(line) {
            if let Some((file, _)) = file_of(&here, &id) {
                add(file);
            }
        }
    }
    // Il file o la classe da cui è partito l'errore.
    let mut inside: Option<Vec<(String, HashSet<String>)>> = None;
    for line in &trace {
        if let Some(jar) = jar_in(line) {
            if here.iter().any(|(f, _)| *f == jar) {
                add(&jar);
                continue;
            }
        }
        let Some(class) = class_in(line) else { continue };
        let index = inside.get_or_insert_with(|| here.iter().map(|(f, _)| (f.clone(), classes(&mods.join(f)))).collect());
        if let Some((file, _)) = index.iter().find(|(_, names)| names.contains(&class)) {
            add(file);
        }
    }
    // Le librerie usate da tutti vanno in fondo.
    found.sort_by_key(|f| here.iter().find(|(x, _)| x == f).is_some_and(|(_, c)| LIBRARIES.iter().any(|l| c.answers_to(l))));
    found
}

/// L'errore che ha chiuso il gioco: dalla causa più profonda a quella più in superficie.
fn last_words(case: &Case<'_>) -> Vec<String> {
    let text: Vec<String> = match &case.report {
        // Nel rapporto l'errore è il primo; il resto è l'elenco di tutto ciò che c'era.
        Some(r) => r.lines().take_while(|l| !l.starts_with("-- System Details")).map(String::from).collect(),
        None => {
            // Senza rapporto: dall'ultimo errore del registro in poi.
            let is_start = |l: &String| {
                let l = l.trim_start();
                !l.starts_with("at ") && !l.starts_with("Caused by") && (l.contains("Exception") || l.contains("Error") || l.contains("FAILED"))
            };
            let from = case.log.iter().rposition(is_start).unwrap_or(case.log.len().saturating_sub(80));
            case.log[from.saturating_sub(3)..].to_vec()
        }
    };
    let mut parts: Vec<Vec<String>> = vec![Vec::new()];
    for line in text {
        if line.trim_start().starts_with("Caused by") {
            parts.push(Vec::new());
        }
        parts.last_mut().expect("ce n'è sempre una").push(line);
    }
    parts.into_iter().rev().flatten().collect()
}

/// I nomi di mod scritti in una riga d'errore.
fn named_mods(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut after = |sign: &str, ends: &[char]| {
        if let Some((_, rest)) = line.split_once(sign) {
            let id = rest.split(|c: char| ends.contains(&c) || c.is_whitespace()).next().unwrap_or_default().trim_matches(['\'', '"', ',', '.', ':']);
            if !id.is_empty() && id.len() < 64 && !NOT_MODS.contains(&id) {
                out.push(id.to_string());
            }
        }
    };
    after("provided by '", &['\'']); // Fabric: Could not execute entrypoint stage 'main' due to errors, provided by 'x'
    after("Mixin apply for mod ", &[' ']);
    after("from mod ", &[' ', ')', ']', '-']);
    after("Mod loading issue for: ", &[' ']); // NeoForge
    after("Error loading mod ", &[' ', '(']);
    // "Create (create) has failed to load correctly"
    if let Some((before, _)) = line.split_once(" has failed to load correctly") {
        if let Some((_, id)) = before.rsplit_once('(') {
            out.push(id.trim_end_matches(')').to_string());
        }
    }
    // Pezzi di mod infilati nel gioco: handler$zfk000$sodium$disegna
    for piece in line.split("handler$").skip(1) {
        if let Some(id) = piece.split('$').nth(1).filter(|_| piece.matches('$').count() >= 2) {
            out.push(id.to_string());
        }
    }
    out
}

/// Forge scrive accanto a ogni riga il file da cui viene: "~[create-6.0.1.jar%23245!/:6.0.1]".
fn jar_in(line: &str) -> Option<String> {
    let end = line.find(".jar")? + 4;
    let start = line[..end].rfind(['[', '/', '\\']).map_or(0, |i| i + 1);
    let name = line[start..end].trim_start_matches('~').to_string();
    (!name.contains(' ')).then_some(name)
}

/// "at knot//com.esempio.Mod$1.avvia(Mod.java:12)" -> "com/esempio/Mod$1.class"
fn class_in(line: &str) -> Option<String> {
    const OURS: [&str; 22] = [
        "java.", "javax.", "jdk.", "sun.", "com.sun.", "net.minecraft.", "com.mojang.", "net.fabricmc.loader.", "org.quiltmc.loader.",
        "org.spongepowered.", "cpw.mods.", "net.minecraftforge.", "net.neoforged.", "org.lwjgl.", "io.netty.", "it.unimi.", "org.apache.",
        "com.google.", "kotlin.", "scala.", "com.llamalad7.mixinextras.", "org.objectweb.",
    ];
    // "Mod$1 has been compiled by a more recent version of the Java Runtime"
    if let Some((before, _)) = line.split_once(" has been compiled by a more recent version") {
        return Some(format!("{}.class", before.rsplit([' ', '\t']).next()?.replace('.', "/")));
    }
    let call = line.trim_start().strip_prefix("at ")?.split('(').next()?;
    let call = call.rsplit('/').next()?; // via "knot//" e "TRANSFORMER/mod@1.0/"
    let class = call.rsplit_once('.')?.0;
    (class.contains('.') && !OURS.iter().any(|p| class.starts_with(p))).then(|| format!("{}.class", class.replace('.', "/")))
}

fn classes(jar: &Path) -> HashSet<String> {
    let open = || zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(jar).ok()?)).ok();
    open().map(|z| z.file_names().filter(|n| n.ends_with(".class")).map(String::from).collect()).unwrap_or_default()
}

// ---------- L'ultima volta che funzionava ----------

fn enabled(dir: &Path) -> Vec<(String, u64)> {
    std::fs::read_dir(dir.join("mods"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| content::is_mod_file(&e.file_name().to_string_lossy()))
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.metadata().map(|m| utils::modified_ms(&m)).unwrap_or(0)))
        .collect()
}

/// Il gioco è partito: si segna con quali mod.
pub fn remember_good(dir: &Path) {
    let mut files: Vec<String> = enabled(dir).into_iter().map(|(f, _)| f).collect();
    files.sort();
    let text = serde_json::to_string(&files).unwrap_or_default();
    if std::fs::read_to_string(dir.join(GOOD)).is_ok_and(|old| old == text) {
        return;
    }
    let _ = super::downloader::write_atomic(&dir.join(GOOD), text.as_bytes());
}

/// La mod più recente fra quelle che l'ultima volta non c'erano.
fn newest_since_good(dir: &Path) -> Option<String> {
    let good: Vec<String> = serde_json::from_str(&std::fs::read_to_string(dir.join(GOOD)).ok()?).ok()?;
    enabled(dir).into_iter().filter(|(f, _)| !good.contains(f)).max_by_key(|(_, t)| *t).map(|(f, _)| f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(String::from).collect()
    }

    fn jar(path: PathBuf, id: &str, wants: &str, class: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let opt = zip::write::SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", opt).unwrap();
        zip.write_all(format!(r#"{{"id":"{0}","name":"{0}","version":"1.0","depends":{{{1}}}}}"#, id, wants).as_bytes()).unwrap();
        zip.start_file(class, opt).unwrap();
        zip.finish().unwrap();
    }

    fn case(dir: &Path, log: &str) -> Case<'static> {
        Case {
            dir: Box::leak(dir.to_path_buf().into_boxed_path()),
            loader: Loader::Fabric,
            version: "1.20.1",
            log: lines(log),
            report: None,
            playing: false,
            server: false,
            ram_mb: 4096,
            system_ram_mb: 16384,
            pinned: false,
        }
    }

    #[test]
    fn hears_every_complaint() {
        let c = |who: &str, about: &str, name: &str, missing| Complaint { who: who.into(), about: about.into(), name: name.into(), missing };
        let log = "\t - Mod 'Iris' (iris) 1.6.11 requires version 0.5.3 of mod 'Sodium' (sodium), but only the wrong version is present: 0.4.10+build.27!
\t - Mod 'Sodium Extra' (sodium-extra) 0.6.0 requires any version of sodium, which is missing!
\t - Mod 'Sodium Extra' (sodium-extra) 0.6.0 requires any version of sodium, which is missing!
\t - Mod 'Vecchia' (vecchia) 1.0 requires version 1.19.2 of 'Minecraft' (minecraft), but only the wrong version is present: 1.20.1!
\t - Mod 'Bolle' (bolle) 0.3 recommends any version of midnightlib, which is missing!
\t - Mod 'Tele' (tele) 2 requires version 1.2 or later of mod 'Lib Bella' (lib_bella), which is missing!
[main/ERROR]: \tMod ID: 'mantle', Requested by: 'tconstruct', Expected range: '[1.9,)', Actual version: '[MISSING]'";
        assert_eq!(complaints(&lines(log)), [
            c("iris", "sodium", "Sodium", false),
            c("sodium-extra", "sodium", "", true),
            c("vecchia", "minecraft", "Minecraft", false),
            c("tele", "lib_bella", "Lib Bella", true),
            c("tconstruct", "mantle", "", true),
        ]);
    }

    #[test]
    fn finds_who_did_it() {
        let dir = std::env::temp_dir().join(format!("novacraft-dottore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        jar(dir.join("mods/buona.jar"), "buona", "", "it/buona/Main.class");
        jar(dir.join("mods/cattiva.jar"), "cattiva", "", "it/cattiva/Main$1.class");
        jar(dir.join("mods/amica.jar"), "amica", r#""cattiva":"*""#, "it/amica/Main.class");
        jar(dir.join("mods/fabric-api.jar"), "fabric-api", "", "net/fabricmc/fabric/Api.class");

        let crash = "[main/ERROR]: Uncaught exception in thread \"main\"
java.lang.RuntimeException: Could not start
\tat net.fabricmc.loader.impl.launch.knot.Knot.launch(Knot.java:74)
\tat knot//it.buona.Main.avvia(Main.java:3)
Caused by: java.lang.NullPointerException
\tat java.base/java.util.Objects.requireNonNull(Objects.java:233)
\tat knot//net.fabricmc.fabric.Api.chiama(Api.java:9)
\tat knot//it.cattiva.Main$1.run(Main.java:12)";
        let c = case(&dir, crash);
        // La causa vera sta in fondo; la libreria di tutti passa dopo.
        assert_eq!(culprits(&c), ["cattiva.jar", "buona.jar", "fabric-api.jar"]);

        for (line, who) in [
            ("Could not execute entrypoint stage 'main' due to errors, provided by 'cattiva'!", "cattiva"),
            ("Mixin apply for mod cattiva failed cattiva.mixins.json:Foo from mod cattiva -> net.minecraft.Bar", "cattiva"),
            ("\tat net.minecraft.class_310.handler$zfk000$cattiva$disegna(class_310.java:512)", "cattiva"),
            ("Failure message: Cattiva (cattiva) has failed to load correctly", "cattiva"),
        ] {
            assert!(named_mods(line).iter().any(|n| n == who), "{}", line);
        }
        assert_eq!(jar_in("\tat com.x.Y.z(Y.java:1) ~[create-1.20.1-6.0.jar%23245!/:6.0] {re:classloading}").as_deref(), Some("create-1.20.1-6.0.jar"));
        assert_eq!(class_in("java.lang.UnsupportedClassVersionError: it/nuova/Main has been compiled by a more recent version of the Java Runtime").as_deref(), Some("it/nuova/Main.class"));
        assert!(class_in("\tat net.minecraft.client.main.Main.main(Main.java:1)").is_none());

        // Spegnerla porta con sé chi ne ha bisogno, e si torna indietro.
        let mut cure = Cure::default();
        assert!(turn_off(&c, &mut cure, "cattiva.jar", "prova"));
        assert_eq!(cure.said, ["ho spento cattiva (e amica, che senza non parte): prova"]);
        assert!(cure.removed, "i mondi vanno copiati prima di riaprire");
        assert!(dir.join("mods/amica.jar.disabled").is_file() && dir.join("mods/buona.jar").is_file());
        cure.take_back(&dir);
        assert!(dir.join("mods/amica.jar").is_file() && dir.join("mods/cattiva.jar").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn memory_and_last_good_start() {
        let dir = std::env::temp_dir().join(format!("novacraft-dottore2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        jar(dir.join("mods/a.jar"), "a", "", "a/A.class");
        let run = |c: &Case<'static>, cure: &mut Cure| tauri::async_runtime::block_on(treat(c, cure));
        let mut cure = Cure::default();
        assert_eq!(run(&case(&dir, "java.lang.OutOfMemoryError: Java heap space"), &mut cure), Some(Next::Ram(6144)));
        assert_eq!(cure.said, ["ho dato 6 GB di memoria al posto di 4 GB: era finita"]);
        let mut small = case(&dir, "java.lang.OutOfMemoryError: Java heap space");
        small.system_ram_mb = 5000;
        assert_eq!(run(&small, &mut cure), None); // non ce n'è altra
        assert_eq!(run(&case(&dir, "Error: Could not reserve enough space for 4194304KB object heap"), &mut cure), Some(Next::Ram(2048)));

        // Un errore senza nomi: prima si ricontrollano i file, poi si guarda che cosa è cambiato.
        remember_good(&dir);
        jar(dir.join("mods/nuova.jar"), "nuova", "", "n/N.class");
        let odd = case(&dir, "qualcosa è andato storto");
        let mut cure = Cure::default();
        assert_eq!(run(&odd, &mut cure), Some(Next::Repair));
        assert_eq!(run(&odd, &mut cure), Some(Next::Again));
        assert!(dir.join("mods/nuova.jar.disabled").is_file() && dir.join("mods/a.jar").is_file());
        assert_eq!(run(&odd, &mut cure), None);
        cure.take_back(&dir);
        assert!(dir.join("mods/nuova.jar").is_file());
        // Mentre si gioca, un motivo sconosciuto non si cura tirando a indovinare.
        let mut playing = case(&dir, "Could not execute entrypoint stage 'main' due to errors, provided by 'nuova'!");
        playing.playing = true;
        assert_eq!(run(&playing, &mut Cure::default()), None);
        assert!(dir.join("mods/nuova.jar").is_file(), "a chi sta giocando non si spegne niente");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn broken_settings_are_made_again() {
        let dir = std::env::temp_dir().join(format!("novacraft-dottore3-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("config")).unwrap();
        std::fs::write(dir.join("config/rotta.toml"), b"\0\0").unwrap();
        let log = |name: &str| lines(&format!("ConfigLoadingException: Failed loading config file {} of type CLIENT for modid x", name));
        assert!(broken_config(&log("rotta.toml"), &dir).is_some());
        assert!(broken_config(&log("../fuori.toml"), &dir).is_none());
        assert!(broken_config(&log("altra.toml"), &dir).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((gb(4096), gb(6656)), ("4 GB".to_string(), "6,5 GB".to_string()));
    }
}
