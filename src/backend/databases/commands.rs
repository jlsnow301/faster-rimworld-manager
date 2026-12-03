use std::path::Path;

use super::{
    model::{DatabaseDownloadResult, DatabaseFileStatus, DatabaseKind},
    service,
};

pub(crate) async fn download_database(
    config_dir: &Path,
    database: DatabaseKind,
    game_version: String,
) -> Result<DatabaseDownloadResult, String> {
    service::download_database(config_dir, database, game_version).await
}

pub(crate) fn list_database_statuses(config_dir: &Path) -> Result<Vec<DatabaseFileStatus>, String> {
    service::list_database_statuses(config_dir)
}
