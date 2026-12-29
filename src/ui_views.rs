use std::collections::HashSet;
use std::path::PathBuf;

use eframe::egui;
use egui::{Color32, ColorImage, Key, RichText, Rounding, Sense, Stroke, TextureOptions, Vec2};

use crate::app::FastExplorerApp;
use crate::fs_worker::{format_size, format_timestamp, FileEntry, SortCol};
use crate::shell_win::{
    compress_to_zip, extract_archive, is_image_path, open_in_notepad_pp, open_in_terminal,
    open_in_windows_explorer, open_with_dialog, set_clipboard_files, set_desktop_background,
    show_properties_dialog,
};
use crate::tidy::{
    analyze_folder, classify_file, is_actively_downloading, render_glass_folder_rgba, FileKind,
};
use crate::types::{
    is_home_path, CompareDiff, ContextAction, DisplayRow, GroupBy, IconKind, ViewMode,
};
use crate::ui_widgets::{
    column_splitter, draw_cell_text, draw_glass_folder_overlay, ensure_row_visible,
    fit_aspect_size, folder_style_for_name, header_cell, kind_vibrant_colors,
    show_item_context_menu, truncate_chars,
};

impl FastExplorerApp {
    pub(crate) fn render_pane_card(
        &mut self,
        ui: &mut egui::Ui,
        pane_id: usize,
        is_active: bool,
        show_split_border: bool,
    ) {
        let th = self.theme();
        let border_stroke = if show_split_border && is_active {
            Stroke::new(1.5_f32, Color32::from_rgb(29, 112, 236))
        } else {
            Stroke::new(1.0_f32, th.card_stroke)
        };
        ui.push_id(pane_id, |ui| {
            self.compare_pane_id = pane_id;
            egui::Frame::none()
                .fill(th.card_fill)
                .rounding(Rounding::same(12.0))
                .stroke(border_stroke)
                .inner_margin(6.0)
                .show(ui, |ui| {
                    if ui.available_width() < 10.0 || ui.available_height() < 10.0 {
                        return;
                    }
                    if show_split_border {
                        let pane_title = if is_home_path(&self.current_path) {
                            "Home".to_string()
                        } else {
                            self.current_path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| self.current_path.display().to_string())
                        };
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("📁 {pane_title}"))
                                    .size(12.0)
                                    .strong()
                                    .color(if is_active {
                                        th.text_primary
                                    } else {
                                        th.text_secondary
                                    }),
                            );
                            if self.compare_enabled {
                                let (badge_txt, badge_col) = if self.compare_diff_count == 0 {
                                    ("✓ Identik".to_string(), Color32::from_rgb(40, 175, 95))
                                } else {
                                    (
                                        format!("⚖ {} beda", self.compare_diff_count),
                                        Color32::from_rgb(235, 130, 30),
                                    )
                                };
                                ui.label(RichText::new(badge_txt).size(11.0).strong().color(badge_col));
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let vlabel = match self.view_mode {
                                    ViewMode::Details => "Details",
                                    ViewMode::Icons => "Icons",
                                    ViewMode::Thumbnails => "Thumbnails",
                                    ViewMode::Tiles => "Tiles",
                                };
                                ui.menu_button(RichText::new(vlabel).size(11.0), |ui| {
                                    for (m, lbl) in [
                                        (ViewMode::Details, "Details"),
                                        (ViewMode::Icons, "Icons"),
                                        (ViewMode::Thumbnails, "Thumbnails"),
                                        (ViewMode::Tiles, "Tiles"),
                                    ] {
                                        if ui.selectable_label(self.view_mode == m, lbl).clicked() {
                                            self.view_mode = m;
                                            self.save_current_folder_pref();
                                            ui.close_menu();
                                        }
                                    }
                                });
                            });
                        });
                        ui.separator();
                    }
                    if let Some(err) = self.error_msg.clone() {
                        if err == "__EMPTY_DRIVE__" {
                            ui.centered_and_justified(|ui| {
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new("💿  Drive kosong — tidak ada disc atau media terpasang")
                                            .size(14.0)
                                            .color(th.text_secondary),
                                    );
                                    ui.add_space(8.0);
                                    if ui.button("🔄 Refresh").clicked() {
                                        self.refresh();
                                    }
                                });
                            });
                        } else if err == "__NET_OFFLINE__" {
                            ui.centered_and_justified(|ui| {
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new("🌐  Network share sedang offline atau tidak dapat dijangkau")
                                            .size(14.0)
                                            .color(th.text_secondary),
                                    );
                                    ui.add_space(8.0);
                                    if ui.button("🔄 Coba Lagi").clicked() {
                                        self.refresh();
                                    }
                                });
                            });
                        } else {
                            ui.colored_label(Color32::RED, format!("Error: {err}"));
                        }
                        return;
                    }
                    if is_home_path(&self.current_path) && !self.is_searching() {
                        self.render_home_dashboard(ui);
                        return;
                    }
                    if (self.group_by == GroupBy::Type || self.active_kind_filter.is_some())
                        && !self.is_searching()
                    {
                        self.render_by_kind_view(ui);
                        return;
                    }
                    match self.view_mode {
                        ViewMode::Details => self.render_details_view(ui),
                        ViewMode::Icons => self.render_grid_view(ui, false),
                        ViewMode::Thumbnails => self.render_grid_view(ui, true),
                        ViewMode::Tiles => self.render_tiles_view(ui),
                    }
                });
        });
    }

    pub(crate) fn get_or_create_glass_folder_tex(
        &mut self,
        ctx: &egui::Context,
        back: Color32,
        front: Color32,
    ) -> egui::TextureId {
        let key = format!(
            "gfolder:{},{},{}-{},{},{}",
            back.r(),
            back.g(),
            back.b(),
            front.r(),
            front.g(),
            front.b()
        );
        if let Some(tex) = self.textures.get(&key) {
            return tex.id();
        }
        let (w, h, rgba) = render_glass_folder_rgba(back, front);
        let img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        let handle = ctx.load_texture(key.clone(), img, TextureOptions::LINEAR);
        let id = handle.id();
        self.textures.insert(key, handle);
        id
    }

    pub(crate) fn render_inline_rename_box(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        height: f32,
        is_dir: bool,
    ) {
        let edit_out = egui::TextEdit::singleline(&mut self.rename_buf)
            .desired_width(width.max(48.0))
            .show(ui);
        let edit = edit_out.response;
        let _ = height;
        let mut just_focused = false;
        if self.focus_rename {
            edit.request_focus();
            let char_len = self.rename_buf.chars().count();
            let sel_end = if is_dir {
                char_len
            } else {
                match self.rename_buf.rfind('.') {
                    Some(dot_byte) if dot_byte > 0 => self.rename_buf[..dot_byte].chars().count(),
                    _ => char_len,
                }
            };
            let mut state = edit_out.state;
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(sel_end),
            )));
            state.store(ui.ctx(), edit.id);
            self.focus_rename = false;
            just_focused = true;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.renaming_path = None;
        } else if !just_focused && edit.lost_focus() {
            self.commit_rename();
        }
    }

    pub(crate) fn render_by_kind_view(&mut self, ui: &mut egui::Ui) {
        let th = self.theme();
        let mut nav_dir: Option<PathBuf> = None;
        let mut open_file_path: Option<PathBuf> = None;
        let mut select_file_path: Option<PathBuf> = None;
        let mut set_kind_filter: Option<Option<FileKind>> = None;
        let mut context_action: Option<ContextAction> = None;

        if let Some(active_kind) = self.active_kind_filter {
            let matching: Vec<FileEntry> = self
                .all_entries
                .iter()
                .filter(|e| {
                    !e.is_dir
                        && !is_actively_downloading(&e.path)
                        && classify_file(&e.path) == active_kind
                })
                .cloned()
                .collect();
            let total_sz: u64 = matching.iter().map(|e| e.size).sum();

            egui::ScrollArea::vertical()
                .id_salt("by_kind_filtered_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let back_btn = egui::Button::new(
                            RichText::new("← Kembali ke By kind")
                                .size(12.0)
                                .strong()
                                .color(th.text_primary),
                        )
                        .fill(if th.light {
                            Color32::from_rgba_unmultiplied(226, 232, 240, 210)
                        } else {
                            Color32::from_rgba_unmultiplied(52, 54, 66, 220)
                        })
                        .rounding(Rounding::same(8.0));
                        if ui.add(back_btn).clicked() {
                            set_kind_filter = Some(None);
                        }
                        ui.add_space(6.0);
                        egui::Frame::none()
                            .fill(active_kind.accent().linear_multiply(0.24))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{}  {}  ·  {} files  ·  {}",
                                        active_kind.glyph(),
                                        active_kind.label(),
                                        matching.len(),
                                        format_size(total_sz)
                                    ))
                                    .size(12.0)
                                    .strong()
                                    .color(th.text_primary),
                                );
                            });
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Tampilan virtual (file tetap di posisi asli)")
                                .size(11.0)
                                .color(th.text_secondary),
                        );
                    });
                    ui.add_space(10.0);
                    if matching.is_empty() {
                        ui.label(
                            RichText::new("Tidak ada file pada kategori ini.")
                                .size(12.5)
                                .color(th.text_secondary),
                        );
                    } else {
                        for e in &matching {
                            let is_sel = self.selected_paths.contains(&e.path)
                                || self.selected_path.as_ref() == Some(&e.path);
                            let is_renaming = self.renaming_path.as_ref() == Some(&e.path);
                            let row_w = ui.available_width().max(240.0);
                            let (rect, resp) = ui.allocate_exact_size(
                                Vec2::new(row_w, 30.0),
                                Sense::click(),
                            );
                            let fill = if is_sel {
                                th.row_selected
                            } else if resp.hovered() {
                                th.row_hover
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter().rect_filled(rect, Rounding::same(6.0), fill);
                            if is_renaming {
                                let edit_rect = egui::Rect::from_min_size(
                                    egui::pos2(rect.left() + 8.0, rect.top() + 3.0),
                                    Vec2::new((rect.width() - 210.0).max(120.0), 24.0),
                                );
                                let mut edit_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(edit_rect)
                                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                );
                                self.render_inline_rename_box(&mut edit_ui, edit_rect.width(), 22.0, false);
                            } else {
                                let p = ui.painter();
                                p.text(
                                    egui::pos2(rect.left() + 10.0, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    format!("{}  {}", active_kind.glyph(), truncate_chars(&e.name, 58)),
                                    egui::FontId::proportional(13.0),
                                    th.text_primary,
                                );
                            }
                            let p = ui.painter();
                            p.text(
                                egui::pos2(rect.right() - 120.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                format_timestamp(e.modified_secs),
                                egui::FontId::proportional(11.5),
                                th.text_secondary,
                            );
                            p.text(
                                egui::pos2(rect.right() - 12.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                format_size(e.size),
                                egui::FontId::proportional(11.5),
                                th.text_secondary,
                            );
                            if !is_renaming && resp.clicked() {
                                select_file_path = Some(e.path.clone());
                            }
                            if !is_renaming && resp.double_clicked() {
                                open_file_path = Some(e.path.clone());
                            }
                            resp.context_menu(|ui| {
                                if let Some(act) = show_item_context_menu(
                                    ui,
                                    e,
                                    self.has_notepad_pp,
                                    !self.clipboard_paths.is_empty(),
                                    self.is_searching(),
                                    false,
                                    false,
                                ) {
                                    context_action = Some(act);
                                }
                            });
                        }
                    }
                });
        } else {
            let folders: Vec<FileEntry> = self
                .all_entries
                .iter()
                .filter(|e| e.is_dir)
                .cloned()
                .collect();
            let insights = analyze_folder(&self.all_entries);

            egui::ScrollArea::vertical()
                .id_salt("by_kind_grid_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    let avail_w = (ui.available_width() - 12.0).max(200.0);
                    let gap = 12.0_f32;
                    let cols = ((avail_w + gap) / (126.0 + gap)).floor().max(1.0) as usize;
                    let card_w = ((avail_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32)
                        .clamp(112.0, 144.0);
                    let card_h = (card_w * (224.0 / 248.0)).clamp(102.0, 132.0);
                    let tile_h = card_h + 4.0;
                    let ui_ctx = ui.ctx().clone();

                    if !folders.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Folders")
                                    .size(13.5)
                                    .strong()
                                    .color(th.text_primary),
                            );
                            ui.label(
                                RichText::new(format!("{}", folders.len()))
                                    .size(12.5)
                                    .color(th.text_secondary),
                            );
                        });
                        ui.add_space(8.0);

                        for chunk in folders.chunks(cols) {
                            let (row_rect, _) = ui.allocate_exact_size(
                                Vec2::new(avail_w, tile_h),
                                Sense::hover(),
                            );
                            for (i, folder) in chunk.iter().enumerate() {
                                let x0 = row_rect.left() + i as f32 * (card_w + gap);
                                let tile_rect = egui::Rect::from_min_size(
                                    egui::pos2(x0, row_rect.top()),
                                    Vec2::new(card_w, tile_h),
                                );
                                let folder_rect = egui::Rect::from_min_size(
                                    tile_rect.min,
                                    Vec2::new(card_w, card_h),
                                );
                                let resp = ui.interact(
                                    tile_rect,
                                    ui.id().with(("bk_dir", &folder.path)),
                                    Sense::click(),
                                );
                                let size_str = self
                                    .folder_size_cache
                                    .get(&folder.path)
                                    .map(|&(b, _)| format_size(b))
                                    .unwrap_or_else(|| "Folder".to_string());
                                let (f_back, f_front, _) =
                                    folder_style_for_name(&folder.name);
                                let tex_id =
                                    self.get_or_create_glass_folder_tex(&ui_ctx, f_back, f_front);
                                let title = truncate_chars(&folder.name, 12);
                                let footer_str = format!(
                                    "Updated {}",
                                    format_timestamp(folder.modified_secs)
                                        .split_whitespace()
                                        .next()
                                        .unwrap_or("")
                                );
                                let is_sel = self.selected_paths.contains(&folder.path)
                                    || self.selected_path.as_ref() == Some(&folder.path);
                                let is_renaming = self.renaming_path.as_ref() == Some(&folder.path);
                                draw_glass_folder_overlay(
                                    ui.painter(),
                                    folder_rect,
                                    tex_id,
                                    if is_renaming { "" } else { &title },
                                    &size_str,
                                    &footer_str,
                                    resp.hovered() || is_sel,
                                );
                                if is_sel {
                                    ui.painter().rect_stroke(
                                        folder_rect.expand(2.0),
                                        Rounding::same(14.0),
                                        Stroke::new(2.0_f32, Color32::from_rgb(59, 130, 246)),
                                    );
                                }
                                if is_renaming {
                                    let edit_rect = egui::Rect::from_min_size(
                                        egui::pos2(
                                            folder_rect.left() + 8.0,
                                            folder_rect.top() + folder_rect.height() * 0.34,
                                        ),
                                        Vec2::new((folder_rect.width() - 16.0).max(60.0), 24.0),
                                    );
                                    let mut edit_ui = ui.new_child(
                                        egui::UiBuilder::new()
                                            .max_rect(edit_rect)
                                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                    );
                                    self.render_inline_rename_box(
                                        &mut edit_ui,
                                        edit_rect.width(),
                                        22.0,
                                        true,
                                    );
                                }
                                if !is_renaming && resp.clicked() {
                                    select_file_path = Some(folder.path.clone());
                                }
                                if !is_renaming && resp.double_clicked() {
                                    nav_dir = Some(folder.path.clone());
                                }
                                resp.context_menu(|ui| {
                                    let is_pinned = self.is_custom_pinned(&folder.path);
                                    let is_builtin_pin = self
                                        .pinned_places
                                        .iter()
                                        .any(|p| p.path == folder.path);
                                    if let Some(act) = show_item_context_menu(
                                        ui,
                                        folder,
                                        self.has_notepad_pp,
                                        !self.clipboard_paths.is_empty(),
                                        self.is_searching(),
                                        is_pinned,
                                        is_builtin_pin,
                                    ) {
                                        context_action = Some(act);
                                    }
                                });
                            }
                            ui.add_space(10.0);
                        }
                        ui.add_space(8.0);
                    }

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("By kind")
                                .size(13.5)
                                .strong()
                                .color(th.text_primary),
                        );
                        ui.label(
                            RichText::new(format!("{}", insights.kinds.len()))
                                .size(12.5)
                                .color(th.text_secondary),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("• Klik folder warna untuk intip isinya tanpa memindahkan file")
                                .size(11.0)
                                .color(th.text_secondary),
                        );
                    });
                    ui.add_space(8.0);

                    if insights.kinds.is_empty() {
                        ui.label(
                            RichText::new("Tidak ada file lepas di folder ini.")
                                .size(12.5)
                                .color(th.text_secondary),
                        );
                    } else {
                        for chunk in insights.kinds.chunks(cols) {
                            let (row_rect, _) = ui.allocate_exact_size(
                                Vec2::new(avail_w, tile_h),
                                Sense::hover(),
                            );
                            for (i, ks) in chunk.iter().enumerate() {
                                let x0 = row_rect.left() + i as f32 * (card_w + gap);
                                let tile_rect = egui::Rect::from_min_size(
                                    egui::pos2(x0, row_rect.top()),
                                    Vec2::new(card_w, tile_h),
                                );
                                let folder_rect = egui::Rect::from_min_size(
                                    tile_rect.min,
                                    Vec2::new(card_w, card_h),
                                );
                                let resp = ui.interact(
                                    tile_rect,
                                    ui.id().with(("bk_kind", ks.kind.label())),
                                    Sense::click(),
                                );
                                let (back_c, front_c) = kind_vibrant_colors(ks.kind);
                                let tex_id =
                                    self.get_or_create_glass_folder_tex(&ui_ctx, back_c, front_c);
                                let sub_label = format!(
                                    "{} file{}",
                                    ks.count,
                                    if ks.count == 1 { "" } else { "s" },
                                );
                                let footer_str = format!("{} total", format_size(ks.bytes));
                                draw_glass_folder_overlay(
                                    ui.painter(),
                                    folder_rect,
                                    tex_id,
                                    ks.kind.label(),
                                    &sub_label,
                                    &footer_str,
                                    resp.hovered(),
                                );
                                if resp.clicked() {
                                    set_kind_filter = Some(Some(ks.kind));
                                }
                            }
                            ui.add_space(10.0);
                        }
                    }

                    if insights.active_downloads > 0 {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "⏳ {} file sedang diunduh — dibiarkan tetap aman di tempatnya.",
                                insights.active_downloads
                            ))
                            .size(11.5)
                            .color(th.text_secondary),
                        );
                    }
                });
        }

        if let Some(dir) = nav_dir {
            self.load_dir(dir, true);
        }
        if let Some(k) = set_kind_filter {
            self.active_kind_filter = k;
            self.selected_path = None;
            self.selected_paths.clear();
            self.selection_anchor = None;
        }
        if let Some(sel) = select_file_path {
            self.selected_path = Some(sel.clone());
            self.selected_paths.clear();
            self.selected_paths.insert(sel);
            self.preview_show_insights = false;
        }
        if let Some(fp) = open_file_path {
            let ctx = ui.ctx().clone();
            self.open_file(&ctx, fp);
        }
        if let Some(act) = context_action {
            let ctx = ui.ctx().clone();
            self.apply_context_action(act, &ctx);
        }
    }


    pub(crate) fn render_central_panel(&mut self, ctx: &egui::Context) {
        let th = self.theme();
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(th.outer_fill).inner_margin(8.0))
            .show(ctx, |ui| {
                if !self.split_enabled {
                    self.render_pane_card(ui, 0, true, false);
                    return;
                }

                let full_rect = ui.available_rect_before_wrap();
                let gap = 8.0;
                let half_w = ((full_rect.width() - gap) * 0.5).max(80.0);
                let left_rect = egui::Rect::from_min_size(
                    full_rect.min,
                    Vec2::new(half_w, full_rect.height()),
                );
                let right_rect = egui::Rect::from_min_size(
                    egui::pos2(left_rect.right() + gap, full_rect.top()),
                    Vec2::new((full_rect.width() - half_w - gap).max(80.0), full_rect.height()),
                );

                let pointer_pos = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));
                let any_pressed = ctx.input(|i| i.pointer.any_pressed());
                let any_drag_active = !self.dragging_paths.is_empty()
                    || ctx.input(|i| !i.raw.hovered_files.is_empty());
                let mut activate_pane: Option<usize> = None;

                for (pane_idx, rect) in [(0usize, left_rect), (1usize, right_rect)] {
                    let is_active = self.active_pane == pane_idx;
                    if !is_active {
                        self.swap_split_pane();
                    }
                    let mut child_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    self.render_pane_card(&mut child_ui, pane_idx, is_active, true);

                    if let Some(pos) = pointer_pos {
                        if rect.contains(pos) {
                            if any_pressed && !is_active {
                                activate_pane = Some(pane_idx);
                            }
                            if any_drag_active && self.drop_target_dir.is_none() {
                                self.drop_target_dir = Some(self.current_path.clone());
                            }
                        }
                    }

                    if !is_active {
                        self.swap_split_pane();
                    }
                }

                if let Some(new_active) = activate_pane {
                    self.swap_split_pane();
                    self.active_pane = new_active;
                    let _ = self.watch_tx.send(self.current_path.clone());
                }
            });
    }

    pub(crate) fn render_details_view(&mut self, ui: &mut egui::Ui) {
        self.last_grid_cols = 1;
        let th = self.theme();
        let avail_w = ui.available_width();
        let divider_w = 6.0;
        let min_name_w = 140.0;
        let fixed_w = self.col_modified_w + self.col_type_w + self.col_size_w + divider_w * 3.0;
        let name_w = (avail_w - fixed_w).max(min_name_w);

        // Resizable column headers (List view style)
        egui::Frame::none()
            .fill(th.header_fill)
            .inner_margin(egui::Margin::symmetric(0.0, 3.0))
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(avail_w, 24.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;

                        if header_cell(
                            ui,
                            "Name",
                            name_w,
                            self.sort_col == SortCol::Name,
                            self.sort_dir,
                            true,
                            &th,
                        ) {
                            self.change_sort(SortCol::Name);
                        }
                        if let Some(dx) = column_splitter(ui, "split_name_mod", divider_w) {
                            self.col_modified_w = (self.col_modified_w - dx).clamp(90.0, 320.0);
                        }

                        if header_cell(
                            ui,
                            "Date Modified",
                            self.col_modified_w,
                            self.sort_col == SortCol::Modified,
                            self.sort_dir,
                            true,
                            &th,
                        ) {
                            self.change_sort(SortCol::Modified);
                        }
                        if let Some(dx) = column_splitter(ui, "split_mod_type", divider_w) {
                            let delta =
                                dx.clamp(-(self.col_modified_w - 90.0), self.col_type_w - 80.0);
                            self.col_modified_w += delta;
                            self.col_type_w -= delta;
                        }

                        if header_cell(
                            ui,
                            "Kind",
                            self.col_type_w,
                            self.sort_col == SortCol::Type,
                            self.sort_dir,
                            true,
                            &th,
                        ) {
                            self.change_sort(SortCol::Type);
                        }
                        if let Some(dx) = column_splitter(ui, "split_type_size", divider_w) {
                            let delta =
                                dx.clamp(-(self.col_type_w - 80.0), self.col_size_w - 60.0);
                            self.col_type_w += delta;
                            self.col_size_w -= delta;
                        }

                        if header_cell(
                            ui,
                            "Size",
                            self.col_size_w,
                            self.sort_col == SortCol::Size,
                            self.sort_dir,
                            false,
                            &th,
                        ) {
                            self.change_sort(SortCol::Size);
                        }
                    },
                );
            });
        ui.separator();
        ui.add_space(2.0);

        let total = self.display_rows.len();
        let row_height = (24.0 * self.zoom_scale).clamp(18.0, 42.0);
        let row_icon_sz = (16.0 * self.zoom_scale).clamp(12.0, 28.0);
        let mut open_dir: Option<PathBuf> = None;
        let mut open_file: Option<PathBuf> = None;
        let mut context_action: Option<ContextAction> = None;
        let mut toggle_group: Option<String> = None;

        let col_mod_w = self.col_modified_w;
        let col_type_w = self.col_type_w;
        let col_size_w = self.col_size_w;
        let view_rect = ui.available_rect_before_wrap();
        self.marquee_any_item_hovered = false;
        let marquee_rect = self.active_marquee_rect(ui.ctx());
        if marquee_rect.is_some() {
            self.selected_paths = self.marquee_base.clone();
        }

        let mut scroll_override = None;
        if self.scroll_to_selected {
            if let Some(sel) = &self.selected_path {
                let entries = self.active_entries();
                if let Some(target_row) = self.display_rows.iter().position(|r| match r {
                    DisplayRow::Entry(idx) => entries.get(*idx).map(|e| &e.path == sel).unwrap_or(false),
                    DisplayRow::GroupHeader { .. } => false,
                }) {
                    scroll_override = ensure_row_visible(
                        ui,
                        target_row,
                        row_height,
                        self.last_scroll_y,
                        self.last_scroll_view_h,
                    );
                }
            }
            self.scroll_to_selected = false;
        }

        let mut sa = egui::ScrollArea::vertical()
            .id_salt("details_scroll")
            .auto_shrink([false, false]);
        if let Some(y) = scroll_override {
            sa = sa.vertical_scroll_offset(y);
        }
        let scroll_out = sa.show_rows(ui, row_height, total, |ui, row_range| {
                let row_avail_w = ui.available_width();
                let row_name_w = (row_avail_w - col_mod_w - col_type_w - col_size_w - divider_w * 3.0)
                    .max(min_name_w);

                for row_idx in row_range {
                    let Some(disp_row) = self.display_rows.get(row_idx).cloned() else {
                        continue;
                    };
                    let entry_idx = match disp_row {
                        DisplayRow::GroupHeader { title, count } => {
                            let collapsed = self.collapsed_groups.contains(&title);
                            let (g_rect, g_resp) = ui.allocate_exact_size(
                                Vec2::new(row_avail_w, row_height),
                                Sense::click(),
                            );
                            let grp_hover = if th.light {
                                Color32::from_rgba_unmultiplied(226, 232, 240, 185)
                            } else {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 18)
                            };
                            let grp_text = if th.light {
                                Color32::from_rgb(29, 98, 210)
                            } else {
                                Color32::from_rgb(122, 186, 255)
                            };
                            let grp_line = if th.light {
                                Color32::from_rgba_unmultiplied(203, 213, 225, 195)
                            } else {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 28)
                            };
                            if g_resp.hovered() {
                                ui.painter().rect_filled(
                                    g_rect,
                                    Rounding::same(6.0),
                                    grp_hover,
                                );
                            }
                            let arrow = if collapsed { ">" } else { "v" };
                            let label = format!("{arrow}  {title} ({count})");
                            ui.painter().with_clip_rect(ui.clip_rect().intersect(g_rect)).text(
                                egui::pos2(g_rect.left() + 8.0, g_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                label,
                                egui::FontId::proportional(12.5),
                                grp_text,
                            );
                            ui.painter().line_segment(
                                [
                                    egui::pos2(g_rect.left() + 8.0, g_rect.bottom() - 1.0),
                                    egui::pos2(g_rect.right() - 8.0, g_rect.bottom() - 1.0),
                                ],
                                Stroke::new(1.0_f32, grp_line),
                            );
                            if g_resp.clicked() {
                                toggle_group = Some(title);
                            }
                            continue;
                        }
                        DisplayRow::Entry(idx) => idx,
                    };
                    let Some(entry) = self.active_entries().get(entry_idx).cloned() else {
                        continue;
                    };
                    let is_selected = self.selected_paths.contains(&entry.path);
                    let is_renaming = self.renaming_path.as_ref() == Some(&entry.path);

                    let tex_id = self.get_or_request_icon(&entry, IconKind::Small).map(|t| t.id());

                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(row_avail_w, row_height),
                        Sense::click_and_drag(),
                    );
                    let name_text_w = (row_name_w - 30.0).max(40.0);
                    let approx_text_w = if entry.name.len() > 80 {
                        name_text_w
                    } else {
                        ui.fonts(|f| {
                            f.layout_no_wrap(
                                entry.name.clone(),
                                egui::FontId::proportional(12.5),
                                Color32::WHITE,
                            )
                            .size()
                            .x
                        })
                        .min(name_text_w)
                    };
                    let name_hit_right = rect.left() + 30.0 + approx_text_w + 12.0;

                    if let Some(m_rect) = marquee_rect {
                        if rect.intersects(m_rect) {
                            self.selected_paths.insert(entry.path.clone());
                            self.selected_path = Some(entry.path.clone());
                        }
                    }
                    let pointer_pos = ui.input(|i| {
                        i.pointer.interact_pos().or_else(|| i.pointer.hover_pos())
                    });
                    let pointer_in_name = pointer_pos
                        .map(|p| p.x <= name_hit_right)
                        .unwrap_or(false);
                    if resp.hovered() && (pointer_in_name || is_selected) {
                        self.marquee_any_item_hovered = true;
                    }
                    let ext_hover = ui.input(|i| !i.raw.hovered_files.is_empty());
                    let is_drop_target = (!self.dragging_paths.is_empty() || ext_hover)
                        && entry.is_dir
                        && resp.hovered()
                        && !self.dragging_paths.contains(&entry.path);
                    if is_drop_target {
                        self.drop_target_dir = Some(entry.path.clone());
                    }
                    if !is_renaming && resp.drag_started() && self.marquee_start.is_none() {
                        if pointer_in_name || is_selected {
                            if !self.selected_paths.contains(&entry.path) {
                                self.select_single(entry.path.clone());
                            }
                            self.pending_os_drag = self.selected_paths.iter().cloned().collect();
                        } else if let Some(pos) = resp.interact_pointer_pos() {
                            self.marquee_base = if ui.input(|i| i.modifiers.ctrl) {
                                self.selected_paths.clone()
                            } else {
                                HashSet::new()
                            };
                            self.marquee_start = Some(pos);
                        }
                    }

                    // Alternating zebra rows + accent selection
                    if is_drop_target {
                        ui.painter().rect(
                            rect,
                            Rounding::same(5.0),
                            Color32::from_rgba_unmultiplied(10, 132, 255, 60),
                            Stroke::new(1.5_f32, Color32::from_rgb(10, 132, 255)),
                        );
                    } else if is_selected {
                        ui.painter().rect_filled(
                            rect,
                            Rounding::same(5.0),
                            th.row_selected,
                        );
                    } else if resp.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            Rounding::same(5.0),
                            th.row_hover,
                        );
                    } else if row_idx % 2 == 1 {
                        ui.painter().rect_filled(
                            rect,
                            Rounding::same(5.0),
                            th.row_zebra,
                        );
                    }

                    let mut child_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    child_ui.set_clip_rect(ui.clip_rect().intersect(rect));
                    child_ui.spacing_mut().item_spacing.x = 0.0;
                    child_ui.add_space(8.0);

                    if let Some(id) = tex_id {
                        child_ui.image((id, Vec2::splat(row_icon_sz)));
                    } else {
                        child_ui.add_space(row_icon_sz);
                    }
                    child_ui.add_space(6.0);

                    let name_text_w = (row_name_w - 30.0).max(40.0);
                    let is_cut = self.clipboard_cut && self.clipboard_paths.contains(&entry.path);
                    let primary_color = if is_cut {
                        th.text_primary.gamma_multiply(0.45)
                    } else if entry.is_hidden {
                        th.text_primary.gamma_multiply(0.65)
                    } else if is_selected {
                        th.row_selected_text
                    } else {
                        th.text_primary
                    };
                    let secondary_color = if is_cut {
                        th.text_secondary.gamma_multiply(0.45)
                    } else if is_selected {
                        if th.light {
                            th.text_secondary
                        } else {
                            Color32::from_rgb(220, 235, 255)
                        }
                    } else {
                        th.text_secondary
                    };

                    if is_renaming {
                        self.render_inline_rename_box(&mut child_ui, name_text_w, 20.0, entry.is_dir);
                    } else {
                        let cmp_tag = if self.split_enabled && self.compare_enabled {
                            self.compare_maps[self.compare_pane_id.min(1)]
                                .get(&entry.name_lower)
                                .copied()
                        } else {
                            None
                        };
                        let badge_w = if cmp_tag.is_some() { 54.0 } else { 0.0 };
                        draw_cell_text(
                            &mut child_ui,
                            &entry.name,
                            (name_text_w - badge_w).max(32.0),
                            row_height,
                            primary_color,
                            egui::Align::LEFT,
                        );
                        if let Some(diff) = cmp_tag {
                            let (tag, col) = match diff {
                                CompareDiff::OnlyHere => ("+ Baru", Color32::from_rgb(34, 175, 92)),
                                CompareDiff::Newer => ("↑ Baru", Color32::from_rgb(29, 112, 236)),
                                CompareDiff::DiffSize => ("≠ Beda", Color32::from_rgb(235, 130, 30)),
                            };
                            draw_cell_text(
                                &mut child_ui,
                                tag,
                                badge_w,
                                row_height,
                                col,
                                egui::Align::RIGHT,
                            );
                        }
                    }

                    child_ui.add_space(divider_w);
                    let mod_str = format_timestamp(entry.modified_secs);
                    draw_cell_text(
                        &mut child_ui,
                        &mod_str,
                        col_mod_w,
                        row_height,
                        secondary_color,
                        egui::Align::LEFT,
                    );

                    child_ui.add_space(divider_w);
                    draw_cell_text(
                        &mut child_ui,
                        &entry.type_name,
                        col_type_w,
                        row_height,
                        secondary_color,
                        egui::Align::LEFT,
                    );

                    child_ui.add_space(divider_w);
                    let size_str = if entry.is_dir {
                        "--".to_string()
                    } else {
                        format_size(entry.size)
                    };
                    draw_cell_text(
                        &mut child_ui,
                        &size_str,
                        col_size_w - 8.0,
                        row_height,
                        secondary_color,
                        egui::Align::RIGHT,
                    );

                    if !is_renaming && resp.clicked() {
                        let (ctrl, shift) = ui.input(|i| (i.modifiers.ctrl, i.modifiers.shift));
                        self.select_item_with_modifiers(&entry.path, ctrl, shift);
                    }
                    if !is_renaming && resp.double_clicked() {
                        if entry.is_dir {
                            open_dir = Some(entry.path.clone());
                        } else {
                            open_file = Some(entry.path.clone());
                        }
                    }

                    if resp.secondary_clicked() && !pointer_in_name {
                        self.bg_menu_pos = resp.interact_pointer_pos();
                    } else if pointer_in_name || resp.context_menu_opened() {
                        resp.context_menu(|ui| {
                            let is_pinned = entry.is_dir && self.is_custom_pinned(&entry.path);
                            let is_builtin_pin = entry.is_dir
                                && self.pinned_places.iter().any(|p| p.path == entry.path);
                            if let Some(act) = show_item_context_menu(
                                ui,
                                &entry,
                                self.has_notepad_pp,
                                !self.clipboard_paths.is_empty(),
                                self.is_searching(),
                                is_pinned,
                                is_builtin_pin,
                            ) {
                                context_action = Some(act);
                            }
                        });
                    }
                }
            });
        self.last_scroll_y = scroll_out.state.offset.y;
        self.last_scroll_view_h = scroll_out.inner_rect.height();

        if let Some(g) = toggle_group {
            if !self.collapsed_groups.remove(&g) {
                self.collapsed_groups.insert(g);
            }
            self.rebuild_display_rows();
        }
        if let Some(dir) = open_dir {
            self.load_dir(dir, true);
        } else if let Some(file) = open_file {
            self.open_file(ui.ctx(), file);
        }
        if let Some(act) = context_action {
            self.apply_context_action(act, ui.ctx());
        }
        self.update_marquee_selection(ui, view_rect, "details_scroll");
    }

    pub(crate) fn render_grid_view(&mut self, ui: &mut egui::Ui, use_thumbnails: bool) {
        let th = self.theme();
        let avail_w = ui.available_width();
        let z = self.zoom_scale;
        let (tile_w, tile_h, icon_size, icon_kind) = if use_thumbnails {
            (
                (126.0 * z).clamp(72.0, 260.0),
                (134.0 * z).clamp(80.0, 270.0),
                (80.0 * z).clamp(36.0, 180.0),
                IconKind::Thumbnail,
            )
        } else {
            (
                (104.0 * z).clamp(62.0, 220.0),
                (106.0 * z).clamp(68.0, 225.0),
                (48.0 * z).clamp(24.0, 128.0),
                IconKind::LargeIcon,
            )
        };
        let cols = ((avail_w / tile_w).floor() as usize).max(1);
        self.last_grid_cols = cols;
        let total_items = self.filtered_indices.len();
        let total_rows = total_items.div_ceil(cols);

        let mut open_dir: Option<PathBuf> = None;
        let mut open_file: Option<PathBuf> = None;
        let mut context_action: Option<ContextAction> = None;

        let view_rect = ui.available_rect_before_wrap();
        self.marquee_any_item_hovered = false;
        let marquee_rect = self.active_marquee_rect(ui.ctx());
        if marquee_rect.is_some() {
            self.selected_paths = self.marquee_base.clone();
        }

        let mut scroll_override = None;
        if self.scroll_to_selected {
            if let Some(sel) = &self.selected_path {
                let entries = self.active_entries();
                if let Some(pos) = self.filtered_indices.iter().position(|&idx| {
                    entries.get(idx).map(|e| &e.path == sel).unwrap_or(false)
                }) {
                    scroll_override = ensure_row_visible(
                        ui,
                        pos / cols,
                        tile_h,
                        self.last_scroll_y,
                        self.last_scroll_view_h,
                    );
                }
            }
            self.scroll_to_selected = false;
        }

        let mut sa = egui::ScrollArea::vertical()
            .id_salt("grid_scroll")
            .auto_shrink([false, false]);
        if let Some(y) = scroll_override {
            sa = sa.vertical_scroll_offset(y);
        }
        let scroll_out = sa.show_rows(ui, tile_h, total_rows, |ui, row_range| {
                for row_idx in row_range {
                    ui.horizontal(|ui| {
                        for col in 0..cols {
                            let idx = row_idx * cols + col;
                            if idx >= total_items {
                                break;
                            }
                            let Some(&entry_idx) = self.filtered_indices.get(idx) else {
                                break;
                            };
                            let Some(entry) = self.active_entries().get(entry_idx).cloned() else {
                                break;
                            };
                            let is_selected = self.selected_paths.contains(&entry.path);
                            let tex_info = self
                                .get_or_request_icon(&entry, icon_kind)
                                .map(|t| (t.id(), t.size_vec2()));

                            let (rect, resp) = ui.allocate_exact_size(
                                Vec2::new(tile_w - 6.0, tile_h - 6.0),
                                Sense::click_and_drag(),
                            );
                            if resp.hovered() {
                                self.marquee_any_item_hovered = true;
                            }
                            if let Some(m_rect) = marquee_rect {
                                if rect.intersects(m_rect) {
                                    self.selected_paths.insert(entry.path.clone());
                                    self.selected_path = Some(entry.path.clone());
                                }
                            }
                            let ext_hover = ui.input(|i| !i.raw.hovered_files.is_empty());
                            let is_drop_target = (!self.dragging_paths.is_empty() || ext_hover)
                                && entry.is_dir
                                && resp.hovered()
                                && !self.dragging_paths.contains(&entry.path);
                            if is_drop_target {
                                self.drop_target_dir = Some(entry.path.clone());
                            }
                            if resp.drag_started() && self.marquee_start.is_none() {
                                if !self.selected_paths.contains(&entry.path) {
                                    self.select_single(entry.path.clone());
                                }
                                self.pending_os_drag = self.selected_paths.iter().cloned().collect();
                            }

                            if is_drop_target {
                                ui.painter().rect(
                                    rect,
                                    Rounding::same(6.0),
                                    Color32::from_rgba_unmultiplied(10, 132, 255, 60),
                                    Stroke::new(1.5_f32, Color32::from_rgb(10, 132, 255)),
                                );
                            } else if is_selected {
                                ui.painter().rect(
                                    rect,
                                    Rounding::same(6.0),
                                    th.row_selected,
                                    Stroke::new(1.0_f32, th.row_selected_stroke),
                                );
                            } else if resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    Rounding::same(6.0),
                                    th.row_hover,
                                );
                            }

                            let is_cut = self.clipboard_cut && self.clipboard_paths.contains(&entry.path);
                            let slot_bottom = rect.top() + 10.0 + icon_size;
                            // Draw icon/thumbnail preserving its natural aspect ratio (bottom-aligned like Windows Explorer)
                            if let Some((id, tex_sz)) = tex_info {
                                let max_w = if use_thumbnails && !entry.is_dir {
                                    (rect.width() - 12.0).max(icon_size)
                                } else {
                                    icon_size
                                };
                                let max_h = icon_size;
                                let draw_sz = fit_aspect_size(tex_sz, max_w, max_h);
                                let icon_rect = egui::Rect::from_min_size(
                                    egui::pos2(
                                        rect.center().x - draw_sz.x * 0.5,
                                        slot_bottom - draw_sz.y,
                                    ),
                                    draw_sz,
                                );
                                let tint = if is_cut {
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 115)
                                } else {
                                    Color32::WHITE
                                };
                                ui.painter().image(
                                    id,
                                    icon_rect,
                                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                    tint,
                                );
                                if use_thumbnails && !entry.is_dir && is_image_path(&entry.path) {
                                    ui.painter().rect_stroke(
                                        icon_rect,
                                        Rounding::same(2.0),
                                        Stroke::new(
                                            1.0_f32,
                                            if th.light {
                                                Color32::from_rgba_unmultiplied(0, 0, 0, 28)
                                            } else {
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 32)
                                            },
                                        ),
                                    );
                                }
                            }

                            // Draw filename centered horizontally (or inline rename input)
                            let is_renaming = self.renaming_path.as_ref() == Some(&entry.path);
                            if is_renaming {
                                let edit_rect = egui::Rect::from_min_size(
                                    egui::pos2(rect.left() + 4.0, slot_bottom + 3.0),
                                    Vec2::new((rect.width() - 8.0).max(48.0), 24.0),
                                );
                                let mut edit_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(edit_rect)
                                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                                );
                                self.render_inline_rename_box(
                                    &mut edit_ui,
                                    edit_rect.width(),
                                    22.0,
                                    entry.is_dir,
                                );
                            } else {
                                let base_tc = if is_selected {
                                    th.row_selected_text
                                } else {
                                    th.text_primary
                                };
                                let text_color = if is_cut {
                                    base_tc.gamma_multiply(0.45)
                                } else {
                                    base_tc
                                };
                                let mut job = egui::text::LayoutJob::simple(
                                    entry.name.clone(),
                                    egui::FontId::proportional(12.0),
                                    text_color,
                                    rect.width() - 12.0,
                                );
                                job.halign = egui::Align::Center;
                                job.wrap.max_rows = 2;
                                job.wrap.break_anywhere = true;
                                let galley = ui.fonts(|f| f.layout_job(job));
                                let text_pos = egui::pos2(rect.center().x, slot_bottom + 6.0);
                                ui.painter()
                                    .with_clip_rect(ui.clip_rect().intersect(rect))
                                    .galley(text_pos, galley, text_color);
                            }

                            if !is_renaming && resp.clicked() {
                                let (ctrl, shift) =
                                    ui.input(|i| (i.modifiers.ctrl, i.modifiers.shift));
                                self.select_item_with_modifiers(&entry.path, ctrl, shift);
                            }
                            if !is_renaming && resp.double_clicked() {
                                if entry.is_dir {
                                    open_dir = Some(entry.path.clone());
                                } else {
                                    open_file = Some(entry.path.clone());
                                }
                            }
                            resp.context_menu(|ui| {
                                let is_pinned = entry.is_dir && self.is_custom_pinned(&entry.path);
                                let is_builtin_pin = entry.is_dir
                                    && self.pinned_places.iter().any(|p| p.path == entry.path);
                                if let Some(act) = show_item_context_menu(
                                    ui,
                                    &entry,
                                    self.has_notepad_pp,
                                    !self.clipboard_paths.is_empty(),
                                    self.is_searching(),
                                    is_pinned,
                                    is_builtin_pin,
                                ) {
                                    context_action = Some(act);
                                }
                            });
                        }
                    });
                }
            });
        self.last_scroll_y = scroll_out.state.offset.y;
        self.last_scroll_view_h = scroll_out.inner_rect.height();

        if let Some(dir) = open_dir {
            self.load_dir(dir, true);
        } else if let Some(file) = open_file {
            self.open_file(ui.ctx(), file);
        }
        if let Some(act) = context_action {
            self.apply_context_action(act, ui.ctx());
        }
        self.update_marquee_selection(ui, view_rect, "grid_scroll");
    }

    pub(crate) fn render_tiles_view(&mut self, ui: &mut egui::Ui) {
        let th = self.theme();
        let avail_w = ui.available_width();
        let z = self.zoom_scale;
        let tile_w = (265.0 * z).clamp(180.0, 460.0);
        let tile_h = (68.0 * z).clamp(48.0, 120.0);
        let tile_icon_sz = (44.0 * z).clamp(28.0, 84.0);
        let cols = ((avail_w / tile_w).floor() as usize).max(1);
        self.last_grid_cols = cols;
        let total_items = self.filtered_indices.len();
        let total_rows = total_items.div_ceil(cols);

        let mut open_dir: Option<PathBuf> = None;
        let mut open_file: Option<PathBuf> = None;
        let mut context_action: Option<ContextAction> = None;

        let view_rect = ui.available_rect_before_wrap();
        self.marquee_any_item_hovered = false;
        let marquee_rect = self.active_marquee_rect(ui.ctx());
        if marquee_rect.is_some() {
            self.selected_paths = self.marquee_base.clone();
        }

        let mut scroll_override = None;
        if self.scroll_to_selected {
            if let Some(sel) = &self.selected_path {
                let entries = self.active_entries();
                if let Some(pos) = self.filtered_indices.iter().position(|&idx| {
                    entries.get(idx).map(|e| &e.path == sel).unwrap_or(false)
                }) {
                    scroll_override = ensure_row_visible(
                        ui,
                        pos / cols,
                        tile_h,
                        self.last_scroll_y,
                        self.last_scroll_view_h,
                    );
                }
            }
            self.scroll_to_selected = false;
        }

        let mut sa = egui::ScrollArea::vertical()
            .id_salt("tiles_scroll")
            .auto_shrink([false, false]);
        if let Some(y) = scroll_override {
            sa = sa.vertical_scroll_offset(y);
        }
        let scroll_out = sa.show_rows(ui, tile_h, total_rows, |ui, row_range| {
                for row_idx in row_range {
                    ui.horizontal(|ui| {
                        for col in 0..cols {
                            let idx = row_idx * cols + col;
                            if idx >= total_items {
                                break;
                            }
                            let Some(&entry_idx) = self.filtered_indices.get(idx) else {
                                break;
                            };
                            let Some(entry) = self.active_entries().get(entry_idx).cloned() else {
                                break;
                            };
                            let is_selected = self.selected_paths.contains(&entry.path);
                            let tex_info = self
                                .get_or_request_icon(&entry, IconKind::Thumbnail)
                                .map(|t| (t.id(), t.size_vec2()));

                            let (rect, resp) = ui.allocate_exact_size(
                                Vec2::new(tile_w - 8.0, tile_h - 6.0),
                                Sense::click_and_drag(),
                            );
                            if resp.hovered() {
                                self.marquee_any_item_hovered = true;
                            }
                            if let Some(m_rect) = marquee_rect {
                                if rect.intersects(m_rect) {
                                    self.selected_paths.insert(entry.path.clone());
                                    self.selected_path = Some(entry.path.clone());
                                }
                            }
                            let ext_hover = ui.input(|i| !i.raw.hovered_files.is_empty());
                            let is_drop_target = (!self.dragging_paths.is_empty() || ext_hover)
                                && entry.is_dir
                                && resp.hovered()
                                && !self.dragging_paths.contains(&entry.path);
                            if is_drop_target {
                                self.drop_target_dir = Some(entry.path.clone());
                            }
                            if resp.drag_started() && self.marquee_start.is_none() {
                                if !self.selected_paths.contains(&entry.path) {
                                    self.select_single(entry.path.clone());
                                }
                                self.pending_os_drag = self.selected_paths.iter().cloned().collect();
                            }

                            if is_drop_target {
                                ui.painter().rect(
                                    rect,
                                    Rounding::same(6.0),
                                    Color32::from_rgba_unmultiplied(10, 132, 255, 60),
                                    Stroke::new(1.5_f32, Color32::from_rgb(10, 132, 255)),
                                );
                            } else if is_selected {
                                ui.painter().rect(
                                    rect,
                                    Rounding::same(6.0),
                                    th.row_selected,
                                    Stroke::new(1.0_f32, th.row_selected_stroke),
                                );
                            } else if resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    Rounding::same(6.0),
                                    th.row_hover,
                                );
                            }

                            let mut tile_ui = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(rect)
                                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                            );
                            tile_ui.set_clip_rect(ui.clip_rect().intersect(rect));
                            tile_ui.add_space(8.0);
                            let (slot_r, _) = tile_ui.allocate_exact_size(
                                Vec2::splat(tile_icon_sz),
                                Sense::hover(),
                            );
                            if let Some((id, tex_sz)) = tex_info {
                                let draw_sz = fit_aspect_size(tex_sz, tile_icon_sz, tile_icon_sz);
                                let img_r = egui::Rect::from_center_size(slot_r.center(), draw_sz);
                                tile_ui.painter().image(
                                    id,
                                    img_r,
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    Color32::WHITE,
                                );
                            }
                            tile_ui.add_space(8.0);

                            let is_renaming = self.renaming_path.as_ref() == Some(&entry.path);
                            tile_ui.vertical(|ui| {
                                ui.add_space(6.0);
                                if is_renaming {
                                    let w = (rect.width() - tile_icon_sz - 28.0).max(80.0);
                                    self.render_inline_rename_box(ui, w, 20.0, entry.is_dir);
                                } else {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&entry.name)
                                                .size(13.0)
                                                .color(if is_selected {
                                                    th.row_selected_text
                                                } else {
                                                    th.text_primary
                                                }),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&entry.type_name)
                                            .size(11.0)
                                            .color(th.text_secondary),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                                if !entry.is_dir {
                                    ui.label(
                                        RichText::new(format_size(entry.size))
                                            .size(11.0)
                                            .color(th.text_muted),
                                    );
                                }
                            });

                            if !is_renaming && resp.clicked() {
                                let (ctrl, shift) =
                                    ui.input(|i| (i.modifiers.ctrl, i.modifiers.shift));
                                self.select_item_with_modifiers(&entry.path, ctrl, shift);
                            }
                            if !is_renaming && resp.double_clicked() {
                                if entry.is_dir {
                                    open_dir = Some(entry.path.clone());
                                } else {
                                    open_file = Some(entry.path.clone());
                                }
                            }
                            resp.context_menu(|ui| {
                                let is_pinned = entry.is_dir && self.is_custom_pinned(&entry.path);
                                let is_builtin_pin = entry.is_dir
                                    && self.pinned_places.iter().any(|p| p.path == entry.path);
                                if let Some(act) = show_item_context_menu(
                                    ui,
                                    &entry,
                                    self.has_notepad_pp,
                                    !self.clipboard_paths.is_empty(),
                                    self.is_searching(),
                                    is_pinned,
                                    is_builtin_pin,
                                ) {
                                    context_action = Some(act);
                                }
                            });
                        }
                    });
                }
            });
        self.last_scroll_y = scroll_out.state.offset.y;
        self.last_scroll_view_h = scroll_out.inner_rect.height();

        if let Some(dir) = open_dir {
            self.load_dir(dir, true);
        } else if let Some(file) = open_file {
            self.open_file(ui.ctx(), file);
        }
        if let Some(act) = context_action {
            self.apply_context_action(act, ui.ctx());
        }
        self.update_marquee_selection(ui, view_rect, "tiles_scroll");
    }

    pub(crate) fn apply_context_action(&mut self, act: ContextAction, ctx: &egui::Context) {
        match act {
            ContextAction::Open(p, is_dir) => {
                if is_dir {
                    self.load_dir(p, true);
                } else {
                    self.open_file(ctx, p);
                }
            }
            ContextAction::Preview(p) => {
                self.selected_path = Some(p);
                self.show_quick_look = true;
            }
            ContextAction::OpenWith(p) => {
                open_with_dialog(&p);
            }
            ContextAction::SetBackground(p) => {
                set_desktop_background(&p);
            }
            ContextAction::EditNotepadPP(p) => {
                open_in_notepad_pp(&p);
            }
            ContextAction::OpenTerminal(p) => {
                open_in_terminal(&p);
            }
            ContextAction::TogglePin(p) => {
                self.toggle_pin_quick_access(p);
            }
            ContextAction::Extract(p, into_subfolder) => {
                let tx = self.bg_refresh_tx.clone();
                let ctx_c = ctx.clone();
                std::thread::spawn(move || {
                    if extract_archive(&p, into_subfolder) {
                        let _ = tx.send(());
                        ctx_c.request_repaint();
                    }
                });
            }
            ContextAction::CompressZip(p) => {
                let targets = if self.selected_paths.contains(&p) && self.selected_paths.len() > 1 {
                    self.selected_paths.iter().cloned().collect()
                } else {
                    vec![p.clone()]
                };
                if let Some(parent) = p.parent() {
                    let stem = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Archive");
                    let mut dest_zip = parent.join(format!("{stem}.zip"));
                    let mut idx = 2;
                    while dest_zip.exists() {
                        dest_zip = parent.join(format!("{stem} ({idx}).zip"));
                        idx += 1;
                    }
                    let tx = self.bg_refresh_tx.clone();
                    let ctx_c = ctx.clone();
                    std::thread::spawn(move || {
                        if compress_to_zip(&targets, &dest_zip) {
                            let _ = tx.send(());
                            ctx_c.request_repaint();
                        }
                    });
                }
            }
            ContextAction::OpenFolder(p) => {
                if let Some(parent) = p.parent() {
                    self.load_dir(parent.to_path_buf(), true);
                    self.select_single(p);
                }
            }
            ContextAction::Cut(p) => {
                let paths = if self.selected_paths.contains(&p) && !self.selected_paths.is_empty() {
                    self.selected_paths.iter().cloned().collect()
                } else {
                    vec![p]
                };
                set_clipboard_files(&paths, true);
                self.clipboard_paths = paths;
                self.clipboard_cut = true;
            }
            ContextAction::Copy(p) => {
                let paths = if self.selected_paths.contains(&p) && !self.selected_paths.is_empty() {
                    self.selected_paths.iter().cloned().collect()
                } else {
                    vec![p]
                };
                set_clipboard_files(&paths, false);
                self.clipboard_paths = paths;
                self.clipboard_cut = false;
            }
            ContextAction::Paste => {
                self.paste_clipboard(ctx);
            }
            ContextAction::OpenInExplorer(p) => {
                open_in_windows_explorer(&p);
            }
            ContextAction::CopyPath(p) => {
                ctx.copy_text(p.display().to_string());
            }
            ContextAction::Rename(p, _name) => {
                self.start_rename(p);
            }
            ContextAction::Delete(p) => {
                if !self.selected_paths.contains(&p) {
                    self.select_single(p);
                }
                self.delete_selected_and_advance(ctx, ctx.input(|i| i.modifiers.shift));
            }
            ContextAction::Properties(p) => {
                show_properties_dialog(&p);
            }
        }
    }

}
