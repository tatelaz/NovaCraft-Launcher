//! Banco di prova: installa un caricatore e avvia il gioco vero, senza launcher.
//!
//! Non gira coi test normali. Vuole una cartella dati a parte, scelta quando si compila:
//! `NOVACRAFT_DATA=C:/prova NOVACRAFT_PROVA=forge@1.20.1 cargo test --lib prova -- --ignored --nocapture`
//!
//! Dopo la versione si può aggiungere quella del caricatore (`forge@1.20.1@47.4.0`);
//! `NOVACRAFT_MOD=jei,shader:bsl-shaders` installa anche dei contenuti e
//! `NOVACRAFT_SOLO=1` si ferma prima di avviare.
//! `NOVACRAFT_NOME=neymar NOVACRAFT_MONDO=Prova NOVACRAFT_RESTA=60` entra in un mondo
//! (già dentro `saves`) con quel nome e la sua skin, e resta aperto per guardarla.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::downloader::Tracker;
use super::launch::{build_command, LaunchSpec};
use super::{install, modrinth, skinpack};
use crate::store::Profile;
use crate::{files, utils};

/// Il gioco è arrivato al menu quando accende l'audio.
const READY: [&str; 4] = ["Sound engine started", "OpenAL initialized", "Starting up SoundSystem", "SoundSystem Author"];

#[test]
#[ignore = "avvia Minecraft davvero"]
fn avvia_il_gioco() {
    assert!(option_env!("NOVACRAFT_DATA").is_some(), "serve NOVACRAFT_DATA, per non toccare i dati veri");
    let what = std::env::var("NOVACRAFT_PROVA").expect("manca NOVACRAFT_PROVA");
    let parts: Vec<&str> = what.split('@').collect();
    let profile = Profile {
        loader: parts[0].into(),
        version: parts[1].into(),
        loader_version: parts.get(2).copied().unwrap_or_default().into(),
        dir: format!("instances/{}", utils::safe_file_stem(&what)),
        ..Profile::default()
    };
    let game_dir = profile.game_dir();
    std::fs::create_dir_all(&game_dir).unwrap();
    let quiet = "pauseOnLostFocus:false\nsoundCategory_master:0.0\nsound:0.0\nmusic:0.0\nonboardAccessibility:false\n";
    std::fs::write(game_dir.join("options.txt"), quiet).unwrap();

    tauri::async_runtime::block_on(async {
        for slug in std::env::var("NOVACRAFT_MOD").unwrap_or_default().split(',').filter(|s| !s.is_empty()) {
            let (kind, slug) = slug.split_once(':').unwrap_or(("mod", slug));
            match modrinth::install(&game_dir, kind, slug, profile.loader(), &profile.version).await {
                Ok(r) => println!("MOD {} {:?} {:?}", slug, r.installed, r.warnings),
                Err(e) => println!("MOD {} ERRORE {}", slug, e),
            }
        }
        // Due volte: la seconda deve trovare tutto pronto.
        for first in [true, false] {
            let t = Instant::now();
            let ready = match install::prepare(&profile, &Tracker::new(), false).await {
                Ok(r) => r,
                Err(e) => panic!("ESITO {} PREPARAZIONE FALLITA: {}", what, e),
            };
            println!("PRONTO {} in {:.1} s, java {}", what, t.elapsed().as_secs_f32(), ready.java);
            if first || std::env::var("NOVACRAFT_SOLO").is_ok() {
                continue;
            }
            let base = utils::get_novacraft_dir();
            let name = std::env::var("NOVACRAFT_NOME").unwrap_or_else(|_| "Prova".into());
            let world = std::env::var("NOVACRAFT_MONDO").ok();
            let skin: Vec<_> = files::skin_png(&name).await.map(|(png, _)| (name.clone(), png)).into_iter().collect();
            let jar = ready.vanilla.client_jar(&base);
            println!("SKIN {:?}", skinpack::apply(&game_dir, &jar, &skin, ready.vanilla.is_legacy()));
            let mut args = build_command(&LaunchSpec {
                base_dir: &base,
                game_dir: &game_dir,
                vanilla: &ready.vanilla,
                loader: ready.loader.as_ref(),
                username: &name,
                ram_mb: 2048,
                world: world.as_deref(),
                join: std::env::var("NOVACRAFT_PORTA").ok().and_then(|p| p.parse().ok()),
            })
            .unwrap();
            args.extend(["--width", "640", "--height", "360"].map(String::from));
            let (outcome, log) = watch(&ready.java, &args, &game_dir);
            std::fs::write(game_dir.join("prova.log"), log.join("\n")).unwrap();
            println!("ESITO {} {}", what, outcome);
            if !outcome.starts_with("OK") {
                println!("{}", log[log.len().saturating_sub(25)..].join("\n"));
            }
        }
    });
}

/// Rompe un'isola apposta e guarda se il dottore la fa ripartire da solo:
/// `NOVACRAFT_PROVA=fabric@1.20 NOVACRAFT_GUASTO=sodium@<codice>,iris@<codice> cargo test --lib ripara_da_solo -- --ignored --nocapture`
///
/// Ogni voce è un progetto di Modrinth e il codice di una sua versione, messa senza controlli;
/// `NOVACRAFT_TOGLI=fabric-api` toglie i file che cominciano così.
#[test]
#[ignore = "avvia Minecraft davvero, più volte"]
fn ripara_da_solo() {
    use super::doctor::{self, Case, Cure, Next};
    assert!(option_env!("NOVACRAFT_DATA").is_some(), "serve NOVACRAFT_DATA, per non toccare i dati veri");
    let what = std::env::var("NOVACRAFT_PROVA").expect("manca NOVACRAFT_PROVA");
    let (loader, version) = what.split_once('@').expect("caricatore@versione");
    let name = std::env::var("NOVACRAFT_CARTELLA").unwrap_or_else(|_| format!("guasto-{}", what));
    let mut profile = Profile { loader: loader.into(), version: version.into(), dir: format!("instances/{}", utils::safe_file_stem(&name)), ..Profile::default() };
    let dir = profile.game_dir();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("mods")).unwrap();
    std::fs::write(dir.join("options.txt"), "pauseOnLostFocus:false\nsoundCategory_master:0.0\nonboardAccessibility:false\n").unwrap();
    tauri::async_runtime::block_on(async {
        for item in std::env::var("NOVACRAFT_GUASTO").unwrap_or_default().split(',').filter(|s| !s.is_empty()) {
            let (slug, number) = item.split_once('@').unwrap_or((item, ""));
            if number.is_empty() {
                let done = modrinth::install(&dir, "mod", slug, profile.loader(), version).await.unwrap();
                println!("MESSA {:?}", done.installed);
                continue;
            }
            // Il codice della versione: il numero da solo può valere per più caricatori.
            let url = format!("https://api.modrinth.com/v2/version/{}", number);
            let v: modrinth::Version = super::downloader::get_json(&url, "Modrinth").await.unwrap();
            println!("MESSA {}", modrinth::download_version(&v, &dir.join("mods")).await.unwrap());
        }
        for start in std::env::var("NOVACRAFT_TOGLI").unwrap_or_default().split(',').filter(|s| !s.is_empty()) {
            for e in std::fs::read_dir(dir.join("mods")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(start)) {
                println!("TOLTA {:?}", e.file_name());
                std::fs::remove_file(e.path()).unwrap();
            }
        }
        let base = utils::get_novacraft_dir();
        let (mut cure, mut ram_mb, mut thorough) = (Cure::default(), std::env::var("NOVACRAFT_RAM").ok().and_then(|r| r.parse().ok()).unwrap_or(2048), false);
        for round in 1.. {
            let ready = install::prepare(&profile, &Tracker::new(), thorough).await.unwrap();
            let mut args = build_command(&LaunchSpec {
                base_dir: &base,
                game_dir: &dir,
                vanilla: &ready.vanilla,
                loader: ready.loader.as_ref(),
                username: "Prova",
                ram_mb,
                world: None,
                join: None,
            })
            .unwrap();
            args.extend(["--width", "640", "--height", "360"].map(String::from));
            let (outcome, log) = watch(&ready.java, &args, &dir);
            println!("GIRO {} {}", round, outcome);
            std::fs::write(dir.join(format!("giro{}.log", round)), log.join("\n")).unwrap();
            if outcome.starts_with("OK") {
                println!("ESITO GUARITO dopo {} giri: {:#?}", round, cure.said);
                return;
            }
            let report = std::fs::read_dir(dir.join("crash-reports")).into_iter().flatten().flatten().max_by_key(|e| e.metadata().unwrap().modified().unwrap());
            let case = Case {
                dir: &dir,
                loader: profile.loader(),
                version,
                report: report.and_then(|r| std::fs::read_to_string(r.path()).ok()),
                log,
                playing: false,
                server: false,
                ram_mb,
                system_ram_mb: utils::system_ram_mb(),
                pinned: false,
            };
            let next = doctor::treat(&case, &mut cure).await;
            println!("CURA {:?}: {:?}", next, cure.said.last());
            let _ = std::fs::remove_dir_all(dir.join("crash-reports"));
            thorough = next == Some(Next::Repair);
            match next {
                None => {
                    cure.take_back(&dir);
                    panic!("ESITO NON GUARITO: {:#?}", cure.said);
                }
                Some(Next::Ram(mb)) => ram_mb = mb,
                Some(Next::Unpin) => profile.loader_version.clear(),
                _ => {}
            }
        }
    });
}

fn watch(java: &str, args: &[String], dir: &Path) -> (String, Vec<String>) {
    let stay: u64 = std::env::var("NOVACRAFT_RESTA").ok().and_then(|s| s.parse().ok()).unwrap_or(3);
    let started = Instant::now();
    let mut child = Command::new(java)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let streams: [Box<dyn std::io::Read + Send>; 2] =
        [Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
    for stream in streams {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stream).split(b'\n').map_while(Result::ok) {
                let _ = tx.send(String::from_utf8_lossy(&line).trim_end().to_string());
            }
        });
    }
    let mut log = Vec::new();
    let mut ready: Option<Instant> = None;
    let mut doomed: Option<Instant> = None;
    loop {
        // Una riga alla volta, senza mai restare qui oltre i tempi limite.
        if let Ok(line) = rx.recv_timeout(Duration::from_millis(200)) {
            if ready.is_none() && READY.iter().any(|s| line.contains(s)) {
                ready = Some(Instant::now());
            }
            if doomed.is_none() && super::session::is_doomed(&line) {
                doomed = Some(Instant::now());
            }
            log.push(line);
        }
        if doomed.is_some_and(|d| d.elapsed().as_millis() > 1500) {
            let _ = child.kill();
        }
        let secs = started.elapsed().as_secs_f32();
        if let Ok(Some(status)) = child.try_wait() {
            log.extend(rx.try_iter());
            return (format!("CHIUSO DA SOLO dopo {:.0} s ({})", secs, status), log);
        }
        // Qualche secondo oltre il menu, per accorgersi di chi si chiude subito dopo.
        let done = ready.filter(|r| r.elapsed().as_secs() >= stay);
        if done.is_some() || secs > 150.0 + stay as f32 {
            let _ = child.kill();
            let _ = child.wait();
            return match done {
                Some(at) => (format!("OK: al menu in {:.0} s", (at - started).as_secs_f32()), log),
                None => ("BLOCCATO: mai arrivato al menu".into(), log),
            };
        }
    }
}

/// Accende un server vero con i preset, aspetta che sia pronto e lo spegne:
/// `NOVACRAFT_DATA=C:/prova NOVACRAFT_PROVA=paper@26.3 cargo test --lib accendi -- --ignored --nocapture`
///
/// Accetta le regole di Minecraft per i server (EULA) nella cartella di prova:
/// lanciarlo solo se si è d'accordo.
/// Fa i primi passi di un gioco che entra, e dice quanto ha aspettato alla porta.
fn first_login(port: u16, name: &str) -> String {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn number(mut n: u32) -> Vec<u8> {
        let mut out = Vec::new();
        while n > 127 {
            out.push((n & 127) as u8 | 128);
            n >>= 7;
        }
        out.push(n as u8);
        out
    }
    let text = |s: &str| [number(s.len() as u32), s.as_bytes().to_vec()].concat();
    let packet = |body: Vec<u8>| [number(body.len() as u32), body].concat();
    let hello = |protocol: u32, next: u8| {
        packet([vec![0], number(protocol), text("127.0.0.1"), port.to_be_bytes().to_vec(), vec![next]].concat())
    };
    let open = || {
        let s = TcpStream::connect(("127.0.0.1", port))?;
        s.set_read_timeout(Some(Duration::from_secs(45)))?;
        Ok::<_, std::io::Error>(s)
    };
    let run = || -> std::io::Result<String> {
        let (mut s, mut buf, mut seen) = (open()?, [0; 4096], Vec::new());
        s.write_all(&[hello(47, 1), packet(vec![0])].concat())?;
        let protocol = loop {
            let n = s.read(&mut buf)?;
            seen.extend(&buf[..n]);
            let said = String::from_utf8_lossy(&seen);
            let digits = said.split_once("\"protocol\":").map(|(_, t)| t.chars().take_while(char::is_ascii_digit).collect::<String>());
            match digits.and_then(|d| d.parse().ok()) {
                Some(p) => break p,
                None if n == 0 => return Ok("MUTO".into()),
                None => {}
            }
        };
        let extra: Vec<u8> = match protocol {
            ..=758 => vec![],
            759 | 761..=763 => vec![0],
            760 => vec![0, 0],
            _ => vec![9; 16],
        };
        let mut s = open()?;
        let t = Instant::now();
        s.write_all(&[hello(protocol, 2), packet([vec![0], text(name), extra].concat())].concat())?;
        // Il primo pacchetto può essere solo "da adesso si comprime": conta il successivo.
        let mut got = 0;
        while got <= 4 {
            match s.read(&mut buf)? {
                0 => return Ok(format!("RIFIUTATO dopo {:.1} s (protocollo {})", t.elapsed().as_secs_f32(), protocol)),
                n => got += n,
            }
        }
        let wait = t.elapsed().as_secs_f32();
        Ok(format!("{} in {:.1} s (protocollo {}, {} byte)", if wait < 10.0 { "OK" } else { "LENTO" }, wait, protocol, got))
    };
    // Appena acceso, per un attimo il server chiude senza rispondere: si riprova.
    for _ in 0..8 {
        match run() {
            Ok(said) if said.starts_with("MUTO") => std::thread::sleep(Duration::from_millis(700)),
            Ok(said) => return said,
            Err(e) => return format!("ERRORE {}", e),
        }
    }
    "RIFIUTATO: nessuna risposta alla prima domanda".into()
}

#[test]
#[ignore = "accende un server vero"]
fn accendi_il_server() {
    use crate::server::run::{understand, Event};
    use crate::server::store::Server;
    use crate::server::{setup, software};
    use std::io::Write;

    assert!(option_env!("NOVACRAFT_DATA").is_some(), "serve NOVACRAFT_DATA, per non toccare i dati veri");
    let what = std::env::var("NOVACRAFT_PROVA").expect("manca NOVACRAFT_PROVA");
    let (kind, version) = what.split_once('@').expect("tipo@versione");
    let mut server = Server {
        id: what.clone(),
        name: format!("Prova {}", what),
        software: kind.into(),
        version: version.into(),
        dir: format!("servers/{}", utils::safe_file_stem(&what)),
        ..Server::default()
    };
    server.options.voice = std::env::var("NOVACRAFT_VOCE").is_ok(); // una porta sola: non in due insieme
    let port: u16 = std::env::var("NOVACRAFT_PORTA").ok().and_then(|p| p.parse().ok()).unwrap_or(0);
    tauri::async_runtime::block_on(async {
        let t = Instant::now();
        let ready = match software::prepare(&server, &Tracker::new()).await {
            Ok(r) => r,
            Err(e) => panic!("ESITO {} PREPARAZIONE FALLITA: {}", what, e),
        };
        let (addons, problems) = setup::sync_addons(&server).await;
        println!("PRONTO {} in {:.1} s, aggiunte {:?}, problemi {:?}", what, t.elapsed().as_secs_f32(), addons, problems);
        let port = if port > 0 { port } else { std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port() };
        setup::write_config(&server, port, "Prova").unwrap();
        let mut child = Command::new(&ready.java)
            .args(software::memory_args(2048))
            .args(&ready.args)
            .arg("nogui")
            .current_dir(server.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        utils::die_together(&child);
        let started = Instant::now();
        let mut input = child.stdin.take().unwrap();
        let (tx, rx) = mpsc::channel();
        let streams: [Box<dyn std::io::Read + Send>; 2] =
            [Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
        for stream in streams {
            let tx = tx.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stream).split(b'\n').map_while(Result::ok) {
                    let _ = tx.send(String::from_utf8_lossy(&line).trim_end().to_string());
                }
            });
        }
        // Con una porta fissa resta acceso, per poterci entrare con un gioco vero.
        let stay: u64 = std::env::var("NOVACRAFT_RESTA").ok().and_then(|s| s.parse().ok()).unwrap_or(6);
        let (mut log, mut on, mut asked, mut pregen): (Vec<String>, Option<Instant>, bool, i8) = (Vec::new(), None, false, -1);
        let outcome = loop {
            if let Ok(line) = rx.recv_timeout(Duration::from_millis(200)) {
                match understand(&line) {
                    Some(Event::Ready) if on.is_none() => {
                        on = Some(Instant::now());
                        // Un server acceso non basta: chi entra la prima volta deve passare in fretta.
                        let name = std::env::var("NOVACRAFT_NOME").unwrap_or_else(|_| "Dinnerbone".into());
                        std::thread::spawn(move || println!("INGRESSO {}", first_login(port, &name)));
                        println!("ACCESO {} in {:.0} s", what, started.elapsed().as_secs_f32());
                        for c in ["chunky quiet 2", "chunky radius 100", "chunky start"] {
                            let _ = writeln!(input, "{}", c);
                        }
                    }
                    Some(Event::Pregen(p)) => pregen = pregen.max(p),
                    Some(e @ (Event::Joined(_) | Event::Left(_) | Event::Chat(..))) => println!("EVENTO {:?}", e),
                    _ => {}
                }
                log.push(line);
            }
            if let Ok(Some(status)) = child.try_wait() {
                log.extend(rx.try_iter());
                break if asked && status.success() { format!("OK, terreno {}%", pregen) } else { format!("CHIUSO DA SOLO ({})", status) };
            }
            if on.is_some_and(|t| t.elapsed().as_secs() > stay) && !asked {
                asked = true;
                let _ = writeln!(input, "stop");
            }
            if started.elapsed().as_secs() > 200 + stay {
                let _ = child.kill();
                break "BLOCCATO".into();
            }
        };
        std::fs::write(server.path().join("prova.log"), log.join("\n")).unwrap();
        println!("ESITO server {} {}", what, outcome);
        if !outcome.starts_with("OK") {
            println!("{}", log[log.len().saturating_sub(25)..].join("\n"));
        }
    });
}
