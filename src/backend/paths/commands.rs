use std::path::Path;

use super::{
    detection,
    model::{DetectedPaths, PathSettings},
    settings,
};

pub(crate) fn load_path_settings(config_dir: &Path) -> Result<PathSettings, String> {
    settings::load_path_settings_for_app(config_dir)
}

pub(crate) fn save_path_settings(
    config_dir: &Path,
    path_settings: &PathSettings,
) -> Result<(), String> {
    settings::save_path_settings(config_dir, path_settings)
}

pub(crate) fn detect_rimworld_paths() -> Result<DetectedPaths, String> {
    detection::detect_rimworld_paths()
}

pub(crate) fn detect_rimworld_version(game_path: &str) -> Result<Option<String>, String> {
    detection::detect_rimworld_version(game_path)
}
