use gpui_kit::base::StyledExt;
use gpui_kit::component::{
    ActiveTheme, Disableable,
    button::{Button, ButtonVariants},
    input::{Input, InputContentType, InputEvent, InputState},
    scroll::ScrollableElement,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::{
    databases::{
        commands as databases,
        model::{DatabaseFileStatus, DatabaseKind},
    },
    paths::{
        commands as paths,
        model::{DetectedPaths, PathSettings},
    },
    steam::commands as steam,
};

use super::Shell;

const PATH_FIELDS: [&str; 4] = [
    "RimWorld installation",
    "RimWorld config folder",
    "Local mods folder",
    "Steam Workshop folder",
];
const DATABASES: [(DatabaseKind, &str, &str); 3] = [
    (
        DatabaseKind::CommunityRules,
        "Community rules",
        "Community-curated mod load-order rules.",
    ),
    (
        DatabaseKind::SteamWorkshop,
        "Steam Workshop",
        "Mod metadata and dependency information.",
    ),
    (
        DatabaseKind::NoVersionWarning,
        "No version warning",
        "Suppresses known false-positive game version warnings.",
    ),
];

pub(super) struct Settings {
    fields: [Entity<InputState>; 4],
    pub(super) path_message: SharedString,
    path_busy: bool,
    pub(super) database_busy: Option<DatabaseKind>,
    database_status: Option<Vec<DatabaseFileStatus>>,
    database_message: SharedString,
    key: Entity<InputState>,
    key_busy: bool,
    key_configured: bool,
    key_message: SharedString,
    _key_events: Subscription,
}

impl Settings {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let fields =
            PATH_FIELDS.map(|label| cx.new(|cx| InputState::new(window, cx).placeholder(label)));
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Enter your 32-character key")
                .masked(true)
        });
        let key_events = cx.subscribe(&key, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            fields,
            path_message: "".into(),
            path_busy: false,
            database_busy: None,
            database_status: None,
            database_message: "".into(),
            key,
            key_busy: cfg!(windows),
            key_configured: false,
            key_message: "".into(),
            _key_events: key_events,
        }
    }

    pub(super) fn paths(&self, cx: &App) -> PathSettings {
        let [game_path, config_path, local_mods_path, workshop_path] = self
            .fields
            .each_ref()
            .map(|field| field.read(cx).value().trim().to_owned());
        PathSettings {
            game_path,
            config_path,
            local_mods_path,
            workshop_path,
        }
    }

    pub(super) fn set_paths(&self, paths: &PathSettings, window: &mut Window, cx: &mut App) {
        self.update_fields(
            [
                Some(paths.game_path.clone()),
                Some(paths.config_path.clone()),
                Some(paths.local_mods_path.clone()),
                Some(paths.workshop_path.clone()),
            ],
            window,
            cx,
        );
    }

    fn update_fields(&self, values: [Option<String>; 4], window: &mut Window, cx: &mut App) {
        for (field, value) in self.fields.iter().zip(values) {
            if let Some(value) = value {
                field.update(cx, |state, cx| state.set_value(value, window, cx));
            }
        }
    }
}

impl Shell {
    pub(super) fn refresh_settings_status(&mut self, cx: &mut Context<Self>) {
        let Ok(config_dir) = self.config_directory() else {
            return;
        };
        let job = cx.background_spawn(async move {
            (
                databases::list_database_statuses(&config_dir),
                cfg!(windows).then(steam::steam_api_key_configured),
            )
        });
        cx.spawn(async move |this, cx| {
            let (databases, key) = job.await;
            let _ = this.update(cx, |this, cx| {
                this.settings.set_database_status(databases);
                this.settings.key_busy = false;
                match key {
                    Some(Ok(configured)) => this.settings.key_configured = configured,
                    Some(Err(error)) => this.settings.key_message = error.into(),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn detect_paths(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.path_busy = true;
        self.settings.path_message = "Detecting RimWorld paths…".into();
        cx.notify();
        let job = cx.background_spawn(async { paths::detect_rimworld_paths() });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.settings.path_busy = false;
                this.settings.path_message = match result {
                    Ok(DetectedPaths {
                        game_path,
                        config_path,
                        local_mods_path,
                        workshop_path,
                    }) => {
                        let mut values = [game_path, config_path, local_mods_path, workshop_path];
                        for (value, input) in values.iter_mut().zip(&this.settings.fields) {
                            if !input.read(cx).value().trim().is_empty() {
                                *value = None;
                            }
                        }
                        let found = values.iter().flatten().count();
                        this.settings.update_fields(values, window, cx);
                        if found == 0 {
                            "No empty paths could be filled. Existing paths were kept.".into()
                        } else {
                            format!("Filled {found} paths. Review and save the paths.").into()
                        }
                    }
                    Err(error) => error.into(),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn browse_path(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(PATH_FIELDS[ix].into()),
        });
        self.settings.path_busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.settings.path_busy = false;
                match result {
                    Ok(Ok(Some(mut paths))) => {
                        if let Some(path) = paths.pop() {
                            this.settings.fields[ix].update(cx, |state, cx| {
                                state.set_value(path.to_string_lossy().into_owned(), window, cx);
                            });
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.settings.path_message = error.to_string().into(),
                    Err(error) => this.settings.path_message = error.to_string().into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn download_database(&mut self, kind: DatabaseKind, cx: &mut Context<Self>) {
        let config_dir = match self.config_directory() {
            Ok(config_dir) => config_dir,
            Err(error) => {
                self.settings.database_message = error.into();
                cx.notify();
                return;
            }
        };
        let version = self.game_version().to_owned();
        self.settings.database_busy = Some(kind);
        self.settings.database_message = "".into();
        cx.notify();
        self.network(
            async move {
                let downloaded = databases::download_database(&config_dir, kind, version).await?;
                Ok((downloaded, databases::list_database_statuses(&config_dir)))
            },
            |this, result, cx| {
                this.settings.database_busy = None;
                match result {
                    Ok((downloaded, statuses)) => {
                        this.settings.database_message = match statuses {
                            Ok(statuses) => {
                                this.settings.database_status = Some(statuses);
                                format!("Database updated ({} bytes).", downloaded.bytes_downloaded).into()
                            }
                            Err(error) => {
                                let statuses = this.settings.database_status.get_or_insert_with(Vec::new);
                                let updated = DatabaseFileStatus { database: downloaded.database, last_modified: Some(downloaded.last_modified) };
                                if let Some(status) = statuses.iter_mut().find(|status| status.database == updated.database) {
                                    *status = updated;
                                } else {
                                    statuses.push(updated);
                                }
                                format!("Database updated, but its status could not be refreshed: {error}").into()
                            }
                        };
                        this.rescan_inventory(cx);
                    }
                    Err(error) => this.settings.database_message = error.into(),
                }
                cx.notify();
            },
            cx,
        )
        .detach();
    }

    fn save_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.settings.key.read(cx).value().to_string();
        self.settings.key_busy = true;
        self.settings.key_message = "Storing the Steam Web API key…".into();
        cx.notify();
        let job = cx.background_spawn(async move { steam::save_steam_api_key(key) });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.settings.key_busy = false;
                this.settings.key_message = match result {
                    Ok(()) => {
                        this.settings.key_configured = true;
                        this.settings
                            .key
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        "Steam Web API key saved.".into()
                    }
                    Err(error) => error.into(),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_key(&mut self, cx: &mut Context<Self>) {
        self.settings.key_busy = true;
        self.settings.key_message = "Removing the Steam Web API key…".into();
        cx.notify();
        let job = cx.background_spawn(async { steam::remove_steam_api_key() });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.settings.key_busy = false;
                this.settings.key_message = match result {
                    Ok(()) => {
                        this.settings.key_configured = false;
                        "Steam Web API key removed.".into()
                    }
                    Err(error) => error.into(),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn test_key(&mut self, cx: &mut Context<Self>) {
        self.settings.key_busy = true;
        self.settings.key_message = "Testing the Steam Web API connection…".into();
        cx.notify();
        self.network(
            steam::test_steam_api_connection(),
            |this, result, cx| {
                this.settings.key_busy = false;
                this.settings.key_message = match result {
                    Ok(()) => "Steam Web API connection verified.".into(),
                    Err(error) => error.into(),
                };
                cx.notify();
            },
            cx,
        )
        .detach();
    }

    pub(super) fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = &self.settings;
        let path_busy = self.list_busy() || settings.path_busy;
        div()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .p_5()
                    .max_w(rems(50.))
                    .mx_auto()
                    .child(div().text_xl().font_semibold().child("Settings"))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(div().font_semibold().child("RimWorld paths"))
                            .children(settings.fields.iter().enumerate().map(|(ix, field)| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_sm().child(PATH_FIELDS[ix]))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    Input::new(field)
                                                        .aria_label(PATH_FIELDS[ix])
                                                        .cleanable(true)
                                                        .disabled(path_busy),
                                                ),
                                            )
                                            .child(
                                                Button::new(("browse", ix))
                                                    .outline()
                                                    .label("Choose…")
                                                    .accessibility_label(format!(
                                                        "Choose {}",
                                                        PATH_FIELDS[ix]
                                                    ))
                                                    .disabled(path_busy)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.browse_path(ix, window, cx)
                                                        },
                                                    )),
                                            ),
                                    )
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Button::new("detect-paths")
                                            .outline()
                                            .label("Auto-detect paths")
                                            .disabled(path_busy)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.detect_paths(window, cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("save-paths")
                                            .label("Save paths")
                                            .disabled(path_busy)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.save_paths(window, cx)
                                            })),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(settings.path_message.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .pt_4()
                            .child(div().font_semibold().child("Databases"))
                            .children(DATABASES.into_iter().enumerate().map(
                                |(ix, (kind, label, description))| {
                                    let database_status: SharedString = match settings
                                        .database_status
                                        .as_ref()
                                        .and_then(|statuses| {
                                            statuses.iter().find(|status| status.database == kind)
                                        }) {
                                        None => "Status unavailable".into(),
                                        Some(status) => status
                                            .last_modified
                                            .and_then(|modified| i64::try_from(modified).ok())
                                            .and_then(chrono::DateTime::from_timestamp_millis)
                                            .map_or_else(
                                                || "Not downloaded".into(),
                                                |date| {
                                                    format!("Updated {}", date.date_naive()).into()
                                                },
                                            ),
                                    };
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(div().font_medium().child(label))
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(description),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(database_status),
                                        )
                                        .child(
                                            Button::new(("download-database", ix))
                                                .outline()
                                                .accessibility_label(format!(
                                                    "Download or update {label}"
                                                ))
                                                .label(if settings.database_busy == Some(kind) {
                                                    "Downloading…"
                                                } else {
                                                    "Download / update"
                                                })
                                                .disabled(self.list_busy())
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.download_database(kind, cx)
                                                })),
                                        )
                                },
                            ))
                            .when(!settings.database_message.is_empty(), |section| {
                                section.child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(settings.database_message.clone()),
                                )
                            }),
                    )
                    .child(self.render_credentials(cx)),
            )
    }

    fn render_credentials(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = &self.settings;
        let busy = settings.key_busy;
        let empty = settings.key.read(cx).value().trim().is_empty();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_4()
            .child(div().font_semibold().child("Steam Web API"))
            .when(!cfg!(windows), |section| {
                section.child("Steam Web API key storage is available on Windows.")
            })
            .when(cfg!(windows), |section| {
                section
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("Steam API keys are stored in Windows Credential Manager."),
                    )
                    .child(
                        Button::new("create-api-key")
                            .ghost()
                            .label("Get a Steam API key")
                            .on_click(|_, _, cx| {
                                cx.open_url("https://steamcommunity.com/dev/apikey")
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_sm().child("Steam Web API key"))
                            .child(
                                Input::new(&settings.key)
                                    .content_type(InputContentType::Password)
                                    .cleanable(true)
                                    .disabled(busy),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("save-key")
                                    .label("Save API key")
                                    .disabled(busy || empty)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.save_key(window, cx)
                                        }),
                                    ),
                            )
                            .child(
                                Button::new("test-key")
                                    .outline()
                                    .label("Test connection")
                                    .disabled(busy || !settings.key_configured)
                                    .on_click(cx.listener(|this, _, _, cx| this.test_key(cx))),
                            )
                            .child(
                                Button::new("remove-key")
                                    .outline()
                                    .label("Remove key")
                                    .disabled(busy || !settings.key_configured)
                                    .on_click(cx.listener(|this, _, _, cx| this.remove_key(cx))),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(if settings.key_message.is_empty() {
                                if busy {
                                    "Checking credential storage…"
                                } else if settings.key_configured {
                                    "A Steam Web API key is stored."
                                } else {
                                    "No Steam Web API key is stored."
                                }
                                .into()
                            } else {
                                settings.key_message.clone()
                            }),
                    )
            })
    }
}

impl Settings {
    fn set_database_status(&mut self, result: Result<Vec<DatabaseFileStatus>, String>) {
        match result {
            Ok(status) => self.database_status = Some(status),
            Err(error) => self.database_message = error.into(),
        }
    }
}
