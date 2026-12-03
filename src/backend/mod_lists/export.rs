use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub(crate) fn export_active_mod_list(
    output_path: PathBuf,
    active_mods: Vec<String>,
) -> Result<PathBuf, String> {
    match fs::symlink_metadata(&output_path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(format!(
                "Could not export active mod list {}: refusing to overwrite a symbolic link.",
                output_path.display()
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "Could not inspect active mod list export {}: {error}",
                output_path.display()
            ));
        }
    }
    let parent = output_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temporary_file = tempfile::NamedTempFile::new_in(parent)
        .map_err(|error| format!("Could not create temporary active mod list export: {error}"))?;
    temporary_file
        .write_all(active_mods.join("\n").as_bytes())
        .map_err(|error| format!("Could not write temporary active mod list export: {error}"))?;
    temporary_file
        .as_file()
        .sync_all()
        .map_err(|error| format!("Could not flush temporary active mod list export: {error}"))?;
    temporary_file.persist(&output_path).map_err(|error| {
        format!(
            "Could not export active mod list {}: {}",
            output_path.display(),
            error.error
        )
    })?;
    Ok(output_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_directory() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock should be after the epoch")
            .as_nanos();
        std::env::temp_dir().join(format!("active-mod-export-{nonce}"))
    }

    #[test]
    fn writes_active_package_ids_in_load_order() {
        let directory = unique_temp_directory();
        fs::create_dir_all(&directory).expect("fixture directory should be created");
        let path = directory.join("active-mods.txt");
        let package_ids = vec![
            "ludeon.rimworld".to_string(),
            "brrainz.harmony".to_string(),
            "sample.vehiclemod".to_string(),
        ];

        export_active_mod_list(path.clone(), package_ids)
            .expect("active mod list should be exported");

        let contents = fs::read_to_string(&path).expect("exported file should be readable");
        assert_eq!(
            contents,
            "ludeon.rimworld\nbrrainz.harmony\nsample.vehiclemod"
        );
        fs::remove_dir_all(directory).expect("fixture directory should be removed");
    }

    #[cfg(unix)]
    #[test]
    fn refuses_export_through_symlink_to_game_config() {
        use std::os::unix::fs::symlink;

        let directory = unique_temp_directory();
        fs::create_dir_all(&directory).expect("fixture directory should be created");
        let game_config = directory.join("ModsConfig.xml");
        let export_link = directory.join("active-mods.txt");
        let original = "<ModsConfigData><activeMods/></ModsConfigData>";
        fs::write(&game_config, original).expect("game config should be written");
        symlink(&game_config, &export_link).expect("export symlink should be created");

        assert!(export_active_mod_list(export_link.clone(), vec!["Core".to_string()]).is_err());
        assert_eq!(fs::read_to_string(&game_config).unwrap(), original);
        assert!(
            fs::symlink_metadata(export_link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        fs::remove_dir_all(directory).expect("fixture directory should be removed");
    }
}
