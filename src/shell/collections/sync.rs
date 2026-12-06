use std::collections::{BTreeMap, HashMap, HashSet};

use gpui_kit::component::checkbox::Checkbox;

use crate::backend::{
    mods::{
        inventory::RIMWORLD_GAME_CONTENT_NAMES,
        model::{InstalledMod, normalized_package_id},
    },
    steam::{
        collections::follow::{self, Follows},
        subscriptions,
    },
};
use crate::shell::FileActivity;

use super::*;

type Key = (u64, u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChangeKind {
    Add,
    AddInstalled,
    AddActive,
    Activate,
    Resubscribe,
    Remove,
    Downloading,
    Downloaded,
    Unavailable,
}

impl ChangeKind {
    fn selectable(self) -> bool {
        !matches!(self, Self::Downloading | Self::Unavailable)
    }

    fn subscribes(self) -> bool {
        matches!(
            self,
            Self::Add | Self::AddInstalled | Self::AddActive | Self::Resubscribe
        )
    }

    fn membership_addition(status: Option<&ComparedStatus>, downloading: bool) -> Self {
        match status {
            Some(ComparedStatus::Active { .. } | ComparedStatus::InstalledInactive { .. })
                if downloading =>
            {
                Self::Downloaded
            }
            Some(ComparedStatus::Missing) if downloading => Self::Downloading,
            Some(ComparedStatus::Active { .. }) => Self::AddActive,
            Some(ComparedStatus::InstalledInactive { .. }) => Self::AddInstalled,
            Some(ComparedStatus::Missing) => Self::Add,
            _ => Self::Unavailable,
        }
    }

    fn local_drift(status: &ComparedStatus) -> Option<Self> {
        match status {
            ComparedStatus::InstalledInactive { .. } => Some(Self::Activate),
            ComparedStatus::Missing => Some(Self::Resubscribe),
            _ => None,
        }
    }
}

struct Change {
    key: Key,
    title: SharedString,
    kind: ChangeKind,
    membership_update: bool,
}

#[derive(Default)]
pub(super) struct CollectionSync {
    follows: Option<Follows>,
    error: Option<String>,
    changes: Vec<Change>,
    selected: HashSet<Key>,
}

struct PlannedChange {
    key: Key,
    title: SharedString,
    add: bool,
    awaiting_download: bool,
    steam: bool,
    package: Option<String>,
}

impl Collections {
    pub(in crate::shell) fn pending_change_count(&self) -> usize {
        self.sync
            .changes
            .iter()
            .filter(|change| change.kind.selectable())
            .count()
    }

    pub(super) fn sync_error(&self) -> Option<String> {
        self.sync.error.clone()
    }

    pub(super) fn change_count(&self) -> usize {
        self.sync.changes.len()
    }

    pub(super) fn removal_identities(&self) -> (HashSet<u64>, HashSet<String>) {
        let mut ids = HashSet::new();
        let mut packages = HashSet::new();
        if let Some(follows) = &self.sync.follows {
            for change in &self.sync.changes {
                if change.kind == ChangeKind::Remove {
                    let (source, id) = change.key;
                    ids.insert(id);
                    if let Some(package) = follows
                        .get(&source)
                        .and_then(|follow| follow.packages.get(&id))
                    {
                        packages.insert(normalized_package_id(package));
                    }
                }
            }
        }
        (ids, packages)
    }

    pub(super) fn detail_update_indices(&self, source: u64) -> impl Iterator<Item = usize> + '_ {
        self.sync
            .changes
            .iter()
            .enumerate()
            .filter_map(move |(ix, change)| {
                (change.key.0 == source && change.membership_update).then_some(ix)
            })
    }

    pub(super) fn source_title(&self, id: u64) -> Option<&str> {
        self.roots
            .iter()
            .find(|root| root.id == id)?
            .collection
            .as_ref()
            .map(|collection| collection.title())
    }

    pub(super) fn is_item_selected(&self, id: u64) -> bool {
        self.roots
            .iter()
            .any(|root| self.sync.selected.contains(&(root.id, id)))
    }

    pub(super) fn ignored_in(&self, source: u64, id: u64) -> bool {
        self.sync
            .follows
            .as_ref()
            .and_then(|follows| follows.get(&source))
            .is_some_and(|follow| follow.ignored.contains(&id))
    }

    pub(super) fn item_ignored(&self, sources: &[u64], id: u64) -> bool {
        sources.iter().all(|&source| self.ignored_in(source, id))
    }

    pub(super) fn rebuild_changes(&mut self) {
        let sync = &mut self.sync;
        sync.changes.clear();
        let Some(follows) = &sync.follows else {
            return;
        };
        let compared: HashMap<_, _> = self
            .comparison
            .iter()
            .flat_map(|diff| &diff.items)
            .map(|item| (item.id, item))
            .collect();
        for root in &self.roots {
            let (RootState::Ready, Some(collection), Some(follow)) =
                (&root.state, &root.collection, follows.get(&root.id))
            else {
                continue;
            };
            if follow.paused {
                continue;
            }
            for (id, title, add) in follow::membership_changes(follow, collection) {
                let downloading = follow.downloading.contains(&id);
                let kind = if add {
                    ChangeKind::membership_addition(
                        compared.get(&id).map(|item| &item.status),
                        downloading,
                    )
                } else {
                    ChangeKind::Remove
                };
                sync.changes.push(Change {
                    key: (root.id, id),
                    title: title.into(),
                    kind,
                    membership_update: !add || !downloading || !follow.packages.contains_key(&id),
                });
            }
            for &id in follow.applied.keys() {
                if follow.downloading.contains(&id) || follow.ignored.contains(&id) {
                    continue;
                }
                let Some(item) = compared
                    .get(&id)
                    .filter(|item| item.sources.contains(&root.id))
                else {
                    continue;
                };
                if let Some(kind) = ChangeKind::local_drift(&item.status) {
                    sync.changes.push(Change {
                        key: (root.id, id),
                        title: item.title.as_str().into(),
                        kind,
                        membership_update: false,
                    });
                }
            }
        }
        if !sync.selected.is_empty() {
            let selectable: HashSet<_> = sync
                .changes
                .iter()
                .filter(|change| change.kind.selectable())
                .map(|change| change.key)
                .collect();
            sync.selected.retain(|key| selectable.contains(key));
        }
    }

    fn needed_elsewhere(&self, source: u64, id: u64) -> bool {
        self.roots.iter().any(|root| {
            if root.id == source || self.ignored_in(root.id, id) {
                return false;
            }
            root.collection
                .as_ref()
                .is_some_and(|collection| collection.contains_item(id))
                || (!matches!(root.state, RootState::Ready)
                    && self
                        .sync
                        .follows
                        .as_ref()
                        .and_then(|follows| follows.get(&root.id))
                        .is_some_and(|follow| follow.applied.contains_key(&id)))
        })
    }
}

impl Shell {
    pub(in crate::shell) fn load_collection_follows(&mut self, cx: &mut Context<Self>) {
        let config = self.config_directory();
        let job =
            cx.background_spawn(async move { config.and_then(|config| follow::load(&config)) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(follows) => {
                        this.collections.roots.extend(
                            follows
                                .iter()
                                .filter(|(_, follow)| follow.paused)
                                .map(|(&id, _)| Root {
                                    id,
                                    state: RootState::Paused,
                                    collection: None,
                                }),
                        );
                        this.collections.sync.follows = Some(follows);
                        this.check_followed_collections(cx);
                    }
                    Err(error) => this.collections.sync.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::shell) fn open_collections(&mut self, cx: &mut Context<Self>) {
        self.show_collection_view(View::Sources, cx);
        self.set_page(Page::Collections, cx);
    }

    fn check_followed_collections(&mut self, cx: &mut Context<Self>) {
        let Some(follows) = &self.collections.sync.follows else {
            return;
        };
        let ids: Vec<_> = follows
            .iter()
            .filter_map(|(&id, follow)| {
                (!follow.paused
                    && !self.collections.roots.iter().any(|root| {
                        root.id == id && matches!(root.state, RootState::Loading { .. })
                    }))
                .then_some(id)
            })
            .collect();
        for id in ids {
            self.fetch_collection(id, cx);
        }
    }

    pub(super) fn can_edit_follows(&self) -> bool {
        !self.list_busy() && self.collections.sync.follows.is_some()
    }

    fn save_collection_follows(
        &mut self,
        follows: Follows,
        after: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.file_job(
            FileActivity::Other,
            "Saving collections…",
            move |config| {
                follow::save(config, &follows)?;
                Ok(follows)
            },
            move |this, result, cx| match result {
                Ok(follows) => {
                    this.collections.sync.follows = Some(follows);
                    this.collections.sync.error = None;
                    this.refresh_collection_comparison(cx);
                    this.set_status("Collections saved.", cx);
                    after(this, cx);
                }
                Err(error) => {
                    this.collections.sync.error = Some(error.clone());
                    this.set_status(error, cx);
                }
            },
            cx,
        );
    }

    pub(super) fn add_followed_collection(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.can_edit_follows() {
            return;
        }
        let mut follows = self.collections.sync.follows.clone().unwrap_or_default();
        follows.entry(id).or_default();
        self.save_collection_follows(follows, move |this, cx| this.fetch_collection(id, cx), cx);
    }

    pub(super) fn remove_followed_collection(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.can_edit_follows() {
            return;
        }
        let mut follows = self.collections.sync.follows.clone().unwrap_or_default();
        if follows.remove(&id).is_some() {
            self.save_collection_follows(
                follows,
                move |this, cx| this.remove_collection(id, cx),
                cx,
            );
        } else {
            self.remove_collection(id, cx);
        }
    }

    pub(super) fn toggle_collection_follow(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.can_edit_follows() {
            return;
        }
        let mut follows = self.collections.sync.follows.clone().unwrap_or_default();
        let Some(follow) = follows.get_mut(&id) else {
            return;
        };
        follow.paused = !follow.paused;
        let paused = follow.paused;
        self.save_collection_follows(
            follows,
            move |this, cx| {
                if paused {
                    if let Some(root) = this.collections.roots.iter_mut().find(|root| root.id == id)
                    {
                        root.state = RootState::Paused;
                    }
                    this.collections.rebuild();
                    this.refresh_collection_comparison(cx);
                } else {
                    this.fetch_collection(id, cx);
                }
            },
            cx,
        );
    }

    fn set_item_ignored(&mut self, (source, id): Key, ignore: bool, cx: &mut Context<Self>) {
        if !self.can_edit_follows() {
            return;
        }
        let mut follows = self.collections.sync.follows.clone().unwrap_or_default();
        let Some(follow) = follows.get_mut(&source) else {
            return;
        };
        if ignore {
            follow.applied.remove(&id);
            follow.packages.remove(&id);
            follow.downloading.remove(&id);
            follow.ignored.insert(id);
        } else {
            follow.ignored.remove(&id);
        }
        self.save_collection_follows(follows, |_, _| {}, cx);
    }

    pub(super) fn can_select_all_additions(&self) -> bool {
        let sync = &self.collections.sync;
        self.can_apply_collection_changes()
            && sync.changes.iter().any(|change| {
                change.kind.selectable()
                    && change.kind != ChangeKind::Remove
                    && !sync.selected.contains(&change.key)
            })
    }

    pub(super) fn select_all_additions(&mut self, cx: &mut Context<Self>) {
        if self.can_apply_collection_changes() {
            let sync = &mut self.collections.sync;
            sync.selected
                .extend(sync.changes.iter().filter_map(|change| {
                    (change.kind.selectable() && change.kind != ChangeKind::Remove)
                        .then_some(change.key)
                }));
            cx.notify();
        }
    }

    pub(super) fn render_apply_collection_changes(&self, cx: &mut Context<Self>) -> Button {
        let selected = self.collections.sync.selected.len();
        Button::new("apply-collection-changes").small().primary()
            .label(if selected == 0 { "Apply selected".into() } else { format!("Apply selected ({selected})") })
            .disabled(!self.can_apply_collection_changes() || selected == 0)
            .tooltip("Change Steam subscriptions and update the current draft; Save writes ModsConfig.xml")
            .on_click(cx.listener(|this, _, _, cx| this.apply_collection_changes(cx)))
    }

    pub(super) fn render_item_ignore(
        &self,
        source: u64,
        id: u64,
        ignored: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(SharedString::from(format!(
            "ignore-collection-item-{source}-{id}"
        )))
        .small()
        .ghost()
        .label(if ignored { "Restore" } else { "Ignore" })
        .tooltip(if ignored {
            "Review this item in Diff again"
        } else {
            "Do not prompt about this item in this collection"
        })
        .disabled(!self.can_edit_follows())
        .on_click(
            cx.listener(move |this, _, _, cx| this.set_item_ignored((source, id), !ignored, cx)),
        )
    }

    pub(super) fn render_change_row(
        &self,
        row: Div,
        ix: usize,
        review: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = &self.collections;
        let change = &state.sync.changes[ix];
        let key @ (source, id) = change.key;
        let (label, color) = match change.kind {
            ChangeKind::Add => ("+ Subscribe and activate", cx.theme().success),
            ChangeKind::AddInstalled => {
                ("+ Subscribe and activate · installed", cx.theme().success)
            }
            ChangeKind::AddActive => ("+ Subscribe · already active", cx.theme().success),
            ChangeKind::Activate | ChangeKind::Downloaded => ("+ Activate", cx.theme().success),
            ChangeKind::Resubscribe => ("+ Resubscribe and activate", cx.theme().success),
            ChangeKind::Remove if state.needed_elsewhere(source, id) => {
                ("− Remove · kept by another collection", cx.theme().danger)
            }
            ChangeKind::Remove => ("− Remove", cx.theme().danger),
            ChangeKind::Downloading => (
                "Downloading · rescan when ready",
                cx.theme().muted_foreground,
            ),
            ChangeKind::Unavailable => ("Cannot verify local item", cx.theme().warning),
        };
        row.when(change.kind.selectable(), |row| row.bg(color.alpha(0.12)))
            .child(message(label, color).flex_shrink_0())
            .when(review && change.kind.selectable(), |row| {
                row.child(
                    Checkbox::new(SharedString::from(format!(
                        "select-collection-change-{source}-{id}"
                    )))
                    .checked(state.sync.selected.contains(&key))
                    .disabled(!self.can_apply_collection_changes())
                    .label(change.title.clone())
                    .on_change(cx.listener(move |this, checked, _, cx| {
                        if *checked {
                            this.collections.sync.selected.insert(key);
                        } else {
                            this.collections.sync.selected.remove(&key);
                        }
                        cx.notify();
                    })),
                )
            })
            .when(!review || !change.kind.selectable(), |row| {
                row.child(row_title(change.title.clone()))
            })
            .when(review, |row| {
                row.child(
                    message(
                        state.source_title(source).unwrap_or("Workshop collection"),
                        cx.theme().muted_foreground,
                    )
                    .truncate()
                    .min_w_0()
                    .flex_1(),
                )
            })
            .when(review && change.kind != ChangeKind::Remove, |row| {
                row.child(self.render_item_ignore(source, id, false, cx))
            })
    }

    fn can_apply_collection_changes(&self) -> bool {
        self.can_edit_follows()
            && self.collections.comparison.is_some()
            && !self
                .collections
                .roots
                .iter()
                .any(|root| matches!(root.state, RootState::Loading { .. }))
    }

    fn plan_collection_changes(&self, automatic: bool, cx: &App) -> Vec<PlannedChange> {
        let state = &self.collections;
        let Some(diff) = &state.comparison else {
            return Vec::new();
        };
        let statuses: HashMap<_, _> = diff
            .items
            .iter()
            .map(|item| (item.id, &item.status))
            .collect();
        let installed = self.workspace.read(cx).installed_mods();
        state
            .sync
            .changes
            .iter()
            .filter(|change| {
                if automatic {
                    change.kind == ChangeKind::Downloaded
                } else {
                    change.kind.selectable() && state.sync.selected.contains(&change.key)
                }
            })
            .map(|change| {
                let (source, id) = change.key;
                let add = change.kind != ChangeKind::Remove;
                let steam = if add {
                    change.kind.subscribes()
                } else {
                    !state.needed_elsewhere(source, id)
                };
                let package = if add {
                    match statuses.get(&id) {
                        Some(
                            ComparedStatus::Active { package_id }
                            | ComparedStatus::InstalledInactive { package_id },
                        ) => Some(package_id.clone()),
                        _ => None,
                    }
                } else if steam {
                    let known_package = state
                        .sync
                        .follows
                        .as_ref()
                        .and_then(|follows| follows.get(&source))
                        .and_then(|follow| follow.packages.get(&id));
                    removal_package(installed, id, known_package.map(String::as_str))
                } else {
                    None
                };
                PlannedChange {
                    key: change.key,
                    title: change.title.clone(),
                    add,
                    awaiting_download: add && package.is_none(),
                    steam,
                    package,
                }
            })
            .collect()
    }

    fn apply_collection_changes(&mut self, cx: &mut Context<Self>) {
        if !self.can_apply_collection_changes() {
            return;
        }
        let plan = self.plan_collection_changes(false, cx);
        let mut requests = BTreeMap::new();
        for change in &plan {
            if change.steam {
                requests.insert(change.key.1, change.add);
            }
        }
        if requests.is_empty() {
            if !plan.is_empty() {
                self.finish_collection_changes(plan, HashMap::new(), cx);
            }
            return;
        }
        self.set_file_activity(Some(FileActivity::Other), cx);
        self.set_status("Applying collection changes in Steam…", cx);
        self.network(
            async move { Ok(subscriptions::apply(requests.into_iter().collect()).await) },
            move |this, result, cx| {
                this.set_file_activity(None, cx);
                match result {
                    Ok(results) => {
                        this.finish_collection_changes(plan, results.into_iter().collect(), cx)
                    }
                    Err(error) => {
                        this.collections.sync.error = Some(error.clone());
                        this.set_status(error, cx);
                    }
                }
            },
            cx,
        )
        .detach();
    }

    pub(in crate::shell) fn stage_downloaded_collections(&mut self, cx: &mut Context<Self>) {
        if !self.can_apply_collection_changes() {
            return;
        }
        let plan = self.plan_collection_changes(true, cx);
        if !plan.is_empty() {
            self.finish_collection_changes(plan, HashMap::new(), cx);
        }
    }

    fn finish_collection_changes(
        &mut self,
        plan: Vec<PlannedChange>,
        results: HashMap<u64, Result<(), String>>,
        cx: &mut Context<Self>,
    ) {
        let Some(mut follows) = self.collections.sync.follows.clone() else {
            return;
        };
        let draft = self.workspace.read(cx).active_ids();
        let mut added_packages = Vec::new();
        let mut removed_packages = HashSet::new();
        let mut failures = 0;
        let mut first_error = None;
        let mut downloading = 0;
        let mut applied = 0;
        for change in plan {
            let (source, id) = change.key;
            if change.steam {
                match results.get(&id) {
                    Some(Ok(())) => {}
                    failure => {
                        failures += 1;
                        let error = match failure {
                            Some(Err(error)) => error.as_str(),
                            _ => "Steam did not return a result.",
                        };
                        first_error.get_or_insert_with(|| format!("{}: {error}", change.title));
                        continue;
                    }
                }
            }
            let Some(follow) = follows.get_mut(&source) else {
                continue;
            };
            if change.add {
                follow.applied.insert(id, change.title.to_string());
                if change.awaiting_download {
                    downloading += 1;
                    follow.downloading.insert(id);
                } else {
                    follow.downloading.remove(&id);
                    if let Some(package) = change.package {
                        follow.packages.insert(id, normalized_package_id(&package));
                        added_packages.push(package);
                    }
                }
            } else {
                follow.applied.remove(&id);
                follow.packages.remove(&id);
                follow.downloading.remove(&id);
                removed_packages.extend(change.package);
            }
            applied += 1;
        }
        let error =
            first_error.map(|error| format!("{failures} collection changes failed. {error}"));
        if applied == 0 {
            if let Some(error) = error {
                self.collections.sync.error = Some(error.clone());
                self.set_status(error, cx);
            }
            return;
        }
        let updated_draft = if !added_packages.is_empty() || !removed_packages.is_empty() {
            let mut active = draft.map_or_else(
                || {
                    self.official_content
                        .iter()
                        .copied()
                        .find(|&id| id == "ludeon.rimworld")
                        .map(str::to_owned)
                        .into_iter()
                        .collect()
                },
                <[String]>::to_vec,
            );
            update_draft(&mut active, added_packages, &removed_packages);
            (draft != Some(active.as_slice())).then_some(active)
        } else {
            None
        };
        self.save_collection_follows(
            follows,
            move |this, cx| {
                let draft_changed = updated_draft.is_some();
                if let Some(active) = updated_draft {
                    this.set_active_ids(active, cx);
                }
                let mut status = format!("Applied {applied} collection changes.");
                if downloading > 0 {
                    status.push_str(&format!(
                        " {downloading} awaiting download; rescan after Steam finishes."
                    ));
                }
                if draft_changed {
                    status.push_str(" Save to write the draft to ModsConfig.xml.");
                }
                if let Some(error) = &error {
                    status.push(' ');
                    status.push_str(error);
                }
                this.collections.sync.error = error;
                this.set_status(status, cx);
            },
            cx,
        );
    }
}

fn removal_package(
    installed: &[InstalledMod],
    id: u64,
    known_package: Option<&str>,
) -> Option<String> {
    let matches_id = |entry: &InstalledMod| {
        entry
            .published_file_id
            .as_deref()
            .and_then(|id| id.parse().ok())
            == Some(id)
    };
    let mut copies = installed.iter().filter(|entry| matches_id(entry));
    let package = copies
        .next()
        .map(|entry| normalized_package_id(&entry.package_id))
        .or_else(|| known_package.map(normalized_package_id))?;
    if package.is_empty()
        || RIMWORLD_GAME_CONTENT_NAMES
            .iter()
            .any(|(official, _)| official.eq_ignore_ascii_case(&package))
        || copies.any(|entry| normalized_package_id(&entry.package_id) != package)
        || installed
            .iter()
            .any(|entry| !matches_id(entry) && normalized_package_id(&entry.package_id) == package)
    {
        None
    } else {
        Some(package)
    }
}

fn update_draft(active: &mut Vec<String>, additions: Vec<String>, removals: &HashSet<String>) {
    if !removals.is_empty() {
        active.retain(|id| !removals.contains(&normalized_package_id(id)));
    }
    if !additions.is_empty() {
        let mut seen: HashSet<_> = active.iter().map(|id| normalized_package_id(id)).collect();
        active.extend(
            additions
                .into_iter()
                .filter(|id| seen.insert(normalized_package_id(id))),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{ChangeKind, ComparedStatus, removal_package, update_draft};

    #[test]
    fn previously_applied_installed_mod_can_activate_without_a_steam_subscription() {
        let status = ComparedStatus::InstalledInactive {
            package_id: "example.mod".into(),
        };
        assert_eq!(
            ChangeKind::local_drift(&status).map(ChangeKind::subscribes),
            Some(false)
        );
    }

    #[test]
    fn newly_added_active_mod_still_subscribes_when_accepted() {
        let status = ComparedStatus::Active {
            package_id: "example.mod".into(),
        };
        assert!(ChangeKind::membership_addition(Some(&status), false).subscribes());
    }

    #[test]
    fn previously_applied_mod_with_missing_files_can_resubscribe() {
        let kind = ChangeKind::local_drift(&ComparedStatus::Missing);
        assert_eq!(kind.map(ChangeKind::subscribes), Some(true));
    }

    #[test]
    fn a_downloaded_mod_stages_without_resubscribing() {
        let status = ComparedStatus::InstalledInactive {
            package_id: "example.mod".into(),
        };
        let kind = ChangeKind::membership_addition(Some(&status), true);
        assert_eq!(kind, ChangeKind::Downloaded);
        assert!(!kind.subscribes());
    }

    #[test]
    fn selected_changes_preserve_unrelated_order_and_avoid_case_insensitive_duplicates() {
        let mut active = ["ludeon.rimworld", "Remove.Me", "Keep.A", "KEEP.B"]
            .map(str::to_owned)
            .to_vec();
        update_draft(
            &mut active,
            vec![
                "Add.First".into(),
                "keep.b".into(),
                "add.first".into(),
                "Add.Second".into(),
            ],
            &HashSet::from(["remove.me".into()]),
        );
        assert_eq!(
            active,
            [
                "ludeon.rimworld",
                "Keep.A",
                "KEEP.B",
                "Add.First",
                "Add.Second"
            ]
        );
    }

    #[test]
    fn removal_uses_the_accepted_package_even_after_the_files_disappear() {
        let mut active = vec!["Keep.Me".to_owned(), "Missing.Mod".to_owned()];
        let removals = removal_package(&[], 7, Some("missing.mod"))
            .into_iter()
            .collect();
        update_draft(&mut active, Vec::new(), &removals);
        assert_eq!(active, ["Keep.Me"]);
    }
}
