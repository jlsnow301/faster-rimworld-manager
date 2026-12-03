use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::import::{is_xml_representable, parse_xml_mod_list};
use super::model::{ConfigRevision, ModListSourceFormat, ParsedModList, SaveModListArgs};

pub(crate) fn load_startup_mod_list(
    config_folder: &str,
) -> Result<Option<(ConfigRevision, ParsedModList)>, String> {
    if config_folder.trim().is_empty() {
        return Ok(None);
    }
    let config_directory = Path::new(config_folder);
    if !config_directory.is_dir() {
        return Ok(None);
    }

    let destination = config_directory.join("ModsConfig.xml");
    let (resolved_destination, previous_contents) = read_revision_contents(&destination)?;
    let parsed = match previous_contents.as_deref() {
        Some(contents) => {
            let contents = std::str::from_utf8(contents).map_err(|error| {
                format!(
                    "Could not decode ModsConfig.xml at {}: {error}",
                    destination.display()
                )
            })?;
            let parsed =
                parse_xml_mod_list(contents.trim_start_matches('\u{feff}')).map_err(|error| {
                    format!(
                        "Could not validate ModsConfig.xml at {}: {error}",
                        destination.display()
                    )
                })?;
            if parsed.source_format != ModListSourceFormat::ModsConfigXml {
                return Err(format!(
                    "Could not validate ModsConfig.xml at {}: expected a ModsConfigData root element.",
                    destination.display()
                ));
            }
            parsed
        }
        None => ParsedModList {
            package_ids: vec!["Ludeon.RimWorld".to_string()],
            game_version: None,
            known_expansions: None,
            source_format: ModListSourceFormat::ModsConfigXml,
            is_proposed: true,
        },
    };
    let revision = ConfigRevision {
        destination,
        resolved_destination,
        previous_contents,
    };
    Ok(Some((revision, parsed)))
}

fn read_revision_contents(path: &Path) -> Result<(PathBuf, Option<Vec<u8>>), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => {
            let resolved = fs::canonicalize(path).map_err(|error| {
                format!(
                    "Could not resolve ModsConfig.xml at {}: {error}",
                    path.display()
                )
            })?;
            let contents = fs::read(&resolved).map_err(|error| {
                format!(
                    "Could not read ModsConfig.xml at {}: {error}",
                    path.display()
                )
            })?;
            Ok((resolved, Some(contents)))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let parent = path.parent().ok_or_else(|| {
                format!("Could not resolve ModsConfig.xml at {}.", path.display())
            })?;
            let resolved_parent = fs::canonicalize(parent).map_err(|error| {
                format!(
                    "Could not resolve ModsConfig.xml at {}: {error}",
                    path.display()
                )
            })?;
            let file_name = path.file_name().ok_or_else(|| {
                format!("Could not resolve ModsConfig.xml at {}.", path.display())
            })?;
            Ok((resolved_parent.join(file_name), None))
        }
        Err(error) => Err(format!(
            "Could not inspect ModsConfig.xml at {}: {error}",
            path.display()
        )),
    }
}

pub(crate) fn save_mod_list(
    revision: &ConfigRevision,
    args: &SaveModListArgs,
) -> Result<ConfigRevision, String> {
    validate_save_args(args)?;
    let contents = serialize_mods_config(args);
    let expected_permissions = verify_revision(revision)?;
    let parent = revision.resolved_destination.parent().ok_or_else(|| {
        format!(
            "Could not resolve ModsConfig.xml at {}.",
            revision.destination.display()
        )
    })?;
    let mut temporary_file = tempfile::NamedTempFile::new_in(parent)
        .map_err(|error| format!("Could not create temporary ModsConfig.xml: {error}"))?;
    temporary_file
        .write_all(contents.as_bytes())
        .map_err(|error| format!("Could not write temporary ModsConfig.xml: {error}"))?;
    if let Some(permissions) = expected_permissions {
        temporary_file
            .as_file()
            .set_permissions(permissions)
            .map_err(|error| format!("Could not preserve ModsConfig.xml permissions: {error}"))?;
    }
    temporary_file
        .as_file()
        .sync_all()
        .map_err(|error| format!("Could not flush temporary ModsConfig.xml: {error}"))?;

    verify_revision(revision)?;
    if revision.previous_contents.is_some() {
        temporary_file
            .persist(&revision.resolved_destination)
            .map_err(|error| {
                format!(
                    "Could not save {}: {}",
                    revision.destination.display(),
                    error.error
                )
            })?;
    } else {
        temporary_file
            .persist_noclobber(&revision.resolved_destination)
            .map_err(|error| {
                format!(
                    "Could not save {}: {}",
                    revision.destination.display(),
                    error.error
                )
            })?;
    }
    Ok(ConfigRevision {
        destination: revision.destination.clone(),
        resolved_destination: revision.resolved_destination.clone(),
        previous_contents: Some(contents.into_bytes()),
    })
}

fn verify_revision(revision: &ConfigRevision) -> Result<Option<fs::Permissions>, String> {
    let current_resolution = match fs::symlink_metadata(&revision.destination) {
        Ok(_) => fs::canonicalize(&revision.destination)
            .map_err(|error| format!("ModsConfig.xml destination changed: {error}"))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let (resolved, _) = read_revision_contents(&revision.destination).map_err(|_| {
                "ModsConfig.xml destination changed since it was loaded.".to_string()
            })?;
            resolved
        }
        Err(error) => {
            return Err(format!(
                "Could not inspect ModsConfig.xml destination: {error}"
            ));
        }
    };
    if current_resolution != revision.resolved_destination {
        return Err("ModsConfig.xml destination changed since it was loaded.".to_string());
    }

    let current_contents = match fs::read(&revision.destination) {
        Ok(contents) => Some(contents),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(format!(
                "Could not read ModsConfig.xml before saving: {error}"
            ));
        }
    };
    if current_contents.as_deref() != revision.previous_contents.as_deref() {
        return Err(
            "ModsConfig.xml changed since it was loaded; reload before saving.".to_string(),
        );
    }
    match current_contents {
        Some(_) => fs::metadata(&revision.resolved_destination)
            .map(|metadata| Some(metadata.permissions()))
            .map_err(|error| format!("Could not inspect ModsConfig.xml permissions: {error}")),
        None => Ok(None),
    }
}

fn validate_save_args(args: &SaveModListArgs) -> Result<(), String> {
    if !is_xml_representable(&args.version) {
        return Err(
            "Mod-list version contains characters that cannot be represented in XML.".to_string(),
        );
    }
    for package_id in &args.active_mods {
        validate_package_id(package_id)?;
    }
    for expansion in &args.known_expansions {
        validate_package_id(expansion)?;
    }
    Ok(())
}

fn validate_package_id(id: &str) -> Result<(), String> {
    if id.trim().is_empty() || !is_xml_representable(id) {
        return Err("Mod-list IDs must be nonblank and XML-representable.".to_string());
    }
    Ok(())
}

fn serialize_mods_config(args: &SaveModListArgs) -> String {
    let mut xml =
        String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<ModsConfigData>\n  <version>");
    xml.push_str(&quick_xml::escape::escape(&args.version));
    xml.push_str("</version>\n  <activeMods>");
    for package_id in &args.active_mods {
        xml.push_str("\n    <li>");
        xml.push_str(&quick_xml::escape::escape(package_id));
        xml.push_str("</li>");
    }
    xml.push_str("\n  </activeMods>\n  <knownExpansions>");
    for expansion in &args.known_expansions {
        xml.push_str("\n    <li>");
        xml.push_str(&quick_xml::escape::escape(expansion));
        xml.push_str("</li>");
    }
    xml.push_str("\n  </knownExpansions>\n</ModsConfigData>");
    xml
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_directory(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock should be after the epoch")
            .as_nanos();
        std::env::temp_dir().join(format!("mod-list-config-{name}-{nonce}"))
    }

    fn args() -> SaveModListArgs {
        SaveModListArgs {
            version: "1.7".to_string(),
            active_mods: vec!["Ludeon.RimWorld".to_string()],
            known_expansions: Vec::new(),
        }
    }

    #[test]
    fn proposes_core_and_absent_revision_for_missing_config() {
        let root = unique_temp_directory("missing-config");
        fs::create_dir_all(&root).expect("config folder should be created");

        let (revision, parsed) =
            load_startup_mod_list(root.to_str().expect("path should be UTF-8"))
                .expect("missing config should load")
                .expect("existing config folder should produce a list");

        assert_eq!(parsed.package_ids, ["Ludeon.RimWorld"]);
        assert!(parsed.is_proposed);
        assert_eq!(revision.previous_contents, None);
        fs::remove_dir_all(root).expect("fixture directory should be removed");
    }

    #[test]
    fn rejects_non_config_xml_root_for_live_config() {
        let root = unique_temp_directory("wrong-root");
        fs::create_dir_all(&root).expect("config folder should be created");
        fs::write(
            root.join("ModsConfig.xml"),
            "<savedModList><meta><modIds><li>Core</li></modIds></meta></savedModList>",
        )
        .expect("fixture XML should be written");

        assert!(load_startup_mod_list(root.to_str().expect("path should be UTF-8")).is_err());
        fs::remove_dir_all(root).expect("fixture directory should be removed");
    }

    #[test]
    fn rejects_stale_file_generation_without_overwriting_external_change() {
        let root = unique_temp_directory("stale-config");
        fs::create_dir_all(&root).expect("config folder should be created");
        let destination = root.join("ModsConfig.xml");
        fs::write(
            &destination,
            "<ModsConfigData><activeMods/></ModsConfigData>",
        )
        .expect("fixture XML should be written");
        let (revision, _) = load_startup_mod_list(root.to_str().expect("path should be UTF-8"))
            .expect("config should load")
            .expect("existing folder should produce a list");
        fs::write(&destination, "externally changed")
            .expect("external modification should be written");

        assert!(save_mod_list(&revision, &args()).is_err());
        assert_eq!(
            fs::read_to_string(&destination).unwrap(),
            "externally changed"
        );
        fs::remove_dir_all(root).expect("fixture directory should be removed");
    }

    #[test]
    fn refuses_new_file_collision_after_startup_load() {
        let root = unique_temp_directory("new-file-collision");
        fs::create_dir_all(&root).expect("config folder should be created");
        let (revision, _) = load_startup_mod_list(root.to_str().expect("path should be UTF-8"))
            .expect("missing config should load")
            .expect("existing folder should produce a list");
        let destination = root.join("ModsConfig.xml");
        fs::write(&destination, "created elsewhere").expect("colliding file should be written");

        assert!(save_mod_list(&revision, &args()).is_err());
        assert_eq!(
            fs::read_to_string(destination).unwrap(),
            "created elsewhere"
        );
        fs::remove_dir_all(root).expect("fixture directory should be removed");
    }

    #[cfg(unix)]
    #[test]
    fn saves_through_existing_symlink_and_preserves_link_and_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let root = unique_temp_directory("symlink-config");
        fs::create_dir_all(&root).expect("config folder should be created");
        let target = root.join("real-config.xml");
        let link = root.join("ModsConfig.xml");
        fs::write(&target, "<ModsConfigData><activeMods/></ModsConfigData>")
            .expect("target config should be written");
        fs::set_permissions(&target, fs::Permissions::from_mode(0o640))
            .expect("target permissions should be set");
        symlink(&target, &link).expect("config symlink should be created");
        let (revision, _) = load_startup_mod_list(root.to_str().expect("path should be UTF-8"))
            .expect("symlink config should load")
            .expect("existing folder should produce a list");

        let saved_revision = save_mod_list(&revision, &args()).expect("symlink target should save");

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert!(saved_revision.previous_contents.is_some());
        assert!(parse_xml_mod_list(&fs::read_to_string(&target).unwrap()).is_ok());
        fs::remove_dir_all(root).expect("fixture directory should be removed");
    }

    #[cfg(unix)]
    #[test]
    fn rejects_retargeted_config_symlink() {
        use std::os::unix::fs::symlink;

        let root = unique_temp_directory("retargeted-symlink");
        fs::create_dir_all(&root).expect("config folder should be created");
        let first = root.join("first.xml");
        let second = root.join("second.xml");
        let link = root.join("ModsConfig.xml");
        let original = "<ModsConfigData><activeMods/></ModsConfigData>";
        fs::write(&first, original).expect("first config should be written");
        fs::write(&second, original).expect("second config should be written");
        symlink(&first, &link).expect("config symlink should be created");
        let (revision, _) = load_startup_mod_list(root.to_str().expect("path should be UTF-8"))
            .expect("symlink config should load")
            .expect("existing folder should produce a list");
        fs::remove_file(&link).expect("old symlink should be removed");
        symlink(&second, &link).expect("retargeted symlink should be created");

        assert!(save_mod_list(&revision, &args()).is_err());
        assert_eq!(fs::read_to_string(&second).unwrap(), original);
        fs::remove_dir_all(root).expect("fixture directory should be removed");
    }
    #[test]
    fn save_preserves_order_and_returns_persisted_generation() {
        let root = unique_temp_directory("save-mod-list");
        fs::create_dir_all(&root).expect("config folder should be created");
        let (revision, _) = load_startup_mod_list(root.to_str().expect("path should be UTF-8"))
            .expect("missing config should load")
            .expect("existing folder should produce a list");
        let args = SaveModListArgs {
            version: "1.7&test".to_string(),
            active_mods: vec!["Ludeon.RimWorld".to_string(), "Author.Mod&Name".to_string()],
            known_expansions: vec!["Ludeon.RimWorld".to_string()],
        };

        let saved_revision = save_mod_list(&revision, &args).expect("mod list should save");
        let saved =
            fs::read_to_string(&saved_revision.destination).expect("saved config should read");
        let parsed = parse_xml_mod_list(&saved).expect("saved XML should parse");

        assert_eq!(parsed.package_ids, args.active_mods);
        assert_eq!(parsed.game_version.as_deref(), Some("1.7&test"));
        assert_eq!(
            saved_revision.previous_contents.as_deref(),
            Some(saved.as_bytes())
        );
        fs::remove_dir_all(root).expect("fixture directory should be removed");
    }
}
