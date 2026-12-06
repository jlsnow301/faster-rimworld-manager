use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{Link, StyledExt};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::{ScrollableElement, Scrollbar, ScrollbarMode};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    Icon, IconName, Selectable as _, Sizable as _, VirtualListScrollHandle, WindowExt as _, h_flex,
    v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::backend::mods::model::{InstalledMod, normalized_package_id};
use crate::backend::steam::model::{OutdatedWorkshopMod, SteamModPreview};

const CORE_PACKAGE_ID: &str = "ludeon.rimworld";
const KEY_CONTEXT: &str = "Workspace";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WorkspaceEvent {
    ActiveChanged,
    Selected(Option<String>),
    Unsubscribe(String),
    DeleteMod {
        path: String,
        unsubscribe_url: Option<String>,
    },
    CheckModUpdate(String),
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
    details_focus: FocusHandle,
    game_version: String,
    diagnostics: HashMap<String, ModDiagnostics>,
    diagnostic_counts: (usize, usize),
    steam_preview: Option<SteamModPreview>,
    steam_preview_image: Option<Arc<gpui_kit::Image>>,
    steam_preview_message: String,
    outdated: HashMap<String, SharedString>,
    editing_enabled: bool,
    library_loading: bool,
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
            details_focus: cx.focus_handle(),
            game_version: String::new(),
            diagnostics: HashMap::new(),
            diagnostic_counts: (0, 0),
            steam_preview_image: None,
            steam_preview: None,
            steam_preview_message: String::new(),
            outdated: HashMap::new(),
            editing_enabled: true,
            library_loading: false,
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

    pub(crate) fn installed_mods(&self) -> &[InstalledMod] {
        &self.mods
    }

    pub(crate) fn installed_at(&self, path: &str) -> Option<&InstalledMod> {
        self.mods.iter().find(|entry| entry.path == path)
    }

    pub(crate) fn remove_uninstalled_from_draft(
        &mut self,
        package_id: &str,
        installed: &[InstalledMod],
        cx: &mut Context<Self>,
    ) {
        let normalized = normalized_package_id(package_id);
        if installed
            .iter()
            .any(|entry| has_normalized_id(&entry.package_id, &normalized))
        {
            return;
        }
        if let Some(active) = &mut self.active {
            let previous_len = active.len();
            active.retain(|id| !has_normalized_id(id, &normalized));
            if active.len() != previous_len {
                self.refresh_after_list_change();
                cx.emit(WorkspaceEvent::ActiveChanged);
                cx.notify();
            }
        }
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

    pub(crate) fn set_library_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        self.library_loading = loading;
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
            self.outdated.insert(
                normalized_package_id(&item.package_id),
                workshop_update_details(item.steam_time_updated),
            );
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = match side {
            ListSide::Active => &mut self.active_list,
            ListSide::Inactive => &mut self.inactive_list,
        };
        list.focus_handle.focus(window, cx);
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

    fn can_edit_lists(&self) -> bool {
        self.editing_enabled && self.active.is_some()
    }

    fn list_ids(&self, side: ListSide) -> &[String] {
        match side {
            ListSide::Active => self.active.as_deref().unwrap_or_default(),
            ListSide::Inactive => &self.inactive,
        }
    }

    fn move_mod(&mut self, side: ListSide, index: usize, cx: &mut Context<Self>) {
        if !self.editing_enabled {
            return;
        }
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if transfer_mod(active, &mut self.inactive, side, index) {
            self.refresh_after_list_change();
            cx.emit(WorkspaceEvent::ActiveChanged);
            cx.notify();
        }
    }

    fn drop_mod(
        &mut self,
        drag: &ModDrag,
        target: ListSide,
        insertion: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if !self.can_edit_lists() {
            return;
        }
        let Some(index) = drag.index_in(self.list_ids(drag.side)) else {
            return;
        };
        if drag.side != target {
            self.move_mod(drag.side, index, cx);
        } else if let Some(insertion) = insertion {
            self.reorder_mod(target, index, insertion, cx);
        }
    }

    fn reorder_mod(
        &mut self,
        side: ListSide,
        source: usize,
        insertion: usize,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if !self.editing_enabled {
            return None;
        }
        let active = self.active.as_mut()?;
        let ids = match side {
            ListSide::Active => active,
            ListSide::Inactive => &mut self.inactive,
        };
        let list = match side {
            ListSide::Active => &self.active_list,
            ListSide::Inactive => &self.inactive_list,
        };
        let selected_source = list
            .keyboard_index
            .and_then(|index| list.visible.get(index))
            .is_some_and(|item| {
                item.index == source
                    && Some(item.package_id.as_str()) == self.selected_package_id.as_deref()
            });
        let destination = move_within_list(ids, side, source, insertion)?;
        if side == ListSide::Active {
            self.refresh_after_list_change();
            cx.emit(WorkspaceEvent::ActiveChanged);
        } else {
            self.refresh_visible(ListSide::Inactive);
        }
        let list = match side {
            ListSide::Active => &mut self.active_list,
            ListSide::Inactive => &mut self.inactive_list,
        };
        let visible = list
            .visible
            .binary_search_by_key(&destination, |item| item.index)
            .ok();
        if selected_source {
            list.keyboard_index = visible;
        }
        cx.notify();
        visible
    }

    fn reorder_selection(&mut self, side: ListSide, direction: isize, cx: &mut Context<Self>) {
        let list = match side {
            ListSide::Active => &self.active_list,
            ListSide::Inactive => &self.inactive_list,
        };
        let Some(package_id) = self.selected_package_id.as_deref() else {
            return;
        };
        let Some(index) = list
            .keyboard_index
            .filter(|&index| {
                list.visible
                    .get(index)
                    .is_some_and(|item| item.package_id == package_id)
            })
            .or_else(|| {
                list.visible
                    .iter()
                    .position(|item| item.package_id == package_id)
            })
        else {
            return;
        };
        let Some(neighbor) = index
            .checked_add_signed(direction)
            .and_then(|index| list.visible.get(index))
        else {
            return;
        };
        let source = list.visible[index].index;
        let insertion = neighbor.index + usize::from(direction > 0);
        if let Some(index) = self.reorder_mod(side, source, insertion, cx) {
            let list = match side {
                ListSide::Active => &mut self.active_list,
                ListSide::Inactive => &mut self.inactive_list,
            };
            list.keyboard_index = Some(index);
            list.scroll.scroll_to_item(index, ScrollStrategy::Center);
        }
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
        let update = self.outdated.get(&normalized_id).cloned();
        let package_id = visible.package_id.as_str().into();
        let name = mod_data
            .map_or(visible.package_id.as_str(), |mod_data| {
                mod_data.name.as_str()
            })
            .into();
        let errors = diagnostics.and_then(|state| format_issue_list(&state.errors));
        let warnings = diagnostics.and_then(|state| format_issue_list(&state.warnings));
        let selected = self
            .selected_package_id
            .as_deref()
            .is_some_and(|selected| normalized_package_id(selected) == normalized_id);
        let can_move = self.can_edit_lists()
            && !(side == ListSide::Active && normalized_id == CORE_PACKAGE_ID);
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
            official_icon: official_content_icon(&normalized_id),
            errors,
            warnings,
            update,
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

    fn open_mod_details(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mod_data) = self.selected_mod() else {
            return;
        };
        let fields = [
            (
                "Package ID",
                SharedString::from(mod_data.package_id.as_str()),
            ),
            ("Source", SharedString::from(mod_data.source.as_str())),
            ("Install path", SharedString::from(mod_data.path.as_str())),
            (
                "Steam Workshop ID",
                SharedString::from(
                    mod_data
                        .published_file_id
                        .as_deref()
                        .unwrap_or("Not available"),
                ),
            ),
        ];
        let description = if mod_data.description.is_empty() {
            "No XML description available.".into()
        } else {
            SharedString::from(mod_data.description.as_str())
        };
        let diagnostics = self
            .diagnostics
            .get(&normalized_package_id(&mod_data.package_id))
            .cloned();

        self.details_focus.focus(window, cx);
        window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .title("Mod details")
                .close_button(false)
                .child(
                    v_flex()
                        .gap_3()
                        .child(
                            DialogDescription::new()
                                .child("Information read from the installed mod."),
                        )
                        .children(
                            fields
                                .iter()
                                .map(|(label, value)| detail_row(label, value.clone())),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .border_t_1()
                                .border_color(cx.theme().border)
                                .pt_3()
                                .child(div().font_semibold().child("About this mod"))
                                .child(
                                    div()
                                        .text_sm()
                                        .whitespace_normal()
                                        .child(description.clone()),
                                ),
                        )
                        .when_some(diagnostics.as_ref(), |body, issues| {
                            body.child(render_diagnostics(issues, cx))
                        }),
                )
                .footer(
                    DialogFooter::new().child(
                        Button::new("close-mod-details")
                            .label("Close")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
        });
    }

    fn render_preview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut panel = v_flex()
            .min_w_0()
            .min_h_0()
            .flex_1()
            .self_start()
            .h(relative(0.75))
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
                            .tooltip("Close mod preview")
                            .small()
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.clear_selection(cx))),
                    )
                });
            panel = panel.child(header);
            if let Some(selected_id) = selected_id {
                panel = panel.child(
                    v_flex()
                        .min_h_0()
                        .flex_1()
                        .gap_3()
                        .overflow_y_scrollbar()
                        .child(detail_row("Package ID", selected_id.to_string()))
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child("This mod is not installed."),
                        )
                        .children(diagnostics_content),
                );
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
        let selected_package_id = &mod_data.package_id;
        let author = mod_data.author.clone();
        let version = mod_data.mod_version.clone();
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
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new("open-mod-details")
                                .icon(IconName::Info)
                                .accessibility_label("Show on-disk details")
                                .tooltip("Show on-disk details")
                                .small()
                                .ghost()
                                .track_focus(&self.details_focus)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_mod_details(window, cx);
                                })),
                        )
                        .child(
                            Button::new("clear-mod-preview")
                                .icon(IconName::WindowClose)
                                .accessibility_label("Close mod preview")
                                .tooltip("Close mod preview")
                                .small()
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| this.clear_selection(cx))),
                        ),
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
        let show_loading = self.library_loading && ids.is_empty();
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
                        render_mod_row(&entity, side_for_list, row, view.can_edit_lists(), cx)
                    })
                    .collect()
            },
        )
        .track_scroll(&list.scroll);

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
        let can_edit = self.can_edit_lists();

        v_flex()
            .min_w_0()
            .min_h_0()
            .flex_1()
            .gap_2()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().group_box)
            .py_3()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .px_3()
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
                    .px_3()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(severity_summary),
            )
            .child(
                h_flex()
                    .min_w_0()
                    .gap_1()
                    .px_3()
                    .child(Input::new(&search).small())
                    .child(
                        Button::new(match side {
                            ListSide::Inactive => "inactive-dim-filter",
                            ListSide::Active => "active-dim-filter",
                        })
                        .icon(if dim { IconName::Eye } else { IconName::EyeOff })
                        .accessibility_label(format!("Dim unmatched {title}"))
                        .tooltip(if dim {
                            "Show unmatched mods at full brightness"
                        } else {
                            "Dim unmatched mods"
                        })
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
                        .tooltip(if filter_warnings {
                            "Stop filtering by warnings"
                        } else {
                            "Filter to mods with warnings"
                        })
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
                        .tooltip(if filter_errors {
                            "Stop filtering by errors"
                        } else {
                            "Filter to mods with errors"
                        })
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
                    .relative()
                    .border_1()
                    .border_color(cx.theme().transparent)
                    .track_focus(&focus_handle)
                    .focus(move |style| style.border_color(focus_color))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        let modifiers = event.keystroke.modifiers;
                        let reorder = modifiers == Modifiers::alt();
                        if event.is_held || (modifiers.modified() && !reorder) {
                            return;
                        }
                        let direction = match event.keystroke.key.as_str() {
                            "up" => -1,
                            "down" => 1,
                            _ => return,
                        };
                        cx.stop_propagation();
                        if reorder {
                            this.reorder_selection(side, direction, cx);
                        } else {
                            this.navigate_selection(side, direction, window, cx);
                        }
                    }))
                    .when(can_edit, |element| {
                        element
                            .drag_over::<ModDrag>(move |style, drag, _, cx| {
                                if drag.side == side {
                                    style
                                } else {
                                    style.border_color(focus_color).bg(cx.theme().accent)
                                }
                            })
                            .on_drop(cx.listener(move |this, drag: &ModDrag, _, cx| {
                                this.drop_mod(drag, side, None, cx)
                            }))
                    })
                    .when(show_loading, |element| {
                        element.child(v_flex().children((0..4).map(|_| {
                            v_flex()
                                .h_10()
                                .justify_center()
                                .gap_1()
                                .px_3()
                                .border_b_1()
                                .border_color(cx.theme().border)
                                .child(Skeleton::new().w_32().h_3())
                                .child(Skeleton::new().w_20().h_2())
                        })))
                    })
                    .when(!show_loading && visible_len == 0, |element| {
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
                    .when(visible_len > 0, |element| {
                        element.child(virtual_list).child(
                            Scrollbar::vertical(&list.scroll)
                                .id(match side {
                                    ListSide::Inactive => "workspace-inactive-scrollbar",
                                    ListSide::Active => "workspace-active-scrollbar",
                                })
                                .mode(ScrollbarMode::Always),
                        )
                    }),
            )
    }
}
#[derive(Clone)]
struct ModDrag {
    side: ListSide,
    package_id: SharedString,
    name: SharedString,
    occurrence: usize,
}

impl ModDrag {
    fn index_in(&self, ids: &[String]) -> Option<usize> {
        package_index(ids, &self.package_id, self.occurrence)
    }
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

fn package_index(ids: &[String], package_id: &str, occurrence: usize) -> Option<usize> {
    let normalized = normalized_package_id(package_id);
    ids.iter()
        .enumerate()
        .filter(|(_, id)| has_normalized_id(id, &normalized))
        .nth(occurrence)
        .filter(|(_, id)| id.as_str() == package_id)
        .map(|(index, _)| index)
}

fn has_normalized_id(id: &str, normalized: &str) -> bool {
    if !id.is_ascii() {
        return normalized_package_id(id) == normalized;
    }
    let (base, suffix) = id.split_at(id.len().saturating_sub("_steam".len()));
    let id = if suffix.eq_ignore_ascii_case("_steam") {
        base
    } else {
        id
    };
    id.eq_ignore_ascii_case(normalized)
}

fn transfer_mod(
    active: &mut Vec<String>,
    inactive: &mut Vec<String>,
    side: ListSide,
    index: usize,
) -> bool {
    let (source, target) = match side {
        ListSide::Active => (active, inactive),
        ListSide::Inactive => (inactive, active),
    };
    let Some(package_id) = source.get(index) else {
        return false;
    };
    if side == ListSide::Active && has_normalized_id(package_id, CORE_PACKAGE_ID) {
        return false;
    }
    target.push(source.remove(index));
    true
}

fn reorder_destination(
    ids: &[String],
    side: ListSide,
    source: usize,
    insertion: usize,
) -> Option<usize> {
    if insertion > ids.len() {
        return None;
    }
    let destination = insertion - usize::from(source < insertion);
    if source == destination
        || (side == ListSide::Active
            && ids[source.min(destination)..=source.max(destination)]
                .iter()
                .any(|id| has_normalized_id(id, CORE_PACKAGE_ID)))
    {
        return None;
    }
    Some(destination)
}

fn move_within_list(
    ids: &mut [String],
    side: ListSide,
    source: usize,
    insertion: usize,
) -> Option<usize> {
    let destination = reorder_destination(ids, side, source, insertion)?;
    if source < destination {
        ids[source..=destination].rotate_left(1);
    } else {
        ids[destination..=source].rotate_right(1);
    }
    Some(destination)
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

fn mod_context_menu(
    menu: PopupMenu,
    workspace: &Entity<Workspace>,
    row: &ModDrag,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let view = workspace.read(cx);
    let normalized = normalized_package_id(&row.package_id);
    let can_move =
        view.can_edit_lists() && !(row.side == ListSide::Active && normalized == CORE_PACKAGE_ID);
    let installed = view
        .mod_indices
        .get(&normalized)
        .map(|index| &view.mods[*index]);
    let removable = installed.filter(|entry| {
        matches!(entry.source.as_str(), "local" | "workshop")
            && official_content_icon(&normalized).is_none()
    });
    let workshop_url = removable
        .filter(|entry| entry.source == "workshop")
        .and_then(|entry| entry.published_file_id.as_deref())
        .and_then(workshop_page_urls)
        .map(|(_, steam)| steam);
    let editable = view.editing_enabled;
    let row = row.clone();
    let weak = workspace.downgrade();
    let mut menu = menu.item(
        PopupMenuItem::new(match row.side {
            ListSide::Inactive => "Activate",
            ListSide::Active => "Deactivate",
        })
        .disabled(!can_move)
        .on_click({
            let weak = weak.clone();
            move |_, _, cx| {
                let _ = weak.update(cx, |view, cx| {
                    if let Some(index) = row.index_in(view.list_ids(row.side)) {
                        view.move_mod(row.side, index, cx);
                    }
                });
            }
        }),
    );
    if let Some(entry) = removable {
        if workshop_url.is_some() {
            let path = entry.path.clone();
            let weak = weak.clone();
            menu = menu.item(
                PopupMenuItem::new("Check for updates")
                    .disabled(!editable)
                    .on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |_, cx| {
                            cx.emit(WorkspaceEvent::CheckModUpdate(path.clone()))
                        });
                    }),
            );
        }
        let path = entry.path.clone();
        menu = menu
            .separator()
            .submenu("Remove", window, cx, move |mut menu, _, _| {
                if let Some(url) = &workshop_url {
                    let url = url.clone();
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new("Unsubscribe in Steam…")
                            .disabled(!editable)
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |_, cx| {
                                    cx.emit(WorkspaceEvent::Unsubscribe(url.clone()))
                                });
                            }),
                    );
                }
                let actions = [
                    ("Delete files…", None),
                    (
                        "Unsubscribe in Steam and delete files…",
                        workshop_url.clone(),
                    ),
                ];
                let count = if workshop_url.is_some() { 2 } else { 1 };
                for (label, unsubscribe_url) in actions.into_iter().take(count) {
                    let path = path.clone();
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .disabled(!editable)
                            .danger()
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |_, cx| {
                                    cx.emit(WorkspaceEvent::DeleteMod {
                                        path: path.clone(),
                                        unsubscribe_url: unsubscribe_url.clone(),
                                    })
                                });
                            }),
                    );
                }
                menu
            });
    }
    menu
}

#[derive(Clone, Copy)]
enum FilterKind {
    Dim,
    Warnings,
    Errors,
}

struct RowData {
    package_id: SharedString,
    identity: String,
    occurrence: usize,
    visible_index: usize,
    index: usize,
    name: SharedString,
    matches: bool,
    selected: bool,
    can_move: bool,
    official_icon: Option<AssetIconName>,
    errors: Option<SharedString>,
    warnings: Option<SharedString>,
    update: Option<SharedString>,
}
fn render_mod_row(
    workspace: &Entity<Workspace>,
    side: ListSide,
    row: RowData,
    can_edit: bool,
    cx: &mut App,
) -> AnyElement {
    let visible_index = row.visible_index;
    let package_id = row.package_id.clone();
    let select_workspace = workspace.clone();
    let row_name = row.name.clone();
    let selected = row.selected;
    let can_move = row.can_move;
    let menu_workspace = workspace.clone();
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
        name: row.name.clone(),
        occurrence: row.occurrence,
    };
    let drop_color = cx.theme().primary;
    let name_color = if row.errors.is_some() {
        cx.theme().danger
    } else if row.warnings.is_some() {
        cx.theme().warning
    } else {
        cx.theme().foreground
    };
    let mut accessibility_label = format!("Show details for {row_name}");
    for (prefix, detail) in [
        ("Errors: ", row.errors.as_ref()),
        ("Warnings: ", row.warnings.as_ref()),
        ("", row.update.as_ref()),
    ] {
        if let Some(detail) = detail {
            accessibility_label.push_str(". ");
            accessibility_label.push_str(prefix);
            accessibility_label.push_str(detail);
        }
    }
    h_flex()
        .id(format!("workspace-row-{identity}"))
        .w_full()
        .h(rems(2.))
        .relative()
        .min_w_0()
        .pr(Scrollbar::width())
        .border_b_1()
        .border_color(cx.theme().border)
        .when(can_move, |row| {
            row.on_drag(drag.clone(), |data, _, _, cx| cx.new(|_| data.clone()))
        })
        .child(
            Button::new(format!("select-mod-{identity}"))
                .w_full()
                .h_full()
                .min_w_0()
                .flex_1()
                .justify_start()
                .ghost()
                .rounded(ButtonRounded::None)
                .selected(selected)
                .accessibility_label(accessibility_label)
                .on_click(move |_, window, cx| {
                    select_workspace.update(cx, |this, cx| {
                        this.select_list_mod(side, visible_index, &package_id, window, cx);
                    });
                })
                .child(
                    h_flex()
                        .min_w_0()
                        .w_full()
                        .gap_2()
                        .opacity(if row.matches { 1. } else { 0.5 })
                        .when_some(row.official_icon, |element, icon| {
                            element.child(Icon::new(icon).xsmall().text_color(name_color))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_color(name_color)
                                .child(row_name),
                        )
                        .when_some(row.errors, |element, detail| {
                            element.child(row_status_icon(
                                "mod-errors",
                                AssetIconName::CircleAlert,
                                cx.theme().danger,
                                detail,
                            ))
                        })
                        .when_some(row.warnings, |element, detail| {
                            element.child(row_status_icon(
                                "mod-warnings",
                                AssetIconName::TriangleAlert,
                                cx.theme().warning,
                                detail,
                            ))
                        })
                        .when_some(row.update, |element, detail| {
                            element.child(row_status_icon(
                                "mod-workshop-update",
                                AssetIconName::Download,
                                cx.theme().muted_foreground,
                                detail,
                            ))
                        }),
                ),
        )
        .when(can_edit, |element| {
            element
                .child(row_drop_zone(workspace, side, row.index, false, drop_color))
                .child(row_drop_zone(workspace, side, row.index, true, drop_color))
        })
        .context_menu(move |menu, window, cx| {
            mod_context_menu(menu, &menu_workspace, &drag, window, cx)
        })
        .into_any_element()
}

fn row_drop_zone(
    workspace: &Entity<Workspace>,
    side: ListSide,
    row_index: usize,
    after: bool,
    color: Hsla,
) -> impl IntoElement {
    let insertion = row_index + usize::from(after);
    let target = workspace.clone();
    let workspace = workspace.clone();
    div()
        .absolute()
        .left_0()
        .right(Scrollbar::width())
        .h(relative(0.5))
        .map(|element| {
            if after {
                element.bottom_0()
            } else {
                element.top_0()
            }
        })
        .drag_over::<ModDrag>(move |style, drag, _, cx| {
            if drag.side != side {
                return style;
            }
            let workspace = workspace.read(cx);
            let ids = workspace.list_ids(side);
            if !drag
                .index_in(ids)
                .is_some_and(|index| reorder_destination(ids, side, index, insertion).is_some())
            {
                return style;
            }
            let style = style.border_color(color);
            if after {
                style.border_b_2()
            } else {
                style.border_t_2()
            }
        })
        .on_drop(move |drag: &ModDrag, _, cx| {
            target.update(cx, |workspace, cx| {
                workspace.drop_mod(drag, side, Some(insertion), cx);
            });
        })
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

fn official_content_icon(package_id: &str) -> Option<AssetIconName> {
    Some(match package_id {
        CORE_PACKAGE_ID => AssetIconName::Gamepad2,
        "ludeon.rimworld.royalty" => AssetIconName::Crown,
        "ludeon.rimworld.ideology" => AssetIconName::BookOpen,
        "ludeon.rimworld.biotech" => AssetIconName::Dna,
        "ludeon.rimworld.anomaly" => AssetIconName::Ghost,
        "ludeon.rimworld.odyssey" => AssetIconName::Rocket,
        _ => return None,
    })
}

fn row_status_icon(
    id: &'static str,
    icon: AssetIconName,
    color: Hsla,
    detail: SharedString,
) -> impl IntoElement {
    h_flex()
        .id(id)
        .flex_shrink_0()
        .child(Icon::new(icon).xsmall().text_color(color))
        .tooltip(move |window, cx| {
            Tooltip::new(detail.clone())
                .max_w(rems(20.))
                .whitespace_normal()
                .build(window, cx)
        })
}

fn format_issue_list(issues: &[Diagnostic]) -> Option<SharedString> {
    if issues.is_empty() {
        return None;
    }

    let mut text = String::new();
    for (index, issue) in issues.iter().enumerate() {
        if index > 0 {
            text.push_str(". ");
        }
        text.push_str(issue.title);
        for (index, detail) in issue.details.iter().enumerate() {
            text.push_str(if index == 0 { ": " } else { ", " });
            text.push_str(detail);
        }
    }
    Some(text.into())
}

fn workshop_update_details(timestamp: u64) -> SharedString {
    let updated = i64::try_from(timestamp)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0));
    match updated {
        Some(updated) => {
            format!("Steam update available. Latest Workshop update: {updated}").into()
        }
        None => "Steam update available. Latest Workshop update time is unavailable.".into(),
    }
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
fn detail_row(label: &'static str, value: impl Into<SharedString>) -> impl IntoElement {
    let value: SharedString = value.into();
    h_flex()
        .min_w_0()
        .gap_2()
        .child(div().text_sm().font_semibold().child(label))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_sm()
                .whitespace_normal()
                .child(value),
        )
}
#[cfg(test)]
mod tests {
    use super::{ListSide, move_within_list, package_index, transfer_mod};

    #[test]
    fn filtered_row_transfer_uses_its_full_list_identity() {
        let mut active = Vec::new();
        let mut inactive = vec!["hidden.mod".to_string(), "visible.mod".to_string()];

        let index = package_index(&inactive, "visible.mod", 0).unwrap();
        assert!(transfer_mod(
            &mut active,
            &mut inactive,
            ListSide::Inactive,
            index,
        ));
        assert_eq!(active, vec!["visible.mod".to_string()]);
        assert_eq!(inactive, vec!["hidden.mod".to_string()]);
    }

    #[test]
    fn duplicate_normalized_ids_transfer_the_requested_occurrence() {
        let mut active = vec!["Example.Mod".to_string(), "example.mod_steam".to_string()];
        let mut inactive = Vec::new();

        let index = package_index(&active, "example.mod_steam", 1).unwrap();
        assert!(transfer_mod(
            &mut active,
            &mut inactive,
            ListSide::Active,
            index,
        ));
        assert_eq!(active, vec!["Example.Mod".to_string()]);
        assert_eq!(inactive, vec!["example.mod_steam".to_string()]);
    }

    #[test]
    fn filtered_drop_inserts_without_swapping_or_reordering_hidden_rows() {
        let mut ids = ["first", "hidden-a", "hidden-b", "last", "tail"].map(str::to_owned);

        assert_eq!(move_within_list(&mut ids, ListSide::Active, 0, 4), Some(3));
        assert_eq!(ids, ["hidden-a", "hidden-b", "last", "first", "tail"]);
        assert_eq!(move_within_list(&mut ids, ListSide::Active, 4, 1), Some(1));
        assert_eq!(ids, ["hidden-a", "tail", "hidden-b", "last", "first"]);
    }

    #[test]
    fn active_core_cannot_be_reordered_or_crossed_when_hidden() {
        let mut ids = ["first", "Ludeon.RimWorld_STEAM", "last"].map(str::to_owned);

        assert_eq!(move_within_list(&mut ids, ListSide::Active, 0, 3), None);
        assert_eq!(move_within_list(&mut ids, ListSide::Active, 1, 0), None);
        assert_eq!(ids, ["first", "Ludeon.RimWorld_STEAM", "last"]);
    }

    #[test]
    fn dropping_on_an_adjacent_edge_without_changing_order_is_a_no_op() {
        let mut ids = ["first", "second"].map(str::to_owned);

        assert_eq!(move_within_list(&mut ids, ListSide::Inactive, 0, 1), None);
        assert_eq!(ids, ["first", "second"]);
    }

    #[test]
    fn an_occurrence_must_still_match_its_exact_package_id() {
        let ids = ["example.mod_steam", "Example.Mod"].map(str::to_owned);

        assert_eq!(package_index(&ids, "example.mod_steam", 1), None);
    }
}
