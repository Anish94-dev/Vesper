use crate::app::{compact_url, page_icon, search_field, toggle_switch, BrowserApp, ConfirmKind};
use crate::config::*;
use crate::platform;
use crate::storage::DownloadStatus;
use crate::theme::{
    self, bold_font, cr, paint_icon, paint_logo, paint_site_tile, paint_text_clipped, ui_font, Icon,
    Palette,
};
use egui::{
    Align, Align2, Color32, CursorIcon, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2,
};

impl BrowserApp {
    pub(crate) fn page_loading(&self, ui: &Ui, content: Rect, pal: &Palette, title: &str, url: &str, loading: bool) {
        ui.painter().rect_filled(content, 0.0, pal.bg);
        let center = content.center();
        let tile = Rect::from_center_size(Pos2::new(center.x, center.y - 34.0), Vec2::splat(46.0));
        paint_site_tile(ui.painter(), tile, url, pal, self.private);
        paint_text_clipped(
            ui.painter(),
            Rect::from_center_size(Pos2::new(center.x, center.y + 14.0), Vec2::new(420.0, 26.0)),
            if title.trim().is_empty() { url } else { title },
            bold_font(17.0),
            pal.text,
            Align2::CENTER_CENTER,
        );
        ui.painter().text(
            Pos2::new(center.x, center.y + 42.0),
            Align2::CENTER_CENTER,
            if loading { "Connecting to the page…" } else { "Preparing the page…" },
            ui_font(13.0),
            pal.muted,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn page_crashed(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        content: Rect,
        pal: &Palette,
        reason: &str,
        url: &str,
        title: &str,
    ) {
        ui.painter().rect_filled(content, 0.0, pal.bg);
        let card_w = 500.0_f32.min(content.width() - 40.0);
        let card_h = 350.0;
        let card = Rect::from_center_size(content.center(), Vec2::new(card_w, card_h));
        ui.painter().rect_filled(card, cr(18.0), pal.surface);
        ui.painter().rect_stroke(card, cr(18.0), Stroke::new(1.0, pal.border), StrokeKind::Inside);
        let icon_tile = Rect::from_center_size(Pos2::new(card.center().x, card.top() + 62.0), Vec2::splat(52.0));
        ui.painter().rect_filled(icon_tile, cr(15.0), pal.danger_soft);
        paint_icon(ui.painter(), Rect::from_center_size(icon_tile.center(), Vec2::splat(26.0)), Icon::Warning, pal.danger, 1.9);
        ui.painter().text(
            Pos2::new(card.center().x, card.top() + 112.0),
            Align2::CENTER_CENTER,
            "This page hit a problem",
            bold_font(21.0),
            pal.text,
        );
        paint_text_clipped(
            ui.painter(),
            Rect::from_center_size(Pos2::new(card.center().x, card.top() + 142.0), Vec2::new(card_w - 56.0, 22.0)),
            reason,
            ui_font(13.5),
            pal.muted,
            Align2::CENTER_CENTER,
        );
        let label = if title.trim().is_empty() { compact_url(url) } else { title.to_string() };
        paint_text_clipped(
            ui.painter(),
            Rect::from_center_size(Pos2::new(card.center().x, card.top() + 168.0), Vec2::new(card_w - 56.0, 20.0)),
            &format!("{label} · {}", compact_url(url)),
            ui_font(12.0),
            pal.faint,
            Align2::CENTER_CENTER,
        );
        ui.painter().text(
            Pos2::new(card.center().x, card.top() + 204.0),
            Align2::CENTER_CENTER,
            "Your other tabs are safe. Vesper keeps this page separate.",
            ui_font(12.5),
            pal.muted,
        );
        let btn_y = card.bottom() - 66.0;
        let reload_rect = Rect::from_min_size(Pos2::new(card.center().x - 176.0, btn_y), Vec2::new(172.0, 38.0));
        let close_rect = Rect::from_min_size(Pos2::new(card.center().x + 6.0, btn_y), Vec2::new(172.0, 38.0));
        if theme::primary_button(ui, reload_rect, "Reload page", Some(Icon::Reload), pal, "crash-reload") {
            self.reload_active(true, ctx);
        }
        if theme::ghost_button(ui, close_rect, "Close tab", Some(Icon::Close), pal, "crash-close") {
            self.close_tab(self.active, ctx);
        }
    }

    // ------------------------------------------------------------------
    // New tab page
    // ------------------------------------------------------------------

    pub(crate) fn page_new_tab(&mut self, ui: &mut Ui, ctx: &egui::Context, content: Rect, pal: &Palette) {
        let accent = pal.accent_or_private(self.private);
        let backdrop = ui.painter().with_clip_rect(content);
        paint_newtab_backdrop(&backdrop, content, accent, pal);

        let max_w = 760.0_f32.min((content.width() - 48.0).max(300.0));
        let x = content.left() + (content.width() - max_w) / 2.0;
        let rect = Rect::from_min_max(Pos2::new(x, content.top()), Pos2::new(x + max_w, content.bottom()));

        let mut submitted_query: Option<String> = None;
        let mut open_url: Option<String> = None;
        let mut open_settings = false;
        let mut next_engine: Option<SearchEngine> = None;
        let total_blocked = self.blocker_shared.lock().map(|g| g.blocked_total).unwrap_or(0);
        let bookmark_rows = if self.bookmark_items.is_empty() {
            0usize
        } else {
            (self.bookmark_items.len().min(6) + 2) / 3
        };
        // Rough height of the column, used only to balance the page vertically.
        let estimated = if bookmark_rows == 0 { 407.0 } else { 467.0 + bookmark_rows as f32 * 66.0 };
        let top_pad = ((content.height() - estimated) * 0.42).clamp(26.0, 120.0);

        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            ScrollArea::vertical()
                .id_salt("vesper-newtab-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(max_w);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.add_space(top_pad);

                    ui.vertical_centered(|ui| {
                        // ----- Logo, greeting and search -----
                        let (halo, _) = ui.allocate_exact_size(Vec2::new(max_w, 82.0), Sense::hover());
                        paint_radial_glow(ui.painter(), halo.center(), 74.0, accent, if pal.is_dark { 52 } else { 32 });
                        paint_logo(ui.painter(), Rect::from_center_size(halo.center(), Vec2::splat(66.0)));

                        ui.add_space(8.0);
                        let heading = if self.private {
                            "Browse without a trace.".to_string()
                        } else {
                            greeting().to_string()
                        };
                        let subline = if self.private {
                            "Pages you open here stay out of history. This window closes clean."
                        } else {
                            "Search the web or open a page to get started."
                        };
                        ui.label(RichText::new(heading).font(bold_font(31.0)).color(pal.text));
                        ui.add_space(5.0);
                        ui.label(RichText::new(subline).font(ui_font(13.8)).color(pal.muted));

                        ui.add_space(24.0);

                        // Search field.
                        let search_id = egui::Id::new("vesper-newtab-search");
                        let field_w = 620.0_f32.min(max_w);
                        let (field_rect, field_resp) = ui.allocate_exact_size(Vec2::new(field_w, 58.0), Sense::click());
                        let focused = ui.memory(|m| m.has_focus(search_id));
                        let hovered = field_resp.hovered();

                        theme::paint_shadow(
                            ui.painter(),
                            field_rect.translate(Vec2::new(0.0, 4.0)),
                            29.0,
                            if pal.is_dark {
                                Color32::from_rgba_unmultiplied(0, 0, 0, 210)
                            } else {
                                Color32::from_rgba_unmultiplied(70, 50, 35, 80)
                            },
                        );
                        ui.painter().rect_filled(field_rect, cr(29.0), pal.raised);
                        let border = if focused {
                            accent
                        } else if hovered {
                            pal.muted
                        } else {
                            pal.border
                        };
                        ui.painter().rect_stroke(
                            field_rect,
                            cr(29.0),
                            Stroke::new(if focused { 1.6 } else { 1.0 }, border),
                            StrokeKind::Inside,
                        );
                        if focused {
                            let ring = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if pal.is_dark { 44 } else { 32 });
                            ui.painter().rect_stroke(field_rect.expand(3.0), cr(32.0), Stroke::new(3.0, ring), StrokeKind::Inside);
                        }
                        paint_icon(
                            ui.painter(),
                            Rect::from_center_size(Pos2::new(field_rect.left() + 25.0, field_rect.center().y), Vec2::splat(19.0)),
                            Icon::Search,
                            if focused { accent } else { pal.muted },
                            1.9,
                        );

                        // Search-engine chip inside the field: click to cycle engines.
                        let chip_font = ui_font(12.0);
                        let engine_label = self.settings.search_engine.label();
                        let chip_text_w = ui
                            .painter()
                            .layout_no_wrap(engine_label.to_string(), chip_font.clone(), pal.text)
                            .size()
                            .x;
                        let chip_rect = Rect::from_center_size(
                            Pos2::new(field_rect.right() - 12.0 - (chip_text_w + 36.0) / 2.0, field_rect.center().y),
                            Vec2::new(chip_text_w + 36.0, 34.0),
                        );

                        let text_rect = Rect::from_min_max(
                            Pos2::new(field_rect.left() + 52.0, field_rect.top() + 8.0),
                            Pos2::new(chip_rect.left() - 10.0, field_rect.bottom() - 8.0),
                        );
                        let resp = ui
                            .scope_builder(UiBuilder::new().max_rect(text_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
                                ui.add(
                                    TextEdit::singleline(&mut self.newtab_query)
                                        .id(search_id)
                                        .frame(false)
                                        .font(ui_font(15.8))
                                        .text_color(pal.text)
                                        .hint_text(RichText::new(if self.private { "Search privately or enter an address" } else { "Search the web or enter an address" }).color(pal.faint))
                                        .desired_width(f32::INFINITY)
                                        .margin(Margin::symmetric(0, 4)),
                                )
                            })
                            .inner;

                        let chip_resp = ui.interact(chip_rect, egui::Id::new("vesper-newtab-engine"), Sense::click());
                        let chip_hover = chip_resp.hovered();
                        ui.painter().rect_filled(chip_rect, cr(17.0), if chip_hover { pal.hover } else { pal.surface_alt });
                        ui.painter().text(
                            Pos2::new(chip_rect.left() + 12.0, chip_rect.center().y),
                            Align2::LEFT_CENTER,
                            engine_label,
                            chip_font,
                            if chip_hover { pal.text } else { pal.muted },
                        );
                        paint_icon(
                            ui.painter(),
                            Rect::from_center_size(Pos2::new(chip_rect.right() - 16.0, chip_rect.center().y), Vec2::splat(11.0)),
                            Icon::ChevronDown,
                            if chip_hover { pal.text } else { pal.faint },
                            1.8,
                        );
                        if chip_resp.on_hover_text("Click to switch search engine").clicked() {
                            let all = SearchEngine::ALL;
                            let idx = all.iter().position(|e| *e == self.settings.search_engine).unwrap_or(0);
                            let next = all[(idx + 1) % all.len()];
                            self.settings.search_engine = next;
                            self.mark_settings_dirty();
                            self.suggestions_key.clear();
                            self.suggestions_version = self.suggestions_version.wrapping_add(1);
                            next_engine = Some(next);
                            // Keep the caret in the field so typing can continue right away.
                            ui.memory_mut(|m| m.request_focus(search_id));
                        }

                        if field_resp.clicked() {
                            // Clicking the icon or the padding focuses the search input.
                            ui.memory_mut(|m| m.request_focus(search_id));
                        }
                        if field_resp.hovered() || resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::Text);
                        }
                        if chip_hover {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            let q = std::mem::take(&mut self.newtab_query);
                            if !q.trim().is_empty() {
                                submitted_query = Some(q);
                            }
                        }

                        // ----- Quick links -----
                        ui.add_space(30.0);
                        let links: [(InternalPage, Icon); 4] = [
                            (InternalPage::History, Icon::Clock),
                            (InternalPage::Bookmarks, Icon::Bookmark),
                            (InternalPage::Downloads, Icon::Download),
                            (InternalPage::Settings, Icon::Sliders),
                        ];
                        let link_w = 98.0;
                        let link_gap = 14.0;
                        let links_w = link_w * links.len() as f32 + link_gap * (links.len() - 1) as f32;
                        let (links_row, _) = ui.allocate_exact_size(Vec2::new(max_w, 78.0), Sense::hover());
                        let links_left = links_row.center().x - links_w / 2.0;
                        for (i, (page, icon)) in links.iter().enumerate() {
                            let item = Rect::from_min_size(
                                Pos2::new(links_left + i as f32 * (link_w + link_gap), links_row.top()),
                                Vec2::new(link_w, 78.0),
                            );
                            let item_resp = ui.interact(item, egui::Id::new(("vesper-newtab-link", page.url())), Sense::click());
                            let active = item_resp.hovered();
                            let tile = Rect::from_center_size(Pos2::new(item.center().x, item.top() + 24.0), Vec2::splat(48.0));
                            ui.painter().rect_filled(tile, cr(15.0), if active { pal.hover } else { pal.surface });
                            ui.painter().rect_stroke(
                                tile,
                                cr(15.0),
                                Stroke::new(1.0, if active { pal.border } else { pal.border_soft }),
                                StrokeKind::Inside,
                            );
                            paint_icon(ui.painter(), Rect::from_center_size(tile.center(), Vec2::splat(20.0)), *icon, accent, 1.8);
                            ui.painter().text(
                                Pos2::new(item.center().x, item.bottom() - 12.0),
                                Align2::CENTER_CENTER,
                                page.title(),
                                ui_font(12.3),
                                if active { pal.text } else { pal.muted },
                            );
                            if active {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if item_resp.clicked() {
                                open_url = Some(page.url().to_string());
                            }
                        }

                        // ----- Favorites (only shown once there are bookmarks) -----
                        let bookmarks: Vec<(String, String)> = self
                            .bookmark_items
                            .iter()
                            .take(6)
                            .map(|b| (b.title.clone(), b.url.clone()))
                            .collect();
                        if !bookmarks.is_empty() {
                            ui.add_space(30.0);
                            let (head_rect, _) = ui.allocate_exact_size(Vec2::new(max_w, 20.0), Sense::hover());
                            paint_icon(
                                ui.painter(),
                                Rect::from_center_size(Pos2::new(head_rect.left() + 7.0, head_rect.center().y), Vec2::splat(14.0)),
                                Icon::Star,
                                pal.faint,
                                1.6,
                            );
                            ui.painter().text(
                                Pos2::new(head_rect.left() + 20.0, head_rect.center().y),
                                Align2::LEFT_CENTER,
                                "Favorites",
                                bold_font(12.3),
                                pal.muted,
                            );
                            let view_font = ui_font(12.0);
                            let view_w = ui
                                .painter()
                                .layout_no_wrap("View all".to_string(), view_font.clone(), accent)
                                .size()
                                .x
                                + 28.0;
                            let view_rect = Rect::from_center_size(
                                Pos2::new(head_rect.right() - view_w / 2.0, head_rect.center().y),
                                Vec2::new(view_w, 24.0),
                            );
                            let view_resp = ui.interact(view_rect, egui::Id::new("vesper-newtab-all-bookmarks"), Sense::click());
                            ui.painter().text(
                                Pos2::new(view_rect.right() - 2.0, view_rect.center().y),
                                Align2::RIGHT_CENTER,
                                "View all",
                                view_font,
                                if view_resp.hovered() { pal.accent_hover } else { accent },
                            );
                            if view_resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if view_resp.clicked() {
                                open_url = Some(InternalPage::Bookmarks.url().to_string());
                            }

                            ui.add_space(10.0);
                            let gap = 10.0;
                            let tile_w = (max_w - gap * 2.0) / 3.0;
                            let tile_h = 56.0;
                            for chunk in bookmarks.chunks(3) {
                                let (row_rect, _) = ui.allocate_exact_size(Vec2::new(max_w, tile_h + 10.0), Sense::hover());
                                for (i, (title, url)) in chunk.iter().enumerate() {
                                    let b_rect = Rect::from_min_size(
                                        Pos2::new(row_rect.left() + i as f32 * (tile_w + gap), row_rect.top()),
                                        Vec2::new(tile_w, tile_h),
                                    );
                                    let b_resp = ui.interact(b_rect, egui::Id::new(("vesper-newtab-bookmark", url.as_str())), Sense::click());
                                    let active = b_resp.hovered();
                                    ui.painter().rect_filled(b_rect, cr(13.0), if active { pal.hover } else { pal.surface });
                                    ui.painter().rect_stroke(
                                        b_rect,
                                        cr(13.0),
                                        Stroke::new(1.0, if active { pal.border } else { pal.border_soft }),
                                        StrokeKind::Inside,
                                    );
                                    let site = Rect::from_center_size(Pos2::new(b_rect.left() + 27.0, b_rect.center().y), Vec2::splat(28.0));
                                    paint_site_tile(ui.painter(), site, url, pal, self.private);
                                    let text_left = b_rect.left() + 48.0;
                                    paint_text_clipped(
                                        ui.painter(),
                                        Rect::from_min_max(
                                            Pos2::new(text_left, b_rect.top() + 9.0),
                                            Pos2::new(b_rect.right() - 10.0, b_rect.top() + 29.0),
                                        ),
                                        title,
                                        ui_font(12.8),
                                        pal.text,
                                        Align2::LEFT_CENTER,
                                    );
                                    paint_text_clipped(
                                        ui.painter(),
                                        Rect::from_min_max(
                                            Pos2::new(text_left, b_rect.top() + 27.0),
                                            Pos2::new(b_rect.right() - 10.0, b_rect.top() + 46.0),
                                        ),
                                        &compact_url(url),
                                        ui_font(11.2),
                                        pal.muted,
                                        Align2::LEFT_CENTER,
                                    );
                                    if active {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    if b_resp.clicked() {
                                        open_url = Some(url.clone());
                                    }
                                }
                            }
                        }

                        // ----- Shield summary -----
                        ui.add_space(28.0);
                        let (footer_rect, _) = ui.allocate_exact_size(Vec2::new(max_w, 38.0), Sense::hover());
                        let summary = match total_blocked {
                            0 => "Vesper Shield is on".to_string(),
                            1 => "Vesper Shield blocked 1 request".to_string(),
                            n => format!("Vesper Shield blocked {n} requests"),
                        };
                        let font = ui_font(12.3);
                        let summary_w = ui
                            .painter()
                            .layout_no_wrap(summary.clone(), font.clone(), pal.muted)
                            .size()
                            .x;
                        let manage_w = ui
                            .painter()
                            .layout_no_wrap("Manage".to_string(), font.clone(), accent)
                            .size()
                            .x;
                        let pill_w = (18.0 + 16.0 + 8.0 + summary_w + 12.0 + 3.0 + 12.0 + manage_w + 18.0).min(max_w);
                        let pill = Rect::from_center_size(footer_rect.center(), Vec2::new(pill_w, 38.0));
                        let pill_resp = ui.interact(pill, egui::Id::new("vesper-newtab-shield"), Sense::click());
                        let active = pill_resp.hovered();
                        ui.painter().rect_filled(pill, cr(19.0), if active { pal.hover } else { pal.surface });
                        ui.painter().rect_stroke(
                            pill,
                            cr(19.0),
                            Stroke::new(1.0, if active { pal.border } else { pal.border_soft }),
                            StrokeKind::Inside,
                        );
                        let mut cx = pill.left() + 18.0;
                        paint_icon(
                            ui.painter(),
                            Rect::from_center_size(Pos2::new(cx + 8.0, pill.center().y), Vec2::splat(16.0)),
                            Icon::ShieldCheck,
                            accent,
                            1.8,
                        );
                        cx += 16.0 + 8.0;
                        ui.painter().text(
                            Pos2::new(cx, pill.center().y),
                            Align2::LEFT_CENTER,
                            &summary,
                            font.clone(),
                            if active { pal.text } else { pal.muted },
                        );
                        cx += summary_w + 12.0;
                        ui.painter().circle_filled(Pos2::new(cx + 1.5, pill.center().y), 1.6, pal.faint);
                        cx += 3.0 + 12.0;
                        ui.painter().text(
                            Pos2::new(cx, pill.center().y),
                            Align2::LEFT_CENTER,
                            "Manage",
                            font,
                            if active { pal.accent_hover } else { accent },
                        );
                        if active {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if pill_resp.clicked() {
                            open_settings = true;
                        }
                    });
                    ui.add_space(26.0);
                });
        });

        if let Some(next) = next_engine {
            self.set_toast(format!("Search engine: {}", next.label()), ctx);
        }
        if open_settings {
            // Site shield controls live in Settings.
            self.navigate_active_to(InternalPage::Settings.url(), ctx);
        }
        if let Some(q) = submitted_query {
            self.navigate_active(&q, ctx);
        } else if let Some(url) = open_url {
            self.navigate_active_to(&url, ctx);
        }
    }

    // ------------------------------------------------------------------
    // History
    // ------------------------------------------------------------------

    pub(crate) fn page_history(&mut self, ui: &mut Ui, ctx: &egui::Context, content: Rect, pal: &Palette) {
        self.ensure_data();
        ui.painter().rect_filled(content, 0.0, pal.bg);
        let max_w = 940.0_f32.min((content.width() - 48.0).max(320.0));
        let rect = page_rect(content, max_w);

        let mut open_url: Option<String> = None;
        let mut delete_id: Option<i64> = None;
        let mut clear_clicked = false;

        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            let header = page_header(ui, pal, InternalPage::History, self.private);
            if !self.history_items.is_empty() || !self.history_search.trim().is_empty() {
                let btn = Rect::from_min_size(Pos2::new(header.right() - 126.0 - if self.private { 104.0 } else { 0.0 }, header.top() + 12.0), Vec2::new(126.0, 36.0));
                if theme::ghost_button(ui, btn, "Clear all", Some(Icon::Trash), pal, "history-clear") {
                    clear_clicked = true;
                }
            }
            ui.add_space(12.0);
            let resp = search_field(ui, pal, &mut self.history_search, "Search history", "history");
            if resp.changed() {
                self.history_dirty = true;
            }
            if self.history_dirty {
                self.history_items = self.db.history(&self.history_search, 500).unwrap_or_default();
                self.history_dirty = false;
            }
            ui.add_space(12.0);

            if self.history_items.is_empty() {
                empty_state(
                    ui,
                    pal,
                    Icon::Clock,
                    if self.history_search.trim().is_empty() { "No history yet" } else { "No matching pages" },
                    if self.private {
                        "History in this private window stays in memory and clears when the window closes."
                    } else if self.history_search.trim().is_empty() {
                        "Pages you visit in normal windows will show up here."
                    } else {
                        "Try a different word, or clear the search."
                    },
                    content,
                );
                return;
            }

            let row_h = 62.0;
            ScrollArea::vertical()
                .id_salt("vesper-history-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for h in &self.history_items {
                        let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                        let hovered = resp.hovered();
                        if hovered {
                            ui.painter().rect_filled(row.shrink2(Vec2::new(0.0, 2.0)), cr(10.0), pal.hover);
                        }
                        let tile = Rect::from_center_size(Pos2::new(row.left() + 26.0, row.center().y), Vec2::new(32.0, 32.0));
                        paint_site_tile(ui.painter(), tile, &h.url, pal, self.private);
                        let del_rect = Rect::from_center_size(Pos2::new(row.right() - 22.0, row.center().y), Vec2::new(30.0, 30.0));
                        let text_right = del_rect.left() - 12.0;
                        let time_text = friendly_time(h.visited_at);
                        let time_galley = ui.painter().layout_no_wrap(time_text.clone(), ui_font(11.5), pal.faint);
                        let time_w = time_galley.size().x.clamp(48.0, 100.0);
                        let time_rect = Rect::from_min_max(Pos2::new(text_right - time_w - 8.0, row.top()), Pos2::new(text_right, row.bottom()));
                        paint_text_clipped(ui.painter(), time_rect, &time_text, ui_font(11.5), pal.faint, Align2::RIGHT_CENTER);
                        let text_left = row.left() + 52.0;
                        let text_w = (time_rect.left() - 14.0 - text_left).max(40.0);
                        let title = if h.title.trim().is_empty() { compact_url(&h.url) } else { h.title.clone() };
                        paint_text_clipped(
                            ui.painter(),
                            Rect::from_min_max(Pos2::new(text_left, row.top() + 10.0), Pos2::new(text_left + text_w, row.top() + 32.0)),
                            &title,
                            ui_font(13.8),
                            pal.text,
                            Align2::LEFT_CENTER,
                        );
                        paint_text_clipped(
                            ui.painter(),
                            Rect::from_min_max(Pos2::new(text_left, row.top() + 31.0), Pos2::new(text_left + text_w, row.top() + 51.0)),
                            &compact_url(&h.url),
                            ui_font(11.8),
                            pal.muted,
                            Align2::LEFT_CENTER,
                        );
                        let d_resp = ui.interact(del_rect, ui.id().with(("history-del", h.id)), Sense::click());
                        if d_resp.hovered() {
                            ui.painter().rect_filled(del_rect, cr(7.0), pal.danger_soft);
                        }
                        paint_icon(
                            ui.painter(),
                            Rect::from_center_size(del_rect.center(), Vec2::splat(15.0)),
                            Icon::Trash,
                            if d_resp.hovered() { pal.danger } else { pal.faint },
                            1.7,
                        );
                        if d_resp.clicked() {
                            delete_id = Some(h.id);
                        } else if resp.clicked() {
                            let pointer = ui.input(|i| i.pointer.interact_pos());
                            if !pointer.map(|p| del_rect.contains(p)).unwrap_or(false) {
                                open_url = Some(h.url.clone());
                            }
                        }
                        ui.painter().line_segment(
                            [Pos2::new(row.left() + 52.0, row.bottom()), Pos2::new(row.right() - 8.0, row.bottom())],
                            Stroke::new(1.0, pal.border_soft),
                        );
                    }
                });
        });

        if clear_clicked {
            self.open_confirm(ConfirmKind::ClearHistory);
        }
        if let Some(id) = delete_id {
            let _ = self.db.delete_history(id);
            self.history_dirty = true;
            self.suggestions_version = self.suggestions_version.wrapping_add(1);
        } else if let Some(url) = open_url {
            self.navigate_active_to(&url, ctx);
        }
    }

    // ------------------------------------------------------------------
    // Bookmarks
    // ------------------------------------------------------------------

    pub(crate) fn page_bookmarks(&mut self, ui: &mut Ui, ctx: &egui::Context, content: Rect, pal: &Palette) {
        self.ensure_data();
        ui.painter().rect_filled(content, 0.0, pal.bg);
        let max_w = 940.0_f32.min((content.width() - 48.0).max(320.0));
        let rect = page_rect(content, max_w);

        let mut open_url: Option<String> = None;
        let mut delete_url: Option<String> = None;
        let mut start_edit: Option<(i64, String)> = None;
        let mut save_edit: Option<(i64, String)> = None;
        let mut cancel_edit = false;

        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            page_header(ui, pal, InternalPage::Bookmarks, self.private);
            ui.add_space(12.0);
            search_field(ui, pal, &mut self.bookmark_search, "Search bookmarks", "bookmarks");
            ui.add_space(12.0);

            // Inline rename card.
            if let Some((id, buf)) = self.editing_bookmark.as_mut() {
                let edit_id = *id;
                let (card_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::hover());
                ui.painter().rect_filled(card_rect, cr(11.0), pal.surface);
                ui.painter().rect_stroke(card_rect, cr(11.0), Stroke::new(1.0, pal.accent), StrokeKind::Inside);
                let input_rect = Rect::from_min_max(Pos2::new(card_rect.left() + 10.0, card_rect.top() + 11.0), Pos2::new(card_rect.right() - 184.0, card_rect.bottom() - 11.0));
                let resp = text_input_raw(ui, pal, input_rect, buf, "Bookmark name", "edit-bookmark-input");
                let save_rect = Rect::from_min_size(Pos2::new(card_rect.right() - 172.0, card_rect.top() + 11.0), Vec2::new(78.0, 36.0));
                let cancel_rect = Rect::from_min_size(Pos2::new(card_rect.right() - 88.0, card_rect.top() + 11.0), Vec2::new(78.0, 36.0));
                if theme::primary_button(ui, save_rect, "Save", None, pal, "bookmark-save")
                    || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    save_edit = Some((edit_id, buf.clone()));
                }
                if theme::ghost_button(ui, cancel_rect, "Cancel", None, pal, "bookmark-cancel") {
                    cancel_edit = true;
                }
                ui.add_space(10.0);
            }

            let query = self.bookmark_search.trim().to_ascii_lowercase();
            let filtered: Vec<(i64, String, String, i64)> = self
                .bookmark_items
                .iter()
                .filter(|b| query.is_empty() || b.title.to_ascii_lowercase().contains(&query) || b.url.to_ascii_lowercase().contains(&query))
                .map(|b| (b.id, b.title.clone(), b.url.clone(), b.created_at))
                .collect();

            if filtered.is_empty() {
                empty_state(
                    ui,
                    pal,
                    Icon::Bookmark,
                    if self.bookmark_items.is_empty() { "No bookmarks yet" } else { "No matching bookmarks" },
                    if self.bookmark_items.is_empty() {
                        "Press Ctrl+D on a page you like, or click the star in the address bar."
                    } else {
                        "Try a different word, or clear the search."
                    },
                    content,
                );
                return;
            }

            let row_h = 62.0;
            let editing = self.editing_bookmark.is_some();
            ScrollArea::vertical()
                .id_salt("vesper-bookmarks-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (id, title, url, created) in &filtered {
                        let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                        let hovered = resp.hovered();
                        if hovered {
                            ui.painter().rect_filled(row.shrink2(Vec2::new(0.0, 2.0)), cr(10.0), pal.hover);
                        }
                        let tile = Rect::from_center_size(Pos2::new(row.left() + 26.0, row.center().y), Vec2::new(32.0, 32.0));
                        paint_site_tile(ui.painter(), tile, url, pal, self.private);
                        let del_rect = Rect::from_center_size(Pos2::new(row.right() - 22.0, row.center().y), Vec2::new(30.0, 30.0));
                        let edit_rect = Rect::from_center_size(Pos2::new(row.right() - 56.0, row.center().y), Vec2::new(30.0, 30.0));
                        let text_left = row.left() + 52.0;
                        let text_w = (edit_rect.left() - 14.0 - text_left).max(40.0);
                        paint_text_clipped(
                            ui.painter(),
                            Rect::from_min_max(Pos2::new(text_left, row.top() + 10.0), Pos2::new(text_left + text_w, row.top() + 32.0)),
                            title,
                            ui_font(13.8),
                            pal.text,
                            Align2::LEFT_CENTER,
                        );
                        paint_text_clipped(
                            ui.painter(),
                            Rect::from_min_max(Pos2::new(text_left, row.top() + 31.0), Pos2::new(text_left + text_w, row.top() + 51.0)),
                            &format!("{} · Added {}", compact_url(url), friendly_time(*created)),
                            ui_font(11.8),
                            pal.muted,
                            Align2::LEFT_CENTER,
                        );
                        let mut over_button = false;
                        if !editing {
                            let e_resp = ui.interact(edit_rect, ui.id().with(("bookmark-edit", id)), Sense::click());
                            if e_resp.hovered() {
                                ui.painter().rect_filled(edit_rect, cr(7.0), pal.hover);
                                over_button = true;
                            }
                            paint_icon(ui.painter(), Rect::from_center_size(edit_rect.center(), Vec2::splat(15.0)), Icon::Edit, if e_resp.hovered() { pal.text } else { pal.faint }, 1.7);
                            if e_resp.clicked() {
                                start_edit = Some((*id, title.clone()));
                                over_button = true;
                            }
                        }
                        let d_resp = ui.interact(del_rect, ui.id().with(("bookmark-del", id)), Sense::click());
                        if d_resp.hovered() {
                            ui.painter().rect_filled(del_rect, cr(7.0), pal.danger_soft);
                            over_button = true;
                        }
                        paint_icon(ui.painter(), Rect::from_center_size(del_rect.center(), Vec2::splat(15.0)), Icon::Trash, if d_resp.hovered() { pal.danger } else { pal.faint }, 1.7);
                        if d_resp.clicked() {
                            delete_url = Some(url.clone());
                        } else if resp.clicked() && !over_button {
                            open_url = Some(url.clone());
                        }
                        ui.painter().line_segment(
                            [Pos2::new(row.left() + 52.0, row.bottom()), Pos2::new(row.right() - 8.0, row.bottom())],
                            Stroke::new(1.0, pal.border_soft),
                        );
                    }
                });
        });

        if let Some((id, title)) = save_edit {
            let _ = self.db.rename_bookmark(id, &title);
            self.editing_bookmark = None;
            self.bookmarks_dirty = true;
        } else if cancel_edit {
            self.editing_bookmark = None;
        } else if let Some((id, title)) = start_edit {
            self.editing_bookmark = Some((id, title));
        } else if let Some(url) = delete_url {
            if let Err(e) = self.db.remove_bookmark(&url) {
                self.set_toast(e, ctx);
            } else {
                self.bookmarks_dirty = true;
                self.suggestions_version = self.suggestions_version.wrapping_add(1);
                if self.editing_bookmark.as_ref().map(|(_, _)| false).unwrap_or(false) {
                    self.editing_bookmark = None;
                }
                self.set_toast("Bookmark removed", ctx);
            }
        } else if let Some(url) = open_url {
            self.navigate_active_to(&url, ctx);
        }
    }

    // ------------------------------------------------------------------
    // Downloads
    // ------------------------------------------------------------------

    pub(crate) fn page_downloads(&mut self, ui: &mut Ui, ctx: &egui::Context, content: Rect, pal: &Palette) {
        self.ensure_data();
        ui.painter().rect_filled(content, 0.0, pal.bg);
        let max_w = 940.0_f32.min((content.width() - 48.0).max(320.0));
        let rect = page_rect(content, max_w);

        let mut open_path: Option<String> = None;
        let mut reveal_path: Option<String> = None;
        let mut delete_id: Option<i64> = None;
        let mut open_folder = false;
        let mut clear_clicked = false;

        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            let header = page_header(ui, pal, InternalPage::Downloads, self.private);
            let private_offset = if self.private { 104.0 } else { 0.0 };
            let folder_rect = Rect::from_min_size(Pos2::new(header.right() - 184.0 - private_offset, header.top() + 12.0), Vec2::new(184.0, 36.0));
            if theme::ghost_button(ui, folder_rect, "Open Downloads folder", Some(Icon::Folder), pal, "downloads-folder") {
                open_folder = true;
            }
            if !self.download_items.is_empty() {
                let clear_rect = Rect::from_min_size(Pos2::new(header.right() - 310.0 - private_offset, header.top() + 12.0), Vec2::new(116.0, 36.0));
                if theme::ghost_button(ui, clear_rect, "Clear list", Some(Icon::Trash), pal, "downloads-clear") {
                    clear_clicked = true;
                }
            }
            ui.add_space(14.0);

            if self.download_items.is_empty() {
                empty_state(
                    ui,
                    pal,
                    Icon::Download,
                    "No downloads yet",
                    "Files you download from web pages will appear here with their status.",
                    content,
                );
                return;
            }

            let row_h = 68.0;
            ScrollArea::vertical()
                .id_salt("vesper-downloads-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for d in &self.download_items {
                        let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(row.shrink2(Vec2::new(0.0, 2.0)), cr(10.0), pal.hover);
                        }
                        let tile = Rect::from_center_size(Pos2::new(row.left() + 27.0, row.center().y), Vec2::new(36.0, 36.0));
                        ui.painter().rect_filled(tile, cr(10.0), pal.accent_soft_or_private(self.private));
                        paint_icon(ui.painter(), Rect::from_center_size(tile.center(), Vec2::splat(19.0)), Icon::Download, pal.accent_or_private(self.private), 1.8);

                        let del_rect = Rect::from_center_size(Pos2::new(row.right() - 22.0, row.center().y), Vec2::new(30.0, 30.0));
                        let reveal_rect = Rect::from_center_size(Pos2::new(row.right() - 56.0, row.center().y), Vec2::new(30.0, 30.0));
                        let open_rect = Rect::from_min_size(Pos2::new(row.right() - 150.0, row.center().y - 16.0), Vec2::new(70.0, 32.0));
                        let text_left = row.left() + 54.0;
                        let text_right = open_rect.left() - 14.0;
                        let text_w = (text_right - text_left).max(60.0);
                        let status_color = match d.status {
                            DownloadStatus::Done => pal.success,
                            DownloadStatus::Failed | DownloadStatus::Canceled => pal.danger,
                            DownloadStatus::InProgress => pal.accent_or_private(self.private),
                        };
                        let status_bg = match d.status {
                            DownloadStatus::Done => pal.success_soft,
                            DownloadStatus::Failed | DownloadStatus::Canceled => pal.danger_soft,
                            DownloadStatus::InProgress => pal.accent_soft_or_private(self.private),
                        };
                        let status_text = format!("{} · {}", d.status.label(), friendly_time(d.finished_at.unwrap_or(d.created_at)));
                        let sg = ui.painter().layout_no_wrap(status_text.clone(), ui_font(11.0), status_color);
                        let pill_w = sg.size().x + 16.0;
                        let pill = Rect::from_min_size(Pos2::new(text_right - pill_w, row.top() + 12.0), Vec2::new(pill_w, 20.0));
                        ui.painter().rect_filled(pill, cr(10.0), status_bg);
                        paint_text_clipped(ui.painter(), pill.shrink2(Vec2::new(8.0, 0.0)), &status_text, ui_font(11.0), status_color, Align2::CENTER_CENTER);
                        paint_text_clipped(
                            ui.painter(),
                            Rect::from_min_max(Pos2::new(text_left, row.top() + 12.0), Pos2::new((pill.left() - 10.0).max(text_left + 40.0), row.top() + 34.0)),
                            &d.filename,
                            ui_font(13.8),
                            pal.text,
                            Align2::LEFT_CENTER,
                        );
                        paint_text_clipped(
                            ui.painter(),
                            Rect::from_min_max(Pos2::new(text_left, row.top() + 34.0), Pos2::new(text_left + text_w, row.top() + 54.0)),
                            &format!("{} · {}", pretty_host(&d.url), d.path),
                            ui_font(11.6),
                            pal.muted,
                            Align2::LEFT_CENTER,
                        );

                        if d.status == DownloadStatus::Done {
                            let done_path = d.path.clone();
                            if theme::ghost_button(ui, open_rect, "Open", None, pal, &format!("dl-open-{}", d.id)) {
                                open_path = Some(done_path);
                            }
                            let r_resp = ui.interact(reveal_rect, ui.id().with(("dl-reveal", d.id)), Sense::click());
                            if r_resp.hovered() {
                                ui.painter().rect_filled(reveal_rect, cr(7.0), pal.hover);
                            }
                            paint_icon(ui.painter(), Rect::from_center_size(reveal_rect.center(), Vec2::splat(15.0)), Icon::Folder, if r_resp.hovered() { pal.text } else { pal.muted }, 1.7);
                            if r_resp.clicked() {
                                reveal_path = Some(d.path.clone());
                            }
                        }
                        let d_resp = ui.interact(del_rect, ui.id().with(("dl-del", d.id)), Sense::click());
                        if d_resp.hovered() {
                            ui.painter().rect_filled(del_rect, cr(7.0), pal.danger_soft);
                        }
                        paint_icon(ui.painter(), Rect::from_center_size(del_rect.center(), Vec2::splat(15.0)), Icon::Trash, if d_resp.hovered() { pal.danger } else { pal.faint }, 1.7);
                        if d_resp.clicked() {
                            delete_id = Some(d.id);
                        }
                        ui.painter().line_segment(
                            [Pos2::new(row.left() + 54.0, row.bottom()), Pos2::new(row.right() - 8.0, row.bottom())],
                            Stroke::new(1.0, pal.border_soft),
                        );
                    }
                });
        });

        if open_folder {
            platform::show_folder(&self.paths.downloads_dir);
        }
        if clear_clicked {
            self.open_confirm(ConfirmKind::ClearDownloads);
        }
        if let Some(id) = delete_id {
            let _ = self.db.delete_download(id);
            self.downloads_dirty = true;
        } else if let Some(path) = open_path {
            if let Err(e) = platform::open_path(&path) {
                self.set_toast(e, ctx);
            }
        } else if let Some(path) = reveal_path {
            platform::reveal_in_explorer(&path);
        }
    }

    // ------------------------------------------------------------------
    // Settings
    // ------------------------------------------------------------------

    pub(crate) fn page_settings(&mut self, ui: &mut Ui, ctx: &egui::Context, content: Rect, pal: &Palette) {
        ui.painter().rect_filled(content, 0.0, pal.bg);
        let max_w = 880.0_f32.min((content.width() - 48.0).max(320.0));
        let rect = page_rect(content, max_w);

        let mut open_clear = false;
        let mut open_folder: Option<std::path::PathBuf> = None;
        let mut remove_exception: Option<String> = None;
        let mut adblock_changed = false;

        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            page_header(ui, pal, InternalPage::Settings, self.private);
            ui.add_space(12.0);
            ScrollArea::vertical()
                .id_salt("vesper-settings-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 10.0;

                    // --- Appearance ---
                    card(ui, pal, |ui| {
                        card_title(ui, pal, "Appearance", Some("Pick the look that feels right for you."));
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            for mode in ThemeMode::ALL {
                                let icon = match mode {
                                    ThemeMode::Dark => Icon::Moon,
                                    ThemeMode::Light => Icon::Sun,
                                    ThemeMode::System => Icon::Grid,
                                };
                                if select_chip(ui, pal, self.private, mode.label(), Some(icon), self.settings.theme == mode, &format!("theme-{:?}", mode)) {
                                    self.settings.theme = mode;
                                    self.mark_settings_dirty();
                                }
                            }
                        });
                    });

                    // --- Startup and search ---
                    card(ui, pal, |ui| {
                        card_title(ui, pal, "Startup & search", Some("Choose where Vesper starts and how it searches."));
                        ui.add_space(8.0);
                        // Three startup choices: the New Tab page, a custom address, or
                        // restoring the last session. Picking a start page turns tab
                        // restore off so the choice actually takes effect next launch.
                        let restore_selected = self.settings.restore_tabs;
                        let custom_selected = self.home_custom && !restore_selected;
                        if radio_option(ui, pal, self.private, "New Tab page", "Start with shortcuts, search, and your bookmarks.", !restore_selected && !custom_selected, "home-newtab") {
                            let changed = self.settings.restore_tabs || self.settings.homepage != InternalPage::NewTab.url();
                            self.home_custom = false;
                            self.settings.restore_tabs = false;
                            self.settings.homepage = InternalPage::NewTab.url().to_string();
                            if changed {
                                self.mark_settings_dirty();
                            }
                        }
                        if radio_option(ui, pal, self.private, "Custom address", "Open a web page, for example your favorite start page.", custom_selected, "home-custom") {
                            if !custom_selected {
                                self.home_custom = true;
                                self.settings.restore_tabs = false;
                                if InternalPage::from_input(&self.settings.homepage).is_some() {
                                    self.settings.homepage = String::new();
                                }
                                self.mark_settings_dirty();
                            }
                        }
                        if self.home_custom {
                            let (input_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
                            let resp = text_input_raw(ui, pal, input_rect.shrink2(Vec2::new(10.0, 1.0)), &mut self.settings.homepage, "https://example.com", "home-input");
                            if resp.changed() {
                                self.mark_settings_dirty();
                            }
                            ui.add_space(4.0);
                            let hint = if self.settings.restore_tabs {
                                "The Home button opens this address. Startup is set to continue where you left off."
                            } else {
                                "The Home button and startup use this address. Leave it empty to use the New Tab page."
                            };
                            ui.label(RichText::new(hint).font(ui_font(11.5)).color(pal.faint));
                        }
                        if radio_option(ui, pal, self.private, "Continue where you left off", "Reopen the tabs from your last normal window. Private windows are never restored.", restore_selected, "home-restore") {
                            if !self.settings.restore_tabs {
                                self.settings.restore_tabs = true;
                                self.mark_settings_dirty();
                            }
                        }
                        ui.add_space(10.0);
                        ui.label(RichText::new("Search engine").font(ui_font(13.0)).color(pal.text));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                            for engine in SearchEngine::ALL {
                                if select_chip(ui, pal, self.private, engine.label(), None, self.settings.search_engine == engine, &format!("engine-{}", engine.label())) {
                                    self.settings.search_engine = engine;
                                    self.mark_settings_dirty();
                                    self.suggestions_key.clear();
                                    self.suggestions_version = self.suggestions_version.wrapping_add(1);
                                }
                            }
                        });
                    });

                    // --- Browser ---
                    card(ui, pal, |ui| {
                        card_title(ui, pal, "Browser", None);
                        ui.add_space(6.0);
                        if toggle_row(ui, pal, self.private, "Show bookmarks bar", "Keep your favorite pages one click away under the toolbar.", self.settings.show_bookmarks_bar, true, "opt-bookmarks-bar") {
                            self.settings.show_bookmarks_bar = !self.settings.show_bookmarks_bar;
                            self.mark_settings_dirty();
                        }
                    });

                    // --- Shield ---
                    card(ui, pal, |ui| {
                        card_title(ui, pal, "Vesper Shield", Some("Block ads and trackers before pages load them."));
                        ui.add_space(6.0);
                        if toggle_row(ui, pal, self.private, "Block ads and trackers", "Uses the built-in filter list plus any lists in your filters folder.", self.settings.adblock_enabled, true, "opt-adblock") {
                            self.settings.adblock_enabled = !self.settings.adblock_enabled;
                            self.mark_settings_dirty();
                            adblock_changed = true;
                        }
                        ui.add_space(2.0);
                        let (stats_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 54.0), Sense::hover());
                        ui.painter().rect_filled(stats_rect, cr(10.0), pal.surface_alt);
                        let total_blocked = self.blocker_shared.lock().map(|g| g.blocked_total).unwrap_or(0);
                        let stats = [
                            (format!("{}", self.rule_count), "filter rules"),
                            (format!("{}", total_blocked), "requests blocked"),
                            (format!("{}", self.user_lists), "custom lists"),
                        ];
                        let col_w = stats_rect.width() / 3.0;
                        for (i, (value, label)) in stats.iter().enumerate() {
                            let cx = stats_rect.left() + col_w * (i as f32 + 0.5);
                            ui.painter().text(Pos2::new(cx, stats_rect.center().y - 8.0), Align2::CENTER_CENTER, value, bold_font(17.0), pal.text);
                            ui.painter().text(Pos2::new(cx, stats_rect.center().y + 11.0), Align2::CENTER_CENTER, *label, ui_font(11.0), pal.muted);
                            if i > 0 {
                                let x = stats_rect.left() + col_w * i as f32;
                                ui.painter().line_segment([Pos2::new(x, stats_rect.top() + 12.0), Pos2::new(x, stats_rect.bottom() - 12.0)], Stroke::new(1.0, pal.border));
                            }
                        }
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("Filters folder: {}", self.paths.filters_dir.display())).font(ui_font(11.5)).color(pal.faint));
                        });
                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            if place_button(ui, pal, "Open filters folder", false, Some(Icon::Folder), "open-filters", 164.0) {
                                open_folder = Some(self.paths.filters_dir.clone());
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new("Per-site control").font(ui_font(13.0)).color(pal.text));
                        ui.add_space(2.0);
                        ui.label(RichText::new("Use the shield button in the toolbar to pause blocking on one site. Paused sites appear below.").font(ui_font(12.0)).color(pal.muted));
                        ui.add_space(6.0);
                        if self.settings.site_exceptions.is_empty() {
                            ui.label(RichText::new("No sites are paused. Shield is on everywhere.").font(ui_font(12.0)).color(pal.faint));
                        } else {
                            let sites = self.settings.site_exceptions.clone();
                            for host in sites {
                                let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
                                ui.painter().rect_filled(row, cr(9.0), pal.surface_alt);
                                paint_icon(ui.painter(), Rect::from_center_size(Pos2::new(row.left() + 20.0, row.center().y), Vec2::splat(16.0)), Icon::ShieldOff, pal.muted, 1.7);
                                paint_text_clipped(ui.painter(), Rect::from_min_max(Pos2::new(row.left() + 38.0, row.top()), Pos2::new(row.right() - 102.0, row.bottom())), &host, ui_font(12.8), pal.text, Align2::LEFT_CENTER);
                                let btn = Rect::from_min_size(Pos2::new(row.right() - 92.0, row.center().y - 14.0), Vec2::new(82.0, 28.0));
                                if theme::ghost_button(ui, btn, "Resume", None, pal, &format!("resume-{}", host)) {
                                    remove_exception = Some(host.clone());
                                }
                                ui.add_space(2.0);
                            }
                        }
                    });

                    // --- Privacy ---
                    card(ui, pal, |ui| {
                        card_title(ui, pal, "Privacy & data", Some("Your browsing data stays on this computer. Clear it whenever you like."));
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if place_button(ui, pal, "Clear browsing data…", true, Some(Icon::Trash), "settings-clear-data", 196.0) {
                                open_clear = true;
                            }
                            ui.add_space(10.0);
                            let label = if self.private { "Private window: history and downloads stay in memory and clear when the window closes." } else { "History, bookmarks, and downloads live in a local database." };
                            ui.label(RichText::new(label).font(ui_font(12.0)).color(pal.muted));
                        });
                    });

                    // --- About ---
                    card(ui, pal, |ui| {
                        ui.horizontal(|ui| {
                            let (logo_space, _) = ui.allocate_exact_size(Vec2::new(40.0, 40.0), Sense::hover());
                            paint_logo(ui.painter(), Rect::from_center_size(logo_space.center(), Vec2::splat(36.0)));
                            ui.add_space(6.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(format!("Vesper {VERSION}")).font(bold_font(16.0)).color(pal.text));
                                ui.label(RichText::new(about_line()).font(ui_font(12.0)).color(pal.muted));
                            });
                        });
                        ui.add_space(12.0);
                        info_row(ui, pal, "Page engine", &self.webview_version);
                        info_row(ui, pal, "Interface", "Rust · egui / eframe");
                        let (data_row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
                        ui.painter().text(Pos2::new(data_row.left() + 2.0, data_row.center().y), Align2::LEFT_CENTER, "Data folder", ui_font(12.0), pal.muted);
                        paint_text_clipped(
                            ui.painter(),
                            Rect::from_min_max(Pos2::new(data_row.left() + 112.0, data_row.top()), Pos2::new(data_row.right() - 116.0, data_row.bottom())),
                            &self.paths.data_root.display().to_string(),
                            ui_font(12.0),
                            pal.text,
                            Align2::LEFT_CENTER,
                        );
                        let open_rect = Rect::from_min_size(Pos2::new(data_row.right() - 106.0, data_row.center().y - 15.0), Vec2::new(106.0, 30.0));
                        if theme::ghost_button(ui, open_rect, "Open folder", None, pal, "open-data-folder") {
                            open_folder = Some(self.paths.data_root.clone());
                        }
                    });
                    ui.add_space(20.0);
                });
        });

        if adblock_changed {
            if let Ok(mut guard) = self.blocker_shared.lock() {
                guard.enabled = self.settings.adblock_enabled;
            }
            self.suggestions_version = self.suggestions_version.wrapping_add(1);
        }
        if let Some(host) = remove_exception {
            self.settings.site_exceptions.retain(|h| h != &host);
            if let Ok(mut guard) = self.blocker_shared.lock() {
                guard.disabled_hosts.remove(&host);
            }
            self.mark_settings_dirty();
            self.set_toast(format!("Shield on for {host}"), ctx);
        }
        if let Some(folder) = open_folder {
            platform::show_folder(&folder);
        }
        if open_clear {
            self.clear_dialog = true;
            self.menu = None;
        }
    }
}

/// Short description shown in Settings → About.
fn about_line() -> String {
    "A local-first browser for Windows, built in Rust with WebView2.".to_string()
}

/// Current local hour (0-23) for the New Tab greeting.
fn local_hour() -> u32 {
    unsafe { windows::Win32::System::SystemInformation::GetLocalTime().wHour as u32 }
}

/// Time-of-day greeting for the New Tab page.
fn greeting() -> &'static str {
    match local_hour() {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

fn mix_colors(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// Soft vertical wash plus a wide ambient glow for the New Tab backdrop.
fn paint_newtab_backdrop(painter: &egui::Painter, rect: Rect, accent: Color32, pal: &Palette) {
    use egui::epaint::Mesh;
    let strength = if pal.is_dark { 0.075 } else { 0.055 };
    let top = mix_colors(pal.bg, accent, strength);
    let mut wash = Mesh::default();
    let rows = [
        (rect.top(), top),
        (rect.top() + rect.height() * 0.46, mix_colors(pal.bg, accent, strength * 0.25)),
        (rect.bottom(), pal.bg),
    ];
    for (y, color) in rows {
        wash.colored_vertex(Pos2::new(rect.left(), y), color);
        wash.colored_vertex(Pos2::new(rect.right(), y), color);
    }
    for r in 0..2u32 {
        let a = r * 2;
        wash.add_triangle(a, a + 1, a + 2);
        wash.add_triangle(a + 1, a + 3, a + 2);
    }
    painter.add(wash);
    paint_radial_glow(
        painter,
        Pos2::new(rect.center().x, rect.top() + rect.height() * 0.30),
        rect.width().min(rect.height()) * 0.72,
        accent,
        if pal.is_dark { 26 } else { 15 },
    );
}

/// Smooth radial glow that fades to fully transparent at its edge.
fn paint_radial_glow(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32, alpha: u8) {
    use egui::epaint::Mesh;
    const SEGMENTS: usize = 48;
    let inner = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
    let outer = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 0);
    let mut glow = Mesh::default();
    glow.colored_vertex(center, inner);
    for i in 0..SEGMENTS {
        let angle = i as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        glow.colored_vertex(Pos2::new(center.x + angle.cos() * radius, center.y + angle.sin() * radius), outer);
    }
    for i in 0..SEGMENTS {
        glow.add_triangle(0, 1 + i as u32, 1 + ((i + 1) % SEGMENTS) as u32);
    }
    painter.add(glow);
}

// ----------------------------------------------------------------------
// Page helpers
// ----------------------------------------------------------------------

fn page_rect(content: Rect, max_w: f32) -> Rect {
    let x = content.left() + (content.width() - max_w) / 2.0;
    Rect::from_min_max(Pos2::new(x, content.top() + 26.0), Pos2::new(x + max_w, content.bottom() - 14.0))
}

fn page_header(ui: &mut Ui, pal: &Palette, page: InternalPage, private: bool) -> Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 62.0), Sense::hover());
    let accent = pal.accent_or_private(private);
    let tile = Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 8.0), Vec2::splat(44.0));
    ui.painter().rect_filled(tile, cr(13.0), pal.accent_soft_or_private(private));
    paint_icon(ui.painter(), Rect::from_center_size(tile.center(), Vec2::splat(22.0)), page_icon(page), accent, 1.9);
    ui.painter().text(Pos2::new(tile.right() + 14.0, rect.top() + 22.0), Align2::LEFT_CENTER, page.title(), bold_font(25.0), pal.text);
    ui.painter().text(Pos2::new(tile.right() + 14.0, rect.top() + 45.0), Align2::LEFT_CENTER, page.subtitle(), ui_font(12.8), pal.muted);
    if private {
        let pill = Rect::from_min_size(Pos2::new(rect.right() - 94.0, rect.top() + 16.0), Vec2::new(94.0, 28.0));
        ui.painter().rect_filled(pill, cr(14.0), pal.private_soft);
        paint_icon(ui.painter(), Rect::from_center_size(Pos2::new(pill.left() + 19.0, pill.center().y), Vec2::splat(15.0)), Icon::Private, pal.private, 1.7);
        ui.painter().text(Pos2::new(pill.left() + 32.0, pill.center().y), Align2::LEFT_CENTER, "Private", ui_font(12.0), pal.private);
    }
    rect
}

fn card<R>(ui: &mut Ui, pal: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(pal.surface)
        .stroke(Stroke::new(1.0, pal.border_soft))
        .corner_radius(cr(15.0))
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn card_title(ui: &mut Ui, pal: &Palette, title: &str, desc: Option<&str>) {
    ui.label(RichText::new(title).font(bold_font(16.0)).color(pal.text));
    if let Some(desc) = desc {
        ui.add_space(2.0);
        ui.label(RichText::new(desc).font(ui_font(12.3)).color(pal.muted));
    }
}

fn select_chip(ui: &mut Ui, pal: &Palette, private: bool, label: &str, icon: Option<Icon>, selected: bool, id_salt: &str) -> bool {
    let font = ui_font(12.8);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.text);
    let w = galley.size().x + 28.0 + if icon.is_some() { 22.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 36.0), Sense::click());
    let hovered = resp.hovered();
    let accent = pal.accent_or_private(private);
    let fill = if selected {
        pal.accent_soft_or_private(private)
    } else if hovered {
        pal.hover
    } else {
        pal.surface_alt
    };
    ui.painter().rect_filled(rect, cr(9.0), fill);
    ui.painter().rect_stroke(
        rect,
        cr(9.0),
        Stroke::new(if selected { 1.5 } else { 1.0 }, if selected { accent } else { pal.border }),
        StrokeKind::Inside,
    );
    let color = if selected { accent } else if hovered { pal.text } else { pal.muted };
    let mut x = rect.left() + 12.0;
    if let Some(icon) = icon {
        paint_icon(ui.painter(), Rect::from_center_size(Pos2::new(x + 8.0, rect.center().y), Vec2::splat(15.0)), icon, color, 1.8);
        x += 21.0;
    }
    paint_text_clipped(
        ui.painter(),
        Rect::from_min_max(Pos2::new(x, rect.top()), Pos2::new(rect.right() - 10.0, rect.bottom())),
        label,
        font,
        color,
        Align2::LEFT_CENTER,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let _ = id_salt;
    resp.clicked()
}

fn radio_option(ui: &mut Ui, pal: &Palette, private: bool, title: &str, desc: &str, selected: bool, id_salt: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 48.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.painter().rect_filled(rect, cr(9.0), pal.hover);
    }
    let accent = pal.accent_or_private(private);
    let center = Pos2::new(rect.left() + 18.0, rect.center().y);
    ui.painter().circle_stroke(center, 8.0, Stroke::new(1.6, if selected { accent } else { pal.border }));
    if selected {
        ui.painter().circle_filled(center, 4.2, accent);
    }
    ui.painter().text(Pos2::new(rect.left() + 38.0, rect.center().y - 9.0), Align2::LEFT_CENTER, title, ui_font(13.3), pal.text);
    ui.painter().text(Pos2::new(rect.left() + 38.0, rect.center().y + 10.0), Align2::LEFT_CENTER, desc, ui_font(11.6), pal.muted);
    let _ = id_salt;
    resp.clicked()
}

fn toggle_row(ui: &mut Ui, pal: &Palette, private: bool, title: &str, desc: &str, on: bool, enabled: bool, id_salt: &str) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::hover());
    ui.painter().text(Pos2::new(rect.left() + 2.0, rect.center().y - 9.0), Align2::LEFT_CENTER, title, ui_font(13.3), pal.text);
    ui.painter().text(Pos2::new(rect.left() + 2.0, rect.center().y + 10.0), Align2::LEFT_CENTER, desc, ui_font(11.6), pal.muted);
    toggle_switch(ui, rect, on, pal, id_salt, enabled, private)
}

fn info_row(ui: &mut Ui, pal: &Palette, label: &str, value: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::hover());
    ui.painter().text(Pos2::new(rect.left() + 2.0, rect.center().y), Align2::LEFT_CENTER, label, ui_font(12.0), pal.muted);
    paint_text_clipped(
        ui.painter(),
        Rect::from_min_max(Pos2::new(rect.left() + 112.0, rect.top()), Pos2::new(rect.right() - 4.0, rect.bottom())),
        value,
        ui_font(12.0),
        pal.text,
        Align2::LEFT_CENTER,
    );
}

fn place_button(ui: &mut Ui, pal: &Palette, label: &str, primary: bool, icon: Option<Icon>, id_salt: &str, width: f32) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 36.0), Sense::hover());
    if primary {
        theme::primary_button(ui, rect, label, icon, pal, id_salt)
    } else {
        theme::ghost_button(ui, rect, label, icon, pal, id_salt)
    }
}

fn empty_state(ui: &mut Ui, pal: &Palette, icon: Icon, title: &str, body: &str, content: Rect) {
    let avail_h = ui.available_height().min((content.height() - 150.0).max(180.0));
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), avail_h), Sense::hover());
    let center = Pos2::new(rect.center().x, rect.top() + (avail_h * 0.36).max(90.0));
    let tile = Rect::from_center_size(Pos2::new(center.x, center.y - 34.0), Vec2::splat(58.0));
    ui.painter().rect_filled(tile, cr(17.0), pal.surface_alt);
    paint_icon(ui.painter(), Rect::from_center_size(tile.center(), Vec2::splat(27.0)), icon, pal.muted, 1.8);
    ui.painter().text(Pos2::new(center.x, center.y + 14.0), Align2::CENTER_CENTER, title, bold_font(18.0), pal.text);
    let body_rect = Rect::from_center_size(Pos2::new(center.x, center.y + 44.0), Vec2::new(460.0_f32.min(rect.width() - 20.0), 44.0));
    // Wrap long bodies onto a second line instead of cutting them off with an ellipsis.
    let mut job = egui::text::LayoutJob::simple(body.to_string(), ui_font(12.8), pal.muted, body_rect.width());
    job.halign = Align::Center;
    let galley = ui.painter().layout_job(job);
    let pos = Align2::CENTER_CENTER.align_size_within_rect(galley.size(), body_rect).left_top();
    ui.painter().galley(pos, galley, pal.muted);
}

fn text_input_raw(ui: &mut Ui, pal: &Palette, rect: Rect, buf: &mut String, hint: &str, id_salt: &str) -> egui::Response {
    ui.painter().rect_filled(rect, cr(9.0), pal.surface_alt);
    ui.painter().rect_stroke(rect, cr(9.0), Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let text_rect = rect.shrink2(Vec2::new(12.0, 5.0));
    ui.scope_builder(UiBuilder::new().max_rect(text_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
        ui.add(
            TextEdit::singleline(buf)
                .id(egui::Id::new(("vesper-input", id_salt)))
                .frame(false)
                .font(ui_font(13.5))
                .text_color(pal.text)
                .hint_text(RichText::new(hint).color(pal.faint))
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(0, 2)),
        )
    })
    .inner
}
