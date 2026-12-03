use std::path::PathBuf;

use super::{
    config, export,
    model::{ConfigRevision, ParsedModList, SaveModListArgs},
};

pub(crate) fn load_startup_mod_list(
    config_folder: &str,
) -> Result<Option<(ConfigRevision, ParsedModList)>, String> {
    config::load_startup_mod_list(config_folder)
}

pub(crate) fn save_mod_list(
    revision: &ConfigRevision,
    args: &SaveModListArgs,
) -> Result<ConfigRevision, String> {
    config::save_mod_list(revision, args)
}

pub(crate) fn export_active_mod_list(
    path: PathBuf,
    active_mods: Vec<String>,
) -> Result<PathBuf, String> {
    export::export_active_mod_list(path, active_mods)
}
