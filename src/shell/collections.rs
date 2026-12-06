mod render;
mod sync;

use std::{collections::HashSet, ops::Range};

use gpui_kit::base::{Link, StyledExt};
use gpui_kit::component::{
    ActiveTheme, Disableable, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    tab::{Tab, TabBar},
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::steam::collections::{
    self as steam, Collection, CollectionItem,
    comparison::{self, ComparedItem, ComparedStatus, Comparison},
};

use super::{Page, Shell};

struct Root {
    id: u64,
    state: RootState,
    collection: Option<Collection>,
}

enum RootState {
    Paused,
    Loading { request: u64, _task: Task<()> },
    Ready,
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Sources,
    Diff,
    Detail(u64),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ItemFilter {
    missing_only: bool,
    dim_unmatched: bool,
}

enum DetailRow {
    Heading(&'static str),
    Item(usize),
    Update(usize),
    Message(&'static str),
}

#[derive(Default)]
struct Detail {
    items: Vec<CollectionItem>,
    compared: Option<Vec<ComparedItem>>,
    rows: Vec<DetailRow>,
}

pub(super) struct Collections {
    input: Entity<InputState>,
    scroll: UniformListScrollHandle,
    roots: Vec<Root>,
    linked: Vec<(u64, SharedString)>,
    items: Vec<CollectionItem>,
    comparison: Option<Comparison>,
    active_extras: Vec<usize>,
    view: View,
    item_filter: ItemFilter,
    detail: Detail,
    request: u64,
    input_error: Option<&'static str>,
    pub(super) inventory_issue: Option<String>,
    sync: sync::CollectionSync,
}

impl Collections {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            input: cx.new(|cx| {
                InputState::new(window, cx).placeholder("Paste a Steam collection URL or ID")
            }),
            scroll: UniformListScrollHandle::new(),
            roots: Vec::new(),
            linked: Vec::new(),
            items: Vec::new(),
            comparison: None,
            active_extras: Vec::new(),
            view: View::Sources,
            request: 0,
            sync: sync::CollectionSync::default(),
            item_filter: ItemFilter::default(),
            detail: Detail::default(),
            input_error: None,
            inventory_issue: Some("Installed mods have not been scanned.".into()),
        }
    }

    pub(super) fn subscribe_input(
        &self,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Subscription {
        cx.subscribe_in(
            &self.input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add_collection(window, cx),
                InputEvent::Change if this.collections.input_error.take().is_some() => cx.notify(),
                _ => {}
            },
        )
    }

    fn complete(&self) -> bool {
        self.roots
            .iter()
            .any(|root| matches!(root.state, RootState::Ready))
            && !self.has_incomplete_sources()
    }

    fn has_incomplete_sources(&self) -> bool {
        self.roots
            .iter()
            .any(|root| matches!(root.state, RootState::Loading { .. } | RootState::Failed(_)))
    }

    fn rebuild(&mut self) {
        let loaded = self.roots.iter().filter_map(|root| {
            matches!(root.state, RootState::Ready)
                .then_some(root.collection.as_ref())
                .flatten()
        });
        let mut seen: HashSet<_> = self.roots.iter().map(|root| root.id).collect();
        self.linked = loaded
            .clone()
            .flat_map(Collection::linked)
            .filter(|link| seen.insert(link.id()))
            .map(|link| {
                (
                    link.id(),
                    link.title().map_or_else(
                        || format!("Collection {}", link.id()).into(),
                        SharedString::from,
                    ),
                )
            })
            .collect();
        self.items = steam::merge(loaded);
    }

    fn missing(&self) -> impl Iterator<Item = u64> + '_ {
        self.comparison
            .iter()
            .flat_map(|diff| &diff.items)
            .filter_map(|item| {
                (matches!(item.status, ComparedStatus::Missing)
                    && !self.item_ignored(&item.sources, item.id))
                .then_some(item.id)
            })
    }

    fn copyable_missing(&self) -> impl Iterator<Item = u64> + '_ {
        let has_selected = self.missing().any(|id| self.is_item_selected(id));
        self.missing()
            .filter(move |id| !has_selected || self.is_item_selected(*id))
    }

    fn rebuild_active_extras(&mut self) {
        self.active_extras.clear();
        if let (View::Diff, Some(diff)) = (self.view, &self.comparison) {
            let (removal_ids, removal_packages) = self.removal_identities();
            self.active_extras
                .extend(
                    diff.local_extras
                        .iter()
                        .enumerate()
                        .filter_map(|(ix, extra)| {
                            (extra.active
                                && !extra.workshop_ids.iter().any(|id| removal_ids.contains(id))
                                && !extra
                                    .normalized_package_id
                                    .as_deref()
                                    .is_some_and(|id| removal_packages.contains(id)))
                            .then_some(ix)
                        }),
                );
        }
    }

    fn rebuild_detail_rows(&mut self) {
        let View::Detail(source) = self.view else {
            return;
        };
        let detail = &self.detail;
        let mut installed = Vec::new();
        let mut other = Vec::new();
        let mut ignored = Vec::new();
        for (ix, item) in detail.items.iter().enumerate() {
            let status = detail.compared.as_ref().map(|items| &items[ix].status);
            if self.ignored_in(source, item.id()) {
                ignored.push(DetailRow::Item(ix));
            } else if self.missing_filter_active()
                && !self.item_filter.dim_unmatched
                && !matches!(status, Some(ComparedStatus::Missing))
            {
                continue;
            } else if matches!(
                status,
                Some(ComparedStatus::Active { .. } | ComparedStatus::InstalledInactive { .. })
            ) {
                installed.push(DetailRow::Item(ix));
            } else {
                other.push(DetailRow::Item(ix));
            }
        }
        let mut rows = Vec::new();
        for (heading, group) in [
            ("Installed matches", installed),
            ("Other items", other),
            ("Ignored", ignored),
        ] {
            if !group.is_empty() {
                rows.push(DetailRow::Heading(heading));
                rows.extend(group);
            }
        }
        rows.push(DetailRow::Heading("Collection updates"));
        let mut updates = self.detail_update_indices(source).peekable();
        if updates.peek().is_none() {
            rows.push(DetailRow::Message(
                if self
                    .roots
                    .iter()
                    .any(|root| root.id == source && matches!(root.state, RootState::Ready))
                {
                    "No pending membership changes."
                } else {
                    "No current update result."
                },
            ));
        }
        rows.extend(updates.map(DetailRow::Update));
        self.detail.rows = rows;
    }

    fn missing_filter_active(&self) -> bool {
        self.item_filter.missing_only && self.detail.compared.is_some()
    }
}

impl Shell {
    pub(super) fn refresh_collection_comparison(&mut self, cx: &mut Context<Self>) {
        let collections = &mut self.collections;
        collections.comparison =
            if collections.roots.is_empty() || collections.inventory_issue.is_some() {
                None
            } else {
                let workspace = self.workspace.read(cx);
                Some(comparison::compare(
                    &collections.items,
                    workspace.installed_mods(),
                    workspace.active_ids().unwrap_or_default(),
                ))
            };
        collections.rebuild_changes();
        collections.rebuild_active_extras();
        self.rebuild_collection_detail(cx);
    }

    fn rebuild_collection_detail(&mut self, cx: &App) {
        let state = &mut self.collections;
        let View::Detail(source) = state.view else {
            state.detail = Detail::default();
            return;
        };
        let root = state.roots.iter().find(|root| root.id == source);
        state.detail.items = steam::merge(root.and_then(|root| root.collection.as_ref()));
        state.detail.compared = (state.inventory_issue.is_none() && !state.detail.items.is_empty())
            .then(|| {
                let workspace = self.workspace.read(cx);
                comparison::compare_items(
                    &state.detail.items,
                    workspace.installed_mods(),
                    workspace.active_ids().unwrap_or_default(),
                )
            });
        state.rebuild_detail_rows();
    }

    fn add_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_edit_follows() {
            return;
        }
        let Some(id) = steam::parse_id(self.collections.input.read(cx).value().as_ref()) else {
            self.collections.input_error =
                Some("Enter a valid Steam Workshop collection URL or ID.");
            cx.notify();
            return;
        };
        if self.collections.roots.iter().any(|root| root.id == id) {
            self.collections.input_error = Some("That collection is already listed.");
            cx.notify();
            return;
        }
        self.collections.input_error = None;
        self.collections
            .input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.show_collection_view(View::Sources, cx);
        self.add_followed_collection(id, cx);
    }

    fn fetch_collection(&mut self, id: u64, cx: &mut Context<Self>) {
        self.collections.request += 1;
        let request = self.collections.request;
        let task = self.network(steam::fetch(id), move |this, result, cx| {
            let Some(root) = this.collections.roots.iter_mut().find(|root| root.id == id) else { return; };
            if !matches!(root.state, RootState::Loading { request: current, .. } if current == request) {
                return;
            }
            match result {
                Ok(collection) => {
                    root.collection = Some(collection);
                    root.state = RootState::Ready;
                }
                Err(error) => root.state = RootState::Failed(error),
            }
            this.collections.rebuild();
            this.refresh_collection_comparison(cx);
            cx.notify();
            this.stage_downloaded_collections(cx);
        }, cx);
        let state = RootState::Loading {
            request,
            _task: task,
        };
        if let Some(root) = self.collections.roots.iter_mut().find(|root| root.id == id) {
            root.state = state;
        } else {
            self.collections.roots.push(Root {
                id,
                state,
                collection: None,
            });
        }
        self.collections.rebuild();
        self.refresh_collection_comparison(cx);
        cx.notify();
    }

    fn remove_collection(&mut self, id: u64, cx: &mut Context<Self>) {
        self.collections.roots.retain(|root| root.id != id);
        if self.collections.view == View::Detail(id) {
            self.collections.view = View::Sources;
            self.collections
                .scroll
                .scroll_to_item(0, ScrollStrategy::Top);
        }
        self.collections.rebuild();
        self.refresh_collection_comparison(cx);
        cx.notify();
    }

    fn show_collection_view(&mut self, view: View, cx: &mut Context<Self>) {
        if self.collections.view != view {
            self.collections.view = view;
            self.collections.rebuild_active_extras();
            self.rebuild_collection_detail(cx);
            self.collections
                .scroll
                .scroll_to_item(0, ScrollStrategy::Top);
        }
        cx.notify();
    }

    fn set_collection_item_filter(&mut self, filter: ItemFilter, cx: &mut Context<Self>) {
        let state = &mut self.collections;
        if state.item_filter != filter {
            state.item_filter = filter;
            state.rebuild_detail_rows();
            state.scroll.scroll_to_item(0, ScrollStrategy::Top);
            cx.notify();
        }
    }

    fn copy_missing_collection_links(&mut self, cx: &mut Context<Self>) {
        if self.list_busy() || !self.collections.complete() {
            return;
        }
        let links: Vec<_> = self
            .collections
            .copyable_missing()
            .map(workshop_url)
            .collect();
        if !links.is_empty() {
            let count = links.len();
            cx.write_to_clipboard(ClipboardItem::new_string(links.join("\n")));
            let noun = if count == 1 { "link" } else { "links" };
            self.set_status(format!("Copied {count} Workshop {noun}."), cx);
        }
    }
}

fn row_title(title: impl Into<SharedString>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_sm()
        .font_medium()
        .child(title.into())
}

fn message(text: impl Into<SharedString>, color: Hsla) -> Div {
    div().text_sm().text_color(color).child(text.into())
}

fn workshop_url(id: u64) -> String {
    format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}")
}
