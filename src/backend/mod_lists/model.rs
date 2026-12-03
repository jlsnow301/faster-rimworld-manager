use serde::Deserialize;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ModListSourceFormat {
    ModsConfigXml,
    SavegameXml,
    SavedModListXml,
    RimSortJson,
    Text,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ParsedModList {
    pub(crate) package_ids: Vec<String>,
    pub(crate) game_version: Option<String>,
    pub(crate) known_expansions: Option<Vec<String>>,
    pub(crate) source_format: ModListSourceFormat,
    pub(crate) is_proposed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ConfigRevision {
    pub(crate) destination: std::path::PathBuf,
    pub(crate) resolved_destination: std::path::PathBuf,
    pub(crate) previous_contents: Option<Vec<u8>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SaveModListArgs {
    pub(crate) version: String,
    pub(crate) active_mods: Vec<String>,
    pub(crate) known_expansions: Vec<String>,
}
