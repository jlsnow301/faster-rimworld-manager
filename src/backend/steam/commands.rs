use std::collections::HashSet;

pub(crate) use super::updates::{check_outdated_mods, check_workshop_mod};
use super::{api_key, model::SteamModPreview, preview};

pub(crate) async fn fetch_steam_mod_details(
    published_file_id: String,
) -> Result<Option<SteamModPreview>, String> {
    preview::fetch_steam_mod_details(published_file_id).await
}

pub(crate) fn save_steam_api_key(api_key: String) -> Result<(), String> {
    api_key::save_steam_api_key(api_key)
}

pub(crate) fn remove_steam_api_key() -> Result<(), String> {
    api_key::remove_steam_api_key()
}

pub(crate) fn steam_api_key_configured() -> Result<bool, String> {
    api_key::steam_api_key_configured()
}

pub(crate) async fn test_steam_api_connection() -> Result<(), String> {
    api_key::test_steam_api_connection().await
}

pub(crate) fn workshop_download_urls<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen_ids = HashSet::new();
    let mut urls = Vec::new();

    for raw_id in ids {
        let id = raw_id.trim();
        if id.parse::<u64>().is_ok_and(|numeric_id| numeric_id > 0)
            && !id.is_empty()
            && id.bytes().all(|byte| byte.is_ascii_digit())
            && seen_ids.insert(id)
        {
            urls.push(format!("steam://workshop_download_item/294100/{id}"));
        }
    }

    urls
}

#[cfg(test)]
mod tests {
    use super::workshop_download_urls;

    #[test]
    fn validates_and_deduplicates_workshop_download_urls() {
        let urls = workshop_download_urls(
            ["123", " 123 ", "0", "abc", "18446744073709551616", "456"]
                .iter()
                .copied(),
        );

        assert_eq!(
            urls,
            vec![
                "steam://workshop_download_item/294100/123".to_string(),
                "steam://workshop_download_item/294100/456".to_string()
            ]
        );
    }
}
