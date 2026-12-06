use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Collection, ItemDetails};

pub(crate) type Follows = BTreeMap<u64, Follow>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Follow {
    pub(crate) paused: bool,
    pub(crate) applied: BTreeMap<u64, String>,
    pub(crate) packages: BTreeMap<u64, String>,
    pub(crate) ignored: BTreeSet<u64>,
    pub(crate) downloading: BTreeSet<u64>,
}

pub(crate) fn load(config_dir: &Path) -> Result<Follows, String> {
    let path = config_dir.join("collections.json");
    match fs::read(&path) {
        Ok(contents) => serde_json::from_slice(&contents)
            .map_err(|error| format!("Could not parse {}: {error}", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Follows::default()),
        Err(error) => Err(format!("Could not read {}: {error}", path.display())),
    }
}

pub(crate) fn save(config_dir: &Path, follows: &Follows) -> Result<(), String> {
    fs::create_dir_all(config_dir).map_err(|error| {
        format!(
            "Could not create collection settings directory {}: {error}",
            config_dir.display()
        )
    })?;
    let path = config_dir.join("collections.json");
    let mut temporary = tempfile::NamedTempFile::new_in(config_dir)
        .map_err(|error| format!("Could not stage {}: {error}", path.display()))?;
    serde_json::to_writer_pretty(&mut temporary, follows)
        .map_err(|error| format!("Could not write {}: {error}", path.display()))?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|error| format!("Could not flush {}: {error}", path.display()))?;
    temporary
        .persist(&path)
        .map_err(|error| format!("Could not replace {}: {}", path.display(), error.error))?;
    Ok(())
}

pub(crate) fn membership_changes<'a>(
    follow: &'a Follow,
    collection: &'a Collection,
) -> impl Iterator<Item = (u64, &'a str, bool)> + 'a {
    let present: HashSet<u64> = if follow.applied.is_empty() {
        HashSet::new()
    } else {
        collection.items.iter().map(|(id, _)| *id).collect()
    };
    let additions = collection.items.iter().filter_map(move |(id, details)| {
        if follow.ignored.contains(id)
            || (follow.applied.contains_key(id) && !follow.downloading.contains(id))
        {
            return None;
        }
        let title = match details {
            ItemDetails::Available(title) => title.as_str(),
            ItemDetails::Unavailable(_) => follow.applied.get(id)?.as_str(),
        };
        Some((*id, title, true))
    });
    let removals = follow.applied.iter().filter_map(move |(id, title)| {
        (!follow.ignored.contains(id) && !present.contains(id)).then_some((
            *id,
            title.as_str(),
            false,
        ))
    });
    additions.chain(removals)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collection(items: Vec<(u64, ItemDetails)>) -> Collection {
        Collection {
            id: 100,
            title: "Collection".into(),
            linked: Vec::new(),
            items,
        }
    }

    #[test]
    fn follows_round_trip_and_replace_existing_file() {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("config");
        let mut follows = Follows::from([(
            100,
            Follow {
                paused: true,
                applied: BTreeMap::from([(1, "Accepted".into())]),
                packages: BTreeMap::from([(1, "example.accepted".into())]),
                ignored: BTreeSet::from([2]),
                downloading: BTreeSet::from([3]),
            },
        )]);
        save(&config, &follows).unwrap();
        follows.get_mut(&100).unwrap().ignored.insert(4);
        save(&config, &follows).unwrap();
        assert_eq!(load(&config).unwrap(), follows);
    }

    #[test]
    fn missing_file_defaults_to_no_follows() {
        let directory = tempfile::tempdir().unwrap();
        assert!(load(&directory.path().join("missing")).unwrap().is_empty());
    }

    #[test]
    fn malformed_file_returns_an_error_without_replacing_it() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("collections.json");
        fs::write(&path, "not json").unwrap();
        let error = load(directory.path()).unwrap_err();
        assert!(error.contains("collections.json"));
        assert_eq!(fs::read_to_string(path).unwrap(), "not json");
    }

    #[test]
    fn missing_follow_fields_default_to_empty() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("collections.json"), r#"{"100":{}}"#).unwrap();
        assert_eq!(
            load(directory.path()).unwrap(),
            Follows::from([(100, Follow::default())])
        );
    }

    #[test]
    fn ignored_changes_reappear_when_restored() {
        let collection = collection(vec![(2, ItemDetails::Available("New".into()))]);
        let mut follow = Follow {
            applied: BTreeMap::from([(1, "Removed".into())]),
            ignored: BTreeSet::from([1, 2]),
            ..Follow::default()
        };
        assert!(membership_changes(&follow, &collection).next().is_none());
        follow.ignored.clear();
        assert_eq!(
            membership_changes(&follow, &collection).collect::<Vec<_>>(),
            vec![(2, "New", true), (1, "Removed", false)]
        );
    }

    #[test]
    fn unapplied_members_remain_changes_after_reload() {
        let directory = tempfile::tempdir().unwrap();
        let follows = Follows::from([(100, Follow::default())]);
        save(directory.path(), &follows).unwrap();
        let loaded = load(directory.path()).unwrap();
        let collection = collection(vec![(7, ItemDetails::Available("Pending".into()))]);
        assert_eq!(
            membership_changes(&loaded[&100], &collection).collect::<Vec<_>>(),
            vec![(7, "Pending", true)]
        );
    }

    #[test]
    fn downloading_and_removals_preserve_order_and_unavailable_membership() {
        let follow = Follow {
            applied: BTreeMap::from([
                (1, "Removed first".into()),
                (2, "Unavailable accepted".into()),
                (3, "Downloading title".into()),
                (4, "Removed last".into()),
                (5, "Unavailable downloading".into()),
            ]),
            downloading: BTreeSet::from([3, 5, 6]),
            ..Follow::default()
        };
        let collection = collection(vec![
            (6, ItemDetails::Available("Downloading new".into())),
            (2, ItemDetails::Unavailable("Private".into())),
            (3, ItemDetails::Available("Downloading current".into())),
            (7, ItemDetails::Unavailable("Deleted".into())),
            (5, ItemDetails::Unavailable("Private".into())),
            (8, ItemDetails::Available("New".into())),
        ]);
        assert_eq!(
            membership_changes(&follow, &collection).collect::<Vec<_>>(),
            vec![
                (6, "Downloading new", true),
                (3, "Downloading current", true),
                (5, "Unavailable downloading", true),
                (8, "New", true),
                (1, "Removed first", false),
                (4, "Removed last", false),
            ]
        );
    }
}
