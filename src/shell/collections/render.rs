use gpui_kit::component::Icon;

use super::*;

impl Shell {
    pub(in crate::shell) fn render_collections(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = &self.collections;
        let len = match state.view {
            View::Sources => state.roots.len() + state.linked.len(),
            View::Diff => {
                state.change_count().max(1)
                    + 1
                    + if state.active_extras.is_empty() {
                        0
                    } else {
                        state.active_extras.len() + 1
                    }
            }
            View::Detail(_) => state.detail.rows.len(),
        };
        let diff = state.view == View::Diff;
        let root = match state.view {
            View::Detail(id) => state.roots.iter().find(|root| root.id == id),
            _ => None,
        };
        div().flex().flex_col().size_full().min_h_0().p_4().gap_3()
            .child(div().flex().items_center().gap_3()
                .child(Button::new("back-from-collections").small().outline().label("Back to mods")
                    .on_click(cx.listener(|this, _, _, cx| this.set_page(Page::Mods, cx))))
                .child(div().font_semibold().text_lg().child("Workshop collections")))
            .child(TabBar::new("collections-navigation").underline()
                .child(Tab::new().label("Followed collections"))
                .child(Tab::new().label(if state.change_count() == 0 { "Diff".to_owned() } else { format!("Diff ({})", state.change_count()) }))
                .selected_index(usize::from(diff))
                .on_click(cx.listener(|this, ix, _, cx| this.show_collection_view(if *ix == 0 { View::Sources } else { View::Diff }, cx))))
            .when(state.view == View::Sources, |page| page.child(div().flex().items_center().gap_2()
                .child(div().flex_1().min_w_0().child(Input::new(&state.input).cleanable(true)))
                .child(Button::new("add-collection").primary().label("Add collection")
                    .disabled(!self.can_edit_follows())
                    .on_click(cx.listener(|this, _, window, cx| this.add_collection(window, cx)))))
                .when_some(state.input_error, |page, error| page.child(message(error, cx.theme().warning))))
            .when_some(state.sync_error(), |page, error| page.child(message(error, cx.theme().warning)))
            .when(diff || root.is_some(), |page| page.when_some(state.inventory_issue.as_deref(), |page, issue| page.child(message(issue.to_owned(), cx.theme().warning))))
            .when(diff && state.has_incomplete_sources(), |page| page.child(message("Some collections have not finished checking. Recheck failed collections from their details.", cx.theme().warning)))
            .when_some(root, |page, root| page.child(self.render_collection_detail_header(root, cx)))
            .child(div().flex_1().min_h_0().border_1().border_color(cx.theme().border).rounded(cx.theme().radius)
                .when(len > 0, |body| body.child(uniform_list("collection-results", len,
                    cx.processor(|this, range: Range<usize>, _, cx| range.map(|ix| this.render_collection_row(ix, cx)).collect()),
                ).track_scroll(&state.scroll).size_full()))
                .when(len == 0, |body| body.child(div().p_4().child(message("Add a public RimWorld Workshop collection to compare it with your mods.", cx.theme().muted_foreground)))))
            .when(diff, |page| page.child(self.render_collection_diff_actions(cx)))
    }

    fn render_collection_diff_actions(&self, cx: &mut Context<Self>) -> Div {
        let busy = self.list_busy();
        let can_copy =
            !busy && self.collections.complete() && self.collections.missing().next().is_some();
        let can_select_all = self.can_select_all_additions();
        let shell = cx.entity().downgrade();
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(self.render_apply_collection_changes(cx))
            .child(
                Button::new("collection-diff-more")
                    .small()
                    .ghost()
                    .label("More")
                    .dropdown_menu(move |menu, _, _| {
                        let rescan = shell.clone();
                        let copy = shell.clone();
                        let select = shell.clone();
                        menu.item(
                            PopupMenuItem::new("Rescan installed mods")
                                .disabled(busy)
                                .on_click(move |_, _, cx| {
                                    let _ = rescan.update(cx, |this, cx| this.rescan_inventory(cx));
                                }),
                        )
                        .item(
                            PopupMenuItem::new("Copy missing links")
                                .disabled(!can_copy)
                                .on_click(move |_, _, cx| {
                                    let _ = copy.update(cx, |this, cx| {
                                        this.copy_missing_collection_links(cx)
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new("Select all additions")
                                .disabled(!can_select_all)
                                .on_click(move |_, _, cx| {
                                    let _ =
                                        select.update(cx, |this, cx| this.select_all_additions(cx));
                                }),
                        )
                    }),
            )
    }

    fn can_recheck_collection(&self, id: u64) -> bool {
        self.can_edit_follows()
            && self.collections.roots.iter().any(|root| {
                root.id == id && matches!(root.state, RootState::Ready | RootState::Failed(_))
            })
    }

    fn render_collection_detail_header(&self, root: &Root, cx: &mut Context<Self>) -> Div {
        let id = root.id;
        let state = &self.collections;
        let section_button =
            |id, heading, label, icon: Option<assets::IconName>, cx: &mut Context<Self>| {
                state
                    .detail
                    .rows
                    .iter()
                    .any(|row| matches!(row, DetailRow::Heading(title) if *title == heading))
                    .then(|| {
                        Button::new(id)
                            .small()
                            .ghost()
                            .when_some(icon, |button, icon| button.icon(Icon::new(icon).xsmall()))
                            .label(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let state = &this.collections;
                                if let Some(index) = state.detail.rows.iter().position(
                                |row| matches!(row, DetailRow::Heading(title) if *title == heading),
                            ) {
                                state.scroll.scroll_to_item(index, ScrollStrategy::Top);
                                cx.notify();
                            }
                            }))
                    })
            };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("back-from-collection-detail")
                            .small()
                            .ghost()
                            .label("Back to followed collections")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_collection_view(View::Sources, cx)
                            })),
                    )
                    .child(row_title(root_title(root)))
                    .children(section_button(
                        "show-collection-ignored",
                        "Ignored",
                        "Ignored",
                        Some(assets::IconName::CircleMinus),
                        cx,
                    ))
                    .children(section_button(
                        "show-collection-updates",
                        "Collection updates",
                        "Membership updates",
                        None,
                        cx,
                    ))
                    .child(
                        Button::new("recheck-collection")
                            .small()
                            .outline()
                            .label(if matches!(root.state, RootState::Loading { .. }) {
                                "Checking…"
                            } else {
                                "Recheck"
                            })
                            .disabled(!self.can_recheck_collection(id))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.can_recheck_collection(id) {
                                    this.fetch_collection(id, cx);
                                }
                            })),
                    ),
            )
            .when_some(
                match &root.state {
                    RootState::Paused => Some("Following paused."),
                    RootState::Failed(error) => Some(error.as_str()),
                    _ => None,
                },
                |header, status| header.child(message(status.to_owned(), cx.theme().warning)),
            )
            .when(!state.detail.items.is_empty(), |header| {
                header.child(self.render_collection_item_filters(cx))
            })
    }

    fn render_collection_item_filters(&self, cx: &mut Context<Self>) -> Div {
        let state = &self.collections;
        let filter = state.item_filter;
        div()
            .flex()
            .gap_2()
            .child(
                Button::new("collection-missing-only")
                    .small()
                    .outline()
                    .label("Missing only")
                    .selected(state.missing_filter_active())
                    .toggled(state.missing_filter_active())
                    .disabled(state.detail.compared.is_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_collection_item_filter(
                            ItemFilter {
                                missing_only: !filter.missing_only,
                                ..filter
                            },
                            cx,
                        )
                    })),
            )
            .when(state.missing_filter_active(), |bar| {
                bar.child(
                    Button::new("collection-dim-unmatched")
                        .small()
                        .ghost()
                        .label(if filter.dim_unmatched {
                            "Hide unmatched"
                        } else {
                            "Dim unmatched"
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_collection_item_filter(
                                ItemFilter {
                                    dim_unmatched: !filter.dim_unmatched,
                                    ..filter
                                },
                                cx,
                            )
                        })),
                )
            })
    }

    fn render_collection_row(&self, ix: usize, cx: &mut Context<Self>) -> Div {
        let state = &self.collections;
        let row = div()
            .flex()
            .w_full()
            .items_center()
            .h_10()
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border);
        match state.view {
            View::Sources if ix < state.roots.len() => {
                self.render_collection_source(row, &state.roots[ix], cx)
            }
            View::Sources => {
                let (id, title) = &state.linked[ix - state.roots.len()];
                let id = *id;
                row.child(row_title(title.clone()))
                    .child(message("Linked collection", cx.theme().muted_foreground))
                    .child(
                        Button::new(("add-linked-collection", id))
                            .small()
                            .outline()
                            .label("Add")
                            .disabled(!self.can_edit_follows())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.add_followed_collection(id, cx)
                            })),
                    )
            }
            View::Diff => self.render_collection_diff_row(row, ix, cx),
            View::Detail(source) => match state.detail.rows[ix] {
                DetailRow::Heading(title) => collection_section(row, title, cx),
                DetailRow::Message(text) => row.child(message(text, cx.theme().muted_foreground)),
                DetailRow::Update(change) => self.render_change_row(row, change, false, cx),
                DetailRow::Item(item) => self.render_collection_item(row, source, item, cx),
            },
        }
    }

    fn render_collection_source(&self, row: Div, root: &Root, cx: &mut Context<Self>) -> Div {
        let id = root.id;
        let title = SharedString::from(root_title(root));
        let paused = matches!(root.state, RootState::Paused);
        let loading = matches!(root.state, RootState::Loading { .. });
        let editable = self.can_edit_follows();
        let shell = cx.entity().downgrade();
        row.child(
            div().flex_1().min_w_0().child(
                Button::new(("open-collection-detail", id))
                    .small()
                    .ghost()
                    .w_full()
                    .min_w_0()
                    .accessibility_label(title.clone())
                    .tooltip(title.clone())
                    .child(div().w_full().truncate().text_left().child(title))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_collection_view(View::Detail(id), cx)
                    })),
            ),
        )
        .when_some(
            match root.state {
                RootState::Paused => Some("Paused"),
                RootState::Loading { .. } => Some("Checking…"),
                RootState::Failed(_) => Some("Check failed"),
                RootState::Ready => None,
            },
            |row, status| row.child(message(status, cx.theme().muted_foreground)),
        )
        .child(
            Button::new(("remove-collection", id))
                .small()
                .ghost()
                .label("Remove")
                .disabled(!editable)
                .on_click(
                    cx.listener(move |this, _, _, cx| this.remove_followed_collection(id, cx)),
                ),
        )
        .child(
            Button::new(("collection-more", id))
                .small()
                .ghost()
                .label("More")
                .dropdown_menu(move |menu, _, _| {
                    let shell = shell.clone();
                    menu.item(
                        PopupMenuItem::new(if paused {
                            "Resume following"
                        } else {
                            "Pause following"
                        })
                        .disabled(!editable || loading)
                        .on_click(move |_, _, cx| {
                            let _ =
                                shell.update(cx, |this, cx| this.toggle_collection_follow(id, cx));
                        }),
                    )
                }),
        )
    }

    fn render_collection_diff_row(&self, row: Div, ix: usize, cx: &mut Context<Self>) -> Div {
        let state = &self.collections;
        let changes = state.change_count();
        let extras_heading = changes.max(1) + 1;
        match ix {
            0 => collection_section(row, "Collection changes", cx),
            1 if changes == 0 => row.child(message(
                "No collection changes to review.",
                cx.theme().muted_foreground,
            )),
            ix if ix <= changes => self.render_change_row(row, ix - 1, true, cx),
            ix if ix == extras_heading => {
                collection_section(row, "Other active mods · not affected by Apply", cx)
            }
            ix => {
                let extra = &state.comparison.as_ref().unwrap().local_extras
                    [state.active_extras[ix - extras_heading - 1]];
                let identity = extra.package_id.as_deref().unwrap_or("Unknown package");
                let name = if extra.mod_names.is_empty() {
                    identity.to_owned()
                } else {
                    extra.mod_names.join(", ")
                };
                let show_identity = name != identity;
                row.child(row_title(name))
                    .when(show_identity, |row| {
                        row.child(
                            message(identity.to_owned(), cx.theme().muted_foreground)
                                .min_w_0()
                                .truncate(),
                        )
                    })
                    .when(extra.unverifiable_identity, |row| {
                        row.child(message(
                            "Unverifiable Workshop identity",
                            cx.theme().muted_foreground,
                        ))
                    })
            }
        }
    }

    fn render_collection_item(
        &self,
        row: Div,
        source: u64,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = &self.collections;
        let item = &state.detail.items[ix];
        let id = item.id();
        let ignored = state.ignored_in(source, id);
        let status = state
            .detail
            .compared
            .as_ref()
            .map(|items| &items[ix].status);
        let muted = cx.theme().muted_foreground;
        let warning = cx.theme().warning;
        let (label, detail, color) = match status {
            Some(ComparedStatus::Active { package_id }) => {
                ("Active", Some(package_id.as_str()), muted)
            }
            Some(ComparedStatus::InstalledInactive { package_id }) => {
                ("Installed · inactive", Some(package_id.as_str()), muted)
            }
            Some(ComparedStatus::Missing) => ("Missing", None, warning),
            Some(ComparedStatus::Ambiguous) => ("Ambiguous identity", None, warning),
            Some(ComparedStatus::Unavailable { reason }) => {
                ("Unavailable", Some(reason.as_str()), warning)
            }
            None => match item.details() {
                steam::ItemDetails::Available(_) => ("Not compared", None, muted),
                steam::ItemDetails::Unavailable(reason) => {
                    ("Unavailable", Some(reason.as_str()), warning)
                }
            },
        };
        let title = match item.details() {
            steam::ItemDetails::Available(title) => title.clone(),
            steam::ItemDetails::Unavailable(_) => format!("Workshop item {id}"),
        };
        row.when(
            ignored
                || (state.missing_filter_active()
                    && state.item_filter.dim_unmatched
                    && !matches!(status, Some(ComparedStatus::Missing))),
            |row| row.opacity(0.5),
        )
        .child(row_title(title))
        .child(
            message(
                if ignored { "Ignored" } else { label },
                if ignored { muted } else { color },
            )
            .flex_shrink_0(),
        )
        .when_some(detail, |row, detail| {
            row.child(message(detail.to_owned(), muted).min_w_0().truncate())
        })
        .child(self.render_item_ignore(source, id, ignored, cx))
        .when(
            matches!(item.details(), steam::ItemDetails::Available(_)),
            |row| {
                row.child(
                    Link::new(("workshop-item", id))
                        .href(workshop_url(id))
                        .open_with(|url, _, _, cx| cx.open_url(url))
                        .text_sm()
                        .child("Steam"),
                )
            },
        )
    }
}

fn root_title(root: &Root) -> String {
    root.collection.as_ref().map_or_else(
        || format!("Collection {}", root.id),
        |collection| collection.title().to_owned(),
    )
}

fn collection_section(row: Div, title: &'static str, cx: &App) -> Div {
    row.bg(cx.theme().muted).child(row_title(title))
}
