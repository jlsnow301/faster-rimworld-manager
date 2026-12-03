use std::fs;
use std::path::Path;

use quick_xml::Reader;
use quick_xml::events::Event;
use serde_json::Value;

use super::model::{ModListSourceFormat, ParsedModList};

pub(crate) fn parse_mod_list_file(path: &Path) -> Result<ParsedModList, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("Could not read mod list {}: {error}", path.display()))?;
    let contents = contents.trim_start_matches('\u{feff}').trim();
    if contents.starts_with('{') {
        return parse_json_mod_list(contents);
    }
    if contents.starts_with('<') {
        return parse_xml_mod_list(contents);
    }
    let is_text = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("txt"));
    if is_text {
        return parse_text_mod_list(contents);
    }
    Err(
        "Unrecognized mod-list format. Expected RimWorld XML, RimSort JSON, or a text list."
            .to_string(),
    )
}

fn parse_text_mod_list(contents: &str) -> Result<ParsedModList, String> {
    Ok(ParsedModList {
        package_ids: contents
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect(),
        game_version: None,
        known_expansions: None,
        source_format: ModListSourceFormat::Text,
        is_proposed: false,
    })
}

fn parse_json_mod_list(contents: &str) -> Result<ParsedModList, String> {
    let data: Value = serde_json::from_str(contents)
        .map_err(|error| format!("Invalid JSON mod list: {error}"))?;
    let object = data
        .as_object()
        .ok_or_else(|| "JSON mod list must be an object.".to_string())?;
    let config = match object.get("ModsConfigData") {
        Some(config) => config
            .as_object()
            .ok_or_else(|| "JSON 'ModsConfigData' must be an object.".to_string())?,
        None => object,
    };
    let active = config
        .get("activeMods")
        .ok_or_else(|| "JSON mod list must contain 'activeMods'.".to_string())?;
    let package_ids = json_string_list(active)?;
    let known_expansions = config
        .get("knownExpansions")
        .map(json_string_list)
        .transpose()?;
    let game_version = config
        .get("version")
        .map(|value| match value {
            Value::String(value) => Ok(value.clone()),
            Value::Number(value) => Ok(value.to_string()),
            _ => Err("JSON mod-list version must be a string or number.".to_string()),
        })
        .transpose()?;
    Ok(ParsedModList {
        package_ids,
        game_version,
        known_expansions,
        source_format: ModListSourceFormat::RimSortJson,
        is_proposed: false,
    })
}

fn json_string_list(value: &Value) -> Result<Vec<String>, String> {
    let values = match value {
        Value::Array(values) => values,
        Value::Object(object) if object.len() == 1 => object
            .get("li")
            .and_then(Value::as_array)
            .ok_or_else(|| "JSON mod-list object must contain a 'li' array.".to_string())?,
        Value::Object(_) => {
            return Err("JSON mod-list object must contain only a 'li' array.".to_string());
        }
        _ => return Err("JSON mod-list entries must be arrays of strings.".to_string()),
    };
    values
        .iter()
        .map(|value| {
            let id = value
                .as_str()
                .ok_or_else(|| "Mod-list entries must be strings.".to_string())?;
            validate_package_id(id)?;
            Ok(id.to_string())
        })
        .collect()
}

fn validate_package_id(id: &str) -> Result<(), String> {
    if id.trim().is_empty() || !is_xml_representable(id) {
        return Err("Mod-list IDs must be nonblank and XML-representable.".to_string());
    }
    Ok(())
}

pub(super) fn is_xml_representable(value: &str) -> bool {
    value.chars().all(|character| {
        matches!(character as u32, 0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF)
    })
}

pub(super) fn parse_xml_mod_list(contents: &str) -> Result<ParsedModList, String> {
    let mut reader = Reader::from_str(contents);
    let mut stack: Vec<String> = Vec::new();
    let mut root = None;
    let mut root_closed = false;
    let mut active_count = 0usize;
    let mut known_expansions_present = false;
    let mut item_kind = None;
    let mut item_value = String::new();
    let mut version_value = String::new();
    let mut in_version = false;
    let mut active_mods = Vec::new();
    let mut known_expansions = Vec::new();
    let mut saved_mod_ids = Vec::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                if stack.is_empty() {
                    if root.is_some() || root_closed {
                        return Err("XML mod list must contain one root element.".to_string());
                    }
                    root = Some(element.name().as_ref().to_owned());
                }
                let tag = element.name().as_ref().to_owned();
                if item_kind.is_some() {
                    return Err("Mod-list entries cannot contain nested XML elements.".to_string());
                }
                let parent = stack.last().map(String::as_str);
                let root_name = root.as_deref().unwrap_or_default();
                let is_config = root_name.eq_ignore_ascii_case("ModsConfigData");
                if is_config
                    && tag.eq_ignore_ascii_case("activeMods")
                    && !parent.is_some_and(|value| value.eq_ignore_ascii_case("ModsConfigData"))
                {
                    return Err("activeMods must be a direct child of ModsConfigData.".to_string());
                }
                if is_config
                    && parent.is_some_and(|value| value.eq_ignore_ascii_case("ModsConfigData"))
                {
                    if tag.eq_ignore_ascii_case("activeMods") {
                        active_count += 1;
                    } else if tag.eq_ignore_ascii_case("knownExpansions") {
                        known_expansions_present = true;
                    } else if tag.eq_ignore_ascii_case("version") {
                        in_version = true;
                    }
                }
                if is_config && parent.is_some_and(|value| value.eq_ignore_ascii_case("activeMods"))
                {
                    if !tag.eq_ignore_ascii_case("li") {
                        return Err("activeMods contains an invalid entry.".to_string());
                    }
                    item_kind = Some(0);
                    item_value.clear();
                } else if is_config
                    && parent.is_some_and(|value| value.eq_ignore_ascii_case("knownExpansions"))
                {
                    if !tag.eq_ignore_ascii_case("li") {
                        return Err("knownExpansions contains an invalid entry.".to_string());
                    }
                    item_kind = Some(1);
                    item_value.clear();
                } else if (root_name.eq_ignore_ascii_case("savegame")
                    || root_name.eq_ignore_ascii_case("savedModList"))
                    && stack.len() == 3
                    && stack[1].eq_ignore_ascii_case("meta")
                    && stack[2].eq_ignore_ascii_case("modIds")
                    && tag.eq_ignore_ascii_case("li")
                {
                    item_kind = Some(2);
                    item_value.clear();
                }
                stack.push(tag);
            }
            Ok(Event::Empty(element)) => {
                let tag = element.name();
                let tag = tag.as_ref();
                if item_kind.is_some() {
                    return Err("Mod-list entries cannot contain nested XML elements.".to_string());
                }
                if stack.is_empty() {
                    if root.is_some() || root_closed {
                        return Err("XML mod list must contain one root element.".to_string());
                    }
                    root = Some(tag.to_owned());
                    root_closed = true;
                } else if root
                    .as_deref()
                    .is_some_and(|value| value.eq_ignore_ascii_case("ModsConfigData"))
                {
                    let parent = stack.last().map(String::as_str).unwrap_or_default();
                    if tag.eq_ignore_ascii_case("activeMods")
                        && !parent.eq_ignore_ascii_case("ModsConfigData")
                    {
                        return Err(
                            "activeMods must be a direct child of ModsConfigData.".to_string()
                        );
                    }
                    if parent.eq_ignore_ascii_case("ModsConfigData")
                        && tag.eq_ignore_ascii_case("activeMods")
                    {
                        active_count += 1;
                    } else if parent.eq_ignore_ascii_case("ModsConfigData")
                        && tag.eq_ignore_ascii_case("knownExpansions")
                    {
                        known_expansions_present = true;
                    } else if parent.eq_ignore_ascii_case("activeMods") {
                        if !tag.eq_ignore_ascii_case("li") {
                            return Err("activeMods contains an invalid entry.".to_string());
                        }
                        return Err("Mod-list entries cannot be empty.".to_string());
                    } else if parent.eq_ignore_ascii_case("knownExpansions") {
                        if !tag.eq_ignore_ascii_case("li") {
                            return Err("knownExpansions contains an invalid entry.".to_string());
                        }
                        return Err("Mod-list entries cannot be empty.".to_string());
                    }
                } else if (root.as_deref().is_some_and(|value| {
                    value.eq_ignore_ascii_case("savegame")
                        || value.eq_ignore_ascii_case("savedModList")
                })) && tag.eq_ignore_ascii_case("li")
                    && stack.len() == 3
                    && stack[1].eq_ignore_ascii_case("meta")
                    && stack[2].eq_ignore_ascii_case("modIds")
                {
                    return Err("Mod-list entries cannot be empty.".to_string());
                }
            }
            Ok(Event::Text(text)) => {
                let text = quick_xml::escape::unescape(text.as_ref())
                    .map_err(|error| format!("Invalid XML text: {error}"))?;
                if item_kind.is_some() {
                    item_value.push_str(&text);
                } else if in_version {
                    version_value.push_str(&text);
                } else if (stack.len() == 1
                    || stack
                        .last()
                        .is_some_and(|tag| tag.eq_ignore_ascii_case("activeMods")))
                    && !text.trim().is_empty()
                {
                    return Err("XML mod-list structure contains unexpected text.".to_string());
                } else if stack
                    .last()
                    .is_some_and(|tag| tag.eq_ignore_ascii_case("knownExpansions"))
                    && !text.trim().is_empty()
                {
                    return Err("knownExpansions contains unexpected text.".to_string());
                }
            }
            Ok(Event::GeneralRef(reference)) => {
                let entity = format!("&{};", reference.as_ref());
                let text = quick_xml::escape::unescape(&entity)
                    .map_err(|error| format!("Invalid XML entity: {error}"))?;
                if item_kind.is_some() {
                    item_value.push_str(&text);
                } else if in_version {
                    version_value.push_str(&text);
                } else if (stack.len() == 1
                    || stack
                        .last()
                        .is_some_and(|tag| tag.eq_ignore_ascii_case("activeMods")))
                    && !text.trim().is_empty()
                {
                    return Err("XML mod-list structure contains unexpected text.".to_string());
                } else if stack
                    .last()
                    .is_some_and(|tag| tag.eq_ignore_ascii_case("knownExpansions"))
                    && !text.trim().is_empty()
                {
                    return Err("knownExpansions contains unexpected text.".to_string());
                }
            }
            Ok(Event::CData(text)) => {
                let text = text.as_ref();
                if item_kind.is_some() {
                    item_value.push_str(text);
                } else if in_version {
                    version_value.push_str(text);
                } else if (stack.len() == 1
                    || stack
                        .last()
                        .is_some_and(|tag| tag.eq_ignore_ascii_case("activeMods")))
                    && !text.trim().is_empty()
                {
                    return Err("XML mod-list structure contains unexpected text.".to_string());
                } else if stack
                    .last()
                    .is_some_and(|tag| tag.eq_ignore_ascii_case("knownExpansions"))
                    && !text.trim().is_empty()
                {
                    return Err("knownExpansions contains unexpected text.".to_string());
                }
            }
            Ok(Event::End(element)) => {
                let name = element.name();
                let tag = name.as_ref();
                if !stack
                    .last()
                    .is_some_and(|opened| opened.eq_ignore_ascii_case(tag))
                {
                    return Err("XML mod-list elements are improperly nested.".to_string());
                }
                if tag.eq_ignore_ascii_case("li")
                    && let Some(kind) = item_kind.take()
                {
                    let value = item_value.trim();
                    validate_package_id(value)?;
                    match kind {
                        0 => active_mods.push(value.to_string()),
                        1 => known_expansions.push(value.to_string()),
                        _ => saved_mod_ids.push(value.to_string()),
                    }
                }
                if tag.eq_ignore_ascii_case("version") {
                    in_version = false;
                }
                let is_root = stack.len() == 1;
                let _ = stack.pop();
                if is_root {
                    root_closed = true;
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(error) => return Err(format!("Invalid XML mod list: {error}")),
        }
    }

    if !stack.is_empty() || !root_closed {
        return Err("XML mod list is incomplete.".to_string());
    }
    let root = root.unwrap_or_default();
    let (package_ids, source_format) = if root.eq_ignore_ascii_case("ModsConfigData") {
        if active_count != 1 {
            return Err("ModsConfigData must contain exactly one activeMods list.".to_string());
        }
        (active_mods, ModListSourceFormat::ModsConfigXml)
    } else if root.eq_ignore_ascii_case("savegame") {
        (saved_mod_ids, ModListSourceFormat::SavegameXml)
    } else if root.eq_ignore_ascii_case("savedModList") {
        (saved_mod_ids, ModListSourceFormat::SavedModListXml)
    } else {
        return Err("XML mod list has an unsupported root element.".to_string());
    };
    Ok(ParsedModList {
        package_ids,
        game_version: (!version_value.trim().is_empty()).then(|| version_value.trim().to_string()),
        known_expansions: (source_format == ModListSourceFormat::ModsConfigXml)
            .then_some(known_expansions)
            .filter(|_| known_expansions_present),
        source_format,
        is_proposed: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_game_mods_config_with_version_and_expansions() {
        let parsed = parse_xml_mod_list(
            "<ModsConfigData><version>1.7.2</version><activeMods><li>Core</li><li>Author.Mod</li></activeMods><knownExpansions><li>Ludeon.RimWorld.Royalty</li></knownExpansions></ModsConfigData>",
        )
        .expect("game XML should parse");

        assert_eq!(parsed.package_ids, ["Core", "Author.Mod"]);
        assert_eq!(parsed.game_version.as_deref(), Some("1.7.2"));
        assert_eq!(
            parsed.known_expansions,
            Some(vec!["Ludeon.RimWorld.Royalty".to_string()])
        );
    }

    #[test]
    fn parses_rimsort_json_and_plain_text_exports() {
        let json = parse_json_mod_list(
            r#"{"ModsConfigData":{"version":"1.6","activeMods":{"li":["Core","author.mod"]},"knownExpansions":{"li":[]}}}"#,
        )
        .expect("RimSort JSON should parse");
        let text = parse_text_mod_list("Core\nauthor.mod\n").expect("text list should parse");

        assert_eq!(json.package_ids, ["Core", "author.mod"]);
        assert_eq!(text.package_ids, ["Core", "author.mod"]);
    }

    #[test]
    fn rejects_malformed_and_non_config_xml_without_active_mods() {
        assert!(parse_xml_mod_list("<ModsConfigData><activeMods>").is_err());
        assert!(parse_xml_mod_list("<ModsConfigData/>").is_err());
    }

    #[test]
    fn rejects_invalid_active_mod_xml_structure() {
        for xml in [
            "<ModsConfigData><activeMods><![CDATA[unexpected]]></activeMods></ModsConfigData>",
            "<ModsConfigData><activeMods>&#65;</activeMods></ModsConfigData>",
            "<ModsConfigData>unexpected<activeMods/></ModsConfigData>",
            "<ModsConfigData><activeMods><li><Empty/></li></activeMods></ModsConfigData>",
            "<x:ModsConfigData xmlns:x=\"urn:other\"><activeMods/></x:ModsConfigData>",
            "<ModsConfigData><![CDATA[unexpected]]><activeMods/></ModsConfigData>",
            "<ModsConfigData>&#65;<activeMods/></ModsConfigData>",
        ] {
            assert!(
                parse_xml_mod_list(xml).is_err(),
                "accepted invalid XML: {xml}"
            );
        }
    }

    #[test]
    fn distinguishes_absent_expansions_and_rejects_unexpected_json_shapes() {
        let xml = parse_xml_mod_list("<ModsConfigData><activeMods/></ModsConfigData>")
            .expect("config without expansions should parse");
        assert_eq!(xml.known_expansions, None);

        for json in [
            r#"{"activeMods":null}"#,
            r#"{"activeMods":{"li":"Core"}}"#,
            r#"{"activeMods":["   "]}"#,
            r#"{"activeMods":["\u0001"]}"#,
            r#"{"ModsConfigData":[]}"#,
        ] {
            assert!(
                parse_json_mod_list(json).is_err(),
                "accepted invalid JSON: {json}"
            );
        }
    }
    #[test]
    fn reads_exported_text_lists_from_files() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock should be after the epoch")
            .as_nanos();
        let directory = std::env::temp_dir().join(format!("mod-list-text-import-{nonce}"));
        fs::create_dir_all(&directory).expect("fixture directory should be created");
        let path = directory.join("active-mods.txt");
        fs::write(&path, "Core\nauthor.mod\n").expect("text list should be written");

        let parsed = parse_mod_list_file(&path).expect("text list should parse");

        assert_eq!(parsed.package_ids, ["Core", "author.mod"]);
        fs::remove_dir_all(directory).expect("fixture directory should be removed");
    }
}
