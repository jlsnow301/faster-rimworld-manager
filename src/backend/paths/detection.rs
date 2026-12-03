use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "windows")]
use std::process::Command;

use crate::backend::paths::model::DetectedPaths;

pub(crate) fn detect_rimworld_version(game_path: &str) -> Result<Option<String>, String> {
    let selected_path = Path::new(game_path);
    let content_path =
        resolve_game_content_path(selected_path).unwrap_or_else(|| selected_path.to_path_buf());
    let version_path = content_path.join("Version.txt");
    match fs::read_to_string(&version_path) {
        Ok(contents) => Ok(parse_rimworld_version(&contents)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!(
            "Could not read RimWorld version at {}: {error}",
            version_path.display()
        )),
    }
}

fn parse_rimworld_version(contents: &str) -> Option<String> {
    let version = contents
        .trim_start_matches('\u{feff}')
        .lines()
        .next()?
        .trim();
    let mut components = version.split('.');
    let major = components.next()?;
    let minor = components.next()?;
    if major.is_empty()
        || minor.is_empty()
        || !major.chars().all(|character| character.is_ascii_digit())
        || !minor.chars().all(|character| character.is_ascii_digit())
    {
        return None;
    }
    Some(version.to_string())
}

pub(crate) fn resolve_game_content_path(game_path: &Path) -> Option<PathBuf> {
    let parent = game_path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
        .then_some(game_path)
        .filter(|bundle| bundle.is_dir())
        .and_then(Path::parent);
    [Some(game_path), parent]
        .into_iter()
        .flatten()
        .find(|candidate| {
            candidate.join("Data").is_dir()
                && (has_valid_version_file(candidate) || has_core_metadata(candidate))
        })
        .map(Path::to_path_buf)
}

fn has_valid_version_file(path: &Path) -> bool {
    fs::read_to_string(path.join("Version.txt"))
        .is_ok_and(|contents| parse_rimworld_version(&contents).is_some())
}

fn has_core_metadata(path: &Path) -> bool {
    use quick_xml::events::Event;

    let Ok(contents) = fs::read_to_string(path.join("Data/Core/About/About.xml")) else {
        return false;
    };
    let mut reader = quick_xml::Reader::from_str(&contents);
    let mut depth = 0usize;
    let mut root_valid = false;
    let mut package_id = String::new();
    let mut reading_package_id = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                let tag = element.local_name();
                if depth == 0 {
                    root_valid = tag.as_ref().eq_ignore_ascii_case("ModMetaData");
                } else if depth == 1 && tag.as_ref().eq_ignore_ascii_case("packageId") {
                    reading_package_id = true;
                }
                depth += 1;
            }
            Ok(Event::Text(text)) if reading_package_id => {
                let Ok(text) = quick_xml::escape::unescape(text.as_ref()) else {
                    return false;
                };
                package_id.push_str(&text);
            }
            Ok(Event::GeneralRef(reference)) if reading_package_id => {
                let entity = format!("&{};", reference.as_ref());
                let Ok(text) = quick_xml::escape::unescape(&entity) else {
                    return false;
                };
                package_id.push_str(&text);
            }
            Ok(Event::End(element)) => {
                let tag = element.local_name();
                if depth == 2 && tag.as_ref().eq_ignore_ascii_case("packageId") {
                    reading_package_id = false;
                }
                depth = depth.saturating_sub(1);
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    root_valid && depth == 0 && package_id.trim().eq_ignore_ascii_case("ludeon.rimworld")
}

fn detected_path(path: &Path) -> String {
    #[cfg(target_os = "windows")]
    {
        path.to_string_lossy().replace('/', "\\")
    }
    #[cfg(not(target_os = "windows"))]
    {
        path.to_string_lossy().into_owned()
    }
}

pub(crate) fn detect_rimworld_paths() -> Result<DetectedPaths, String> {
    #[cfg(target_os = "windows")]
    {
        Ok(detect_windows_paths())
    }
    #[cfg(target_os = "macos")]
    {
        Ok(detect_macos_paths())
    }
    #[cfg(target_os = "linux")]
    {
        Ok(detect_linux_paths())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Err("Automatic path detection is not supported on this platform.".to_string())
    }
}

#[cfg(target_os = "windows")]
fn detect_windows_paths() -> DetectedPaths {
    let roots = steam_roots();
    let game = find_steam_game(&roots)
        .map(|(path, library)| (path, Some(library)))
        .or_else(|| find_game_in_roots(&game_search_roots()).map(|path| (path, None)));
    let config = config_directory().filter(|path| path.is_dir());
    let workshop = game
        .as_ref()
        .and_then(|(_, library)| library.as_deref())
        .and_then(workshop_directory);
    let local_mods = game
        .as_ref()
        .and_then(|(game_path, _)| resolve_game_content_path(game_path))
        .map(|path| path.join("Mods"))
        .filter(|path| path.is_dir());
    DetectedPaths {
        game_path: game.map(|(path, _)| detected_path(&path)),
        config_path: config.map(|path| detected_path(&path)),
        local_mods_path: local_mods.map(|path| detected_path(&path)),
        workshop_path: workshop.map(|path| detected_path(&path)),
    }
}

#[cfg(target_os = "windows")]
fn find_steam_game(steam_roots: &[PathBuf]) -> Option<(PathBuf, PathBuf)> {
    for root in steam_roots {
        let mut libraries = vec![root.clone()];
        for vdf_path in [
            root.join("config/libraryfolders.vdf"),
            root.join("steamapps/libraryfolders.vdf"),
        ] {
            if let Ok(contents) = fs::read_to_string(vdf_path) {
                libraries.extend(parse_windows_library_paths(&contents));
            }
        }
        for library in libraries {
            let game_path = library.join("steamapps/common/RimWorld");
            if is_windows_rimworld_installation(&game_path) {
                return Some((game_path, library));
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn find_game_in_roots(roots: &[PathBuf]) -> Option<PathBuf> {
    for root in roots {
        let mut directories = vec![(root.clone(), 0)];
        while let Some((directory, depth)) = directories.pop() {
            if is_windows_rimworld_installation(&directory) {
                return Some(directory);
            }
            if depth >= 2 {
                continue;
            }
            let Ok(entries) = fs::read_dir(directory) else {
                continue;
            };
            for entry in entries.flatten().take(500) {
                if entry.file_type().is_ok_and(|file_type| file_type.is_dir()) {
                    directories.push((entry.path(), depth + 1));
                }
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn is_windows_rimworld_installation(path: &Path) -> bool {
    path.is_dir()
        && (path.join("RimWorld.exe").is_file()
            || path.join("RimWorldWin64.exe").is_file()
            || path.join("RimWorldWin.exe").is_file()
            || has_valid_version_file(path))
}

#[cfg(target_os = "windows")]
fn parse_windows_library_paths(contents: &str) -> Vec<PathBuf> {
    contents
        .lines()
        .filter_map(|line| {
            let mut quoted = line.split('"');
            (quoted.nth(1)? == "path").then(|| {
                PathBuf::from(
                    quoted
                        .nth(1)
                        .unwrap_or_default()
                        .replace("\\\\", "\\")
                        .replace('/', "\\"),
                )
            })
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn steam_roots() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) else {
        return Vec::new();
    };
    let mut roots = steam_registry_path();
    roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
    roots.push(PathBuf::from(r"C:\Program Files\Steam"));
    roots.push(home.join("AppData/Local/Programs/Steam"));
    roots
}

#[cfg(target_os = "windows")]
fn steam_registry_path() -> Vec<PathBuf> {
    [
        r"HKLM\SOFTWARE\Wow6432Node\Valve\Steam",
        r"HKLM\SOFTWARE\Valve\Steam",
    ]
    .into_iter()
    .filter_map(|key| {
        let output = Command::new("reg.exe")
            .args(["query", key, "/v", "InstallPath"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        parse_registry_install_path(&String::from_utf8_lossy(&output.stdout))
    })
    .collect()
}

#[cfg(target_os = "windows")]
fn parse_registry_install_path(output: &str) -> Option<PathBuf> {
    output.lines().find_map(|line| {
        let (name, value) = line.split_once("REG_SZ")?;
        (name.trim() == "InstallPath").then(|| PathBuf::from(value.trim().replace('/', "\\")))
    })
}

#[cfg(target_os = "windows")]
fn game_search_roots() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) else {
        return Vec::new();
    };
    let mut roots = vec![home.join("Games"), home.join("GOG Games")];
    roots.push(PathBuf::from(r"C:\GOG Games"));
    roots.push(PathBuf::from(r"C:\Games"));
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        roots.push(PathBuf::from(program_files).join("GOG Galaxy/Games"));
    }
    if let Some(program_files_x86) = std::env::var_os("ProgramFiles(x86)") {
        roots.push(PathBuf::from(program_files_x86).join("GOG Galaxy/Games"));
    }
    roots
}

#[cfg(target_os = "windows")]
fn config_directory() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|home| home.join("AppData/LocalLow/Ludeon Studios/RimWorld by Ludeon Studios/Config"))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn unix_steam_libraries(root: &Path) -> Vec<PathBuf> {
    let mut libraries = vec![root.to_path_buf()];
    for vdf_path in [
        root.join("config/libraryfolders.vdf"),
        root.join("steamapps/libraryfolders.vdf"),
    ] {
        if let Ok(contents) = fs::read_to_string(vdf_path) {
            libraries.extend(parse_unix_library_paths(&contents));
        }
    }
    libraries
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn parse_unix_library_paths(contents: &str) -> Vec<PathBuf> {
    contents
        .lines()
        .filter_map(|line| {
            let mut quoted = line.split('"');
            (quoted.nth(1)? == "path")
                .then(|| PathBuf::from(quoted.nth(1).unwrap_or_default().replace("\\\\", "\\")))
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn detect_macos_paths() -> DetectedPaths {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let roots = home
        .as_ref()
        .map(|home| vec![home.join("Library/Application Support/Steam")])
        .unwrap_or_default();
    let game = find_macos_steam_game(&roots).or_else(|| find_macos_non_steam_game(home.as_deref()));
    let config = home
        .as_ref()
        .map(|home| home.join("Library/Application Support/Rimworld/Config"))
        .filter(|path| path.is_dir());
    let content = game
        .as_ref()
        .and_then(|(path, _)| resolve_game_content_path(path));
    let local_mods = content
        .map(|path| path.join("Mods"))
        .filter(|path| path.is_dir());
    let workshop = game.as_ref().and_then(|(_, library)| {
        if library.as_os_str().is_empty() {
            None
        } else {
            workshop_directory(library)
        }
    });
    DetectedPaths {
        game_path: game.map(|(path, _)| detected_path(&path)),
        config_path: config.map(|path| detected_path(&path)),
        local_mods_path: local_mods.map(|path| detected_path(&path)),
        workshop_path: workshop.map(|path| detected_path(&path)),
    }
}

#[cfg(target_os = "macos")]
fn find_macos_steam_game(roots: &[PathBuf]) -> Option<(PathBuf, PathBuf)> {
    for root in roots {
        for library in unix_steam_libraries(root) {
            let install = library.join("steamapps/common/RimWorld");
            for bundle_name in ["RimWorld.app", "RimWorldMac.app"] {
                let bundle = install.join(bundle_name);
                if is_rimworld_mac_bundle(&bundle) {
                    return Some((bundle, library));
                }
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn find_macos_non_steam_game(home: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = home {
        roots.push(home.join("Applications"));
    }
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten().take(500) {
            let bundle = entry.path();
            if bundle
                .extension()
                .and_then(|value| value.to_str())
                .is_some_and(|value| value.eq_ignore_ascii_case("app"))
                && is_rimworld_mac_bundle(&bundle)
            {
                return Some((bundle, PathBuf::new()));
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn is_rimworld_mac_bundle(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
        && path.join("Contents").is_dir()
        && resolve_game_content_path(path).is_some()
}

#[cfg(target_os = "linux")]
fn detect_linux_paths() -> DetectedPaths {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let roots = home.as_ref().map(linux_steam_roots).unwrap_or_default();
    let game = find_linux_steam_game(&roots);
    let config = home.as_ref().and_then(|home| {
        linux_config_path(
            home,
            game.as_ref()
                .map(|(path, library)| (path.as_path(), library.as_path())),
        )
    });
    let content = game
        .as_ref()
        .and_then(|(path, _)| resolve_game_content_path(path));
    let local_mods = content
        .map(|path| path.join("Mods"))
        .filter(|path| path.is_dir());
    let workshop = game
        .as_ref()
        .and_then(|(_, library)| workshop_directory(library));
    DetectedPaths {
        game_path: game.map(|(path, _)| detected_path(&path)),
        config_path: config.map(|path| detected_path(&path)),
        local_mods_path: local_mods.map(|path| detected_path(&path)),
        workshop_path: workshop.map(|path| detected_path(&path)),
    }
}

#[cfg(target_os = "linux")]
fn linux_steam_roots(home: &Path) -> Vec<PathBuf> {
    [
        home.join(".steam/debian-installation"),
        home.join(".steam/steam"),
        home.join(".local/share/Steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        home.join("snap/steam/common/.local/share/Steam"),
    ]
    .into_iter()
    .filter(|path| path.is_dir())
    .collect()
}

#[cfg(target_os = "linux")]
fn find_linux_steam_game(roots: &[PathBuf]) -> Option<(PathBuf, PathBuf)> {
    for root in roots {
        for library in unix_steam_libraries(root) {
            let game = library.join("steamapps/common/RimWorld");
            if game.is_dir()
                && (game.join("RimWorld").is_file()
                    || game.join("RimWorldLinux64").is_file()
                    || game.join("RimWorldLinux").is_file()
                    || game.join("RimWorld.exe").is_file()
                    || game.join("RimWorldWin64.exe").is_file()
                    || game.join("RimWorldWin.exe").is_file()
                    || has_valid_version_file(&game))
            {
                return Some((game, library));
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn linux_config_path(home: &Path, game: Option<(&Path, &Path)>) -> Option<PathBuf> {
    let native_config =
        home.join(".config/unity3d/Ludeon Studios/RimWorld by Ludeon Studios/Config");
    let config = match game {
        Some((game, _))
            if ["RimWorld", "RimWorldLinux64", "RimWorldLinux"]
                .iter()
                .any(|executable| game.join(executable).is_file()) =>
        {
            native_config
        }
        Some((game, library))
            if ["RimWorld.exe", "RimWorldWin64.exe", "RimWorldWin.exe"]
                .iter()
                .any(|executable| game.join(executable).is_file()) =>
        {
            library.join("steamapps/compatdata/294100/pfx/drive_c/users/steamuser/AppData/LocalLow/Ludeon Studios/RimWorld by Ludeon Studios/Config")
        }
        _ => native_config,
    };
    config.is_dir().then_some(config)
}

fn workshop_directory(library: &Path) -> Option<PathBuf> {
    let workshop = library.join("steamapps/workshop/content/294100");
    workshop.is_dir().then_some(workshop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock should be after the epoch")
            .as_nanos();
        std::env::temp_dir().join(format!("rimworld-paths-{name}-{stamp}"))
    }

    #[test]
    fn parses_rimworld_version_with_revision_suffix() {
        assert_eq!(
            parse_rimworld_version("\u{feff}1.7.2 rev573\n"),
            Some("1.7.2 rev573".to_string()),
        );
    }

    #[test]
    fn resolves_content_from_inside_bundle_before_split_parent() {
        let root = temp_path("bundle-layout");
        let bundle = root.join("RimWorld.app");
        let inside = bundle.join("Data");
        fs::create_dir_all(&inside).expect("bundle content should be created");
        fs::write(bundle.join("Version.txt"), "1.7.2\n").expect("bundle version should be written");
        fs::create_dir_all(root.join("Data")).expect("split content should be created");
        fs::write(root.join("Version.txt"), "1.6.1\n").expect("split version should be written");

        assert_eq!(resolve_game_content_path(&bundle), Some(bundle.clone()));
        fs::remove_dir_all(root).expect("fixture should be removed");
    }

    #[test]
    fn resolves_split_content_from_bundle_parent() {
        let root = temp_path("split-layout");
        let bundle = root.join("RimWorld.app");
        fs::create_dir_all(bundle.join("Contents")).expect("bundle should be created");
        fs::create_dir_all(root.join("Data")).expect("split content should be created");
        fs::write(root.join("Version.txt"), "1.7.2\n").expect("version should be written");

        assert_eq!(resolve_game_content_path(&bundle), Some(root.clone()));
        fs::remove_dir_all(root).expect("fixture should be removed");
    }

    #[test]
    fn does_not_resolve_a_missing_app_bundle_from_its_parent() {
        let root = temp_path("missing-app-parent");
        let missing_bundle = root.join("RimWorld.app");
        fs::create_dir_all(root.join("Data")).expect("parent content should be created");
        fs::write(root.join("Version.txt"), "1.7.2\n").expect("parent version should be written");

        assert_eq!(resolve_game_content_path(&missing_bundle), None);
        fs::remove_dir_all(root).expect("fixture should be removed");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn selects_linux_config_from_the_selected_game_build_and_library() {
        let root = temp_path("linux-config-selection");
        let home = root.join("home");
        let native_config =
            home.join(".config/unity3d/Ludeon Studios/RimWorld by Ludeon Studios/Config");
        let selected_library = root.join("selected-library");
        let other_library = root.join("other-library");
        let selected_proton_config = selected_library.join(
            "steamapps/compatdata/294100/pfx/drive_c/users/steamuser/AppData/LocalLow/Ludeon Studios/RimWorld by Ludeon Studios/Config",
        );
        let other_proton_config = other_library.join(
            "steamapps/compatdata/294100/pfx/drive_c/users/steamuser/AppData/LocalLow/Ludeon Studios/RimWorld by Ludeon Studios/Config",
        );
        let native_game = root.join("native-game");
        let proton_game = root.join("proton-game");
        fs::create_dir_all(&native_config).expect("native config should be created");
        fs::create_dir_all(&selected_proton_config)
            .expect("selected Proton config should be created");
        fs::create_dir_all(&other_proton_config).expect("other Proton config should be created");
        fs::create_dir_all(&native_game).expect("native game should be created");
        fs::create_dir_all(&proton_game).expect("Proton game should be created");
        fs::write(native_game.join("RimWorldLinux64"), b"game")
            .expect("native executable should be created");
        fs::write(proton_game.join("RimWorldWin64.exe"), b"game")
            .expect("Windows executable should be created");

        assert_eq!(
            linux_config_path(&home, Some((&native_game, &selected_library))),
            Some(native_config),
        );
        assert_eq!(
            linux_config_path(&home, Some((&proton_game, &selected_library))),
            Some(selected_proton_config.clone()),
        );
        fs::remove_dir_all(&selected_proton_config)
            .expect("selected Proton config should be removed");
        assert_eq!(
            linux_config_path(&home, Some((&proton_game, &selected_library))),
            None,
        );
        fs::remove_dir_all(root).expect("fixture should be removed");
    }

    #[test]
    fn version_detection_reads_version_next_to_app_bundle() {
        let root = temp_path("split-version");
        let bundle = root.join("RimWorld.app");
        fs::create_dir_all(bundle.join("Contents")).expect("bundle should be created");
        fs::create_dir_all(root.join("Data")).expect("content should be created");
        fs::write(root.join("Version.txt"), "1.7.2 rev5\n").expect("version should be written");

        assert_eq!(
            detect_rimworld_version(bundle.to_str().expect("path should be UTF-8"))
                .expect("version should be read"),
            Some("1.7.2 rev5".to_string()),
        );
        fs::remove_dir_all(root).expect("fixture should be removed");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn recognizes_rimworld_17_executable() {
        let root = temp_path("modern-executable");
        fs::create_dir_all(&root).expect("game directory should be created");
        fs::write(root.join("RimWorld.exe"), b"game").expect("executable should be created");

        assert!(is_windows_rimworld_installation(&root));
        fs::remove_dir_all(root).expect("fixture should be removed");
    }
    #[cfg(target_os = "windows")]
    #[test]
    fn finds_rimworld_in_a_secondary_steam_library() {
        let root = temp_path("steam-library");
        let library = root.join("SteamLibrary");
        let game = library.join("steamapps/common/RimWorld");
        fs::create_dir_all(&game).expect("game directory should be created");
        fs::write(game.join("RimWorld.exe"), b"game").expect("executable should be created");
        fs::create_dir_all(root.join("config")).expect("Steam config should be created");
        fs::write(
            root.join("config/libraryfolders.vdf"),
            format!(
                "\"libraryfolders\" {{\n\t\"1\" {{\n\t\t\"path\" \"{}\"\n\t}}\n}}",
                library.display()
            ),
        )
        .expect("library list should be written");

        assert_eq!(
            find_steam_game(std::slice::from_ref(&root)),
            Some((game, library))
        );
        fs::remove_dir_all(root).expect("fixture should be removed");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn parses_windows_steam_library_paths() {
        assert_eq!(
            parse_windows_library_paths("\"1\" {\n\t\"path\" \"D:/Steam\\\\Library\"\n}"),
            vec![PathBuf::from(r"D:\Steam\Library")],
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn parses_windows_steam_registry_path() {
        assert_eq!(
            parse_registry_install_path(
                "HKEY_LOCAL_MACHINE\\SOFTWARE\\Valve\\Steam\n    InstallPath    REG_SZ    D:/Games\\Steam\n",
            ),
            Some(PathBuf::from(r"D:\Games\Steam")),
        );
    }
}
