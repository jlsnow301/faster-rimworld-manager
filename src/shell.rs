mod collections;
mod files;
mod settings;
mod workshop;

use std::{future::Future, path::PathBuf, sync::Arc};

use gpui_kit::base::StyledExt;
use gpui_kit::component::{
    ActiveTheme, Disableable, IconName, Sizable, ThemeMode,
    button::{Button, ButtonVariants},
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::{mod_lists::model::ConfigRevision, paths::model::PathSettings};

use crate::workspace::{Workspace, WorkspaceEvent};
use collections::Collections;
use settings::Settings;
use workshop::Workshop;

actions!(
    manager,
    [
        SaveList,
        ImportList,
        ExportList,
        ToggleSettings,
        RefreshMods
    ]
);

const CONTEXT: &str = "ModManager";

pub(crate) fn bind_keys(cx: &mut App) {
    let (save, import, export, settings) = if cfg!(target_os = "macos") {
        ("cmd-s", "cmd-o", "cmd-shift-e", "cmd-,")
    } else {
        ("ctrl-s", "ctrl-o", "ctrl-shift-e", "ctrl-,")
    };
    cx.bind_keys([
        KeyBinding::new(save, SaveList, Some(CONTEXT)),
        KeyBinding::new(import, ImportList, Some(CONTEXT)),
        KeyBinding::new(export, ExportList, Some(CONTEXT)),
        KeyBinding::new(settings, ToggleSettings, Some(CONTEXT)),
        KeyBinding::new("f5", RefreshMods, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Mods,
    Settings,
    Workshop,
    Collections,
}

enum FileActivity {
    LibraryLoad,
    Other,
}

type JobResult<T> = Result<T, String>;

struct NetworkJob<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for NetworkJob<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) struct Shell {
    workspace: Entity<Workspace>,
    focus: FocusHandle,
    settings: Settings,
    workshop: Workshop,
    collections: Collections,
    runtime: tokio::runtime::Handle,
    config_dir: Option<PathBuf>,
    paths: PathSettings,
    live_config: Option<Arc<ConfigRevision>>,
    page: Page,
    status: SharedString,
    installed_game_version: Option<String>,
    list_version: Option<String>,
    known_expansions: Option<Vec<String>>,
    imported_name: Option<SharedString>,
    saved: Option<files::Snapshot>,
    has_workshop: bool,
    official_content: Vec<&'static str>,
    file_activity: Option<FileActivity>,
    _workspace_events: Subscription,
    _collection_input_events: Subscription,
}

impl Shell {
    fn game_version(&self) -> &str {
        self.effective_version(self.list_version.as_deref())
    }

    fn effective_version<'a>(&'a self, list_version: Option<&'a str>) -> &'a str {
        version_for(self.installed_game_version.as_deref(), list_version)
    }

    pub(crate) fn new(
        window: &mut Window,
        runtime: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let workspace = cx.new(|cx| Workspace::new(window, cx));
        let settings = Settings::new(window, cx);
        let workshop = Workshop::new(window, cx);
        let collections = Collections::new(window, cx);
        let workspace_events =
            cx.subscribe_in(
                &workspace,
                window,
                |this, _, event, window, cx| match event {
                    WorkspaceEvent::ActiveChanged => {
                        this.refresh_collection_comparison(cx);
                        cx.notify();
                    }
                    WorkspaceEvent::Selected(id) => this.fetch_preview(id.as_deref(), cx),
                    WorkspaceEvent::Unsubscribe(url) => {
                        if !this.list_busy() {
                            this.open_unsubscribe_page(url, cx);
                        }
                    }
                    WorkspaceEvent::DeleteMod {
                        path,
                        unsubscribe_url,
                    } => {
                        this.confirm_mod_removal(path, unsubscribe_url.as_deref(), window, cx);
                    }
                    WorkspaceEvent::CheckModUpdate(path) => this.check_mod_update(path, cx),
                },
            );
        let collection_input_events = collections.subscribe_input(window, cx);
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| {
                if this.list_busy() {
                    return false;
                }
                if !this.is_dirty(cx) {
                    return true;
                }
                this.confirm_discard(window, cx, |_, window, _| window.remove_window());
                false
            })
            .unwrap_or(true)
        });
        let mut shell = Self {
            workspace,
            focus: cx.focus_handle(),
            settings,
            workshop,
            collections,
            runtime,
            config_dir: dirs::config_dir()
                .map(|directory| directory.join("faster-rimworld-manager")),
            paths: PathSettings::default(),
            live_config: None,
            page: Page::Mods,
            status: "".into(),
            installed_game_version: None,
            list_version: None,
            known_expansions: None,
            imported_name: None,
            saved: None,
            has_workshop: false,
            official_content: Vec::new(),
            file_activity: None,
            _workspace_events: workspace_events,
            _collection_input_events: collection_input_events,
        };
        window.focus(&shell.focus, cx);
        shell.load_collection_follows(cx);
        shell.load_paths(window, cx);
        shell
    }

    fn config_directory(&self) -> JobResult<PathBuf> {
        self.config_dir
            .clone()
            .ok_or_else(|| "Could not locate the application settings directory.".into())
    }

    fn set_status(&mut self, status: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = status.into();
        cx.notify();
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.workspace.read(cx).active_ids().is_some_and(|active| {
            self.saved.as_ref().is_none_or(|saved| {
                saved.active != active
                    || saved.known_expansions.as_slice()
                        != self.known_expansions.as_deref().unwrap_or_default()
                    || self.effective_version(saved.version.as_deref()) != self.game_version()
            })
        })
    }

    fn list_busy(&self) -> bool {
        self.file_activity.is_some() || self.settings.database_busy.is_some()
    }

    fn set_file_activity(&mut self, activity: Option<FileActivity>, cx: &mut Context<Self>) {
        let library_loading = matches!(activity, Some(FileActivity::LibraryLoad));
        let loading_changed =
            library_loading != matches!(self.file_activity, Some(FileActivity::LibraryLoad));
        let editing_enabled = activity.is_none();
        self.file_activity = activity;
        self.workspace.update(cx, |workspace, cx| {
            if loading_changed {
                workspace.set_library_loading(library_loading, cx);
            }
            workspace.set_editing_enabled(editing_enabled, cx);
        });
        cx.notify();
    }

    fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    fn confirm_discard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if !self.is_dirty(cx) {
            action(self, window, cx);
            return;
        }
        self.confirm(
            "Discard unsaved mod list changes?",
            "The changes have not been saved to RimWorld.",
            "Discard changes",
            window,
            cx,
            action,
        );
    }

    fn confirm(
        &mut self,
        title: &str,
        detail: &str,
        confirm_label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.set_file_activity(Some(FileActivity::Other), cx);
        let answer = window.prompt(
            PromptLevel::Warning,
            title,
            Some(detail),
            &["Cancel", confirm_label],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let confirmed = answer.await.is_ok_and(|index| index == 1);
            let _ = this.update_in(cx, |this, window, cx| {
                this.set_file_activity(None, cx);
                if confirmed {
                    action(this, window, cx);
                }
            });
        })
        .detach();
    }

    fn network<T: Send + 'static>(
        &self,
        future: impl Future<Output = JobResult<T>> + Send + 'static,
        finish: impl FnOnce(&mut Self, JobResult<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let mut job = NetworkJob(self.runtime.spawn(future));
        cx.spawn(async move |this, cx| {
            let result = (&mut job.0)
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result);
            let _ = this.update(cx, |this, cx| finish(this, result, cx));
        })
    }

    fn render_header(&self, dirty: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.list_busy();
        let settings = self.page == Page::Settings;
        let has_list = self.workspace.read(cx).active_ids().is_some();
        let (theme_mode, theme_icon, theme_label) = if cx.theme().is_dark() {
            (ThemeMode::Light, IconName::Sun, "Switch to light mode")
        } else {
            (ThemeMode::Dark, IconName::Moon, "Switch to dark mode")
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_5()
            .py_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child("Faster RimWorld Manager"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when_some(self.imported_name.clone(), |row, name| {
                        row.child(
                            div()
                                .max_w_40()
                                .truncate()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(name),
                        )
                    })
                    .when(dirty, |row| {
                        row.child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().warning)
                                .child("Unsaved changes"),
                        )
                    })
                    .child(
                        Button::new("import")
                            .small()
                            .outline()
                            .label("Import…")
                            .disabled(busy || settings)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.import_list(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("export")
                            .small()
                            .outline()
                            .label("Export…")
                            .disabled(busy || settings || !has_list)
                            .on_click(cx.listener(|this, _, _, cx| this.export_list(cx))),
                    )
                    .child(
                        Button::new("save")
                            .small()
                            .outline()
                            .label("Save")
                            .disabled(busy || settings || !has_list)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_list(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("settings")
                            .small()
                            .outline()
                            .label(if settings { "Back to mods" } else { "Settings" })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_settings(cx))),
                    )
                    .child(
                        Button::new("toggle-theme")
                            .small()
                            .ghost()
                            .icon(theme_icon)
                            .accessibility_label(theme_label)
                            .tooltip(theme_label)
                            .on_click(move |_, _, cx| crate::set_theme(theme_mode, cx)),
                    ),
            )
    }

    fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        let page = if self.page == Page::Settings {
            Page::Mods
        } else {
            Page::Settings
        };
        self.set_page(page, cx);
    }

    fn render_mods(&self, dirty: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.list_busy();
        let has_order = self
            .workspace
            .read(cx)
            .active_ids()
            .is_some_and(|ids| ids.len() >= 2);
        let version = format!("Game version {}", self.game_version());
        let collection_changes = self.collections.pending_change_count();
        let workshop_updates = self.workshop.available_update_count();
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap_3()
            .p_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(version),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("refresh")
                                    .small()
                                    .ghost()
                                    .label("Refresh")
                                    .disabled(busy)
                                    .tooltip("Reload installed mods and saved mod list")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.refresh_mods(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("restore")
                                    .small()
                                    .ghost()
                                    .label("Restore")
                                    .disabled(busy || self.saved.is_none() || !dirty)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.restore_list(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("workshop-collections")
                                    .small()
                                    .outline()
                                    .label("Collections")
                                    .when(collection_changes > 0, |button| {
                                        button.icon(IconName::Info)
                                    })
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.open_collections(cx)),
                                    ),
                            )
                            .child(
                                Button::new("workshop-updates")
                                    .small()
                                    .outline()
                                    .label("Updates")
                                    .when(workshop_updates > 0, |button| {
                                        button.icon(IconName::Info)
                                    })
                                    .when_some(self.workshop.check_summary.clone(), Button::tooltip)
                                    .disabled(busy || !self.has_workshop || self.workshop.checking)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.open_or_check_updates(cx)
                                        }),
                                    ),
                            )
                            .child(
                                Button::new("sort")
                                    .small()
                                    .outline()
                                    .label("Sort active mods")
                                    .disabled(busy || !has_order)
                                    .on_click(cx.listener(|this, _, _, cx| this.sort_list(cx))),
                            ),
                    ),
            )
            .child(div().flex_1().min_h_0().child(self.workspace.clone()))
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dirty = self.is_dirty(cx);
        let content = match self.page {
            Page::Mods => self.render_mods(dirty, cx).into_any_element(),
            Page::Settings => self.render_settings(cx).into_any_element(),
            Page::Workshop => self.render_workshop(cx).into_any_element(),
            Page::Collections => self.render_collections(cx).into_any_element(),
        };
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &SaveList, window, cx| this.save_list(window, cx)))
            .on_action(cx.listener(|this, _: &ImportList, window, cx| this.import_list(window, cx)))
            .on_action(cx.listener(|this, _: &ExportList, _, cx| this.export_list(cx)))
            .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| this.toggle_settings(cx)))
            .on_action(
                cx.listener(|this, _: &RefreshMods, window, cx| this.refresh_mods(window, cx)),
            )
            .child(self.render_header(dirty, cx))
            .child(div().flex_1().min_h_0().child(content))
            .child(
                div()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .px_5()
                    .py_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.status.clone()),
            )
    }
}

fn version_for<'a>(installed: Option<&'a str>, configured: Option<&'a str>) -> &'a str {
    installed
        .filter(|version| !version.is_empty())
        .or(configured.filter(|version| !version.is_empty()))
        .unwrap_or("1.4")
}

#[cfg(test)]
mod tests {
    use super::version_for;

    #[test]
    fn configured_version_is_used_without_an_installed_version() {
        assert_eq!(version_for(None, Some("1.7.1000")), "1.7.1000");
    }

    #[test]
    fn saving_without_version_metadata_uses_the_parent_default() {
        assert_eq!(version_for(None, Some("")), "1.4");
    }
}
