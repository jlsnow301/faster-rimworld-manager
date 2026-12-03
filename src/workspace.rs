use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{Link, StyledExt};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{
    Disableable as _, IconName, Selectable as _, Sizable as _, VirtualListScrollHandle, h_flex,
    v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::backend::mods::model::InstalledMod;
use crate::backend::steam::model::{OutdatedWorkshopMod, SteamModPreview};

const CORE_PACKAGE_ID: &str = "ludeon.rimworld";
const KEY_CONTEXT: &str = "Workspace";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WorkspaceEvent {
    ActiveChanged,
    Selected(Option<String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListSide {
    Inactive,
    Active,
}

struct VisibleMod {
    package_id: String,
    identity: String,
    occurrence: usize,
    index: usize,
    matches: bool,
}

#[derive(Clone, Default)]
struct ModDiagnostics {
    errors: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
}

#[derive(Clone)]
struct Diagnostic {
    title: &'static str,
    details: Vec<String>,
}

struct ListState {
    search: Entity<InputState>,
    focus_handle: FocusHandle,
    keyboard_index: Option<usize>,
    query: String,
    dim_nonmatching: bool,
    filter_warnings: bool,
    filter_errors: bool,
    visible: Vec<VisibleMod>,
    item_sizes: Option<Rc<Vec<Size<Pixels>>>>,
    item_size_rem: Option<Pixels>,
    item_size_width: Option<Pixels>,
    scroll: VirtualListScrollHandle,
}

impl ListState {
    fn new(search: Entity<InputState>, focus_handle: FocusHandle) -> Self {
        Self {
            search,
            focus_handle,
            keyboard_index: None,
            query: String::new(),
            dim_nonmatching: false,
            filter_warnings: false,
            filter_errors: false,
            visible: Vec::new(),
            item_sizes: None,
            item_size_rem: None,
            item_size_width: None,
            scroll: VirtualListScrollHandle::new(),
        }
    }

    fn set_visible(&mut self, visible: Vec<VisibleMod>) {
        self.visible = visible;
        self.keyboard_index = None;
        self.item_sizes = None;
    }

    fn ensure_item_sizes(&mut self, rem_size: Pixels, item_width: Pixels) {
        if self.item_size_rem == Some(rem_size)
            && self.item_size_width == Some(item_width)
            && self.item_sizes.is_some()
        {
            return;
        }

        let row_height = px(rem_size.as_f32() * 2.);
        self.item_sizes = Some(Rc::new(
            (0..self.visible.len())
                .map(|_| size(item_width, row_height))
                .collect(),
        ));
        self.item_size_rem = Some(rem_size);
        self.item_size_width = Some(item_width);
    }
}

pub(crate) struct Workspace {
    mods: Vec<InstalledMod>,
    mod_indices: HashMap<String, usize>,
    active: Option<Vec<String>>,
    inactive: Vec<String>,
    active_list: ListState,
    inactive_list: ListState,
    selected_package_id: Option<String>,
    game_version: String,
    diagnostics: HashMap<String, ModDiagnostics>,
    diagnostic_counts: (usize, usize),
    steam_preview: Option<SteamModPreview>,
    steam_preview_image: Option<Arc<gpui_kit::Image>>,
    steam_preview_message: String,
    outdated: HashSet<String>,
    editing_enabled: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

impl Workspace {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let inactive_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search names or package IDs"));
        let active_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search names or package IDs"));
        let inactive_focus = cx.focus_handle().tab_stop(true);
        let active_focus = cx.focus_handle().tab_stop(true);
        let inactive_subscription =
            cx.subscribe_in(&inactive_search, window, |this, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.inactive_list.query = input.read(cx).value().to_string();
                    this.refresh_visible(ListSide::Inactive);
                    cx.notify();
                }
            });
        let active_subscription =
            cx.subscribe_in(&active_search, window, |this, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.active_list.query = input.read(cx).value().to_string();
                    this.refresh_visible(ListSide::Active);
                    cx.notify();
                }
            });

        Self {
            mods: Vec::new(),
            mod_indices: HashMap::new(),
            active: None,
            inactive: Vec::new(),
            active_list: ListState::new(active_search, active_focus),
            inactive_list: ListState::new(inactive_search, inactive_focus),
            selected_package_id: None,
            game_version: String::new(),
            diagnostics: HashMap::new(),
            diagnostic_counts: (0, 0),
            steam_preview_image: None,
            steam_preview: None,
            steam_preview_message: String::new(),
            outdated: HashSet::new(),
            editing_enabled: true,
            _subscriptions: vec![inactive_subscription, active_subscription],
        }
    }

    pub(crate) fn set_library(
        &mut self,
        mods: Vec<InstalledMod>,
        active: Option<Vec<String>>,
        game_version: &str,
        cx: &mut Context<Self>,
    ) {
        let previous_file_id = self
            .selected_mod()
            .and_then(|mod_data| mod_data.published_file_id.clone());
        self.mods = mods;
        self.mod_indices.clear();
        for (index, mod_data) in self.mods.iter().enumerate() {
            self.mod_indices
                .entry(normalized_package_id(&mod_data.package_id))
                .or_insert(index);
        }
        self.active = active;
        self.outdated.clear();
        self.game_version.clear();
        self.game_version.push_str(game_version);
        self.rebuild_inactive();

        let selection_exists = self
            .selected_package_id
            .as_deref()
            .is_some_and(|id| self.mod_indices.contains_key(&normalized_package_id(id)));
        if self.selected_package_id.is_some() && !selection_exists {
            self.selected_package_id = None;
            self.steam_preview = None;
            self.steam_preview_image = None;
            self.steam_preview_message.clear();
            cx.emit(WorkspaceEvent::Selected(None));
        } else if self.selected_package_id.is_some() {
            let selected_file_id = self
                .selected_mod()
                .and_then(|mod_data| mod_data.published_file_id.clone());
            if selected_file_id != previous_file_id {
                self.steam_preview = None;
                self.steam_preview_image = None;
                self.steam_preview_message = selected_file_id.as_ref().map_or_else(
                    || "This mod does not include a Steam Workshop ID.".to_string(),
                    |_| "Loading Steam Workshop details…".to_string(),
                );
                cx.emit(WorkspaceEvent::Selected(selected_file_id));
            }
        }
        self.refresh_after_list_change();
        cx.notify();
    }

    pub(crate) fn active_ids(&self) -> Option<&[String]> {
        self.active.as_deref()
    }

    pub(crate) fn set_active_ids(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        if self.active.as_ref() == Some(&ids) {
            return;
        }
        self.active = Some(ids);
        self.rebuild_inactive();
        self.refresh_after_list_change();
        cx.notify();
    }

    pub(crate) fn set_editing_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.editing_enabled == enabled {
            return;
        }
        self.editing_enabled = enabled;
        cx.notify();
    }

    pub(crate) fn set_steam_preview(
        &mut self,
        preview: Option<SteamModPreview>,
        image: Option<Arc<gpui_kit::Image>>,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        let selected_file_id = self
            .selected_mod()
            .and_then(|mod_data| mod_data.published_file_id.as_deref());
        if preview
            .as_ref()
            .is_some_and(|item| Some(item.published_file_id.as_str()) != selected_file_id)
            || (image.is_some() && preview.is_none())
        {
            return;
        }
        self.steam_preview = preview;
        self.steam_preview_image = image;
        self.steam_preview_message = message.into();
        cx.notify();
    }
    pub(crate) fn set_outdated(
        &mut self,
        outdated: &[OutdatedWorkshopMod],
        cx: &mut Context<Self>,
    ) {
        self.outdated.clear();
        for item in outdated {
            self.outdated
                .insert(normalized_package_id(&item.package_id));
        }
        cx.notify();
    }

    pub(crate) fn set_game_version(&mut self, game_version: &str, cx: &mut Context<Self>) {
        if self.game_version == game_version {
            return;
        }
        self.game_version.clear();
        self.game_version.push_str(game_version);
        self.rebuild_diagnostics();
        self.refresh_visible(ListSide::Active);
        self.refresh_visible(ListSide::Inactive);
        cx.notify();
    }

    fn selected_mod(&self) -> Option<&InstalledMod> {
        let selected = self.selected_package_id.as_deref()?;
        self.mod_indices
            .get(&normalized_package_id(selected))
            .map(|index| &self.mods[*index])
    }

    fn rebuild_inactive(&mut self) {
        let active_ids = self
            .active
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|id| normalized_package_id(id))
            .collect::<HashSet<_>>();
        let mut seen = HashSet::new();
        self.inactive.clear();
        for mod_data in &self.mods {
            let id = normalized_package_id(&mod_data.package_id);
            if id.is_empty() || active_ids.contains(&id) || !seen.insert(id) {
                continue;
            }
            self.inactive.push(mod_data.package_id.clone());
        }
    }

    fn refresh_after_list_change(&mut self) {
        self.rebuild_diagnostics();
        self.refresh_visible(ListSide::Active);
        self.refresh_visible(ListSide::Inactive);
    }

    fn rebuild_diagnostics(&mut self) {
        self.diagnostics = build_diagnostics(
            self.active.as_deref().unwrap_or_default(),
            &self.mods,
            &self.mod_indices,
            &self.game_version,
        );
        self.diagnostic_counts = (
            self.diagnostics
                .values()
                .filter(|state| !state.errors.is_empty())
                .count(),
            self.diagnostics
                .values()
                .filter(|state| !state.warnings.is_empty())
                .count(),
        );
    }

    fn refresh_visible(&mut self, side: ListSide) {
        let visible = match side {
            ListSide::Active => build_visible(
                self.active.as_deref().unwrap_or_default(),
                &self.mods,
                &self.mod_indices,
                &self.diagnostics,
                &self.active_list,
            ),
            ListSide::Inactive => build_visible(
                &self.inactive,
                &self.mods,
                &self.mod_indices,
                &self.diagnostics,
                &self.inactive_list,
            ),
        };
        match side {
            ListSide::Active => self.active_list.set_visible(visible),
            ListSide::Inactive => self.inactive_list.set_visible(visible),
        }
    }

    fn select_list_mod(
        &mut self,
        side: ListSide,
        visible_index: usize,
        package_id: &str,
        cx: &mut Context<Self>,
    ) {
        let list = match side {
            ListSide::Active => &mut self.active_list,
            ListSide::Inactive => &mut self.inactive_list,
        };
        list.keyboard_index = Some(visible_index);
        self.select_mod(package_id, cx);
    }

    fn select_mod(&mut self, package_id: &str, cx: &mut Context<Self>) {
        if self.selected_package_id.as_deref() == Some(package_id) {
            return;
        }
        self.selected_package_id = Some(package_id.to_string());
        self.steam_preview = None;
        self.steam_preview_image = None;
        self.steam_preview_message = self
            .selected_mod()
            .and_then(|mod_data| mod_data.published_file_id.as_ref())
            .map_or_else(
                || "This mod does not include a Steam Workshop ID.".to_string(),
                |_| "Loading Steam Workshop details…".to_string(),
            );
        let published_file_id = self
            .selected_mod()
            .and_then(|mod_data| mod_data.published_file_id.clone());
        cx.emit(WorkspaceEvent::Selected(published_file_id));
        cx.notify();
    }

    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if self.selected_package_id.take().is_none() {
            return;
        }
        self.steam_preview = None;
        self.steam_preview_image = None;
        self.steam_preview_message.clear();
        cx.emit(WorkspaceEvent::Selected(None));
        cx.notify();
    }

    fn move_mod(&mut self, side: ListSide, index: usize, cx: &mut Context<Self>) {
        if !self.editing_enabled || self.active.is_none() {
            return;
        }
        match side {
            ListSide::Inactive => {
                let Some(package_id) = self.inactive.get(index).cloned() else {
                    return;
                };
                self.inactive.remove(index);
                self.active.as_mut().unwrap().push(package_id);
            }
            ListSide::Active => {
                let Some(active) = self.active.as_mut() else {
                    return;
                };
                let Some(package_id) = active.get(index) else {
                    return;
                };
                if normalized_package_id(package_id) == CORE_PACKAGE_ID {
                    return;
                }
                let package_id = active.remove(index);
                self.inactive.push(package_id);
            }
        }
        self.refresh_after_list_change();
        cx.emit(WorkspaceEvent::ActiveChanged);
        cx.notify();
    }

    fn drop_mod(&mut self, drag: &ModDrag, target: ListSide, cx: &mut Context<Self>) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if !self.editing_enabled
            || drag.side == target
            || !move_between_lists(
                active,
                &mut self.inactive,
                drag.side,
                &drag.package_id,
                drag.occurrence,
            )
        {
            return;
        }
        self.refresh_after_list_change();
        cx.emit(WorkspaceEvent::ActiveChanged);
        cx.notify();
    }

    fn can_reorder(&self, side: ListSide, index: usize, target_index: usize) -> bool {
        if !self.editing_enabled || self.active.is_none() {
            return false;
        }
        let ids = match side {
            ListSide::Active => self.active.as_deref().unwrap_or_default(),
            ListSide::Inactive => self.inactive.as_slice(),
        };
        let (Some(_), Some(_)) = (ids.get(index), ids.get(target_index)) else {
            return false;
        };
        side != ListSide::Active
            || !ids[index.min(target_index)..=index.max(target_index)]
                .iter()
                .any(|id| normalized_package_id(id) == CORE_PACKAGE_ID)
    }

    fn reorder_mod(
        &mut self,
        side: ListSide,
        index: usize,
        target_index: usize,
        cx: &mut Context<Self>,
    ) {
        if !self.can_reorder(side, index, target_index) {
            return;
        }
        let list = match side {
            ListSide::Active => self.active.as_mut().unwrap(),
            ListSide::Inactive => &mut self.inactive,
        };
        list.swap(index, target_index);
        if side == ListSide::Active {
            self.rebuild_diagnostics();
            self.refresh_visible(ListSide::Active);
            self.refresh_visible(ListSide::Inactive);
            cx.emit(WorkspaceEvent::ActiveChanged);
        } else {
            self.refresh_visible(ListSide::Inactive);
        }
        cx.notify();
    }

    fn toggle_list_filter(&mut self, side: ListSide, filter: FilterKind, cx: &mut Context<Self>) {
        let list = match side {
            ListSide::Active => &mut self.active_list,
            ListSide::Inactive => &mut self.inactive_list,
        };
        match filter {
            FilterKind::Dim => list.dim_nonmatching = !list.dim_nonmatching,
            FilterKind::Warnings => list.filter_warnings = !list.filter_warnings,
            FilterKind::Errors => list.filter_errors = !list.filter_errors,
        }
        self.refresh_visible(side);
        cx.notify();
    }

    fn row_data(&self, side: ListSide, visible_index: usize) -> Option<RowData> {
        let list = match side {
            ListSide::Active => &self.active_list,
            ListSide::Inactive => &self.inactive_list,
        };
        let visible = list.visible.get(visible_index)?;
        let normalized_id = normalized_package_id(&visible.package_id);
        let mod_data = self
            .mod_indices
            .get(&normalized_id)
            .map(|index| &self.mods[*index]);
        let diagnostics = self.diagnostics.get(&normalized_id);
        let outdated = self.outdated.contains(&normalized_id);
        let package_id = visible.package_id.clone();
        let name = mod_data
            .map(|mod_data| mod_data.name.clone())
            .unwrap_or_else(|| package_id.clone());
        let issues = diagnostics.map(format_issue_list).unwrap_or_default();
        let issues = if outdated {
            if issues.is_empty() {
                "Steam update available.".to_string()
            } else {
                format!("{issues}. Steam update available.")
            }
        } else {
            issues
        };
        let selected = self
            .selected_package_id
            .as_deref()
            .is_some_and(|selected| normalized_package_id(selected) == normalized_id);
        let core = normalized_id == CORE_PACKAGE_ID;
        let can_move =
            self.editing_enabled && self.active.is_some() && !(side == ListSide::Active && core);
        let move_up_index = visible_index
            .checked_sub(1)
            .and_then(|index| list.visible.get(index))
            .map(|neighbor| neighbor.index)
            .filter(|target| self.can_reorder(side, visible.index, *target));
        let move_down_index = list
            .visible
            .get(visible_index + 1)
            .map(|neighbor| neighbor.index)
            .filter(|target| self.can_reorder(side, visible.index, *target));

        Some(RowData {
            package_id,
            identity: visible.identity.clone(),
            occurrence: visible.occurrence,
            visible_index,
            index: visible.index,
            name,
            matches: visible.matches,
            selected,
            can_move,
            can_move_up: move_up_index.is_some(),
            can_move_down: move_down_index.is_some(),
            move_up_index,
            move_down_index,
            has_errors: diagnostics.is_some_and(|state| !state.errors.is_empty()),
            has_warnings: diagnostics.is_some_and(|state| !state.warnings.is_empty()),
            outdated,
            issues,
        })
    }

    fn navigate_selection(
        &mut self,
        side: ListSide,
        direction: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (next_index, package_id, focus_handle) = {
            let list = match side {
                ListSide::Active => &self.active_list,
                ListSide::Inactive => &self.inactive_list,
            };
            if list.visible.is_empty() {
                return;
            }
            let current_index = list
                .keyboard_index
                .filter(|index| *index < list.visible.len())
                .or_else(|| {
                    let selected = normalized_package_id(self.selected_package_id.as_deref()?);
                    list.visible
                        .iter()
                        .position(|visible| normalized_package_id(&visible.package_id) == selected)
                });
            let next_index = match (current_index, direction) {
                (Some(index), 1) => index
                    .checked_add(1)
                    .filter(|next| *next < list.visible.len()),
                (Some(index), -1) => index.checked_sub(1),
                (None, 1) => Some(0),
                (None, -1) => Some(list.visible.len() - 1),
                _ => None,
            };
            let Some(next_index) = next_index else {
                return;
            };
            (
                next_index,
                list.visible[next_index].package_id.clone(),
                list.focus_handle.clone(),
            )
        };
        focus_handle.focus(window, cx);
        self.select_mod(&package_id, cx);
        let list = match side {
            ListSide::Active => &mut self.active_list,
            ListSide::Inactive => &mut self.inactive_list,
        };
        list.keyboard_index = Some(next_index);
        list.scroll
            .scroll_to_item(next_index, ScrollStrategy::Center);
        cx.notify();
    }

    fn render_preview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut panel = v_flex()
            .min_w_0()
            .min_h_0()
            .flex_1()
            .gap_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().group_box)
            .p_3();

        let Some(mod_data) = self.selected_mod() else {
            let selected_id = self.selected_package_id.as_deref();
            let title = selected_id.unwrap_or("Mod preview");
            let diagnostics_content = selected_id
                .and_then(|id| self.diagnostics.get(&normalized_package_id(id)))
                .map(|diagnostics| render_diagnostics(diagnostics, cx));
            let header = h_flex()
                .min_w_0()
                .justify_between()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_lg()
                        .font_semibold()
                        .child(title.to_string()),
                )
                .when(selected_id.is_some(), |header| {
                    header.child(
                        Button::new("clear-mod-preview")
                            .icon(IconName::WindowClose)
                            .accessibility_label("Close mod preview")
                            .small()
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.clear_selection(cx))),
                    )
                });
            panel = panel.child(header);
            if let Some(selected_id) = selected_id {
                panel = panel
                    .child(detail_row("Package ID", selected_id.to_string()))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("This mod is not installed."),
                    );
                if let Some(diagnostics) = diagnostics_content {
                    panel = panel.child(diagnostics);
                }
            } else {
                panel = panel.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Select a mod to see its details."),
                );
            }
            return panel;
        };

        let selected_id = normalized_package_id(&mod_data.package_id);
        let diagnostics = self.diagnostics.get(&selected_id);
        let selected_published_id = mod_data.published_file_id.as_deref();
        let preview = self
            .steam_preview
            .as_ref()
            .filter(|preview| Some(preview.published_file_id.as_str()) == selected_published_id);
        let title = preview.map_or(mod_data.name.as_str(), |preview| preview.title.as_str());
        let workshop_urls = selected_published_id.and_then(workshop_page_urls);
        let preview_image = preview.and(self.steam_preview_image.as_ref()).cloned();
        let local_preview = PathBuf::from(&mod_data.path)
            .join("About")
            .join("Preview.png");
        let selected_package_id = mod_data.package_id.clone();
        let author = mod_data.author.clone();
        let version = mod_data.mod_version.clone();
        let description = mod_data.description.clone();
        let source = mod_data.source.clone();
        let path = mod_data.path.clone();
        let published_file_id = mod_data
            .published_file_id
            .clone()
            .unwrap_or_else(|| "Not available".to_string());
        let preview_message = self.steam_preview_message.clone();
        let diagnostics_content =
            diagnostics.map(|diagnostics| render_diagnostics(diagnostics, cx));

        let preview_image_element = if let Some(image) = preview_image {
            let local_fallback = local_preview.clone();
            img(image.clone())
                .id(format!("steam-preview-{selected_package_id}"))
                .size_full()
                .object_fit(ObjectFit::Contain)
                .with_loading(|| {
                    div()
                        .text_sm()
                        .child("Loading Steam preview…")
                        .into_any_element()
                })
                .with_fallback(move || {
                    img(local_fallback.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(|| {
                            div().text_sm().child("No preview image").into_any_element()
                        })
                        .into_any_element()
                })
        } else {
            img(local_preview)
                .id(format!("local-preview-{selected_package_id}"))
                .size_full()
                .object_fit(ObjectFit::Contain)
                .with_loading(|| {
                    div()
                        .text_sm()
                        .child("Loading local preview…")
                        .into_any_element()
                })
                .with_fallback(|| {
                    div()
                        .text_sm()
                        .child("No local preview image")
                        .into_any_element()
                })
        };
        panel = panel.child(
            h_flex()
                .min_w_0()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_lg()
                        .font_semibold()
                        .child(title.to_string()),
                )
                .child(
                    Button::new("clear-mod-preview")
                        .icon(IconName::WindowClose)
                        .accessibility_label("Close mod preview")
                        .small()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| this.clear_selection(cx))),
                ),
        );

        panel.child(
            v_flex()
                .min_h_0()
                .flex_1()
                .gap_3()
                .overflow_y_scrollbar()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(author.unwrap_or_else(|| "Unknown author".to_string()))
                        .when_some(version, |element, version| {
                            element.child(format!("Version {version}"))
                        }),
                )
                .child(
                    div()
                        .relative()
                        .flex()
                        .min_h_24()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().background)
                        .child(preview_image_element),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .text_sm()
                        .child(detail_row("Package ID", selected_package_id))
                        .child(detail_row("Source", source))
                        .child(detail_row("Steam Workshop ID", published_file_id))
                        .child(detail_row("Install path", path)),
                )
                .child(div().text_sm().child(description))
                .when_some(workshop_urls, |element, (browser_url, steam_url)| {
                    element.child(
                        h_flex()
                            .gap_2()
                            .child(
                                Link::new("workshop-browser-link")
                                    .href(browser_url)
                                    .open_with(|href, _, _, cx| cx.open_url(href))
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .rounded(cx.theme().radius)
                                    .px_3()
                                    .py_2()
                                    .text_sm()
                                    .child("Browser"),
                            )
                            .child(
                                Link::new("workshop-steam-link")
                                    .href(steam_url)
                                    .open_with(|href, _, _, cx| cx.open_url(href))
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .rounded(cx.theme().radius)
                                    .px_3()
                                    .py_2()
                                    .text_sm()
                                    .child("Steam"),
                            ),
                    )
                })
                .when_some(preview, |element, preview| {
                    element.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("Steam Workshop: {}", preview.title)),
                    )
                })
                .when(!preview_message.is_empty(), |element| {
                    element.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(preview_message),
                    )
                })
                .when_some(diagnostics_content, |element, diagnostics| {
                    element.child(diagnostics)
                }),
        )
    }

    fn render_list(
        &self,
        side: ListSide,
        item_sizes: Rc<Vec<Size<Pixels>>>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (title, list, ids) = match side {
            ListSide::Inactive => (
                if self.active.is_some() {
                    "Inactive mods"
                } else {
                    "Installed mods"
                },
                &self.inactive_list,
                self.inactive.as_slice(),
            ),
            ListSide::Active => (
                "Active mods",
                &self.active_list,
                self.active.as_deref().unwrap_or_default(),
            ),
        };
        let entity = cx.entity();
        let dim = list.dim_nonmatching;
        let filter_warnings = list.filter_warnings;
        let filter_errors = list.filter_errors;
        let search = list.search.clone();
        let focus_handle = list.focus_handle.clone();
        let visible_len = list.visible.len();
        let side_for_list = side;
        let virtual_list = v_virtual_list(
            entity.clone(),
            match side {
                ListSide::Inactive => "workspace-inactive-mods",
                ListSide::Active => "workspace-active-mods",
            },
            item_sizes,
            move |view, visible_range, _, cx| {
                visible_range
                    .map(|visible_index| {
                        let Some(row) = view.row_data(side_for_list, visible_index) else {
                            return div().into_any_element();
                        };
                        render_mod_row(&entity, side_for_list, row, cx)
                    })
                    .collect()
            },
        )
        .track_scroll(match side {
            ListSide::Inactive => &self.inactive_list.scroll,
            ListSide::Active => &self.active_list.scroll,
        });

        let severity_summary = match side {
            ListSide::Active if self.active.is_none() => "Active list not loaded".to_string(),
            ListSide::Active => format!(
                "{} errors · {} warnings",
                self.diagnostic_counts.0, self.diagnostic_counts.1
            ),
            ListSide::Inactive => String::new(),
        };
        let count = if side == ListSide::Active && self.active.is_none() {
            "Unknown".to_string()
        } else {
            ids.len().to_string()
        };
        let focus_color = cx.theme().primary;

        v_flex()
            .min_w_0()
            .min_h_0()
            .flex_1()
            .gap_2()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().group_box)
            .p_3()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(div().font_semibold().child(title))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(count),
                    ),
            )
            .child(
                div()
                    .h_4()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(severity_summary),
            )
            .child(
                h_flex()
                    .min_w_0()
                    .gap_1()
                    .child(Input::new(&search).small())
                    .child(
                        Button::new(match side {
                            ListSide::Inactive => "inactive-dim-filter",
                            ListSide::Active => "active-dim-filter",
                        })
                        .icon(if dim { IconName::Eye } else { IconName::EyeOff })
                        .accessibility_label(format!("Dim unmatched {title}"))
                        .selected(dim)
                        .small()
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_list_filter(side, FilterKind::Dim, cx)
                        })),
                    )
                    .child(
                        Button::new(match side {
                            ListSide::Inactive => "inactive-warning-filter",
                            ListSide::Active => "active-warning-filter",
                        })
                        .icon(IconName::TriangleAlert)
                        .accessibility_label(format!("Filter {title} by warnings"))
                        .selected(filter_warnings)
                        .small()
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_list_filter(side, FilterKind::Warnings, cx)
                        })),
                    )
                    .child(
                        Button::new(match side {
                            ListSide::Inactive => "inactive-error-filter",
                            ListSide::Active => "active-error-filter",
                        })
                        .icon(IconName::CircleAlert)
                        .accessibility_label(format!("Filter {title} by errors"))
                        .selected(filter_errors)
                        .small()
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_list_filter(side, FilterKind::Errors, cx)
                        })),
                    ),
            )
            .child(
                div()
                    .min_h_0()
                    .min_w_0()
                    .flex_1()
                    .border_1()
                    .border_color(cx.theme().border)
                    .track_focus(&focus_handle)
                    .focus(move |style| style.border_color(focus_color))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        if event.is_held || event.keystroke.modifiers.modified() {
                            return;
                        }
                        let direction = match event.keystroke.key.as_str() {
                            "up" => -1,
                            "down" => 1,
                            _ => return,
                        };
                        cx.stop_propagation();
                        this.navigate_selection(side, direction, window, cx);
                    }))
                    .on_drop(cx.listener(move |this, drag: &ModDrag, _, cx| {
                        this.drop_mod(drag, side, cx)
                    }))
                    .when(visible_len == 0, |element| {
                        element.child(
                            v_flex()
                                .size_full()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .p_3()
                                .child(if ids.is_empty() {
                                    match side {
                                        ListSide::Active if self.active.is_none() => {
                                            "Active mod list is not loaded."
                                        }
                                        ListSide::Active => "No active mods.",
                                        ListSide::Inactive if self.active.is_none() => {
                                            "No installed mods found."
                                        }
                                        ListSide::Inactive => {
                                            "No inactive mods found. Configure paths in Settings."
                                        }
                                    }
                                } else {
                                    "No matches"
                                })
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(if ids.is_empty() {
                                            if self.active.is_none() {
                                                "Load or create a mod list before transferring mods."
                                            } else {
                                                "Import a mod list or configure RimWorld paths."
                                            }
                                        } else {
                                            "Adjust search or filters to see more mods."
                                        }),
                                ),
                        )
                    })
                    .when(visible_len > 0, |element| element.child(virtual_list)),
            )
    }
}
#[derive(Clone)]
struct ModDrag {
    side: ListSide,
    package_id: String,
    name: SharedString,
    occurrence: usize,
}

impl Render for ModDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .child(self.name.clone())
    }
}

fn move_between_lists(
    active: &mut Vec<String>,
    inactive: &mut Vec<String>,
    source: ListSide,
    package_id: &str,
    occurrence: usize,
) -> bool {
    let ids = match source {
        ListSide::Active => &*active,
        ListSide::Inactive => &*inactive,
    };
    let normalized_id = normalized_package_id(package_id);
    let Some(index) = ids
        .iter()
        .enumerate()
        .filter(|(_, id)| normalized_package_id(id) == normalized_id)
        .nth(occurrence)
        .map(|(index, _)| index)
    else {
        return false;
    };
    if ids[index] != package_id {
        return false;
    }
    if source == ListSide::Active && normalized_id == CORE_PACKAGE_ID {
        return false;
    }
    let package_id = match source {
        ListSide::Active => active.remove(index),
        ListSide::Inactive => inactive.remove(index),
    };
    match source {
        ListSide::Active => inactive.push(package_id),
        ListSide::Inactive => active.push(package_id),
    }
    true
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rem_size = window.rem_size();
        let item_width = px(window.viewport_size().width.as_f32() / 3.);
        self.active_list.ensure_item_sizes(rem_size, item_width);
        self.inactive_list.ensure_item_sizes(rem_size, item_width);
        let active_sizes = self.active_list.item_sizes.as_ref().unwrap().clone();
        let inactive_sizes = self.inactive_list.item_sizes.as_ref().unwrap().clone();

        h_flex()
            .key_context(KEY_CONTEXT)
            .items_stretch()
            .size_full()
            .min_w_0()
            .min_h_0()
            .gap_3()
            .child(self.render_preview(cx))
            .child(self.render_list(ListSide::Inactive, inactive_sizes, cx))
            .child(self.render_list(ListSide::Active, active_sizes, cx))
    }
}

#[derive(Clone, Copy)]
enum FilterKind {
    Dim,
    Warnings,
    Errors,
}

struct RowData {
    package_id: String,
    identity: String,
    occurrence: usize,
    visible_index: usize,
    index: usize,
    name: String,
    matches: bool,
    selected: bool,
    can_move: bool,
    can_move_up: bool,
    can_move_down: bool,
    move_up_index: Option<usize>,
    move_down_index: Option<usize>,
    has_errors: bool,
    has_warnings: bool,
    outdated: bool,
    issues: String,
}
fn render_mod_row(
    workspace: &Entity<Workspace>,
    side: ListSide,
    row: RowData,
    cx: &mut App,
) -> AnyElement {
    let visible_index = row.visible_index;
    let package_id = row.package_id.clone();
    let select_workspace = workspace.clone();
    let row_name = row.name.clone();
    let issue_text = row.issues.clone();
    let selected = row.selected;
    let can_move = row.can_move;
    let can_move_up = row.can_move_up;
    let can_move_down = row.can_move_down;
    let move_up_index = row.move_up_index;
    let move_down_index = row.move_down_index;
    let identity = format!(
        "{}-{}",
        if side == ListSide::Active {
            "active"
        } else {
            "inactive"
        },
        row.identity
    );
    let drag = ModDrag {
        side,
        package_id: row.package_id.clone(),
        name: row.name.as_str().into(),
        occurrence: row.occurrence,
    };
    let name_color = if row.has_errors {
        cx.theme().danger
    } else if row.has_warnings {
        cx.theme().warning
    } else {
        cx.theme().foreground
    };
    let mut row_element = h_flex()
        .id(format!("workspace-row-{identity}"))
        .w_full()
        .min_w_0()
        .gap_1()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            Button::new(format!("select-mod-{identity}"))
                .w_full()
                .min_w_0()
                .flex_1()
                .justify_start()
                .selected(selected)
                .accessibility_label(if issue_text.is_empty() {
                    format!("Show details for {}", row_name)
                } else {
                    format!("Show details for {}. {}", row_name, issue_text)
                })
                .on_click(move |_, _, cx| {
                    select_workspace.update(cx, |this, cx| {
                        this.select_list_mod(side, visible_index, &package_id, cx);
                    });
                })
                .child(
                    h_flex()
                        .min_w_0()
                        .w_full()
                        .gap_2()
                        .opacity(if row.matches { 1. } else { 0.5 })
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_color(name_color)
                                .child(row_name),
                        )
                        .when(row.has_errors, |element| {
                            element.child(div().text_color(cx.theme().danger).child("!"))
                        })
                        .when(row.has_warnings, |element| {
                            element.child(div().text_color(cx.theme().warning).child("△"))
                        })
                        .when(row.outdated, |element| {
                            element.child(
                                div()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Update"),
                            )
                        }),
                ),
        )
        .when(can_move, |element| {
            element.on_drag(drag, |data, _, _, cx| cx.new(|_| data.clone()))
        });

    row_element = row_element.child(
        Button::new(format!("move-up-{identity}"))
            .icon(IconName::ArrowUp)
            .accessibility_label(format!("Move {} up", row.name))
            .small()
            .ghost()
            .disabled(!can_move_up)
            .on_click({
                let workspace = workspace.clone();
                move |_, _, cx| {
                    if let Some(target_index) = move_up_index {
                        workspace.update(cx, |this, cx| {
                            this.reorder_mod(side, row.index, target_index, cx);
                        });
                    }
                }
            }),
    );
    row_element = row_element.child(
        Button::new(format!("move-down-{identity}"))
            .icon(IconName::ArrowDown)
            .accessibility_label(format!("Move {} down", row.name))
            .small()
            .ghost()
            .disabled(!can_move_down)
            .on_click({
                let workspace = workspace.clone();
                move |_, _, cx| {
                    if let Some(target_index) = move_down_index {
                        workspace.update(cx, |this, cx| {
                            this.reorder_mod(side, row.index, target_index, cx);
                        });
                    }
                }
            }),
    );
    row_element = row_element.child(
        Button::new(format!("transfer-{identity}"))
            .icon(if side == ListSide::Inactive {
                IconName::ArrowRight
            } else {
                IconName::ArrowLeft
            })
            .accessibility_label(if side == ListSide::Inactive {
                format!("Activate {}", row.name)
            } else {
                format!("Deactivate {}", row.name)
            })
            .small()
            .ghost()
            .disabled(!can_move)
            .on_click({
                let workspace = workspace.clone();
                move |_, _, cx| {
                    workspace.update(cx, |this, cx| {
                        this.move_mod(side, row.index, cx);
                    });
                }
            }),
    );
    row_element.into_any_element()
}

fn build_visible(
    ids: &[String],
    mods: &[InstalledMod],
    mod_indices: &HashMap<String, usize>,
    diagnostics: &HashMap<String, ModDiagnostics>,
    list: &ListState,
) -> Vec<VisibleMod> {
    let query = list.query.trim().to_lowercase();
    let has_severity_filter = list.filter_warnings || list.filter_errors;
    let mut occurrence_counts = HashMap::<String, usize>::new();
    let mut visible = Vec::new();

    for (index, package_id) in ids.iter().enumerate() {
        let normalized_id = normalized_package_id(package_id);
        let next_occurrence = occurrence_counts.entry(normalized_id.clone()).or_default();
        let occurrence = *next_occurrence;
        *next_occurrence += 1;
        let identity = format!("{normalized_id}-{occurrence}");
        let mod_data = mod_indices.get(&normalized_id).map(|ix| &mods[*ix]);
        if !query.is_empty() && mod_data.is_none() {
            continue;
        }
        let matches_search = query.is_empty()
            || package_id.to_lowercase().contains(&query)
            || mod_data.is_some_and(|mod_data| mod_data.name.to_lowercase().contains(&query));
        let state = diagnostics.get(&normalized_id);
        let matches_severity = !has_severity_filter
            || (list.filter_warnings && state.is_some_and(|state| !state.warnings.is_empty()))
            || (list.filter_errors && state.is_some_and(|state| !state.errors.is_empty()));
        let matches = matches_search && matches_severity;
        if matches || list.dim_nonmatching {
            visible.push(VisibleMod {
                package_id: package_id.clone(),
                identity,
                occurrence,
                index,
                matches,
            });
        }
    }
    visible
}

fn build_diagnostics(
    active: &[String],
    mods: &[InstalledMod],
    mod_indices: &HashMap<String, usize>,
    game_version: &str,
) -> HashMap<String, ModDiagnostics> {
    let mut active_indices = HashMap::new();
    let mut active_package_ids = HashMap::new();
    let mut active_counts = HashMap::<String, usize>::new();
    for (index, package_id) in active.iter().enumerate() {
        let normalized_id = normalized_package_id(package_id);
        active_indices.entry(normalized_id.clone()).or_insert(index);
        active_package_ids
            .entry(normalized_id.clone())
            .or_insert_with(|| package_id.clone());
        *active_counts.entry(normalized_id).or_default() += 1;
    }

    let mut diagnostics = HashMap::new();
    for (package_id, count) in &active_counts {
        if *count > 1 {
            add_diagnostic(
                &mut diagnostics,
                package_id,
                false,
                "Duplicate active mod",
                format!("Appears {count} times in the active list."),
            );
        }
    }

    let mut reported_incompatibilities = HashSet::new();
    for (package_id, index) in &active_indices {
        let Some(mod_index) = mod_indices.get(package_id) else {
            let missing_id = active_package_ids
                .get(package_id)
                .cloned()
                .unwrap_or_else(|| package_id.clone());
            add_diagnostic(
                &mut diagnostics,
                package_id,
                false,
                "Mod is not installed",
                missing_id,
            );
            continue;
        };
        let mod_data = &mods[*mod_index];

        let missing_dependencies = mod_data
            .dependencies
            .iter()
            .filter(|dependency| {
                !active_indices.contains_key(&normalized_package_id(&dependency.package_id))
                    && !dependency
                        .alternative_package_ids
                        .iter()
                        .any(|alternative| {
                            active_indices.contains_key(&normalized_package_id(alternative))
                        })
            })
            .map(|dependency| dependency.name.as_str())
            .collect::<Vec<_>>();
        if !missing_dependencies.is_empty() {
            add_diagnostic(
                &mut diagnostics,
                package_id,
                false,
                "Missing dependencies",
                missing_dependencies.join(", "),
            );
        }

        for incompatible_id in &mod_data.incompatible_with {
            let normalized_incompatible = normalized_package_id(incompatible_id);
            if !active_indices.contains_key(&normalized_incompatible)
                || &normalized_incompatible == package_id
            {
                continue;
            }
            let mut pair = [package_id.as_str(), normalized_incompatible.as_str()];
            pair.sort_unstable();
            if !reported_incompatibilities.insert((pair[0].to_string(), pair[1].to_string())) {
                continue;
            }
            let incompatible_name = mod_indices
                .get(&normalized_incompatible)
                .map(|ix| mods[*ix].name.clone())
                .or_else(|| active_package_ids.get(&normalized_incompatible).cloned())
                .unwrap_or_else(|| incompatible_id.clone());
            let name = if mod_data.name.is_empty() {
                mod_data.package_id.clone()
            } else {
                mod_data.name.clone()
            };
            add_diagnostic(
                &mut diagnostics,
                package_id,
                false,
                "Incompatible mods",
                incompatible_name,
            );
            add_diagnostic(
                &mut diagnostics,
                &normalized_incompatible,
                false,
                "Incompatible mods",
                name,
            );
        }

        for target in &mod_data.load_after {
            if active_indices
                .get(&normalized_package_id(target))
                .is_some_and(|target_index| index <= target_index)
            {
                add_diagnostic(
                    &mut diagnostics,
                    package_id,
                    true,
                    "Load order violation",
                    format!("Should load after {target}."),
                );
            }
        }

        for target in &mod_data.load_before {
            if active_indices
                .get(&normalized_package_id(target))
                .is_some_and(|target_index| index >= target_index)
            {
                add_diagnostic(
                    &mut diagnostics,
                    package_id,
                    true,
                    "Load order violation",
                    format!("Should load before {target}."),
                );
            }
        }

        let current_version = normalized_game_version(game_version);
        let supported_versions = mod_data
            .supported_versions
            .iter()
            .map(|version| normalized_game_version(version))
            .filter(|version| !version.is_empty())
            .collect::<HashSet<_>>();
        if !mod_data.version_warning_silenced
            && !supported_versions.is_empty()
            && !current_version.is_empty()
            && !supported_versions.contains(&current_version)
        {
            add_diagnostic(
                &mut diagnostics,
                package_id,
                true,
                "Version mismatch",
                format!("{current_version}."),
            );
        }
    }
    diagnostics
}

fn add_diagnostic(
    diagnostics: &mut HashMap<String, ModDiagnostics>,
    package_id: &str,
    warning: bool,
    title: &'static str,
    detail: String,
) {
    let state = diagnostics.entry(package_id.to_string()).or_default();
    let issues = if warning {
        &mut state.warnings
    } else {
        &mut state.errors
    };
    if let Some(issue) = issues.iter_mut().find(|issue| issue.title == title) {
        if !detail.is_empty() && !issue.details.contains(&detail) {
            issue.details.push(detail);
        }
    } else {
        issues.push(Diagnostic {
            title,
            details: if detail.is_empty() {
                Vec::new()
            } else {
                vec![detail]
            },
        });
    }
}

fn render_diagnostics(diagnostics: &ModDiagnostics, cx: &App) -> Div {
    let issue_rows = diagnostics
        .errors
        .iter()
        .map(|issue| ("Error", cx.theme().danger, issue))
        .chain(
            diagnostics
                .warnings
                .iter()
                .map(|issue| ("Warning", cx.theme().warning, issue)),
        )
        .map(|(severity, color, issue)| {
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(color)
                        .child(format!("{severity}: {}", issue.title)),
                )
                .children(issue.details.iter().map(|detail| {
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(detail.clone())
                }))
        });
    v_flex()
        .gap_2()
        .child(div().font_semibold().child("Active mod list checks"))
        .children(issue_rows)
}

fn format_issue_list(diagnostics: &ModDiagnostics) -> String {
    diagnostics
        .errors
        .iter()
        .map(|issue| format!("{}: {}", issue.title, issue.details.join(", ")))
        .chain(
            diagnostics
                .warnings
                .iter()
                .map(|issue| format!("{}: {}", issue.title, issue.details.join(", "))),
        )
        .collect::<Vec<_>>()
        .join(". ")
}

fn normalized_package_id(package_id: &str) -> String {
    let lowercase = package_id.to_lowercase();
    lowercase
        .strip_suffix("_steam")
        .unwrap_or(&lowercase)
        .to_string()
}

fn normalized_game_version(version: &str) -> String {
    let trimmed = version.trim();
    let unprefixed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let mut parts = unprefixed.split('.');
    match (parts.next(), parts.next()) {
        (Some(major), Some(minor)) if !major.is_empty() && !minor.is_empty() => {
            format!("{major}.{minor}")
        }
        _ => String::new(),
    }
}

fn workshop_page_urls(published_file_id: &str) -> Option<(String, String)> {
    let id = published_file_id.trim();
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    id.parse::<u64>().ok().filter(|id| *id > 0)?;
    Some((
        format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}"),
        format!("steam://url/CommunityFilePage/{id}"),
    ))
}
fn detail_row(label: &'static str, value: String) -> impl IntoElement {
    h_flex()
        .min_w_0()
        .gap_2()
        .child(div().text_sm().font_semibold().child(label))
        .child(div().min_w_0().flex_1().text_sm().child(value))
}
#[cfg(test)]
mod tests {
    use super::{ListSide, move_between_lists};

    #[test]
    fn filtered_row_transfer_uses_its_full_list_identity() {
        let mut active = Vec::new();
        let mut inactive = vec!["hidden.mod".to_string(), "visible.mod".to_string()];

        assert!(move_between_lists(
            &mut active,
            &mut inactive,
            ListSide::Inactive,
            "visible.mod",
            0,
        ));
        assert_eq!(active, vec!["visible.mod".to_string()]);
        assert_eq!(inactive, vec!["hidden.mod".to_string()]);
    }

    #[test]
    fn duplicate_normalized_ids_transfer_the_requested_occurrence() {
        let mut active = vec!["Example.Mod".to_string(), "example.mod_steam".to_string()];
        let mut inactive = Vec::new();

        assert!(move_between_lists(
            &mut active,
            &mut inactive,
            ListSide::Active,
            "example.mod_steam",
            1,
        ));
        assert_eq!(active, vec!["Example.Mod".to_string()]);
        assert_eq!(inactive, vec!["example.mod_steam".to_string()]);
    }
}
