use std::path::Path;

use super::about_xml::parse_about_xml;
use super::{inventory, model::InstalledMod, sorting};
use crate::backend::paths::model::PathSettings;

pub(crate) fn delete_mod(
    settings: &PathSettings,
    entry: &InstalledMod,
    allow_missing: bool,
) -> Result<(), String> {
    let path = Path::new(&entry.path);
    let root = Path::new(match entry.source.as_str() {
        "local" => &settings.local_mods_path,
        "workshop" => &settings.workshop_path,
        _ => return Err("Only local and Workshop mods can be deleted.".into()),
    });
    if root.as_os_str().is_empty() || path.parent() != Some(root) {
        return Err("The mod is not directly inside its configured mod folder.".into());
    }
    let fail = |error| format!("Could not delete '{}': {error}", path.display());
    let canonical_root = root.canonicalize().map_err(fail)?;
    let canonical_path = match path.canonicalize() {
        Ok(path) => path,
        Err(error) if allow_missing && error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(());
        }
        Err(error) => return Err(fail(error)),
    };
    if canonical_path.parent() != Some(canonical_root.as_path())
        || canonical_path.file_name() != path.file_name()
        || crate::backend::paths::detection::resolve_game_content_path(Path::new(
            &settings.game_path,
        ))
        .and_then(|game| game.join("Data").canonicalize().ok())
        .as_deref()
            == Some(canonical_root.as_path())
    {
        return Err("The mod folder is redirected or contains official game content.".into());
    }
    let contents = std::fs::read_to_string(canonical_path.join("About/About.xml")).map_err(fail)?;
    if parse_about_xml(&contents).is_none_or(|about| about.package_id != entry.package_id) {
        return Err(
            "The mod folder changed since the last scan. Refresh the mod lists and try again."
                .into(),
        );
    }
    std::fs::remove_dir_all(canonical_path).map_err(fail)
}

pub(crate) fn list_installed_mods(
    config_dir: &Path,
    settings: &PathSettings,
    game_version: &str,
) -> Result<Vec<InstalledMod>, String> {
    inventory::list_installed_mods(config_dir, settings, game_version)
}

pub(crate) fn sort_active_mods(
    config_dir: &Path,
    settings: &PathSettings,
    game_version: &str,
    active_mods: Vec<String>,
) -> Result<Vec<String>, String> {
    sorting::sort_active_mods(config_dir, settings, game_version, active_mods)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn deletes_only_the_scanned_mod_directory() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Mods");
        let target = root.join("Example");
        let sibling = root.join("Other");
        for folder in [&target, &sibling] {
            fs::create_dir_all(folder.join("About")).unwrap();
            fs::write(
                folder.join("About/About.xml"),
                "<ModMetaData><name>Example</name><packageId>example.mod</packageId></ModMetaData>",
            )
            .unwrap();
        }
        let settings = PathSettings {
            local_mods_path: root.to_str().unwrap().into(),
            ..PathSettings::default()
        };
        let mut entry = inventory::collect_installed_mods(&settings)
            .unwrap()
            .remove(0);
        let outside = PathSettings {
            local_mods_path: temp.path().to_str().unwrap().into(),
            ..settings.clone()
        };
        assert!(delete_mod(&outside, &entry, false).is_err());
        entry.source = "game".into();
        assert!(delete_mod(&settings, &entry, false).is_err());
        entry.source = "local".into();
        fs::write(
            target.join("About/About.xml"),
            "<ModMetaData><name>Replacement</name><packageId>other.mod</packageId></ModMetaData>",
        )
        .unwrap();
        assert!(delete_mod(&settings, &entry, false).is_err());
        assert!(target.is_dir());
        fs::copy(
            sibling.join("About/About.xml"),
            target.join("About/About.xml"),
        )
        .unwrap();
        delete_mod(&settings, &entry, false).unwrap();
        assert!(!target.exists());
        assert!(sibling.is_dir());
        assert!(delete_mod(&settings, &entry, false).is_err());
        delete_mod(&settings, &entry, true).unwrap();
    }
}
