//! Il comando che avvia Minecraft: classpath, opzioni di Java e argomenti del gioco.

use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::assets;
use super::downloader::DownloadItem;
use super::libraries::{is_library_allowed, library_key, maven_to_path, rules_allow, Library, Rule};
use crate::utils;

/// Il file JSON che descrive una versione (di Mojang o di un caricatore di mod).
#[derive(Deserialize, Clone)]
pub struct VersionJson {
    pub id: String,
    #[serde(rename = "type")]
    pub version_type: Option<String>,
    #[serde(rename = "mainClass")]
    pub main_class: String,
    pub downloads: Option<VersionDownloads>,
    #[serde(default)]
    pub libraries: Vec<Library>,
    #[serde(rename = "assetIndex")]
    pub asset_index: Option<AssetIndexInfo>,
    pub assets: Option<String>,
    pub arguments: Option<Arguments>,
    #[serde(rename = "minecraftArguments")]
    pub minecraft_arguments: Option<String>,
    #[serde(rename = "javaVersion")]
    pub java_version: Option<JavaVersion>,
    pub logging: Option<Logging>,
}

#[derive(Deserialize, Clone)]
pub struct VersionDownloads {
    pub client: DownloadInfo,
    pub server: Option<DownloadInfo>,
}

#[derive(Deserialize, Clone)]
pub struct DownloadInfo {
    pub sha1: String,
    pub url: String,
    pub size: Option<u64>,
}

#[derive(Deserialize, Clone)]
pub struct AssetIndexInfo {
    pub id: String,
    pub sha1: Option<String>,
    pub url: String,
}

/// Argomenti strutturati (dalla 1.13 in poi).
#[derive(Deserialize, Clone, Default)]
pub struct Arguments {
    #[serde(default)]
    pub game: Vec<Value>,
    #[serde(default)]
    pub jvm: Vec<Value>,
    /// Opzioni di Java consigliate da Mojang (dalla 26.x).
    #[serde(rename = "default-user-jvm", default)]
    pub recommended: Vec<Value>,
}

#[derive(Deserialize, Clone)]
pub struct JavaVersion {
    #[serde(rename = "majorVersion")]
    pub major_version: Option<u32>,
}

#[derive(Deserialize, Clone)]
pub struct Logging {
    pub client: Option<LoggingClient>,
}

#[derive(Deserialize, Clone)]
pub struct LoggingClient {
    pub argument: String,
    pub file: LoggingFile,
}

#[derive(Deserialize, Clone)]
pub struct LoggingFile {
    pub id: String,
    pub sha1: String,
    pub size: Option<u64>,
    pub url: String,
}

impl VersionJson {
    pub fn path(base_dir: &Path, id: &str) -> PathBuf {
        base_dir.join("versions").join(id).join(format!("{}.json", id))
    }

    pub fn load(base_dir: &Path, id: &str) -> Result<VersionJson, String> {
        let data = std::fs::read_to_string(Self::path(base_dir, id))
            .map_err(|e| format!("Versione {} non installata ({})", id, e))?;
        serde_json::from_str(&data).map_err(|e| format!("File della versione {} non valido: {}", id, e))
    }

    /// Il file del gioco vero e proprio.
    pub fn client_jar(&self, base_dir: &Path) -> PathBuf {
        base_dir.join("versions").join(&self.id).join(format!("{}.jar", self.id))
    }

    /// Prima della 1.13 gli argomenti avevano un altro formato.
    pub fn is_legacy(&self) -> bool {
        self.arguments.is_none()
    }

    fn arguments(&self) -> Arguments {
        self.arguments.clone().unwrap_or_default()
    }

    /// Si può entrare direttamente in un mondo? (dalla 1.20)
    pub fn supports_quick_play(&self) -> bool {
        self.arguments().game.iter().any(|a| a.to_string().contains("quickPlaySingleplayer"))
    }

    /// Le versioni dalla 1.7 alla 1.18 hanno il famoso difetto di sicurezza
    /// "Log4Shell": Mojang ha pubblicato una configurazione che lo chiude, e va
    /// usata. Dalla 1.18.1 il problema non c'è più.
    fn log4shell_fix(&self) -> Option<&LoggingClient> {
        self.logging
            .as_ref()?
            .client
            .as_ref()
            .filter(|l| matches!(l.file.id.as_str(), "client-1.7.xml" | "client-1.12.xml"))
    }

    pub fn log_config(&self, base_dir: &Path) -> Option<DownloadItem> {
        let fix = self.log4shell_fix()?;
        Some(DownloadItem {
            url: fix.file.url.clone(),
            path: log_config_path(base_dir, &fix.file.id),
            sha1: Some(fix.file.sha1.clone()),
            size: fix.file.size,
        })
    }
}

fn log_config_path(base_dir: &Path, id: &str) -> PathBuf {
    base_dir.join("assets").join("log_configs").join(utils::safe_file_name(id))
}

/// Tutto quello che serve per comporre il comando.
pub struct LaunchSpec<'a> {
    pub base_dir: &'a Path,
    pub game_dir: &'a Path,
    /// La versione vera e propria di Minecraft.
    pub vanilla: &'a VersionJson,
    /// Il profilo del caricatore, se si gioca con le mod.
    pub loader: Option<&'a VersionJson>,
    pub username: &'a str,
    pub ram_mb: u32,
    /// Cartella del mondo in cui entrare subito.
    pub world: Option<&'a str>,
    /// Porta (su questo computer) del server in cui entrare subito.
    pub join: Option<u16>,
}

/// Costruisce gli argomenti da passare a Java.
pub fn build_command(spec: &LaunchSpec) -> Result<Vec<String>, String> {
    let LaunchSpec { base_dir, game_dir, vanilla, loader, username, ram_mb, world, join } = *spec;
    let version_dir = base_dir.join("versions").join(&vanilla.id);
    let natives_dir = version_dir.join("natives");
    let natives = natives_dir.to_string_lossy().to_string();
    let assets_dir = base_dir.join("assets");
    let libraries_dir = base_dir.join("libraries");

    let client_jar = vanilla.client_jar(base_dir);
    if !client_jar.exists() {
        return Err(format!("Il file del gioco {} non è stato scaricato", vanilla.id));
    }
    let mut libraries = vanilla.libraries.clone();
    if let Some(l) = loader {
        libraries.extend(l.libraries.clone());
    }
    let classpath = build_classpath(&libraries, &libraries_dir, &client_jar);

    let assets_index = vanilla.assets.as_deref().unwrap_or("legacy");
    // Le versioni antichissime leggono suoni e texture da una cartella speciale.
    let game_assets = assets::prepare_legacy_assets(base_dir, assets_index, game_dir)
        .unwrap_or_else(|| assets_dir.clone());

    let launcher_version = env!("CARGO_PKG_VERSION");
    let separator = if cfg!(windows) { ";" } else { ":" };
    let version_name = loader.unwrap_or(vanilla).id.clone();
    let vars: HashMap<&str, String> = HashMap::from([
        ("auth_player_name", username.to_string()),
        ("version_name", version_name),
        ("game_directory", game_dir.to_string_lossy().to_string()),
        ("assets_root", assets_dir.to_string_lossy().to_string()),
        ("game_assets", game_assets.to_string_lossy().to_string()),
        ("assets_index_name", assets_index.to_string()),
        ("auth_uuid", utils::offline_uuid(username)),
        ("auth_access_token", "0".to_string()),
        ("auth_session", "0".to_string()),
        ("auth_xuid", "0".to_string()),
        ("clientid", "0".to_string()),
        ("user_type", "legacy".to_string()),
        ("version_type", vanilla.version_type.clone().unwrap_or_else(|| "release".into())),
        ("natives_directory", natives.clone()),
        ("launcher_name", "NovaCraft".to_string()),
        ("launcher_version", launcher_version.to_string()),
        ("classpath", classpath.clone()),
        ("classpath_separator", separator.to_string()),
        ("library_directory", libraries_dir.to_string_lossy().to_string()),
        ("user_properties", "{}".to_string()),
        ("quickPlaySingleplayer", world.unwrap_or_default().to_string()),
        ("quickPlayMultiplayer", join.map(|p| format!("127.0.0.1:{}", p)).unwrap_or_default()),
    ]);

    let mut features: Vec<&str> = Vec::new();
    if world.is_some() && vanilla.supports_quick_play() {
        features.push("is_quick_play_singleplayer");
    }
    if join.is_some() && vanilla.supports_quick_play() {
        features.push("is_quick_play_multiplayer");
    }

    // --- Opzioni di Java ---
    let mut args = vec![
        format!("-Xms{}M", ram_mb.min(512)),
        format!("-Xmx{}M", ram_mb),
    ];
    args.extend(performance_flags(vanilla, ram_mb));
    args.extend([
        format!("-Djava.library.path={}", natives),
        format!("-Djna.tmpdir={}", natives),
        format!("-Dorg.lwjgl.system.SharedLibraryExtractPath={}", natives),
        format!("-Dio.netty.native.workdir={}", natives),
        "-Dminecraft.launcher.brand=NovaCraft".to_string(),
        format!("-Dminecraft.launcher.version={}", launcher_version),
        "-Dlog4j2.formatMsgNoLookups=true".to_string(),
    ]);
    if let Some(fix) = vanilla.log4shell_fix() {
        let path = log_config_path(base_dir, &fix.file.id);
        if path.exists() {
            args.push(fix.argument.replace("${path}", &path.to_string_lossy()));
        }
    }

    if vanilla.is_legacy() && loader.is_some() {
        // I Forge vecchi controllano la firma del gioco, che i Java recenti non
        // riconoscono più. Che il file sia quello giusto lo abbiamo già verificato noi.
        args.push("-Dfml.ignoreInvalidMinecraftCertificates=true".to_string());
        args.push("-Dfml.ignorePatchDiscrepancies=true".to_string());
    }

    let sources: Vec<&VersionJson> = std::iter::once(vanilla).chain(loader).collect();
    // Forge usa `version_name` per riconoscere il file del gioco, che qui si
    // chiama come la versione di Minecraft.
    let mut java_vars = vars.clone();
    java_vars.insert("version_name", vanilla.id.clone());
    for json in &sources {
        // Alcune opzioni valgono solo su certi sistemi (es. -XstartOnFirstThread sui Mac).
        for arg in expand_args(&json.arguments().jvm, &features) {
            // Il classpath lo mettiamo noi qui sotto.
            if arg != "-cp" && arg != "${classpath}" {
                args.push(substitute_vars(&arg, &java_vars));
            }
        }
    }
    args.push("-cp".to_string());
    args.push(classpath);
    args.push(loader.unwrap_or(vanilla).main_class.clone());

    // --- Argomenti del gioco ---
    // Nel formato vecchio l'elenco del caricatore sostituisce per intero quello del gioco.
    let legacy = loader.and_then(|l| l.minecraft_arguments.as_ref()).or(vanilla.minecraft_arguments.as_ref());
    if let (true, Some(legacy)) = (vanilla.is_legacy(), legacy) {
        args.extend(legacy.split_whitespace().map(|a| substitute_vars(a, &vars)));
    }
    for json in &sources {
        args.extend(expand_args(&json.arguments().game, &features).iter().map(|a| substitute_vars(a, &vars)));
    }
    if let Some(port) = join.filter(|_| !vanilla.supports_quick_play()) {
        args.extend(["--server".into(), "127.0.0.1".into(), "--port".into(), port.to_string()]);
    }
    Ok(args)
}

/// Opzioni che rendono il gioco più fluido: quelle consigliate da Mojang per
/// quella versione, altrimenti le classiche del launcher ufficiale.
fn performance_flags(vanilla: &VersionJson, ram_mb: u32) -> Vec<String> {
    let recommended: Vec<String> = expand_args(&vanilla.arguments().recommended, &[])
        .into_iter()
        // La memoria la decide il launcher; AlwaysPreTouch la occuperebbe tutta subito.
        .filter(|a| !a.starts_with("-Xm") && a != "-XX:+AlwaysPreTouch")
        .collect();
    // Il gestore di memoria ZGC è ottimo ma vuole spazio: con poca RAM meglio il classico.
    if !recommended.is_empty() && (ram_mb >= 3072 || !recommended.iter().any(|a| a == "-XX:+UseZGC")) {
        return recommended;
    }
    [
        "-XX:+UnlockExperimentalVMOptions",
        "-XX:+UseG1GC",
        "-XX:G1NewSizePercent=20",
        "-XX:G1ReservePercent=20",
        "-XX:MaxGCPauseMillis=50",
        "-XX:G1HeapRegionSize=16M",
    ]
    .map(String::from)
    .to_vec()
}

/// Quanta memoria dare al gioco quando l'utente lascia "automatica".
pub fn auto_ram_mb(system_mb: u64, mods: usize, legacy: bool) -> u32 {
    let wanted: u64 = match mods {
        0 if legacy => 1536,
        0 => 3072,
        1..=60 => 4096,
        61..=150 => 6144,
        _ => 8192,
    };
    let limit = if system_mb == 0 { 4096 } else { system_mb / 2 };
    (wanted.min(limit).max(1024) / 256 * 256) as u32
}

/// Espande una lista di argomenti: quelli con regole restano solo se valgono qui.
fn expand_args(list: &[Value], features: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for arg in list {
        match arg {
            Value::String(s) => out.push(s.clone()),
            Value::Object(obj) => {
                let allowed = match obj.get("rules") {
                    None => true,
                    Some(r) => serde_json::from_value::<Vec<Rule>>(r.clone())
                        .map(|rules| rules_allow(&rules, features))
                        .unwrap_or(false),
                };
                if !allowed {
                    continue;
                }
                match obj.get("value") {
                    Some(Value::String(s)) => out.push(s.clone()),
                    Some(Value::Array(values)) => {
                        out.extend(values.iter().filter_map(|v| v.as_str().map(String::from)))
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out
}

/// L'elenco dei file .jar per Java: librerie permesse + il gioco.
/// Se una libreria compare due volte (gioco e caricatore) vince l'ultima, così non
/// se ne caricano mai due versioni insieme.
fn build_classpath(libraries: &[Library], libraries_dir: &Path, client_jar: &Path) -> String {
    let separator = if cfg!(windows) { ";" } else { ":" };
    let mut order: Vec<String> = Vec::new();
    let mut by_key: HashMap<String, PathBuf> = HashMap::new();

    for lib in libraries {
        if !is_library_allowed(&lib.rules) {
            continue;
        }
        let path = match &lib.downloads {
            // Le voci con soli componenti di sistema (vecchie versioni) non hanno un .jar.
            Some(downloads) => match &downloads.artifact {
                Some(artifact) => libraries_dir.join(&artifact.path),
                None => continue,
            },
            // Quelle dei caricatori spesso hanno solo il nome.
            None => match maven_to_path(&lib.name) {
                Some(rel) => libraries_dir.join(rel),
                None => continue,
            },
        };
        let key = library_key(&lib.name);
        if !by_key.contains_key(&key) {
            order.push(key.clone());
        }
        by_key.insert(key, path);
    }

    let mut entries: Vec<String> = order
        .iter()
        .map(|key| &by_key[key])
        .filter(|path| path.exists())
        .map(|path| path.to_string_lossy().to_string())
        .collect();
    entries.push(client_jar.to_string_lossy().to_string());
    entries.join(separator)
}

/// Sostituisce i segnaposto ${nome} coi loro valori.
fn substitute_vars(input: &str, vars: &HashMap<&str, String>) -> String {
    let mut result = input.to_string();
    for (key, value) in vars {
        let placeholder = format!("${{{}}}", key);
        if result.contains(&placeholder) {
            result = result.replace(&placeholder, value);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(json: &str) -> VersionJson {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn conditional_arguments() {
        let list: Vec<Value> = serde_json::from_str(
            r#"[
                "--username", "${auth_player_name}",
                {"rules":[{"action":"allow","features":{"is_demo_user":true}}],"value":"--demo"},
                {"rules":[{"action":"allow","features":{"is_quick_play_singleplayer":true}}],"value":["--quickPlaySingleplayer","${quickPlaySingleplayer}"]},
                {"rules":[{"action":"allow","os":{"name":"osx"}}],"value":["-XstartOnFirstThread"]},
                {"rules":[{"action":"allow","os":{"name":"windows"}}],"value":"-XX:HeapDumpPath=x"}
            ]"#,
        )
        .unwrap();
        let args = expand_args(&list, &[]);
        assert_eq!(&args[..2], &["--username".to_string(), "${auth_player_name}".to_string()]);
        assert!(!args.contains(&"--demo".to_string()));
        assert!(!args.contains(&"--quickPlaySingleplayer".to_string()));
        assert_eq!(args.contains(&"-XstartOnFirstThread".to_string()), cfg!(target_os = "macos"));
        assert_eq!(args.contains(&"-XX:HeapDumpPath=x".to_string()), cfg!(windows));
        assert!(expand_args(&list, &["is_quick_play_singleplayer"]).contains(&"--quickPlaySingleplayer".to_string()));
    }

    #[test]
    fn variables() {
        let vars = HashMap::from([("auth_player_name", "Manuel".to_string())]);
        assert_eq!(substitute_vars("--name=${auth_player_name}", &vars), "--name=Manuel");
        assert_eq!(substitute_vars("${unknown}", &vars), "${unknown}");
    }

    #[test]
    fn uses_mojang_flags_without_conflicts() {
        let v = version(
            r#"{"id":"26.3","mainClass":"M","arguments":{"game":[],"jvm":[],"default-user-jvm":[
                {"value":["-Xms2G","-Xmx4G","-XX:+UseCompactObjectHeaders","-XX:+AlwaysPreTouch"]},
                {"rules":[{"action":"allow","os":{"name":"osx"}},{"action":"allow","os":{"name":"linux"}},
                          {"action":"allow","os":{"name":"windows","versionRange":{"min":"10.0.17134"}}}],"value":["-XX:+UseZGC"]},
                {"rules":[{"action":"allow","os":{"name":"windows","versionRange":{"max":"10.0.17134"}}}],"value":["-XX:+UseG1GC"]}
            ]}}"#,
        );
        assert_eq!(performance_flags(&v, 4096), ["-XX:+UseCompactObjectHeaders", "-XX:+UseZGC"]);
        // Poca memoria: un solo gestore, quello classico
        let low = performance_flags(&v, 2048);
        assert!(low.contains(&"-XX:+UseG1GC".to_string()) && !low.contains(&"-XX:+UseZGC".to_string()));
        let old = version(r#"{"id":"1.8","mainClass":"M"}"#);
        assert!(performance_flags(&old, 4096).contains(&"-XX:+UseG1GC".to_string()));
    }

    #[test]
    fn closes_log4shell_only_where_needed() {
        let with = |id: &str| {
            version(&format!(
                r#"{{"id":"x","mainClass":"M","logging":{{"client":{{"argument":"-Dlog4j.configurationFile=${{path}}","file":{{"id":"{id}","sha1":"a","size":1,"url":"u"}}}}}}}}"#
            ))
        };
        assert!(with("client-1.12.xml").log4shell_fix().is_some());
        assert!(with("client-1.7.xml").log4shell_fix().is_some());
        assert!(with("client-1.21.2.xml").log4shell_fix().is_none());
    }

    #[test]
    fn automatic_memory() {
        assert_eq!(auto_ram_mb(16000, 0, false), 3072);
        assert_eq!(auto_ram_mb(16000, 20, false), 4096);
        assert_eq!(auto_ram_mb(16000, 200, false), 7936); // mai più di metà del PC
        assert_eq!(auto_ram_mb(4096, 80, false), 2048);
        assert_eq!(auto_ram_mb(0, 0, true), 1536);
        assert_eq!(auto_ram_mb(1500, 0, false), 1024);
    }
}
