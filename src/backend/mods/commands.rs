use std::path::Path;

use super::{inventory, model::InstalledMod, sorting};
use crate::backend::paths::model::PathSettings;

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
