use std::collections::{HashMap, HashSet};

use crate::backend::mods::{
    inventory::RIMWORLD_GAME_CONTENT_NAMES,
    model::{InstalledMod, normalized_package_id as normalize_package_id},
};

use super::{CollectionItem, ItemDetails};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Comparison {
    pub(crate) items: Vec<ComparedItem>,
    pub(crate) local_extras: Vec<LocalExtra>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComparedItem {
    pub(crate) id: u64,
    pub(crate) title: String,
    pub(crate) sources: Vec<u64>,
    pub(crate) status: ComparedStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ComparedStatus {
    Active { package_id: String },
    InstalledInactive { package_id: String },
    Missing,
    Ambiguous,
    Unavailable { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LocalExtra {
    pub(crate) package_id: Option<String>,
    pub(crate) normalized_package_id: Option<String>,
    pub(crate) mod_names: Vec<String>,
    pub(crate) workshop_ids: Vec<u64>,
    pub(crate) active: bool,
    pub(crate) inactive: bool,
    pub(crate) unverifiable_identity: bool,
}

pub(crate) fn compare_items(
    items: &[CollectionItem],
    installed: &[InstalledMod],
    active_draft: &[String],
) -> Vec<ComparedItem> {
    compare_item_statuses(items, installed, &active_packages(active_draft))
}

fn active_packages(active_draft: &[String]) -> HashSet<String> {
    active_draft
        .iter()
        .map(|id| normalize_package_id(id))
        .collect()
}

fn compare_item_statuses(
    items: &[CollectionItem],
    installed: &[InstalledMod],
    active_ids: &HashSet<String>,
) -> Vec<ComparedItem> {
    let mut installed_by_workshop_id: HashMap<u64, Vec<&InstalledMod>> = HashMap::new();
    let mut workshop_ids_by_package: HashMap<String, HashSet<u64>> = HashMap::new();

    for mod_entry in installed {
        let normalized_id = normalize_package_id(&mod_entry.package_id);
        if let Some(workshop_id) = mod_entry
            .published_file_id
            .as_deref()
            .and_then(parse_workshop_id)
        {
            installed_by_workshop_id
                .entry(workshop_id)
                .or_default()
                .push(mod_entry);
            workshop_ids_by_package
                .entry(normalized_id)
                .or_default()
                .insert(workshop_id);
        }
    }

    items
        .iter()
        .map(|item| {
            let (title, status) = match item.details() {
                ItemDetails::Unavailable(reason) => (
                    format!("Workshop item {}", item.id()),
                    ComparedStatus::Unavailable {
                        reason: reason.clone(),
                    },
                ),
                ItemDetails::Available(title) => {
                    let status = if let Some(copies) = installed_by_workshop_id.get(&item.id()) {
                        let package_id = &copies[0].package_id;
                        let normalized_id = normalize_package_id(package_id);
                        if normalized_id.is_empty()
                            || workshop_ids_by_package[&normalized_id].len() > 1
                            || copies[1..]
                                .iter()
                                .any(|copy| normalize_package_id(&copy.package_id) != normalized_id)
                        {
                            ComparedStatus::Ambiguous
                        } else if active_ids.contains(&normalized_id) {
                            ComparedStatus::Active {
                                package_id: package_id.clone(),
                            }
                        } else {
                            ComparedStatus::InstalledInactive {
                                package_id: package_id.clone(),
                            }
                        }
                    } else {
                        ComparedStatus::Missing
                    };
                    (title.clone(), status)
                }
            };
            ComparedItem {
                id: item.id(),
                title,
                sources: item.sources().to_vec(),
                status,
            }
        })
        .collect()
}

pub(crate) fn compare(
    items: &[CollectionItem],
    installed: &[InstalledMod],
    active_draft: &[String],
) -> Comparison {
    let active_ids = active_packages(active_draft);
    let compared_items = compare_item_statuses(items, installed, &active_ids);
    let collection_ids: HashSet<u64> = items.iter().map(CollectionItem::id).collect();

    let mut local_extras = Vec::new();
    let mut extra_indices = HashMap::new();
    let mut installed_packages = HashSet::new();

    for mod_entry in installed {
        let normalized_id = normalize_package_id(&mod_entry.package_id);
        if !normalized_id.is_empty() {
            installed_packages.insert(normalized_id.clone());
        }
        let workshop_id = mod_entry
            .published_file_id
            .as_deref()
            .and_then(parse_workshop_id);
        if workshop_id.is_some_and(|id| collection_ids.contains(&id)) {
            continue;
        }
        let active = active_ids.contains(&normalized_id);
        if normalized_id.is_empty() {
            local_extras.push(LocalExtra {
                package_id: None,
                normalized_package_id: None,
                mod_names: vec![mod_entry.name.clone()],
                workshop_ids: workshop_id.into_iter().collect(),
                active,
                inactive: !active,
                unverifiable_identity: true,
            });
            continue;
        }

        let index = *extra_indices
            .entry(normalized_id.clone())
            .or_insert_with(|| {
                let index = local_extras.len();
                local_extras.push(LocalExtra {
                    package_id: Some(mod_entry.package_id.clone()),
                    normalized_package_id: Some(normalized_id.clone()),
                    mod_names: Vec::new(),
                    workshop_ids: Vec::new(),
                    active: false,
                    inactive: false,
                    unverifiable_identity: false,
                });
                index
            });
        let extra = &mut local_extras[index];
        extra.mod_names.push(mod_entry.name.clone());
        if let Some(workshop_id) = workshop_id
            && !extra.workshop_ids.contains(&workshop_id)
        {
            extra.workshop_ids.push(workshop_id);
        }
        extra.active |= active;
        extra.inactive |= !active;
        extra.unverifiable_identity |=
            workshop_id.is_none() && !is_official_package(&normalized_id);
    }

    let mut seen_unverifiable_active = HashSet::new();
    for package_id in active_draft {
        let normalized_id = normalize_package_id(package_id);
        let unverifiable = normalized_id.is_empty()
            || (!installed_packages.contains(&normalized_id)
                && !is_official_package(&normalized_id));
        if unverifiable && seen_unverifiable_active.insert(normalized_id.clone()) {
            local_extras.push(LocalExtra {
                package_id: Some(package_id.clone()),
                normalized_package_id: (!normalized_id.is_empty()).then_some(normalized_id),
                mod_names: Vec::new(),
                workshop_ids: Vec::new(),
                active: true,
                inactive: false,
                unverifiable_identity: true,
            });
        }
    }
    Comparison {
        items: compared_items,
        local_extras,
    }
}

fn parse_workshop_id(value: &str) -> Option<u64> {
    let id = value.parse::<u64>().ok()?;
    (id > 0).then_some(id)
}

fn is_official_package(package_id: &str) -> bool {
    RIMWORLD_GAME_CONTENT_NAMES
        .iter()
        .any(|(official_id, _)| normalize_package_id(official_id) == package_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(name: &str, package_id: &str, workshop_id: Option<&str>) -> InstalledMod {
        InstalledMod {
            name: name.to_string(),
            author: None,
            mod_version: None,
            package_id: package_id.to_string(),
            description: String::new(),
            published_file_id: workshop_id.map(str::to_string),
            load_top: false,
            load_bottom: false,
            load_after: Vec::new(),
            load_before: Vec::new(),
            incompatible_with: Vec::new(),
            supported_versions: Vec::new(),
            version_warning_silenced: false,
            dependencies: Vec::new(),
            path: String::new(),
            source: String::new(),
        }
    }

    fn collection_item(id: u64, details: ItemDetails) -> CollectionItem {
        CollectionItem {
            id,
            details,
            sources: vec![10],
        }
    }

    #[test]
    fn compare_marks_package_and_workshop_identity_conflicts_ambiguous() {
        let items = [collection_item(10, ItemDetails::Available("A".to_string()))];
        let installed = [
            installed("A", "example.mod", Some("10")),
            installed("B", "EXAMPLE.MOD_steam", Some("11")),
        ];

        assert_eq!(
            compare(&items, &installed, &[]).items[0].status,
            ComparedStatus::Ambiguous
        );
    }

    #[test]
    fn compare_separates_active_inactive_missing_unavailable_and_extras() {
        let items = [
            collection_item(10, ItemDetails::Available("A".to_string())),
            collection_item(11, ItemDetails::Available("B".to_string())),
            collection_item(12, ItemDetails::Available("C".to_string())),
            collection_item(13, ItemDetails::Unavailable("private".to_string())),
        ];
        let installed = [
            installed("A", "example.active", Some("10")),
            installed("B", "example.inactive", Some("20")),
            installed("Local", "example.local", Some("30")),
            installed("No Workshop ID", "example.unverified", None),
            installed("Unidentified", "", None),
        ];
        let active = [
            "EXAMPLE.ACTIVE_steam".to_string(),
            "missing.active".to_string(),
        ];
        let result = compare(&items, &installed, &active);

        assert_eq!(
            result.items[0].status,
            ComparedStatus::Active {
                package_id: "example.active".to_string()
            }
        );
        assert_eq!(result.items[1].status, ComparedStatus::Missing);
        assert_eq!(result.items[2].status, ComparedStatus::Missing);
        assert_eq!(
            result.items[3].status,
            ComparedStatus::Unavailable {
                reason: "private".to_string()
            }
        );
        assert!(
            result
                .local_extras
                .iter()
                .any(|extra| extra.unverifiable_identity && extra.active)
        );
        assert!(
            result
                .local_extras
                .iter()
                .any(
                    |extra| extra.normalized_package_id.as_deref() == Some("example.local")
                        && extra.inactive
                )
        );
        assert!(
            result
                .local_extras
                .iter()
                .any(
                    |extra| extra.package_id.as_deref() == Some("example.unverified")
                        && extra.unverifiable_identity
                )
        );
    }
}
