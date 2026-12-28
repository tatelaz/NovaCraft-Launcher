//! Segnalazioni: problemi, idee e crash arrivano a chi fa NovaCraft con un clic,
//! senza account e senza aprire siti.
//!
//! Regole: non parte niente se chi gioca non l'ha chiesto (o non ha scelto "fallo
//! sempre"), quello che parte si può leggere prima, e nomi, percorsi, indirizzi,
//! chat e inviti si tolgono qui, prima di uscire dal computer.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::minecraft::downloader::{http_client, write_atomic};
use crate::minecraft::session::lock;
use crate::store::{hash, now_ms};
use crate::utils;

/// Una pagina con un modulo (`segnalazioni/index.html`): i campi hanno gli stessi nomi.
const BOX: &str = "https://novacraft-segnalazioni.netlify.app/";
const MAX_LOG: usize = 16_000;
const MAX_TEXT: usize = 4_000;
/// Un launcher impazzito non deve riempire la cassetta.
const MAX_PER_DAY: usize = 10;
const MAX_WAITING: usize = 20;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// Quello che manda la pagina, ancora da ripulire.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Draft {
    /// "crash", "problema", "idea" o "launcher".
    pub kind: String,
    pub text: String,
    pub contact: String,
    pub cause: String,
    pub log: String,
    pub profile_id: String,
    pub crash_report: Option<String>,
    /// Con i dettagli tecnici, oppure solo le parole di chi scrive.
    pub details: bool,
    /// Parte da solo: lo stesso crash non si rimanda ogni volta.
    pub automatic: bool,
}

/// Quello che esce davvero dal computer.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Report {
    pub tipo: String,
    pub messaggio: String,
    pub contatto: String,
    pub versione: String,
    pub sistema: String,
    pub gioco: String,
    pub causa: String,
    pub registro: String,
    pub ricevuta: String,
}

/// L'isola di cui si parla, per quel che serve a capire.
#[derive(Default)]
pub struct Island {
    pub build: String,
    pub dir: Option<PathBuf>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Sent {
    /// Quando, e di cosa parlava.
    list: Vec<(u64, u32)>,
}

fn folder() -> PathBuf {
    utils::get_novacraft_dir().join("segnalazioni")
}

// ---------- Preparare ----------

pub fn prepare(draft: &Draft, island: &Island, version: &str, names: &[String]) -> Report {
    let mut r = Report {
        tipo: match draft.kind.as_str() {
            k @ ("crash" | "idea" | "launcher") => k.into(),
            _ => "problema".into(),
        },
        messaggio: cut(&without_invites(draft.text.trim()), MAX_TEXT),
        contatto: cut(draft.contact.trim(), 120),
        versione: version.into(),
        ricevuta: format!("{:x}-{:x}", now_ms(), hash(&format!("{}{}", draft.text, draft.log))),
        ..Report::default()
    };
    if !draft.details {
        return r;
    }
    let mut log = String::new();
    if let Some(dir) = &island.dir {
        let report = draft.crash_report.as_deref().and_then(|f| {
            let name = Path::new(f).file_name()?.to_string_lossy().to_string();
            std::fs::read_to_string(dir.join("crash-reports").join(utils::bare_file_name(&name).ok()?)).ok()
        });
        if let Some(text) = report {
            log += &format!("== Rapporto di Minecraft ==\n{}\n", cut(&text, MAX_LOG / 2));
        }
        let mut mods: Vec<String> = std::fs::read_dir(dir.join("mods"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".jar"))
            .collect();
        mods.sort();
        if !mods.is_empty() {
            log += &format!("== {} mod ==\n{}\n", mods.len(), cut(&mods.join(", "), 3000));
        }
    }
    if !draft.log.trim().is_empty() {
        log += &format!("== Registro ==\n{}", cut_start(draft.log.trim(), MAX_LOG / 2));
    }
    r.sistema = system();
    r.gioco = island.build.clone();
    r.causa = clean(&cut(&draft.cause, 500), names);
    r.registro = cut(&clean(&log, names), MAX_LOG);
    r
}

fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// Di un registro conta la fine.
fn cut_start(text: &str, max: usize) -> String {
    let n = text.chars().count();
    if n <= max { text.to_string() } else { format!("…{}", text.chars().skip(n - max).collect::<String>()) }
}

fn system() -> String {
    format!("{}, {} GB", os_name(), utils::system_ram_mb().div_ceil(1024))
}

#[cfg(windows)]
fn os_name() -> String {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    // SAFETY: struttura azzerata con la sua misura, come chiede Windows.
    let build = unsafe {
        let mut v: OSVERSIONINFOW = std::mem::zeroed();
        v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
        RtlGetVersion(&mut v);
        v.dwBuildNumber
    };
    format!("Windows {} ({})", if build >= 22000 { "11" } else { "10" }, build)
}

#[cfg(not(windows))]
fn os_name() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

// ---------- Togliere quello che è privato ----------

/// Toglie dal registro ciò che parla delle persone e non del problema.
pub fn clean(text: &str, names: &[String]) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        // Le chiacchiere in chat e le chiavi di accesso non servono a capire un crash.
        let said = line.split_once("]: ").map_or(line, |(_, t)| t);
        let chat = line.contains("[CHAT]") || said.trim_start_matches("[Not Secure] ").starts_with('<');
        let secret = ["accessToken", "access_token", "Session ID", "password"].iter().any(|w| line.contains(w));
        if chat || secret {
            continue;
        }
        let mut line = without_invites(&without_user_folders(line));
        for name in names.iter().filter(|n| n.len() >= 3) {
            line = replace_word(&line, name, "[giocatore]");
        }
        out += &without_addresses(&line);
        out.push('\n');
    }
    out.trim_end().to_string()
}

/// `C:\Users\Mario\…` e `/home/mario/…` diventano `C:\Users\[utente]\…`.
fn without_user_folders(line: &str) -> String {
    let mut out = line.to_string();
    for start in ["Users\\\\", "Users\\", "Users/", "/home/"] {
        let mut from = 0;
        while let Some(at) = out[from..].find(start).map(|i| from + i + start.len()) {
            let end = out[at..].find(['\\', '/', '"', '\'', ';', ':', ',', ')', '\t']).map_or(out.len(), |i| at + i);
            if end > at && !out[at..].starts_with('[') {
                out.replace_range(at..end, "[utente]");
            }
            from = at;
        }
    }
    out
}

/// Con un invito si può bussare al server di qualcuno.
fn without_invites(text: &str) -> String {
    let mut out = text.to_string();
    for start in ["novacraft://entra/", "NovaCraft-Launcher/#"] {
        let mut from = 0;
        while let Some(at) = out[from..].find(start).map(|i| from + i + start.len()) {
            let end = out[at..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).map_or(out.len(), |i| at + i);
            out.replace_range(at..end, "[invito]");
            from = at + "[invito]".len();
        }
    }
    out
}

fn replace_word(line: &str, word: &str, with: &str) -> String {
    let part_of_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(word) {
        let end = at + word.len();
        let alone = !rest[..at].chars().next_back().or(out.chars().next_back()).is_some_and(part_of_word)
            && !rest[end..].chars().next().is_some_and(part_of_word);
        out += &rest[..at];
        out += if alone { with } else { word };
        rest = &rest[end..];
    }
    out + rest
}

/// Indirizzi di casa ed email. I numeri di versione (`52.0.17.0`) restano.
fn without_addresses(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for piece in line.split_inclusive([' ', '\t', ',', '(', ')', '[', ']', '"', '\'', '=']) {
        let word = piece.trim_end_matches([' ', '\t', ',', '(', ')', '[', ']', '"', '\'', '=']);
        let tail = &piece[word.len()..];
        let (host, port) = word.rsplit_once(':').map_or((word, None), |(h, p)| (h, Some(p)));
        let bare = host.rsplit('/').next().unwrap_or(host);
        let port_like = port.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        let is_ip = bare.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| !ip.is_loopback() && !ip.is_unspecified());
        let is_ip6 = word.trim_start_matches('/').parse::<std::net::Ipv6Addr>().is_ok_and(|ip| !ip.is_loopback() && !ip.is_unspecified());
        let is_mail = word.split_once('@').is_some_and(|(a, b)| {
            // `java.base@25.0.5/java.lang…` non è un'email
            let domain = b.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-');
            !a.is_empty() && domain && b.rsplit_once('.').is_some_and(|(_, end)| end.len() >= 2 && end.bytes().all(|c| c.is_ascii_alphabetic()))
        });
        if (is_ip && (port_like || host.starts_with('/'))) || is_ip6 {
            out += "[indirizzo]";
        } else if is_mail {
            out += "[email]";
        } else {
            out += word;
        }
        out += tail;
    }
    out
}

// ---------- Spedire ----------

/// Una alla volta: due invii insieme potrebbero mandare la stessa due volte.
static SENDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Mette la segnalazione in fila e prova a spedirla. `Ok(false)`: partirà appena c'è rete.
pub async fn send(report: &Report, automatic: bool) -> Result<bool, String> {
    let about = hash(&format!("{}{}{}", report.versione, report.causa, first_error(&report.registro)));
    let day_ago = now_ms().saturating_sub(DAY_MS);
    let recent: Vec<_> = read_sent().list.into_iter().filter(|(when, _)| *when > day_ago).collect();
    if automatic && recent.iter().any(|(_, what)| *what == about) {
        return Ok(true); // già raccontato oggi
    }
    if recent.len() >= MAX_PER_DAY {
        return Err("Per oggi ne hai già mandate parecchie: riprova domani".into());
    }
    if waiting().len() < MAX_WAITING {
        let data = serde_json::to_vec(report).map_err(|e| e.to_string())?;
        write_atomic(&folder().join(format!("{}.json", report.ricevuta)), &data)?;
    }
    let mut sent = Sent { list: recent };
    sent.list.push((now_ms(), about));
    let _ = write_atomic(&folder().join("inviate"), &serde_json::to_vec(&sent).unwrap_or_default());
    flush().await;
    Ok(!folder().join(format!("{}.json", report.ricevuta)).exists())
}

/// Spedisce quelle rimaste in fila, per esempio perché mancava internet.
pub async fn flush() {
    let _one = SENDING.lock().await;
    for path in waiting() {
        let Some(report) = std::fs::read(&path).ok().and_then(|d| serde_json::from_slice::<Report>(&d).ok()) else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        if post(&report).await.is_err() {
            return; // riprova al prossimo avvio
        }
        let _ = std::fs::remove_file(&path);
    }
}

async fn post(r: &Report) -> Result<(), String> {
    let fields = [
        ("form-name", "segnalazione"),
        ("miele", ""),
        ("tipo", &r.tipo),
        ("messaggio", &r.messaggio),
        ("contatto", &r.contatto),
        ("versione", &r.versione),
        ("sistema", &r.sistema),
        ("gioco", &r.gioco),
        ("causa", &r.causa),
        ("registro", &r.registro),
        ("ricevuta", &r.ricevuta),
    ];
    let answer = http_client().post(BOX).timeout(Duration::from_secs(25)).form(&fields).send().await.map_err(|e| e.to_string())?;
    if answer.status().is_success() { Ok(()) } else { Err(format!("la cassetta ha risposto {}", answer.status())) }
}

fn waiting() -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|e| e.path());
    files.filter(|p| p.extension().is_some_and(|e| e == "json")).collect()
}

fn read_sent() -> Sent {
    std::fs::read(folder().join("inviate")).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}

/// La riga che distingue un problema da un altro, senza orari.
fn first_error(log: &str) -> &str {
    log.lines().map(str::trim).find(|l| l.contains("Exception") || l.contains("Error") || l.contains("ERROR")).map_or("", |l| {
        l.split_once("]: ").map_or(l, |(_, t)| t)
    })
}

// ---------- Se cade il launcher ----------

static FALLEN: Mutex<()> = Mutex::new(());

/// Se un pezzo del launcher si rompe, resta scritto: al prossimo avvio si può segnalare.
pub fn watch_falls() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        {
            let _one = lock(&FALLEN);
            let what = info.payload().downcast_ref::<&str>().map(|s| s.to_string());
            let what = what.or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
            let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
            let path = folder().join("caduta.txt");
            if !path.exists() {
                let _ = std::fs::create_dir_all(folder());
                let _ = std::fs::write(path, format!("{}\n{}", cut(&what, 2000), place));
            }
        }
        usual(info);
    }));
}

/// Cos'era successo l'ultima volta, se era successo qualcosa. Si racconta una volta sola.
pub fn last_fall() -> Option<String> {
    let path = folder().join("caduta.txt");
    let text = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(path);
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_things_stay_home() {
        let names = ["CR7".to_string(), "Ricky".to_string(), "Al".to_string()];
        let c = |t: &str| clean(t, &names);
        assert_eq!(c(r"at C:\Users\Mario Rossi\AppData\mods\a.jar"), r"at C:\Users\[utente]\AppData\mods\a.jar");
        assert_eq!(c(r#"{"dir":"C:\\Users\\Mario\\AppData"}"#), r#"{"dir":"C:\\Users\\[utente]\\AppData"}"#);
        assert_eq!(c("/home/mario/.minecraft e C:/Users/Mario/x"), "/home/[utente]/.minecraft e C:/Users/[utente]/x");
        assert_eq!(c("Setting user: Ricky"), "Setting user: [giocatore]");
        assert_eq!(c("RickyMod CR7_ Al CR7,"), "RickyMod CR7_ Al [giocatore],");
        assert_eq!(c("Ricky[/93.41.2.7:51234] logged in"), "[giocatore][[indirizzo]] logged in");
        assert_eq!(c("scrivi a mario.rossi@example.com ora"), "scrivi a [email] ora");
        assert_eq!(c("da tatelaz.github.io/NovaCraft-Launcher/#AbQdf34-_x fine"), "da tatelaz.github.io/NovaCraft-Launcher/#[invito] fine");
        assert_eq!(c("novacraft://entra/AbQdf34"), "novacraft://entra/[invito]");
        assert_eq!(c("a\n[12:00] [Render thread/INFO]: [System] [CHAT] segreto\n[12:00 INFO]: [Not Secure] <Teo> ciao\n--accessToken 123\nb"), "a\nb");
    }

    #[test]
    fn useful_things_remain() {
        for line in [
            "java.lang.NullPointerException: Cannot invoke \"net.minecraft.class_310.method_1551()\"",
            "\tat java.base@25.0.5/java.lang.Thread.run(Unknown Source)",
            "Forge 52.0.17.0 su Minecraft 1.21.1, Connecting to 127.0.0.1, 16655",
            "Mod 'Sodium Extra' (sodium-extra) 0.6.0 requires any version of sodium",
            "java.lang.Object@1a2b3c4d alle 12:30:45",
        ] {
            assert_eq!(clean(line, &["CR7".to_string()]), line);
        }
    }

    #[test]
    fn says_only_what_was_chosen() {
        let dir = std::env::temp_dir().join(format!("novacraft-segnala-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("mods")).unwrap();
        std::fs::create_dir_all(dir.join("crash-reports")).unwrap();
        std::fs::write(dir.join("mods/sodium.jar"), b"x").unwrap();
        std::fs::write(dir.join("crash-reports/crash.txt"), "Description: Ticking entity").unwrap();
        std::fs::write(dir.join("segreto.txt"), "segreto").unwrap();
        let island = Island { build: "fabric 26.3".into(), dir: Some(dir.clone()) };
        let mut draft = Draft { kind: "crash".into(), text: "  si chiude ".into(), log: "riga".into(), details: true, crash_report: Some("crash.txt".into()), ..Draft::default() };
        let r = prepare(&draft, &island, "1.0.0", &[]);
        assert!(r.registro.contains("Ticking entity") && r.registro.contains("sodium.jar") && r.registro.contains("riga"));
        assert!(r.messaggio == "si chiude" && r.gioco == "fabric 26.3" && !r.sistema.is_empty());
        // Un percorso strano non fa leggere altri file
        draft.crash_report = Some("..\\segreto.txt".into());
        assert!(!prepare(&draft, &island, "1.0.0", &[]).registro.contains("segreto"));
        draft.details = false;
        let r = prepare(&draft, &island, "1.0.0", &[]);
        assert!(r.registro.is_empty() && r.sistema.is_empty() && r.gioco.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn long_logs_keep_the_end() {
        let long = "è".repeat(MAX_LOG) + "fine";
        assert!(cut_start(&long, 100).ends_with("fine") && cut_start(&long, 100).chars().count() == 101);
        assert_eq!(cut("città", 4), "citt…");
        assert_eq!(first_error("[12:00] [main/ERROR]: boom\nx"), "boom");
    }
}
