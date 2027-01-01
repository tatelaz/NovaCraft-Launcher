//! Che cosa una mod vuole dalle altre, letto dentro il suo file.
//!
//! Modrinth dice per quale Minecraft è fatta una versione, ma non sempre basta:
//! Iris 1.6.11 dice di andare bene per la 1.20 e poi vuole un Sodium che esiste
//! solo per la 1.20.1. Il gioco se ne accorge quando parte, e si ferma: noi
//! guardiamo prima, negli stessi posti (`fabric.mod.json` per Fabric e Quilt,
//! `mods.toml` per Forge e NeoForge).
//! Nel dubbio si lascia passare: qui si ferma solo ciò che non partirebbe di sicuro.

use serde_json::Value;
use std::cmp::Ordering;
use std::path::Path;

use super::content;
use super::forge::manifest_value;

/// La carta d'identità di una mod.
#[derive(Clone, Debug)]
pub struct Card {
    /// Il nome con cui la chiamano le altre, e gli eventuali soprannomi.
    ids: Vec<String>,
    name: String,
    version: String,
    /// Le mod che vuole, e quelle con cui non parte: nome e versioni.
    wants: Vec<(String, Vec<String>)>,
    refuses: Vec<(String, Vec<String>)>,
    /// Viene da Forge o NeoForge, che contano le versioni a modo loro.
    maven: bool,
}

impl Card {
    pub fn id(&self) -> &str {
        self.ids.first().map(String::as_str).unwrap_or_default()
    }

    pub fn answers_to(&self, id: &str) -> bool {
        self.ids.iter().any(|i| i.eq_ignore_ascii_case(id))
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Nome e versione, come si dicono a voce: "Iris 1.6.4".
    pub fn title(&self) -> String {
        format!("{} {}", self.name, short(&self.version)).trim().to_string()
    }

    /// Senza quella mod non parte?
    pub fn needs_mod(&self, other: &Card) -> bool {
        self.wants.iter().any(|(id, _)| other.answers_to(id))
    }

    /// È Forge o NeoForge a leggerla.
    pub fn is_forge(&self) -> bool {
        self.maven
    }

    /// È una versione più nuova della stessa mod? Nel dubbio no.
    pub fn is_newer_than(&self, other: &Card) -> bool {
        self.id() == other.id()
            && match (number(&self.version), number(&other.version)) {
                (Some(a), Some(b)) => compare(&a, &b).is_gt(),
                _ => false,
            }
    }
}

/// Due mod che insieme non partono.
#[derive(Debug)]
pub struct Clash {
    /// Chi si lamenta, e di chi (la posizione nell'elenco).
    pub who: usize,
    pub about: usize,
    /// Il perché, in parole semplici.
    pub why: String,
}

/// Legge la carta di una mod; `None` se è di un altro caricatore o non si capisce.
pub fn read(path: &Path) -> Option<Card> {
    let text = |name: &str| content::read_inside(path, name, 1 << 20).map(|d| String::from_utf8_lossy(&d).to_string());
    if let Some(card) = text("fabric.mod.json").and_then(|t| parse(&content::loose_json(&t)?)) {
        return Some(card);
    }
    read_forge(path)
}

/// La carta che leggono Forge e NeoForge, anche se il file va bene pure per Fabric.
pub fn read_forge(path: &Path) -> Option<Card> {
    let text = |name: &str| content::read_inside(path, name, 1 << 20).map(|d| String::from_utf8_lossy(&d).to_string());
    let toml = text("META-INF/neoforge.mods.toml").or_else(|| text("META-INF/mods.toml"))?;
    parse_toml(&toml, &text("META-INF/MANIFEST.MF").unwrap_or_default())
}

/// Le righe `chiave = "valore"` di un mods.toml, sezione per sezione. Non è un
/// lettore completo: qui servono solo nomi e versioni, che stanno su una riga.
fn parse_toml(text: &str, manifest: &str) -> Option<Card> {
    let mut card = Card { ids: Vec::new(), name: String::new(), version: String::new(), wants: Vec::new(), refuses: Vec::new(), maven: true };
    let mut section = String::new();
    // La dipendenza che si sta leggendo: nome, versioni, obbligatoria, incompatibile, da che parte serve.
    let mut dep: Option<(String, String, bool, bool, String)> = None;
    let mut inside_text = false; // in una descrizione lunga più righe
    let keep = |card: &mut Card, dep: Option<(String, String, bool, bool, String)>| {
        let Some((id, range, needed, refused, side)) = dep else { return };
        if id.is_empty() || side.eq_ignore_ascii_case("server") {
            return;
        }
        if refused {
            card.refuses.push((id, maven_ranges(&range)));
        } else if needed {
            card.wants.push((id, maven_ranges(&range)));
        }
    };
    for line in text.lines() {
        let line = line.trim();
        let marks = line.matches("'''").count() + line.matches("\"\"\"").count();
        if inside_text || marks % 2 == 1 {
            inside_text ^= marks % 2 == 1;
            continue;
        }
        if line.starts_with('[') {
            keep(&mut card, dep.take());
            section = line.split('#').next().unwrap_or_default().chars().filter(|c| !" []\"'".contains(*c)).collect();
            if section.starts_with("dependencies") {
                dep = Some((String::new(), String::new(), true, false, String::new()));
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| !line.starts_with('#')) else { continue };
        let (key, value) = (key.trim().trim_matches('"'), value.trim());
        let quote = value.chars().next().filter(|c| ['"', '\''].contains(c));
        let value = match quote {
            Some(q) => value[1..].split(q).next().unwrap_or_default().to_string(),
            None => value.split('#').next().unwrap_or_default().trim().to_string(),
        };
        match (&mut dep, key) {
            (Some(d), "modId") => d.0 = value,
            (Some(d), "versionRange") => d.1 = value,
            (Some(d), "mandatory") => d.2 = value == "true",
            (Some(d), "type") => (d.2, d.3) = (value.eq_ignore_ascii_case("required"), value.eq_ignore_ascii_case("incompatible")),
            (Some(d), "side") => d.4 = value,
            // Un file può contenere più mod: la prima dà il nome, le altre sono soprannomi.
            (None, "modId") if section == "mods" => card.ids.push(value),
            (None, "displayName") if section == "mods" && card.name.is_empty() => card.name = value,
            (None, "version") if section == "mods" && card.version.is_empty() => card.version = value,
            _ => {}
        }
    }
    keep(&mut card, dep.take());
    if card.version.contains("${") {
        card.version = manifest_value(manifest, "Implementation-Version").unwrap_or_default();
    }
    if card.name.is_empty() {
        card.name = card.id().to_string();
    }
    (!card.ids.is_empty()).then_some(card)
}

/// "[1.9,2.0)" -> ">=1.9 <2.0". Più intervalli di fila sono più possibilità.
fn maven_ranges(range: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = range.trim();
    while let Some(end) = rest.find([']', ')']) {
        let (piece, tail) = rest.split_at(end + 1);
        rest = tail.trim_start_matches([',', ' ']);
        let (open, close) = (piece.starts_with('['), piece.ends_with(']'));
        let body = piece.trim_matches(['[', ']', '(', ')', ' ']);
        out.push(match body.split_once(',') {
            None => format!("={}", body),
            Some((low, high)) => {
                let (low, high) = (low.trim(), high.trim());
                let mut rules = Vec::new();
                if !low.is_empty() {
                    rules.push(format!("{}{}", if open { ">=" } else { ">" }, low));
                }
                if !high.is_empty() {
                    rules.push(format!("{}{}", if close { "<=" } else { "<" }, high));
                }
                if rules.is_empty() { "*".to_string() } else { rules.join(" ") }
            }
        });
    }
    // Una versione senza parentesi è solo un consiglio.
    if out.is_empty() { vec!["*".to_string()] } else { out }
}

fn parse(json: &Value) -> Option<Card> {
    let id = json["id"].as_str()?.to_string();
    let texts = |v: &Value| -> Vec<String> {
        match v {
            Value::String(s) => vec![s.clone()],
            Value::Array(list) => list.iter().filter_map(|s| s.as_str().map(String::from)).collect(),
            _ => Vec::new(),
        }
    };
    let rules = |key: &str| -> Vec<(String, Vec<String>)> {
        json[key].as_object().into_iter().flatten().map(|(id, v)| (id.clone(), texts(v))).collect()
    };
    Some(Card {
        name: json["name"].as_str().unwrap_or(&id).to_string(),
        version: json["version"].as_str().unwrap_or_default().to_string(),
        wants: rules("depends"),
        refuses: rules("breaks"),
        ids: std::iter::once(id).chain(texts(&json["provides"])).collect(),
        maven: false,
    })
}

/// Le mod accese di una cartella, col nome del file.
pub fn in_folder(dir: &Path) -> Vec<(String, Card)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().to_string();
            content::is_mod_file(&file).then(|| read(&e.path())).flatten().map(|card| (file, card))
        })
        .collect()
}

/// La prima coppia che non può partire e in cui c'entra una mod nuova (da `fresh`
/// in poi). Gli altri problemi c'erano già, e non sono affar nostro.
pub fn clash(cards: &[&Card], fresh: usize) -> Option<Clash> {
    clashes(cards, fresh).into_iter().next()
}

/// Tutte le coppie che non possono partire e in cui c'entra una mod nuova.
pub fn clashes(cards: &[&Card], fresh: usize) -> Vec<Clash> {
    let mut all = Vec::new();
    for (who, card) in cards.iter().enumerate() {
        for (rules, wanted) in [(&card.wants, true), (&card.refuses, false)] {
            for (id, ranges) in rules {
                // Di una mod possono esserci due copie: ne basta una che vada bene.
                let found: Vec<usize> = (0..cards.len()).filter(|i| *i != who && cards[*i].ids.contains(id)).collect();
                let Some(&about) = found.first() else { continue };
                let is_new = who >= fresh || found.iter().any(|i| *i >= fresh);
                let bad = |i: &usize| {
                    let other = cards[*i];
                    // Per Forge "1.21.1-21.1.0" e "21.1.0" non si confrontano: meglio non dire niente.
                    let odd = card.maven && ranges.iter().any(|r| r.contains('-') != other.version.contains('-'));
                    !odd && in_ranges(&other.version, ranges) == Some(!wanted)
                };
                if is_new && found.iter().all(bad) {
                    let other = cards[about];
                    let why = if wanted {
                        format!("{} vuole {} {}, ma qui c'è la {}", card.name, other.name, spoken(ranges), short(&other.version))
                    } else {
                        format!("{} non va d'accordo con {} {}", card.name, other.name, short(&other.version))
                    };
                    all.push(Clash { who, about, why });
                }
            }
        }
    }
    all
}

/// "0.4.10+build.27" -> "0.4.10"
pub fn short(version: &str) -> &str {
    version.split('+').next().unwrap_or(version)
}

/// Le versioni accettate, dette a parole.
fn spoken(ranges: &[String]) -> String {
    let one = |r: &String| {
        let v = short(r.trim_start_matches(['>', '<', '=', '~', '^'])).trim_end_matches('-').to_string();
        match r.as_str() {
            r if r.contains(' ') => r.to_string(),
            r if r.starts_with(">=") || r.starts_with(['~', '^']) => format!("dalla {} in su", v),
            r if r.starts_with('>') => format!("dopo la {}", v),
            r if r.starts_with("<=") => format!("fino alla {}", v),
            r if r.starts_with('<') => format!("prima della {}", v),
            _ => v,
        }
    };
    match ranges {
        // "da … a …" per gli intervalli di Forge
        [one] if one.starts_with(">=") && one.contains(" <") => {
            let (low, high) = one.split_once(" <").unwrap_or_default();
            format!("dalla {} alla {}", short(low.trim_start_matches(">=")), short(high.trim_start_matches('=')))
        }
        _ => ranges.iter().map(one).collect::<Vec<_>>().join(" o "),
    }
}

// ---------- Versioni ----------

/// Una versione come la legge Fabric: "0.5.3-beta.1+mc1.20". Il pezzo dopo il +
/// non conta; una x vuol dire "qualunque numero".
struct Number {
    parts: Vec<Option<u64>>,
    /// Quello dopo il trattino: viene prima della versione senza.
    pre: Option<String>,
}

fn number(text: &str) -> Option<Number> {
    let text = short(text);
    let (core, pre) = text.split_once('-').map_or((text, None), |(c, p)| (c, Some(p.to_string())));
    let part = |p: &str| match p {
        "x" | "X" | "*" => Some(None),
        n => n.parse().ok().map(Some),
    };
    Some(Number { parts: core.split('.').map(part).collect::<Option<_>>()?, pre })
}

fn compare(a: &Number, b: &Number) -> Ordering {
    let at = |n: &Number, i: usize| n.parts.get(i).copied().flatten().unwrap_or(0);
    (0..a.parts.len().max(b.parts.len()))
        .map(|i| at(a, i).cmp(&at(b, i)))
        .find(|o| o.is_ne())
        .unwrap_or_else(|| match (&a.pre, &b.pre) {
            (None, None) => Ordering::Equal,
            (None, _) => Ordering::Greater,
            (_, None) => Ordering::Less,
            (Some(a), Some(b)) => compare_pre(a, b),
        })
}

fn compare_pre(a: &str, b: &str) -> Ordering {
    let pieces = |s: &str| -> Vec<String> { s.split('.').filter(|p| !p.is_empty()).map(String::from).collect() };
    let (a, b) = (pieces(a), pieces(b));
    for (x, y) in a.iter().zip(&b) {
        let order = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            (Ok(_), _) => Ordering::Less,
            (_, Ok(_)) => Ordering::Greater,
            _ => x.cmp(y),
        };
        if order.is_ne() {
            return order;
        }
    }
    a.len().cmp(&b.len())
}

/// La versione è fra quelle elencate? `None` se non si riesce a dire.
fn in_ranges(version: &str, ranges: &[String]) -> Option<bool> {
    let answers: Vec<Option<bool>> = ranges.iter().map(|r| in_range(version, r)).collect();
    if answers.contains(&Some(true)) {
        return Some(true);
    }
    if answers.is_empty() || answers.contains(&None) {
        return None;
    }
    Some(false)
}

/// Una riga come ">=0.5 <0.6-": devono valere tutte le condizioni.
fn in_range(version: &str, range: &str) -> Option<bool> {
    let mut sure = true;
    for rule in range.split_whitespace() {
        match obeys(version, rule) {
            Some(true) => {}
            Some(false) => return Some(false),
            None => sure = false,
        }
    }
    sure.then_some(true)
}

fn obeys(version: &str, rule: &str) -> Option<bool> {
    if rule == "*" {
        return Some(true);
    }
    let sign = [">=", "<=", ">", "<", "=", "~", "^"].into_iter().find(|s| rule.starts_with(s)).unwrap_or_default();
    let wanted = &rule[sign.len()..];
    if version == wanted {
        return Some(!matches!(sign, ">" | "<"));
    }
    let (v, w) = (number(version)?, number(wanted)?);
    let same = |n: usize| (0..n).all(|i| v.parts.get(i).copied().flatten().unwrap_or(0) == w.parts.get(i).copied().flatten().unwrap_or(0));
    if let Some(open) = w.parts.iter().position(Option::is_none) {
        // "0.6.x": contano solo i numeri prima della x.
        return matches!(sign, "" | "=").then(|| same(open));
    }
    let order = compare(&v, &w);
    Some(match sign {
        ">=" => order.is_ge(),
        "<=" => order.is_le(),
        ">" => order.is_gt(),
        "<" => order.is_lt(),
        "~" => order.is_ge() && same(2),
        "^" => order.is_ge() && same(1),
        _ => order.is_eq(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(json: Value) -> Card {
        parse(&json).unwrap()
    }

    #[test]
    fn reads_versions_like_the_game() {
        let yes = [
            ("0.5.3", "0.5.3"),
            ("0.5.3+mc1.20.1", "0.5.3"),
            ("0.6.13+mc1.21.4", "0.6.x"),
            ("0.9.4+mc26.4", ">=0.9.3-"),
            ("0.9.3-beta.1", ">=0.9.3-"),
            ("1.8.8", ">=1.8 <2"),
            ("1.2.9", "~1.2.3"),
            ("1.9", "^1.2.3"),
            ("1.0", "1.0.0"),
            ("qualsiasi", "*"),
        ];
        for (v, r) in yes {
            assert_eq!(in_range(v, r), Some(true), "{} in {}", v, r);
        }
        let no = [
            ("0.4.10+build.27", "0.5.3"),
            ("0.7.0", "0.6.x"),
            ("0.9.3-beta.1", ">=0.9.3"),
            ("0.9.3-beta.2", "<0.9.3-beta.2"),
            ("1.3.0", "~1.2.3"),
            ("2.0", "^1.2.3"),
            ("1.10", "<1.9"),
        ];
        for (v, r) in no {
            assert_eq!(in_range(v, r), Some(false), "{} in {}", v, r);
        }
        // Nel dubbio non si dice né sì né no.
        assert_eq!(in_range("fabric-1.2", ">=1.0"), None);
        assert_eq!(in_ranges("1.0", &["boh!".into(), "2.0".into()]), None);
        assert_eq!(in_ranges("0.6.1", &["0.5.x".into(), "0.6.x".into()]), Some(true));
    }

    #[test]
    fn finds_mods_that_cannot_start_together() {
        let sodium = card(serde_json::json!({"id": "sodium", "name": "Sodium", "version": "0.4.10+build.27", "breaks": {"canvas": "*"}}));
        let new_iris = card(serde_json::json!({"id": "iris", "name": "Iris", "version": "1.6.11", "depends": {"sodium": "0.5.3", "minecraft": "1.20.x"}}));
        let old_iris = card(serde_json::json!({"id": "iris", "name": "Iris", "version": "1.6.4", "depends": {"fabricloader": ">=0.12.3"}}));

        let found = clash(&[&sodium, &new_iris], 1).unwrap();
        assert_eq!((found.who, found.about), (1, 0));
        assert_eq!(found.why, "Iris vuole Sodium 0.5.3, ma qui c'è la 0.4.10");
        assert!(clash(&[&sodium, &old_iris], 1).is_none());
        // Un problema che c'era già non ferma le mod che non c'entrano.
        assert!(clash(&[&sodium, &new_iris], 2).is_none());
        // Due copie della stessa mod: basta che una vada bene.
        let right = card(serde_json::json!({"id": "sodium", "version": "0.5.3"}));
        assert!(clash(&[&sodium, &right, &new_iris], 2).is_none());

        let canvas = card(serde_json::json!({"id": "altro", "name": "Canvas", "version": "1.0", "provides": ["canvas"]}));
        assert_eq!(clash(&[&canvas, &sodium], 1).unwrap().why, "Sodium non va d'accordo con Canvas 1.0");
    }

    #[test]
    fn reads_forge_cards() {
        let toml = r#"
modLoader="javafml"
[[mods]] # la principale
modId="create"
version="${file.jarVersion}"
displayName="Create"
description='''
modId="finto"
[[mods]]
'''
[[mods]]
modId="ponder"
version="1.0"
[[dependencies.create]]
    modId="flywheel"
    mandatory=true
    versionRange="[1.0.0,2.0)"
    side="BOTH"
[[dependencies.create]]
    modId="jei"
    mandatory=false
    versionRange="[15,)"
[[dependencies."create"]]
    modId="vecchia"
    type="incompatible"
    versionRange="(,3.0]"
[[dependencies.create]]
    modId="soloserver"
    mandatory=true
    side="SERVER"
"#;
        let create = parse_toml(toml, "Implementation-Version: 6.0.1\r\n").unwrap();
        assert_eq!((create.id(), create.title().as_str()), ("create", "Create 6.0.1"));
        assert!(create.answers_to("ponder") && !create.answers_to("finto"));
        assert_eq!(create.wants, [("flywheel".to_string(), vec![">=1.0.0 <2.0".to_string()])]);
        assert_eq!(create.refuses, [("vecchia".to_string(), vec!["<=3.0".to_string()])]);

        let other = |id: &str, version: &str| parse_toml(&format!("[[mods]]\nmodId=\"{}\"\nversion=\"{}\"", id, version), "").unwrap();
        assert!(clash(&[&create, &other("flywheel", "1.0.4")], 1).is_none());
        assert_eq!(clash(&[&create, &other("flywheel", "2.1")], 1).unwrap().why, "Create vuole flywheel dalla 1.0.0 alla 2.0, ma qui c'è la 2.1");
        assert!(clash(&[&create, &other("vecchia", "2.0")], 1).is_some());
        // Due modi diversi di scrivere la versione: nel dubbio si passa.
        assert!(clash(&[&create, &other("flywheel", "1.20.1-0.6.11")], 1).is_none());
        assert!(other("flywheel", "1.0.10").is_newer_than(&other("flywheel", "1.0.9")));
        assert!(!other("flywheel", "2").is_newer_than(&other("jei", "1")));
        assert_eq!(maven_ranges("[1,2),[3,)"), [">=1 <2", ">=3"]);
        assert_eq!((maven_ranges("1.5"), maven_ranges("[1.5]"), maven_ranges("(,)")), (vec!["*".into()], vec!["=1.5".into()], vec!["*".into()]));
    }

    #[test]
    fn says_ranges_in_words() {
        let say = |r: &[&str]| spoken(&r.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(say(&["0.5.3"]), "0.5.3");
        assert_eq!(say(&[">=0.9.3-"]), "dalla 0.9.3 in su");
        assert_eq!(say(&["0.5.x", "0.6.x"]), "0.5.x o 0.6.x");
    }
}
