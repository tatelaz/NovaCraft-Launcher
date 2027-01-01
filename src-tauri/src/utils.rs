use md5::{Digest, Md5};
use std::env;
use std::path::{Path, PathBuf};

/// Generate an offline-mode UUID v3 from a username.
/// Uses the same algorithm as Minecraft servers with online-mode=false:
/// UUID = MD5("OfflinePlayer:<username>") with version/variant bits set.
pub fn offline_uuid(username: &str) -> String {
    let input = format!("OfflinePlayer:{}", username);
    let hash = Md5::digest(input.as_bytes());
    let mut bytes = hash.to_vec();

    // Set UUID version to 3 (MD5-based)
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    // Set UUID variant to IETF (RFC 4122)
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5],
        bytes[6], bytes[7],
        bytes[8], bytes[9],
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

/// `UUID.hashCode()` of Java, from which the game picks the default character.
pub fn java_uuid_hash(uuid: &str) -> i32 {
    let bits = u128::from_str_radix(&uuid.replace('-', ""), 16).unwrap_or_default();
    ((bits >> 96) as u32 ^ (bits >> 64) as u32 ^ (bits >> 32) as u32 ^ bits as u32) as i32
}

/// Get the NovaCraft data directory (%APPDATA%/NovaCraft on Windows).
/// Creates the directory if it doesn't exist.
pub fn get_novacraft_dir() -> PathBuf {
    let base = if cfg!(windows) {
        env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")))
    } else {
        dirs::data_dir().unwrap_or_else(|| PathBuf::from("."))
    };

    // Le versioni di prova possono usare una cartella loro, per non toccare i dati veri.
    let novacraft_dir = base.join(option_env!("NOVACRAFT_DATA").unwrap_or("NovaCraft"));
    if !novacraft_dir.exists() {
        let _ = std::fs::create_dir_all(&novacraft_dir);
    }
    novacraft_dir
}

/// Cartella per i file temporanei e la memoria veloce del launcher (si può sempre cancellare).
pub fn cache_dir() -> PathBuf {
    get_novacraft_dir().join("launcher-cache")
}

/// Memoria RAM del computer, in MB (0 se non si riesce a leggerla).
pub fn system_ram_mb() -> u64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: la struttura è azzerata e `dwLength` impostato, come chiede l'API di Windows.
        unsafe {
            let mut status: MEMORYSTATUSEX = std::mem::zeroed();
            status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut status) != 0 {
                return status.ullTotalPhys / 1_048_576;
            }
        }
        0
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok())
            .map_or(0, |b| b / 1_048_576)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|t| t.lines().next()?.split_whitespace().nth(1)?.parse::<u64>().ok())
            .map_or(0, |kb| kb / 1024)
    }
}

/// Su certi Windows 10 manca WebView2, il componente che disegna la finestra.
/// L'installer lo aggiunge da solo; a chi apre solo il programma va spiegato,
/// altrimenti non succederebbe niente.
pub fn webview_ready() -> bool {
    #[cfg(windows)]
    if tauri::webview_version().is_err() {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONINFORMATION, MB_YESNO, SW_SHOWNORMAL};
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let text = wide(
            "A questo computer manca WebView2, il componente gratuito di Microsoft che disegna la finestra di NovaCraft.\n\n\
             Il modo più semplice è installare NovaCraft col file Setup: lo aggiunge da solo.\n\n\
             Vuoi aprire la pagina di Microsoft per scaricarlo?",
        );
        let (title, verb) = (wide("NovaCraft"), wide("open"));
        let page = wide("https://developer.microsoft.com/microsoft-edge/webview2/#download-section");
        // SAFETY: testi terminati da zero e vivi per tutta la chiamata.
        unsafe {
            if MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONINFORMATION) == IDYES {
                ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), page.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
            }
        }
        return false;
    }
    true
}

/// Se il launcher muore all'improvviso, il server muore con lui: altrimenti
/// resterebbe acceso di nascosto, col mondo bloccato.
pub fn die_together(child: &std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use std::sync::OnceLock;
        use windows_sys::Win32::System::JobObjects::*;
        static JOB: OnceLock<usize> = OnceLock::new();
        // SAFETY: struttura azzerata e dimensione dichiarata come chiede Windows;
        // l'oggetto resta aperto finché vive il launcher, ed è proprio lo scopo.
        unsafe {
            let job = *JOB.get_or_init(|| {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let size = std::mem::size_of_val(&info) as u32;
                SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const _, size);
                job as usize
            });
            AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
        }
    }
    #[cfg(not(windows))]
    let _ = child;
}

/// Quanto spazio libero resta sul disco di quella cartella, in byte.
pub fn free_space(path: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0u64;
        // SAFETY: il percorso finisce con zero e `free` resta valida per tutta la chiamata.
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
        (ok != 0).then_some(free)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

/// Spazio occupato da una cartella, in byte.
pub fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

/// Data di modifica in millisecondi dal 1970.
pub fn modified_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

/// Keep only characters that are safe in a file name ([A-Za-z0-9_-]).
pub fn safe_file_stem(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if cleaned.is_empty() {
        "_".to_string()
    } else {
        cleaned
    }
}

/// Come `safe_file_stem`, ma tiene anche i punti (per i nomi con estensione).
pub fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || "_-.".contains(c) { c } else { '_' })
        .collect();
    let trimmed = cleaned.trim_matches('.');
    if trimmed.is_empty() { "_".to_string() } else { trimmed.to_string() }
}

/// Nome di cartella per un mondo importato: tiene spazi e accenti, toglie solo
/// ciò che Windows non accetta.
pub fn safe_world_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .take(80)
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').trim();
    if trimmed.is_empty() { "Mondo".to_string() } else { trimmed.to_string() }
}

/// Reduce a file name coming from outside (API, frontend) to a bare name,
/// so it can never point outside the intended folder.
pub fn bare_file_name(name: &str) -> Result<String, String> {
    let bare = Path::new(name)
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    if bare.is_empty() || bare == "." || bare == ".." || bare != name {
        return Err(format!("Nome file non valido: {}", name));
    }
    Ok(bare)
}

/// Un percorso arrivato da fuori (modpack, installer) resta dentro la cartella in cui lo si mette?
pub fn is_inside(relative: &str) -> bool {
    let clean = relative.replace('\\', "/");
    !clean.is_empty()
        && !clean.contains(':')
        && Path::new(&clean).components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Lo stesso percorso con le sole barre del sistema. Le isole sono salvate come
/// `instances/isola_…`: Explorer scambia quella `/` per un'opzione e apre Documenti.
fn plain_path(path: &Path) -> PathBuf {
    path.components().collect()
}

/// Open a folder in the OS file manager (Explorer / Finder / file manager).
pub fn open_in_file_manager(path: &Path) -> Result<(), String> {
    let _ = std::fs::create_dir_all(path);
    let path = plain_path(path);

    #[cfg(windows)]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";

    std::process::Command::new(program)
        .arg(path)
        .spawn()
        .map_err(|e| format!("Impossibile aprire la cartella: {}", e))?;
    Ok(())
}

/// Apre la cartella di un file, col file già selezionato.
pub fn reveal(file: &Path) -> Result<(), String> {
    let file = plain_path(file);
    #[cfg(windows)]
    let opened = {
        use std::os::windows::process::CommandExt;
        // Explorer vuole le virgolette solo intorno al percorso.
        std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", file.display())).spawn()
    };
    #[cfg(target_os = "macos")]
    let opened = std::process::Command::new("open").arg("-R").arg(&file).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let opened = std::process::Command::new("xdg-open").arg(file.parent().unwrap_or(&file)).spawn();
    opened.map(|_| ()).map_err(|e| format!("Impossibile aprire la cartella: {}", e))
}

/// Every Java installation we can find on this computer (system ones, not the
/// runtimes NovaCraft downloads), without duplicates.
pub fn find_java_candidates() -> Vec<String> {
    let mut found: Vec<PathBuf> = Vec::new();
    let exe = java_executable();

    // JAVA_HOME first
    if let Ok(java_home) = env::var("JAVA_HOME") {
        found.push(PathBuf::from(java_home).join("bin").join(exe));
    }

    // Then everything on PATH
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(exe);
            // On macOS /usr/bin/java is only a stub that pops up an
            // "install Java" window when no JDK is present: skip it.
            if cfg!(target_os = "macos") && candidate == Path::new("/usr/bin/java") {
                continue;
            }
            found.push(candidate);
        }
    }

    // Common install folders (each vendor puts one sub-folder per version)
    let roots: &[&str] = if cfg!(windows) {
        &[
            "C:\\Program Files\\Java",
            "C:\\Program Files (x86)\\Java",
            "C:\\Program Files\\Eclipse Adoptium",
            "C:\\Program Files\\Microsoft",
            "C:\\Program Files\\Zulu",
            "C:\\Program Files\\BellSoft",
            "C:\\Program Files\\Amazon Corretto",
        ]
    } else if cfg!(target_os = "macos") {
        &["/Library/Java/JavaVirtualMachines"]
    } else {
        &["/usr/lib/jvm"]
    };
    for root in roots {
        if let Ok(entries) = std::fs::read_dir(root) {
            for entry in entries.flatten() {
                let base = entry.path();
                found.push(base.join("bin").join(exe));
                found.push(base.join("Contents/Home/bin").join(exe)); // macOS layout
            }
        }
    }

    let mut result: Vec<String> = Vec::new();
    for p in found {
        if p.is_file() {
            let s = p.to_string_lossy().to_string();
            if !result.iter().any(|r| r.eq_ignore_ascii_case(&s)) {
                result.push(s);
            }
        }
    }
    result
}

/// Returns the platform-specific Java executable name.
fn java_executable() -> &'static str {
    if cfg!(windows) {
        "javaw.exe"
    } else {
        "java"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn explorer_gets_only_backslashes() {
        let island = Path::new(r"C:\Users\Tu\NovaCraft").join("instances/isola_1").join("mods");
        assert_eq!(plain_path(&island).to_string_lossy(), r"C:\Users\Tu\NovaCraft\instances\isola_1\mods");
    }

    #[test]
    fn offline_uuid_matches_minecraft() {
        // Value produced by Minecraft servers in offline mode for "Notch".
        assert_eq!(offline_uuid("Notch"), "b50ad385-829d-3141-a216-7e7d7539ba7f");
    }

    #[test]
    fn file_names_are_sanitized() {
        assert_eq!(safe_file_name("client-1.12.xml"), "client-1.12.xml");
        assert_eq!(safe_file_name("../../x"), "_.._x");
        assert_eq!(safe_file_stem("Steve_01"), "Steve_01");
        assert_eq!(safe_file_stem("../evil"), "___evil");
        assert!(bare_file_name("sodium.jar").is_ok());
        assert!(bare_file_name("../sodium.jar").is_err());
        assert!(bare_file_name("a/b.jar").is_err());
        assert!(bare_file_name("").is_err());
        assert!(is_inside("mods/a.jar") && is_inside("config\\x.toml"));
        for bad in ["../fuori.jar", "mods/../../x", "/etc/passwd", "C:/Windows/x", "C:\\x", ""] {
            assert!(!is_inside(bad), "{}", bad);
        }
    }
}
