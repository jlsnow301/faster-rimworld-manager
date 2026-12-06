use std::{collections::HashSet, ops::Range, sync::Arc, time::Duration};

use gpui_kit::base::StyledExt;
use gpui_kit::component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::steam::{commands as steam, model::WorkshopUpdateCheckResult};

use super::{Page, Shell};

async fn download_preview(url: &str) -> Option<Arc<Image>> {
    const LIMIT: usize = 8 * 1024 * 1024;
    let url = reqwest::Url::parse(url).ok()?;
    let host = url.host_str()?;
    if url.scheme() != "https"
        || !(host.ends_with(".steamusercontent.com")
            || host.ends_with(".steamstatic.com")
            || host == "steamuserimages-a.akamaihd.net")
    {
        return None;
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .ok()?;
    let mut response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let format = match response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)?
        .to_str()
        .ok()?
        .split(';')
        .next()?
    {
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::Webp,
        "image/gif" => ImageFormat::Gif,
        _ => return None,
    };
    let length = usize::try_from(response.content_length().unwrap_or_default()).ok()?;
    if length > LIMIT {
        return None;
    }
    let mut bytes = Vec::with_capacity(length);
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > LIMIT - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    (!bytes.is_empty()).then(|| Arc::new(Image::from_bytes(format, bytes)))
}

pub(super) struct Workshop {
    search: Entity<InputState>,
    scroll: UniformListScrollHandle,
    result: Option<WorkshopUpdateCheckResult>,
    visible: Vec<usize>,
    selected: HashSet<String>,
    pub(super) checking: bool,
    pub(super) check_summary: Option<SharedString>,
    check_task: Option<Task<()>>,
    preview_task: Option<Task<()>>,
    dispatching: bool,
    _search_events: Subscription,
}

impl Workshop {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder("Search by mod name or package ID"));
        let search_events = cx.subscribe(&search, |this, search, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.workshop.filter(search.read(cx).value().as_ref());
                cx.notify();
            }
        });
        Self {
            search,
            scroll: UniformListScrollHandle::new(),
            result: None,
            visible: Vec::new(),
            selected: HashSet::new(),
            checking: false,
            check_summary: None,
            check_task: None,
            preview_task: None,
            dispatching: false,
            _search_events: search_events,
        }
    }

    pub(super) fn reset(&mut self) {
        self.check_task = None;
        self.checking = false;
        self.check_summary = None;
        self.result = None;
        self.visible.clear();
        self.selected.clear();
    }

    pub(super) fn available_update_count(&self) -> usize {
        self.result
            .as_ref()
            .map_or(0, |result| result.outdated_mods.len())
    }

    fn filter(&mut self, search: &str) {
        self.visible.clear();
        let search = search.trim().to_lowercase();
        if let Some(result) = &self.result {
            self.visible
                .extend(
                    result
                        .outdated_mods
                        .iter()
                        .enumerate()
                        .filter_map(|(ix, entry)| {
                            (search.is_empty()
                                || entry.name.to_lowercase().contains(&search)
                                || entry.package_id.to_lowercase().contains(&search))
                            .then_some(ix)
                        }),
                );
        }
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
}

fn describe_updates(result: &WorkshopUpdateCheckResult) -> String {
    let count = result.outdated_mods.len();
    match (count, result.checked_count, result.skipped_count) {
        (0, 0, 0) => "No Workshop mods checked.".into(),
        (0, 0, skipped) => format!("No Workshop mods could be checked ({skipped} skipped)."),
        (0, _, 0) => "No Workshop updates found.".into(),
        (0, _, skipped) => {
            format!("No Workshop updates found; {skipped} mods could not be checked.")
        }
        (1, _, 0) => "1 Workshop update available.".into(),
        (count, _, 0) => format!("{count} Workshop updates available."),
        (count, _, skipped) => format!(
            "Workshop updates available: {count}; mods that could not be checked: {skipped}."
        ),
    }
}

impl Shell {
    pub(super) fn open_or_check_updates(&mut self, cx: &mut Context<Self>) {
        if self.workshop.available_update_count() > 0 {
            self.set_page(Page::Workshop, cx);
        } else {
            self.check_updates(true, cx);
        }
    }

    pub(super) fn check_updates(&mut self, open_results: bool, cx: &mut Context<Self>) {
        if !self.has_workshop || self.workshop.checking || self.workshop.dispatching {
            return;
        }
        let settings = self.paths.clone();
        let manual = open_results || self.page == Page::Workshop;
        self.workshop.checking = true;
        self.workshop.check_summary = None;
        if manual {
            self.set_status("Checking Workshop mods…", cx);
        } else {
            cx.notify();
        }
        self.workshop.check_task = Some(self.network(
            async move { steam::check_outdated_mods(&settings).await },
            move |this, result, cx| {
                this.workshop.checking = false;
                match result {
                    Ok(result) => {
                        let status: SharedString = describe_updates(&result).into();
                        this.workshop.check_summary = Some(status.clone());
                        let has_updates = !result.outdated_mods.is_empty();
                        this.workshop.selected = result
                            .outdated_mods
                            .iter()
                            .map(|entry| entry.published_file_id.clone())
                            .collect();
                        this.workspace.update(cx, |workspace, cx| {
                            workspace.set_outdated(&result.outdated_mods, cx)
                        });
                        this.workshop.result = Some(result);
                        let search = this.workshop.search.read(cx).value();
                        this.workshop.filter(search.as_ref());
                        if open_results && has_updates && this.page == Page::Mods {
                            this.page = Page::Workshop;
                        }
                        if manual {
                            this.set_status(status, cx);
                        } else {
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        let error: SharedString = error.into();
                        this.workshop.check_summary = Some(error.clone());
                        if manual {
                            this.set_status(error, cx);
                        } else {
                            cx.notify();
                        }
                    }
                }
            },
            cx,
        ));
    }

    pub(super) fn check_mod_update(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.list_busy() || self.workshop.dispatching {
            return;
        }
        if self.workshop.checking {
            self.set_status(
                "A Workshop update check is already running. Try again when it finishes.",
                cx,
            );
            return;
        }
        let Some(entry) = self
            .workspace
            .read(cx)
            .installed_at(path)
            .filter(|entry| entry.source == "workshop")
            .cloned()
        else {
            return;
        };
        let name = entry.name.clone();
        let workshop_path = self.paths.workshop_path.clone();
        self.workshop.checking = true;
        self.set_status(format!("Checking {name} for updates…"), cx);
        self.workshop.check_task = Some(self.network(
            async move { steam::check_workshop_mod(&workshop_path, &entry).await },
            move |this, result, cx| {
                this.workshop.checking = false;
                let status = match result {
                    Ok(Some(_)) => format!("A Workshop update is available for {name}."),
                    Ok(None) => format!("{name} is up to date."),
                    Err(error) => format!("Could not check {name}: {error}"),
                };
                this.set_status(status, cx);
            },
            cx,
        ));
    }

    pub(super) fn fetch_preview(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        self.workshop.preview_task = None;
        self.workspace.update(cx, |workspace, cx| {
            workspace.set_steam_preview(
                None,
                None,
                if id.is_some() {
                    "Loading Steam Workshop details…"
                } else {
                    ""
                },
                cx,
            )
        });
        let Some(id) = id else { return };
        let id = id.to_owned();
        self.workshop.preview_task = Some(self.network(
            async move {
                let preview = steam::fetch_steam_mod_details(id).await?;
                let image = match preview
                    .as_ref()
                    .and_then(|details| details.preview_url.as_deref())
                {
                    Some(url) => download_preview(url).await,
                    None => None,
                };
                Ok((preview, image))
            },
            |this, result, cx| {
                let (preview, image, message) = match result {
                    Ok((Some(preview), image)) => (Some(preview), image, "".into()),
                    Ok((None, _)) => (None, None, "No Steam Workshop details found.".into()),
                    Err(error) => (None, None, error),
                };
                this.workspace.update(cx, |workspace, cx| {
                    workspace.set_steam_preview(preview, image, message, cx)
                });
            },
            cx,
        ));
    }

    fn dispatch_updates(&mut self, cx: &mut Context<Self>) {
        if self.workshop.dispatching || self.workshop.selected.is_empty() {
            return;
        }
        let Some(result) = &self.workshop.result else {
            return;
        };
        let urls = steam::workshop_download_urls(
            result
                .outdated_mods
                .iter()
                .filter(|entry| self.workshop.selected.contains(&entry.published_file_id))
                .map(|entry| entry.published_file_id.as_str()),
        );
        if urls.is_empty() {
            self.set_status("The selected Workshop mods have no valid Steam IDs.", cx);
            return;
        }
        self.workshop.dispatching = true;
        self.set_status("Sending Workshop updates to Steam…", cx);
        let job = cx.background_spawn(async move {
            let count = urls.len();
            let opened = urls
                .into_iter()
                .filter(|url| open::that(url).is_ok())
                .count();
            (opened, count)
        });
        cx.spawn(async move |this, cx| {
            let (opened, count) = job.await;
            let _ = this.update(cx, |this, cx| {
                this.finish_workshop_dispatch(opened, count, cx)
            });
        })
        .detach();
    }

    pub(super) fn finish_workshop_dispatch(
        &mut self,
        opened: usize,
        count: usize,
        cx: &mut Context<Self>,
    ) {
        self.workshop.dispatching = false;
        if opened == count && self.page == Page::Workshop {
            self.set_page(Page::Mods, cx);
        }
        let status = if opened == count {
            format!("Sent {count} Workshop requests to Steam. Keep Steam running and signed in.")
        } else if opened == 0 {
            "Could not open Steam. Start the Steam client and try again.".into()
        } else {
            format!(
                "Sent {opened} of {count} Workshop requests to Steam. Check that Steam is running and try again."
            )
        };
        self.set_status(status, cx);
    }

    fn render_update_row(&self, ix: usize, cx: &mut Context<Self>) -> Div {
        let entry = &self
            .workshop
            .result
            .as_ref()
            .map(|result| &result.outdated_mods[self.workshop.visible[ix]]);
        div()
            .flex()
            .items_center()
            .h_10()
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .when_some(*entry, |row, entry| {
                let id = entry.published_file_id.clone();
                row.child(
                    Checkbox::new(SharedString::from(id.clone()))
                        .checked(self.workshop.selected.contains(&id))
                        .disabled(self.workshop.dispatching)
                        .label(SharedString::from(entry.name.clone()))
                        .on_change(cx.listener(move |this, checked, _, cx| {
                            if *checked {
                                this.workshop.selected.insert(id.clone());
                            } else {
                                this.workshop.selected.remove(&id);
                            }
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(SharedString::from(entry.package_id.clone())),
                )
            })
    }

    pub(super) fn render_workshop(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let workshop = &self.workshop;
        let selected = workshop.selected.len();
        let visible = workshop.visible.len();
        let count = workshop
            .result
            .as_ref()
            .map_or(0, |result| result.outdated_mods.len());
        let skipped = workshop
            .result
            .as_ref()
            .map_or(0, |result| result.skipped_count);
        let checked = workshop
            .result
            .as_ref()
            .map_or(0, |result| result.checked_count);
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .p_4()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        Button::new("back-from-updates")
                            .small()
                            .outline()
                            .label("Back to mods")
                            .on_click(cx.listener(|this, _, _, cx| this.set_page(Page::Mods, cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_lg()
                            .font_semibold()
                            .child("Workshop updates"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{selected} of {count} selected")),
                    ),
            )
            .child("Select the outdated Workshop mods to send to Steam.")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&workshop.search).cleanable(true)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("Showing {visible} of {count} · {checked} checked")),
                    ),
            )
            .when(skipped > 0, |page| {
                page.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().warning)
                        .child(format!(
                            "Workshop mods that could not be checked: {skipped}."
                        )),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius)
                    .when(visible == 0, |body| {
                        body.child(div().p_4().text_color(cx.theme().muted_foreground).child(
                            if count == 0 {
                                "No Workshop updates to show."
                            } else {
                                "No outdated mods match this search."
                            },
                        ))
                    })
                    .when(visible > 0, |body| {
                        body.child(
                            uniform_list(
                                "outdated-workshop-mods",
                                visible,
                                cx.processor(|this, range: Range<usize>, _, cx| {
                                    range.map(|ix| this.render_update_row(ix, cx)).collect()
                                }),
                            )
                            .track_scroll(&workshop.scroll)
                            .size_full(),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        Button::new("recheck-updates")
                            .ghost()
                            .label(workshop.check_label_for_refresh())
                            .disabled(workshop.checking || workshop.dispatching)
                            .on_click(cx.listener(|this, _, _, cx| this.check_updates(false, cx))),
                    )
                    .child(
                        Button::new("update-selected")
                            .label(if workshop.dispatching {
                                "Sending to Steam…"
                            } else {
                                "Update selected mods"
                            })
                            .disabled(selected == 0 || workshop.dispatching || workshop.checking)
                            .on_click(cx.listener(|this, _, _, cx| this.dispatch_updates(cx))),
                    ),
            )
    }
}

impl Workshop {
    fn check_label_for_refresh(&self) -> &'static str {
        if self.checking {
            "Checking Workshop…"
        } else {
            "Check again"
        }
    }
}
