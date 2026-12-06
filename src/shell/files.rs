use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::{DialogDescription, DialogFooter},
};
use gpui_kit::*;

use crate::backend::{
    mod_lists::{
        commands as lists,
        import::parse_mod_list_file,
        model::{ConfigRevision, ModListSourceFormat, ParsedModList, SaveModListArgs},
    },
    mods::{commands as mods, inventory::RIMWORLD_GAME_CONTENT_NAMES, model::InstalledMod},
    paths::{commands as paths, detection::resolve_game_content_path, model::PathSettings},
};

use super::{FileActivity, JobResult, Page, Shell, version_for};

pub(super) struct Snapshot {
    pub(super) active: Vec<String>,
    pub(super) known_expansions: Vec<String>,
    pub(super) version: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProfileLoad {
    Rescan,
    Attach,
    Replace,
}

type LoadedConfig = JobResult<Option<(ConfigRevision, ParsedModList)>>;

fn missing_official_content(installed: &[&str], saved: &[String]) -> Vec<&'static str> {
    RIMWORLD_GAME_CONTENT_NAMES
        .iter()
        .filter_map(|&(id, name)| {
            let expected = id == "ludeon.rimworld"
                || saved.iter().any(|enabled| {
                    let (package, suffix) =
                        enabled.split_at_checked(id.len()).unwrap_or((enabled, ""));
                    package.eq_ignore_ascii_case(id)
                        && (suffix.is_empty() || suffix.eq_ignore_ascii_case("_steam"))
                });
            (expected && !installed.contains(&id)).then_some(name)
        })
        .collect()
}

struct Library {
    installed: JobResult<Vec<InstalledMod>>,
    config: Option<LoadedConfig>,
    version: Option<String>,
    version_error: Option<String>,
    inventory_issue: Option<String>,
}

fn load_library(
    config_dir: &Path,
    settings: &PathSettings,
    mode: ProfileLoad,
    list_version: Option<&str>,
) -> Library {
    let config =
        (mode != ProfileLoad::Rescan).then(|| lists::load_startup_mod_list(&settings.config_path));
    let (version, version_error) = match paths::detect_rimworld_version(&settings.game_path) {
        Ok(version) => (version, None),
        Err(error) => (None, Some(error)),
    };
    let saved_version = config
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .and_then(Option::as_ref)
        .and_then(|(_, list)| list.game_version.as_deref());
    let metadata_version = version_for(version.as_deref(), list_version.or(saved_version));
    let installed = mods::list_installed_mods(config_dir, settings, metadata_version);
    let inventory_issue = installed.as_ref().err().cloned().or_else(|| {
        let game = settings.game_path.trim();
        let local = settings.local_mods_path.trim();
        let workshop = settings.workshop_path.trim();
        if [game, local, workshop].iter().all(|path| path.is_empty()) {
            return Some("Set your mod folders in Settings before comparing.".into());
        }
        if !game.is_empty() && resolve_game_content_path(Path::new(game)).is_none() {
            return Some("The configured RimWorld installation is unavailable.".into());
        }
        [("Local mods", local), ("Workshop", workshop)]
            .into_iter()
            .find(|(_, path)| !path.is_empty() && !Path::new(path).is_dir())
            .map(|(label, path)| format!("The configured {label} folder is unavailable: {path}"))
    });
    Library {
        installed,
        inventory_issue,
        config,
        version,
        version_error,
    }
}

impl Shell {
    pub(super) fn load_paths(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(config_dir) = self.config_directory() else {
            self.set_status("Could not locate the application settings directory.", cx);
            return;
        };
        self.set_file_activity(Some(FileActivity::LibraryLoad), cx);
        self.set_status("Loading RimWorld mod lists…", cx);
        let job = cx.background_spawn(async move {
            let mut settings = paths::load_path_settings(&config_dir)?;
            let game_unset = settings.game_path.trim().is_empty();
            let config_unset = settings.config_path.trim().is_empty();
            if (game_unset || config_unset)
                && let Ok(detected) = paths::detect_rimworld_paths()
            {
                if game_unset && let Some(game_path) = detected.game_path {
                    settings.game_path = game_path;
                    if settings.local_mods_path.trim().is_empty() {
                        settings.local_mods_path = detected.local_mods_path.unwrap_or_default();
                    }
                    if settings.workshop_path.trim().is_empty() {
                        settings.workshop_path = detected.workshop_path.unwrap_or_default();
                    }
                }
                if config_unset && let Some(config_path) = detected.config_path {
                    settings.config_path = config_path;
                }
            }
            let needs_setup = !Path::new(&settings.game_path).is_dir()
                || !Path::new(&settings.config_path).is_dir();
            let library = load_library(&config_dir, &settings, ProfileLoad::Replace, None);
            Ok::<_, String>((settings, library, needs_setup))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.set_file_activity(None, cx);
                match result {
                    Ok((settings, library, needs_setup)) => {
                        this.settings.set_paths(&settings, window, cx);
                        this.paths = settings;
                        this.apply_library(library, ProfileLoad::Replace, cx);
                        if needs_setup {
                            this.prompt_rimworld_setup(window, cx);
                        }
                    }
                    Err(error) => this.set_status(error, cx),
                }
                this.refresh_settings_status(cx);
            });
        })
        .detach();
    }
    fn prompt_rimworld_setup(&self, window: &mut Window, cx: &mut Context<Self>) {
        let shell = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let shell = shell.clone();
            dialog
                .title("RimWorld setup needed")
                .child(DialogDescription::new().child(
                    "Could not find the RimWorld installation or configuration folder. RimWorld may not be installed or may not have been run yet. Launch the game once, then use Auto-detect in Settings or enter the paths manually.",
                ))
                .footer(
                    DialogFooter::new()
                        .child(Button::new("dismiss-setup").label("Not now").on_click(
                            |_, window, cx| window.close_dialog(cx),
                        ))
                        .child(
                            Button::new("open-setup-settings")
                                .primary()
                                .label("Open Settings")
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let _ = shell.update(cx, |shell, cx| {
                                        shell.set_page(Page::Settings, cx);
                                    });
                                }),
                        ),
                )
        });
    }

    fn apply_library(&mut self, library: Library, mode: ProfileLoad, cx: &mut Context<Self>) {
        self.installed_game_version = library.version;
        let mut active = if mode == ProfileLoad::Replace {
            None
        } else {
            self.workspace.read(cx).active_ids().map(<[String]>::to_vec)
        };
        let keeping_draft = active.is_some();
        let mut messages = Vec::new();
        if let Some(config) = library.config {
            self.live_config = None;
            self.saved = None;
            if !keeping_draft {
                self.list_version = None;
                self.known_expansions = None;
                self.imported_name = None;
            }
            match config {
                Ok(Some((revision, list))) => {
                    self.live_config = Some(Arc::new(revision));
                    if list.is_proposed {
                        messages.push("ModsConfig.xml does not exist. Save to create it.".into());
                    } else {
                        self.saved = Some(Snapshot {
                            active: list.package_ids.clone(),
                            known_expansions: list.known_expansions.clone().unwrap_or_default(),
                            version: list.game_version.clone(),
                        });
                    }
                    if self.list_version.is_none() {
                        self.list_version = list.game_version;
                    }
                    if self.known_expansions.is_none() {
                        self.known_expansions = list.known_expansions;
                    }
                    if !keeping_draft {
                        active = Some(list.package_ids);
                    }
                }
                Ok(None) if !keeping_draft => messages
                    .push("Import a list or configure your RimWorld paths in Settings.".into()),
                Ok(None) => {}
                Err(error) => messages.push(error),
            }
        }
        let installed = match library.installed {
            Ok(installed) => {
                if messages.is_empty() {
                    messages.push(format!("{} installed mods", installed.len()));
                }
                installed
            }
            Err(error) => {
                messages.push(format!("Could not scan installed mods: {error}"));
                Vec::new()
            }
        };
        if let Some(error) = library.version_error {
            messages.push(error);
        }
        self.apply_inventory(installed, active, cx);
        self.collections.inventory_issue = library.inventory_issue;
        self.refresh_collection_comparison(cx);
        self.set_status(messages.join(" "), cx);
        self.check_updates(false, cx);
        self.stage_downloaded_collections(cx);
    }

    fn apply_inventory(
        &mut self,
        installed: Vec<InstalledMod>,
        active: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        self.has_workshop = installed.iter().any(|entry| entry.source == "workshop");
        self.official_content.clear();
        self.official_content
            .extend(RIMWORLD_GAME_CONTENT_NAMES.iter().filter_map(|&(id, _)| {
                installed
                    .iter()
                    .any(|entry| {
                        entry.source == "game" && entry.package_id.eq_ignore_ascii_case(id)
                    })
                    .then_some(id)
            }));
        self.workshop.reset();
        let version = self.game_version();
        self.workspace.update(cx, |workspace, cx| {
            workspace.set_library(installed, active, version, cx)
        });
    }

    pub(super) fn open_unsubscribe_page(&mut self, url: &str, cx: &mut Context<Self>) -> bool {
        match open::that(url) {
            Ok(()) => {
                self.set_status(
                    "Choose Unsubscribe in Steam, then refresh the mod lists.",
                    cx,
                );
                true
            }
            Err(error) => {
                self.set_status(
                    format!("Could not open the Workshop item in Steam: {error}"),
                    cx,
                );
                false
            }
        }
    }

    pub(super) fn confirm_mod_removal(
        &mut self,
        path: &str,
        unsubscribe_url: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.list_busy() {
            return;
        }
        let Some(entry) = self.workspace.read(cx).installed_at(path).cloned() else {
            return;
        };
        if unsubscribe_url.is_some_and(|url| !self.open_unsubscribe_page(url, cx)) {
            return;
        }
        let detail = if unsubscribe_url.is_some() {
            format!(
                "Unsubscribe in Steam first. Then return here to permanently delete any files still at {}. If this mod is active and no other copy remains, it will be removed from the unsaved load order.",
                entry.path
            )
        } else {
            format!(
                "Permanently delete {}? If this mod is active and no other copy remains, it will be removed from the unsaved load order. Steam may download subscribed mods again.",
                entry.path
            )
        };
        let title = format!("Delete files for “{}”?", entry.name);
        let after_unsubscribe = unsubscribe_url.is_some();
        let label = if after_unsubscribe {
            "I unsubscribed; delete files"
        } else {
            "Delete files"
        };
        self.confirm(&title, &detail, label, window, cx, move |this, _, cx| {
            let settings = this.paths.clone();
            let list_version = this.list_version.clone();
            let package_id = entry.package_id.clone();
            this.file_job(
                FileActivity::LibraryLoad,
                "Deleting mod files…",
                move |config_dir| {
                    mods::delete_mod(&settings, &entry, after_unsubscribe)?;
                    Ok(load_library(
                        config_dir,
                        &settings,
                        ProfileLoad::Rescan,
                        list_version.as_deref(),
                    ))
                },
                move |this, result, cx| match result {
                    Ok(library) => {
                        if let Ok(installed) = &library.installed {
                            this.workspace.update(cx, |view, cx| {
                                view.remove_uninstalled_from_draft(&package_id, installed, cx)
                            });
                        }
                        this.apply_library(library, ProfileLoad::Rescan, cx);
                    }
                    Err(error) => this.set_status(error, cx),
                },
                cx,
            );
        });
    }

    pub(super) fn refresh_mods(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_busy() || self.page != Page::Mods {
            return;
        }
        self.confirm_discard(window, cx, |this, _, cx| {
            this.reload(ProfileLoad::Replace, cx)
        });
    }

    pub(super) fn rescan_inventory(&mut self, cx: &mut Context<Self>) {
        self.reload(ProfileLoad::Rescan, cx);
    }

    fn reload(&mut self, mode: ProfileLoad, cx: &mut Context<Self>) {
        let settings = self.paths.clone();
        let list_version = if mode == ProfileLoad::Rescan {
            self.list_version.clone()
        } else {
            None
        };
        self.file_job(
            FileActivity::LibraryLoad,
            "Loading RimWorld mods…",
            move |config_dir| {
                Ok(load_library(
                    config_dir,
                    &settings,
                    mode,
                    list_version.as_deref(),
                ))
            },
            move |this, result, cx| match result {
                Ok(library) => this.apply_library(library, mode, cx),
                Err(error) => this.set_status(error, cx),
            },
            cx,
        );
    }

    pub(super) fn save_paths(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_busy() {
            return;
        }
        let settings = self.settings.paths(cx);
        let mode = if settings.config_path == self.paths.config_path
            && (self.live_config.is_some() || self.paths.config_path.is_empty())
        {
            ProfileLoad::Rescan
        } else if (self.paths.config_path.is_empty()
            || settings.config_path == self.paths.config_path)
            && self.workspace.read(cx).active_ids().is_some()
        {
            ProfileLoad::Attach
        } else {
            ProfileLoad::Replace
        };
        let apply = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let list_version = if mode == ProfileLoad::Replace {
                None
            } else {
                this.list_version.clone()
            };
            this.file_job(
                FileActivity::LibraryLoad,
                "Saving paths and loading mods…",
                move |config_dir| {
                    paths::save_path_settings(config_dir, &settings)?;
                    let library =
                        load_library(config_dir, &settings, mode, list_version.as_deref());
                    Ok((settings, library))
                },
                move |this, result, cx| match result {
                    Ok((settings, library)) => {
                        this.paths = settings;
                        this.settings.path_message = "Paths saved.".into();
                        this.apply_library(library, mode, cx);
                    }
                    Err(error) => {
                        this.settings.path_message = error.clone().into();
                        this.set_status(error, cx);
                    }
                },
                cx,
            );
        };
        if mode == ProfileLoad::Replace {
            self.confirm_discard(window, cx, apply);
        } else {
            apply(self, window, cx);
        }
    }

    pub(super) fn import_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_busy() || self.page == Page::Settings {
            return;
        }
        self.confirm_discard(window, cx, |this, _, cx| {
            this.set_file_activity(Some(FileActivity::Other), cx);
            let answer = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Import RimWorld mod list".into()),
            });
            cx.spawn(async move |this, cx| {
                let result = match answer.await {
                    Ok(Ok(Some(mut paths))) => match paths.pop() {
                        Some(path) => {
                            cx.background_executor()
                                .spawn(async move {
                                    let source = path
                                        .file_name()
                                        .unwrap_or(path.as_os_str())
                                        .to_string_lossy()
                                        .into_owned();
                                    parse_mod_list_file(&path).map(|list| Some((source, list)))
                                })
                                .await
                        }
                        None => Ok(None),
                    },
                    Ok(Ok(None)) => Ok(None),
                    Ok(Err(error)) => Err(error.to_string()),
                    Err(error) => Err(error.to_string()),
                };
                let _ = this.update(cx, |this, cx| {
                    this.set_file_activity(None, cx);
                    match result {
                        Ok(Some((name, list))) => {
                            if let Some(version) = list.game_version {
                                this.list_version = Some(version);
                            }
                            if let Some(expansions) = list.known_expansions {
                                this.known_expansions = Some(expansions);
                            }
                            this.imported_name = Some(name.into());
                            this.set_active_ids(list.package_ids, cx);
                            let source = match list.source_format {
                                ModListSourceFormat::ModsConfigXml => "a RimWorld config",
                                ModListSourceFormat::SavegameXml => "a RimWorld save",
                                ModListSourceFormat::SavedModListXml => "a saved mod list",
                                ModListSourceFormat::RimSortJson => "a RimSort list",
                                ModListSourceFormat::Text => "a text list",
                            };
                            this.set_status(format!("Imported mods from {source}."), cx);
                        }
                        Ok(None) => cx.notify(),
                        Err(error) => this.set_status(error, cx),
                    }
                });
            })
            .detach();
        });
    }

    pub(super) fn export_list(&mut self, cx: &mut Context<Self>) {
        if self.list_busy() || self.page == Page::Settings {
            return;
        }
        let Some(active) = self.workspace.read(cx).active_ids().map(<[String]>::to_vec) else {
            return;
        };
        let directory = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let answer = cx.prompt_for_new_path(&directory, Some("active-mods.txt"));
        self.set_file_activity(Some(FileActivity::Other), cx);
        cx.spawn(async move |this, cx| {
            let result = match answer.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            let mut path = path;
                            match path.extension() {
                                None => {
                                    path.set_extension("txt");
                                }
                                Some(extension) if extension.eq_ignore_ascii_case("txt") => {}
                                Some(_) => {
                                    return Err("Export the active list to a .txt file.".into());
                                }
                            }
                            lists::export_active_mod_list(path, active).map(Some)
                        })
                        .await
                }
                Ok(Ok(None)) => Ok(None),
                Ok(Err(error)) => Err(error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            let _ = this.update(cx, |this, cx| {
                this.set_file_activity(None, cx);
                match result {
                    Ok(Some(path)) => {
                        this.set_status(format!("Exported active mods to {}", path.display()), cx)
                    }
                    Ok(None) => cx.notify(),
                    Err(error) => this.set_status(error, cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn save_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_busy()
            || self.page == Page::Settings
            || self.workspace.read(cx).active_ids().is_none()
        {
            return;
        }
        if self.live_config.is_none() {
            self.set_status("Choose a RimWorld config folder in Settings, or refresh after repairing ModsConfig.xml.", cx);
            return;
        }
        let persisted = self
            .saved
            .as_ref()
            .map_or(&[][..], |saved| saved.active.as_slice());
        let missing = missing_official_content(&self.official_content, persisted);
        if missing.is_empty() {
            self.write_mod_list(cx);
        } else {
            let detail = format!(
                "The configured RimWorld installation did not provide: {}. Saving writes the active list as shown. Cancel to check your installation path.",
                missing.join(", ")
            );
            self.confirm(
                "Save with missing official content?",
                &detail,
                "Save anyway",
                window,
                cx,
                |this, _, cx| this.write_mod_list(cx),
            );
        }
    }

    fn write_mod_list(&mut self, cx: &mut Context<Self>) {
        let Some(revision) = self.live_config.clone() else {
            return;
        };
        let Some(active) = self.workspace.read(cx).active_ids() else {
            return;
        };
        let version = self.game_version().to_owned();
        let args = SaveModListArgs {
            active_mods: active.to_vec(),
            known_expansions: self.known_expansions.clone().unwrap_or_default(),
            version,
        };
        self.file_job(
            FileActivity::Other,
            "Saving mod list…",
            move |_| {
                let revision = lists::save_mod_list(&revision, &args)?;
                Ok((
                    revision,
                    Snapshot {
                        active: args.active_mods,
                        known_expansions: args.known_expansions,
                        version: Some(args.version),
                    },
                ))
            },
            move |this, result, cx| match result {
                Ok((revision, snapshot)) => {
                    this.live_config = Some(Arc::new(revision));
                    this.list_version = snapshot.version.clone();
                    this.saved = Some(snapshot);
                    this.imported_name = None;
                    this.set_status("Changes saved to ModsConfig.xml.", cx);
                }
                Err(error) => this.set_status(error, cx),
            },
            cx,
        );
    }

    pub(super) fn restore_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_busy() || self.saved.is_none() {
            return;
        }
        self.confirm_discard(window, cx, |this, _, cx| {
            if let Some(saved) = &this.saved {
                let active = saved.active.clone();
                this.known_expansions = Some(saved.known_expansions.clone());
                this.list_version.clone_from(&saved.version);
                this.imported_name = None;
                this.set_active_ids(active, cx);
                this.set_status("Restored the saved mod list.", cx);
            }
        });
    }

    pub(super) fn sort_list(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self.workspace.read(cx).active_ids() else {
            return;
        };
        if self.list_busy() || active.len() < 2 {
            return;
        }
        let active = active.to_vec();
        let settings = self.paths.clone();
        let version = self.game_version().to_owned();
        self.file_job(
            FileActivity::Other,
            "Sorting active mods…",
            move |config_dir| mods::sort_active_mods(config_dir, &settings, &version, active),
            |this, result, cx| match result {
                Ok(sorted) => {
                    this.set_active_ids(sorted, cx);
                    this.set_status("Active mods sorted.", cx);
                }
                Err(error) => this.set_status(error, cx),
            },
            cx,
        );
    }

    pub(super) fn set_active_ids(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let version = self.game_version();
        self.workspace.update(cx, |workspace, cx| {
            workspace.set_game_version(version, cx);
            workspace.set_active_ids(ids, cx);
        });
        self.refresh_collection_comparison(cx);
    }

    pub(super) fn file_job<T: Send + 'static>(
        &mut self,
        activity: FileActivity,
        message: &'static str,
        work: impl FnOnce(&Path) -> JobResult<T> + Send + 'static,
        finish: impl FnOnce(&mut Self, JobResult<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let config_dir = match self.config_directory() {
            Ok(config_dir) => config_dir,
            Err(error) => {
                self.set_status(error, cx);
                return;
            }
        };
        self.set_file_activity(Some(activity), cx);
        self.set_status(message, cx);
        let job = cx.background_spawn(async move { work(&config_dir) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.set_file_activity(None, cx);
                finish(this, result, cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::missing_official_content;

    #[test]
    fn previously_enabled_dlc_is_required_even_with_a_steam_suffix() {
        assert_eq!(
            missing_official_content(
                &["ludeon.rimworld"],
                &["Ludeon.RimWorld.Royalty_STEAM".into()]
            ),
            ["RimWorld - Royalty"],
        );
    }

    #[test]
    fn core_is_required_even_for_an_explicitly_empty_list() {
        assert_eq!(missing_official_content(&[], &[]), ["Core"]);
    }
}
