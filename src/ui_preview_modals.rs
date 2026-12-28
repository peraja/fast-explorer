use std::collections::HashMap;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Color32, Key, RichText, Rounding, Sense, Stroke, Vec2};

use crate::app::FastExplorerApp;
use crate::fs_worker::{format_size, format_timestamp};
use crate::shell_win::{
    download_and_install_update, enable_win_e_handler, get_clipboard_files, open_in_terminal,
    open_in_windows_explorer, preview_with_peek, show_properties_dialog,
};
use crate::tidy::{
    analyze_folder, build_tidy_plan, execute_tidy_plan, undo_tidy_moves, FileKind,
};
use crate::types::{is_home_path, IconKind, UpdateEvent, APP_VERSION};
use crate::ui_widgets::{
    clean_menu_item, icon_close_button, icon_trash_button, is_text_editable,
};

impl FastExplorerApp {
    pub(crate) fn render_preview_pane(&mut self, ctx: &egui::Context) {
        if !self.show_preview_pane {
            return;
        }
        let th = self.theme();
        egui::SidePanel::right("preview_pane")
            .default_width(290.0)
            .min_width(220.0)
            .resizable(true)
            .frame(
                egui::Frame::none()
                    .fill(th.preview_fill)
                    .inner_margin(egui::Margin::same(12.0))
                    .stroke(Stroke::new(1.0_f32, th.sidebar_stroke)),
            )
            .show(ctx, |ui| {
                let on_home = is_home_path(&self.current_path) && !self.is_searching();
                let show_insights = !on_home
                    && (self.preview_show_insights || self.selected_path.is_none());
                if show_insights {
                    self.ensure_deep_insights_requested(ctx);
                    let shallow = analyze_folder(&self.all_entries);
                    let deep_opt = self.deep_insights_cache.get(&self.current_path).cloned();
                    let (total_bytes, folder_count, file_count, kinds_list, scanning) =
                        if let Some(deep) = deep_opt {
                            (
                                deep.total_bytes,
                                deep.total_folders,
                                deep.total_files,
                                deep.kinds,
                                !deep.done,
                            )
                        } else {
                            (
                                shallow.total_bytes,
                                shallow.folder_count,
                                shallow.loose_file_count,
                                shallow.kinds.clone(),
                                true,
                            )
                        };

                    let folder_name = if self.current_path.parent().is_none() {
                        self.drives
                            .iter()
                            .find(|d| d.path == self.current_path)
                            .map(|d| d.label.clone())
                            .unwrap_or_else(|| self.current_path.display().to_string())
                    } else {
                        self.current_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| self.current_path.display().to_string())
                    };
                    let is_downloads = self
                        .pinned_places
                        .iter()
                        .any(|p| p.label.eq_ignore_ascii_case("Downloads") && p.path == self.current_path)
                        || self
                            .current_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(|s| s.eq_ignore_ascii_case("Downloads"))
                            .unwrap_or(false);
                    let mut open_tidy = false;
                    let mut do_undo = false;

                    egui::ScrollArea::vertical()
                        .id_salt("preview_insights_scroll")
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&folder_name)
                                        .size(16.0)
                                        .strong()
                                        .color(th.text_primary),
                                );
                                if scanning {
                                    ui.add_space(4.0);
                                    ui.spinner();
                                }
                            });
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format_size(total_bytes))
                                        .size(22.0)
                                        .strong()
                                        .color(th.text_primary),
                                );
                                ui.label(
                                    RichText::new("in all")
                                        .size(12.5)
                                        .color(th.text_secondary),
                                );
                            });
                            ui.label(
                                RichText::new(format!(
                                    "{} folders · {} files",
                                    folder_count, file_count
                                ))
                                .size(11.5)
                                .color(th.text_secondary),
                            );
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new("WHAT TAKES THE SPACE")
                                    .size(10.5)
                                    .strong()
                                    .color(th.text_secondary),
                            );
                            ui.add_space(6.0);

                            if kinds_list.is_empty() {
                                ui.label(
                                    RichText::new(if scanning {
                                        "Memindai isi folder & subfolder..."
                                    } else {
                                        "Belum ada file di folder ini."
                                    })
                                    .size(12.0)
                                    .color(th.text_secondary),
                                );
                            } else {
                                let max_bytes = total_bytes.max(1) as f32;
                                let bar_track = if th.light {
                                    Color32::from_rgba_unmultiplied(210, 218, 230, 180)
                                } else {
                                    Color32::from_rgba_unmultiplied(64, 68, 82, 180)
                                };
                                for ks in &kinds_list {
                                    let row_w = ui.available_width().max(160.0);
                                    let (rect, _resp) = ui.allocate_exact_size(
                                        Vec2::new(row_w, 30.0),
                                        Sense::hover(),
                                    );
                                    let accent = ks.kind.accent();
                                    ui.painter().circle_filled(
                                        egui::pos2(rect.left() + 6.0, rect.top() + 9.0),
                                        4.0,
                                        accent,
                                    );
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 17.0, rect.top() + 9.0),
                                        egui::Align2::LEFT_CENTER,
                                        format!("{} ({})", ks.kind.label(), ks.count),
                                        egui::FontId::proportional(12.5),
                                        th.text_primary,
                                    );
                                    ui.painter().text(
                                        egui::pos2(rect.right() - 2.0, rect.top() + 9.0),
                                        egui::Align2::RIGHT_CENTER,
                                        format_size(ks.bytes),
                                        egui::FontId::proportional(11.5),
                                        th.text_secondary,
                                    );
                                    let track = egui::Rect::from_min_size(
                                        egui::pos2(rect.left() + 2.0, rect.top() + 21.0),
                                        Vec2::new(row_w - 4.0, 4.5),
                                    );
                                    ui.painter().rect_filled(track, Rounding::same(2.5), bar_track);
                                    let frac = (ks.bytes as f32 / max_bytes).clamp(0.03, 1.0);
                                    let fill_r = egui::Rect::from_min_size(
                                        track.min,
                                        Vec2::new(track.width() * frac, track.height()),
                                    );
                                    ui.painter().rect_filled(fill_r, Rounding::same(2.5), accent);
                                    ui.add_space(4.0);
                                }
                            }

                            if is_downloads {
                                if shallow.active_downloads > 0 {
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(format!(
                                            "⏳ {} file sedang diunduh — tidak disentuh Tidy",
                                            shallow.active_downloads
                                        ))
                                        .size(11.0)
                                        .color(th.text_secondary),
                                    );
                                }
                                let tidy_enabled =
                                    shallow.loose_file_count > shallow.active_downloads;
                                if tidy_enabled {
                                    ui.add_space(12.0);
                                    let tidy_btn = egui::Button::new(
                                        RichText::new("✨ Tidy Downloads...")
                                            .size(13.0)
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(122, 108, 246))
                                    .min_size(Vec2::new(ui.available_width(), 34.0))
                                    .rounding(Rounding::same(9.0));
                                    if ui.add(tidy_btn).clicked() {
                                        open_tidy = true;
                                    }
                                }
                                if let Some((undo_dir, moves)) = &self.last_tidy_undo {
                                    if undo_dir == &self.current_path && !moves.is_empty() {
                                        ui.add_space(6.0);
                                        let undo_btn = egui::Button::new(
                                            RichText::new(format!(
                                                "↺ Undo Tidy ({} files)",
                                                moves.len()
                                            ))
                                            .size(12.0)
                                            .strong()
                                            .color(th.text_primary),
                                        )
                                        .min_size(Vec2::new(ui.available_width(), 28.0))
                                        .rounding(Rounding::same(8.0));
                                        if ui.add(undo_btn).clicked() {
                                            do_undo = true;
                                        }
                                    }
                                }
                            }
                        });

                    if open_tidy {
                        let (plan, skipped) =
                            build_tidy_plan(&self.current_path, &self.all_entries);
                        self.tidy_plan = Some((self.current_path.clone(), plan, skipped));
                    }
                    if do_undo {
                        if let Some((_, moves)) = self.last_tidy_undo.take() {
                            let restored = undo_tidy_moves(&moves);
                            self.deep_insights_cache.remove(&self.current_path);
                            self.last_deep_insights_req = None;
                            self.update_status = Some((
                                format!("↺ Undo Tidy: {restored} file dikembalikan."),
                                Instant::now(),
                            ));
                            self.refresh();
                        }
                    }
                    return;
                }

                let Some(sel) = self.selected_path.clone() else {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            RichText::new("Select a file to preview")
                                .color(Color32::from_rgb(142, 142, 147)),
                        );
                    });
                    return;
                };
                let Some(entry) = self.active_entries().iter().find(|e| e.path == sel).cloned() else {
                    return;
                };

                let is_text = !entry.is_dir && is_text_editable(&entry.path);
                if is_text {
                    self.ensure_text_edit_loaded(&entry.path);
                }
                let tex_id = if !is_text {
                    self.get_or_request_icon(&entry, IconKind::Preview)
                        .map(|t| (t.id(), t.size_vec2()))
                } else {
                    None
                };

                let mut do_save = is_text
                    && self.ql_edit_dirty
                    && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::S));

                egui::ScrollArea::vertical().id_salt("preview_pane_scroll").show(ui, |ui| {
                    if is_text {
                        if self.ql_edit_dirty || self.ql_saved_notice.map(|t| t.elapsed() < Duration::from_secs(2)).unwrap_or(false) {
                            ui.horizontal(|ui| {
                                if self.ql_edit_dirty {
                                    let save_btn = egui::Button::new(
                                        RichText::new("Save (Ctrl+S)").color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(10, 132, 255));
                                    if ui
                                        .add(save_btn)
                                        .on_hover_text("Save changes (Ctrl+S)")
                                        .clicked()
                                    {
                                        do_save = true;
                                    }
                                }
                                if let Some(t) = self.ql_saved_notice {
                                    if t.elapsed() < Duration::from_secs(2) {
                                        ui.label(
                                            RichText::new("Saved!")
                                                .size(12.0)
                                                .color(Color32::from_rgb(80, 210, 120)),
                                        );
                                    }
                                }
                            });
                            ui.add_space(4.0);
                        }
                        let edit = ui.add(
                            egui::TextEdit::multiline(&mut self.ql_edit_buf)
                                .id(egui::Id::new("preview_pane_txt_edit"))
                                .code_editor()
                                .desired_width(f32::INFINITY)
                                .desired_rows(14)
                                .lock_focus(true),
                        );
                        if edit.changed() {
                            self.ql_edit_dirty = true;
                        }
                    } else if let Some((id, sz)) = tex_id {
                        let max_w = ui.available_width().min(260.0).max(10.0);
                        let scale = (max_w / sz.x.max(1.0)).min(220.0 / sz.y.max(1.0)).min(1.0).max(0.01);
                        let disp = Vec2::new((sz.x * scale).max(1.0), (sz.y * scale).max(1.0));
                        ui.vertical_centered(|ui| {
                            ui.image((id, disp));
                        });
                    } else {
                        ui.vertical_centered(|ui| {
                            ui.add_space(40.0);
                            ui.spinner();
                        });
                    }

                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(&entry.name)
                            .size(14.5)
                            .strong()
                            .color(th.text_primary),
                    );
                    ui.label(
                        RichText::new(&entry.type_name)
                            .size(12.0)
                            .color(th.text_secondary),
                    );
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);

                    let size_line = if !entry.is_dir {
                        format!("Size: {}", format_size(entry.size))
                    } else if let Some(&(bytes, done)) = self.folder_size_cache.get(&entry.path) {
                        if done {
                            format!("Size: {}", format_size(bytes))
                        } else {
                            format!("Size: {}...", format_size(bytes))
                        }
                    } else {
                        "Size: Calculating...".to_string()
                    };
                    ui.label(
                        RichText::new(size_line)
                            .size(12.0)
                            .color(th.text_secondary),
                    );
                    ui.label(
                        RichText::new(format!("Modified: {}", format_timestamp(entry.modified_secs)))
                            .size(12.0)
                            .color(th.text_secondary),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Open").clicked() {
                            if entry.is_dir {
                                self.load_dir(entry.path.clone(), true);
                            } else {
                                self.open_file(ctx, entry.path.clone());
                            }
                        }
                        if ui.button("Quick Look").clicked() {
                            self.show_quick_look = true;
                        }
                        if ui.button("PowerToys Peek").clicked() {
                            preview_with_peek(&entry.path);
                        }
                    });
                });
                if do_save && is_text {
                    self.save_text_edit(&entry.path);
                }
            });
    }

    pub(crate) fn render_quick_look(&mut self, ctx: &egui::Context) {
        if !self.show_quick_look {
            return;
        }
        let Some(sel) = self.selected_path.clone() else {
            self.show_quick_look = false;
            return;
        };
        let Some(entry) = self.active_entries().iter().find(|e| e.path == sel).cloned() else {
            self.show_quick_look = false;
            return;
        };

        let is_pdf = !entry.is_dir
            && entry
                .path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("pdf"))
                .unwrap_or(false);
        let is_text = !entry.is_dir && is_text_editable(&entry.path);

        if is_text {
            self.ensure_text_edit_loaded(&entry.path);
        } else if self.ql_edit_path.is_some() && !self.show_preview_pane {
            self.ql_edit_path = None;
            self.ql_edit_buf.clear();
            self.ql_edit_dirty = false;
        }

        let tex_id = if !is_text && !is_pdf {
            self.get_or_request_icon(&entry, IconKind::Preview)
                .map(|t| (t.id(), t.size_vec2()))
        } else {
            None
        };

        let mut close = false;
        let mut step: isize = 0;
        let mut do_delete = false;
        let mut do_save = is_text
            && self.ql_edit_dirty
            && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::S));
        let total_pdf_pages = if is_pdf {
            self.pdf_total_pages.get(&entry.path).copied().unwrap_or(1).max(1)
        } else {
            0
        };

        let th = self.theme();
        egui::Window::new("quick_look_modal")
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_size([740.0, 560.0])
            .frame(
                egui::Frame::none()
                    .fill(th.modal_fill)
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::same(12.0))
                    .stroke(Stroke::new(1.0_f32, th.modal_stroke)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("< Prev").on_hover_text("Left Arrow").clicked() {
                        step = -1;
                    }
                    if ui.button("Next >").on_hover_text("Right Arrow").clicked() {
                        step = 1;
                    }
                    ui.add_space(8.0);
                    let title = if is_text && self.ql_edit_dirty {
                        format!("{} *", entry.name)
                    } else {
                        entry.name.clone()
                    };
                    ui.label(
                        RichText::new(title)
                            .size(14.0)
                            .strong()
                            .color(Color32::WHITE),
                    );
                    if is_pdf && total_pdf_pages > 1 {
                        ui.label(
                            RichText::new(format!("({total_pdf_pages} pages)"))
                                .size(12.0)
                                .color(Color32::from_rgb(165, 170, 180)),
                        );
                    }
                    if let Some(t) = self.ql_saved_notice {
                        if t.elapsed() < Duration::from_secs(2) {
                            ui.label(
                                RichText::new("Saved!")
                                    .size(12.0)
                                    .color(Color32::from_rgb(80, 210, 120)),
                            );
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Icon-only Close button
                        if icon_close_button(ui).on_hover_text("Close (Esc)").clicked() {
                            close = true;
                        }
                        // Icon-only Delete button (no text)
                        if icon_trash_button(ui)
                            .on_hover_text("Delete (Recycle Bin)")
                            .clicked()
                        {
                            do_delete = true;
                        }
                        if ui.button("Open").clicked() {
                            if entry.is_dir {
                                self.load_dir(entry.path.clone(), true);
                                close = true;
                            } else {
                                self.open_file(ctx, entry.path.clone());
                            }
                        }
                        if ui.button("PowerToys Peek").clicked() {
                            preview_with_peek(&entry.path);
                        }
                        if is_text && self.ql_edit_dirty {
                            let save_btn =
                                egui::Button::new(RichText::new("Save (Ctrl+S)").color(Color32::WHITE))
                                    .fill(Color32::from_rgb(10, 132, 255));
                            if ui.add(save_btn).on_hover_text("Save changes (Ctrl+S)").clicked() {
                                do_save = true;
                            }
                        }
                    });
                });
                ui.separator();

                egui::ScrollArea::vertical()
                    .id_salt("quick_look_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if is_text {
                            let edit = ui.add(
                                egui::TextEdit::multiline(&mut self.ql_edit_buf)
                                    .id(egui::Id::new("quick_look_txt_edit"))
                                    .code_editor()
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(24)
                                    .lock_focus(true),
                            );
                            if edit.changed() {
                                self.ql_edit_dirty = true;
                            }
                        } else if is_pdf {
                            let max_w = ui.available_width().max(240.0);
                            for p in 0..total_pdf_pages {
                                let est_h = max_w * 1.414;
                                let page_tex = self.get_or_request_pdf_page(&entry.path, p);
                                let disp = if let Some((_, sz)) = page_tex {
                                    let scale = (max_w / sz.x.max(1.0)).min(1.5).max(0.01);
                                    Vec2::new((sz.x * scale).max(1.0), (sz.y * scale).max(1.0))
                                } else {
                                    Vec2::new(max_w.min(680.0), est_h.min(920.0))
                                };
                                ui.vertical_centered(|ui| {
                                    if let Some((id, _)) = page_tex {
                                        ui.image((id, disp));
                                    } else {
                                        let (rect, _) = ui.allocate_exact_size(disp, Sense::hover());
                                        if ui.is_rect_visible(rect) {
                                            ui.painter().rect_filled(
                                                rect,
                                                Rounding::same(4.0),
                                                Color32::from_rgb(44, 44, 48),
                                            );
                                            ui.painter().text(
                                                rect.center(),
                                                egui::Align2::CENTER_CENTER,
                                                format!("Loading page {}...", p + 1),
                                                egui::FontId::proportional(13.0),
                                                Color32::from_rgb(160, 160, 170),
                                            );
                                        }
                                    }
                                    ui.add_space(10.0);
                                });
                            }
                        } else if let Some((id, sz)) = tex_id {
                            let max_w = ui.available_width().max(200.0);
                            let max_h = 460.0;
                            let scale = (max_w / sz.x.max(1.0))
                                .min(max_h / sz.y.max(1.0))
                                .min(1.5)
                                .max(0.01);
                            let disp = Vec2::new((sz.x * scale).max(1.0), (sz.y * scale).max(1.0));
                            ui.vertical_centered(|ui| {
                                ui.add_space(10.0);
                                ui.image((id, disp));
                            });
                        } else {
                            ui.vertical_centered(|ui| {
                                ui.add_space(120.0);
                                ui.spinner();
                            });
                        }
                    });
            });

        if do_save && is_text {
            self.save_text_edit(&entry.path);
        }
        if close {
            self.show_quick_look = false;
        } else if do_delete {
            self.delete_selected_and_advance(ctx, ctx.input(|i| i.modifiers.shift));
        } else if step != 0 {
            self.step_selection(step, false);
        }
    }


    pub(crate) fn render_tidy_modal(&mut self, ctx: &egui::Context) {
        let Some((dir, plan, skipped)) = self.tidy_plan.clone() else {
            return;
        };
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.tidy_plan = None;
            return;
        }
        let th = self.theme();
        let folder_name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Downloads");

        egui::Area::new(egui::Id::new("tidy_modal_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(egui::pos2(0.0, 0.0))
            .show(ctx, |ui| {
                let screen = ctx.screen_rect();
                ui.painter().rect_filled(
                    screen,
                    Rounding::ZERO,
                    Color32::from_rgba_unmultiplied(0, 0, 0, 125),
                );
            });

        let mut close_modal = false;
        let mut execute_now = false;

        egui::Window::new(format!("✨ Tidy {folder_name}"))
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(430.0, 360.0))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Pratinjau rencana perapian — belum ada file yang dipindahkan. Setelah dijalankan, Anda selalu bisa klik Undo Tidy.")
                        .size(12.0)
                        .color(th.text_secondary),
                );
                ui.add_space(10.0);

                let mut grouped: HashMap<FileKind, (usize, u64)> = HashMap::new();
                for item in &plan {
                    let slot = grouped.entry(item.kind).or_insert((0, 0));
                    slot.0 += 1;
                    slot.1 = slot.1.saturating_add(item.size);
                }
                let mut rows: Vec<(FileKind, usize, u64)> = grouped
                    .into_iter()
                    .map(|(k, (c, s))| (k, c, s))
                    .collect();
                rows.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.1.cmp(&a.1)));

                egui::ScrollArea::vertical()
                    .max_height(195.0)
                    .show(ui, |ui| {
                        for (kind, count, bytes) in &rows {
                            ui.horizontal(|ui| {
                                let (dot_r, _) =
                                    ui.allocate_exact_size(Vec2::new(12.0, 16.0), Sense::hover());
                                ui.painter().circle_filled(
                                    dot_r.center(),
                                    4.5,
                                    kind.accent(),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{}  {}/",
                                        kind.glyph(),
                                        kind.label()
                                    ))
                                    .size(13.0)
                                    .strong()
                                    .color(th.text_primary),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{count} file · {}",
                                                format_size(*bytes)
                                            ))
                                            .size(12.0)
                                            .color(th.text_secondary),
                                        );
                                    },
                                );
                            });
                            ui.add_space(4.0);
                        }
                    });

                if skipped > 0 {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "⏳ {skipped} file sedang diunduh — dibiarkan tetap di tempatnya."
                        ))
                        .size(11.5)
                        .color(Color32::from_rgb(236, 150, 38)),
                    );
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let confirm_btn = egui::Button::new(
                        RichText::new(format!("Tidy Now ({} files)", plan.len()))
                            .size(12.5)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Color32::from_rgb(122, 108, 246))
                    .rounding(Rounding::same(8.0));
                    if ui
                        .add_enabled(!plan.is_empty(), confirm_btn)
                        .clicked()
                    {
                        execute_now = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close_modal = true;
                    }
                });
            });

        if execute_now {
            let moved = execute_tidy_plan(&plan);
            let moved_count = moved.len();
            if moved_count > 0 {
                self.last_tidy_undo = Some((dir, moved));
            }
            self.tidy_plan = None;
            self.active_kind_filter = None;
            self.deep_insights_cache.remove(&self.current_path);
            self.last_deep_insights_req = None;
            self.update_status = Some((
                format!("✨ Tidy selesai: {moved_count} file dirapikan."),
                Instant::now(),
            ));
            self.refresh();
        } else if close_modal {
            self.tidy_plan = None;
        }
    }

    pub(crate) fn render_update_modal(&mut self, ctx: &egui::Context) {
        if !self.show_update_modal {
            return;
        }
        let Some(upd) = self.available_update.clone() else {
            self.show_update_modal = false;
            return;
        };
        if ctx.input(|i| i.key_pressed(Key::Escape)) && !self.update_busy {
            self.show_update_modal = false;
            self.update_err = None;
            return;
        }
        let th = self.theme();
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("update_modal_backdrop"))
            .fixed_pos(screen.min)
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    r,
                    Rounding::ZERO,
                    Color32::from_rgba_unmultiplied(0, 0, 0, 115),
                );
            });

        egui::Window::new("Update Fast Explorer")
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(430.0)
            .max_width(430.0)
            .order(egui::Order::Foreground)
            .frame(
                egui::Frame::none()
                    .fill(th.modal_fill)
                    .stroke(Stroke::new(1.0_f32, th.modal_stroke))
                    .rounding(Rounding::same(14.0))
                    .inner_margin(egui::Margin::same(22.0))
                    .shadow(egui::epaint::Shadow {
                        offset: Vec2::new(0.0, 10.0),
                        blur: 28.0,
                        spread: 0.0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 80),
                    }),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("Update Tersedia: v{}", upd.version))
                        .size(17.5)
                        .strong()
                        .color(th.text_primary),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("Versi saat ini: v{APP_VERSION}  →  Terbaru: v{}", upd.version))
                        .size(12.5)
                        .color(th.text_secondary),
                );
                ui.add_space(10.0);
                let notes_preview = if upd.notes.trim().is_empty() {
                    "Pembaruan performa, tampilan, dan perbaikan bug terbaru.".to_string()
                } else {
                    upd.notes.chars().take(600).collect::<String>()
                };
                egui::ScrollArea::vertical()
                    .max_height(130.0)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(notes_preview)
                                .size(12.0)
                                .color(th.text_secondary),
                        );
                    });
                if let Some(err) = &self.update_err {
                    ui.add_space(6.0);
                    ui.label(RichText::new(err).size(11.5).color(Color32::from_rgb(220, 60, 60)));
                }
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.update_busy {
                        ui.spinner();
                        ui.label(
                            RichText::new("Mengunduh & memasang update...")
                                .size(12.5)
                                .color(th.text_primary),
                        );
                    } else {
                        let btn = egui::Button::new(
                            RichText::new("Update & Restart")
                                .size(13.0)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(29, 112, 236))
                        .rounding(Rounding::same(8.0))
                        .min_size(Vec2::new(145.0, 32.0));
                        if ui.add(btn).clicked() {
                            self.update_busy = true;
                            self.update_err = None;
                            let url = upd.download_url.clone();
                            let tx = self.update_tx.clone();
                            let upd_ctx = ctx.clone();
                            std::thread::spawn(move || {
                                let res = download_and_install_update(&url);
                                let _ = tx.send(UpdateEvent::InstallDone(res));
                                upd_ctx.request_repaint();
                            });
                        }
                        ui.add_space(6.0);
                        let later = egui::Button::new(
                            RichText::new("Nanti Saja")
                                .size(13.0)
                                .color(th.text_primary),
                        )
                        .rounding(Rounding::same(8.0))
                        .min_size(Vec2::new(92.0, 32.0));
                        if ui.add(later).clicked() {
                            self.show_update_modal = false;
                            self.update_err = None;
                        }
                    }
                });
            });
    }

    pub(crate) fn render_welcome_setup(&mut self, ctx: &egui::Context) {
        if self.setup_done || self.win_e_enabled {
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.setup_done = true;
            self.setup_status_err = None;
            self.save_current_app_settings();
            return;
        }
        let th = self.theme();
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("welcome_setup_backdrop"))
            .fixed_pos(screen.min)
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    r,
                    Rounding::ZERO,
                    Color32::from_rgba_unmultiplied(0, 0, 0, 115),
                );
            });

        egui::Window::new("Selamat Datang di Fast Explorer")
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(420.0)
            .max_width(420.0)
            .order(egui::Order::Foreground)
            .frame(
                egui::Frame::none()
                    .fill(th.modal_fill)
                    .stroke(Stroke::new(1.0_f32, th.modal_stroke))
                    .rounding(Rounding::same(14.0))
                    .inner_margin(egui::Margin::same(22.0))
                    .shadow(egui::epaint::Shadow {
                        offset: Vec2::new(0.0, 10.0),
                        blur: 28.0,
                        spread: 0.0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 80),
                    }),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Selamat Datang di Fast Explorer")
                        .size(17.5)
                        .strong()
                        .color(th.text_primary),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Mau buka Fast Explorer otomatis setiap kali menekan tombol Win + E?")
                        .size(13.5)
                        .color(th.text_primary),
                );
                ui.add_space(10.0);
                for point in [
                    "• Aman, tanpa izin Administrator",
                    "• Tetap normal walau file di folder Downloads dipindah/dihapus",
                    "• Bisa dikembalikan ke Windows Explorer kapan saja lewat menu View atau Settings → Apps",
                ] {
                    ui.label(RichText::new(point).size(12.0).color(th.text_secondary));
                    ui.add_space(2.0);
                }
                if let Some(err) = &self.setup_status_err {
                    ui.add_space(4.0);
                    ui.label(RichText::new(err).size(11.5).color(Color32::from_rgb(220, 60, 60)));
                }
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let primary = egui::Button::new(
                        RichText::new("Ya, Aktifkan Win + E")
                            .size(13.0)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Color32::from_rgb(29, 112, 236))
                    .rounding(Rounding::same(8.0))
                    .min_size(Vec2::new(165.0, 32.0));
                    if ui.add(primary).clicked() {
                        match enable_win_e_handler() {
                            Ok(()) => {
                                self.win_e_enabled = true;
                                self.setup_done = true;
                                self.setup_status_err = None;
                                self.save_current_app_settings();
                            }
                            Err(e) => {
                                self.setup_status_err = Some(e);
                            }
                        }
                    }
                    ui.add_space(6.0);
                    let later = egui::Button::new(
                        RichText::new("Nanti Saja")
                            .size(13.0)
                            .color(th.text_primary),
                    )
                    .rounding(Rounding::same(8.0))
                    .min_size(Vec2::new(96.0, 32.0));
                    if ui.add(later).clicked() {
                        self.setup_done = true;
                        self.setup_status_err = None;
                        self.save_current_app_settings();
                    }
                });
            });
    }


    pub(crate) fn render_bg_context_menu(&mut self, ctx: &egui::Context) {
        let Some(pos) = self.bg_menu_pos else {
            return;
        };
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.bg_menu_pos = None;
            return;
        }

        let th = self.theme();
        let (menu_bg, menu_border, menu_text, hover_bg, sep_col) = if th.light {
            (
                Color32::from_rgb(255, 255, 255),
                Color32::from_rgb(224, 227, 234),
                Color32::from_rgb(17, 17, 20),
                Color32::from_rgba_unmultiplied(0, 0, 0, 12),
                Color32::from_rgb(232, 235, 240),
            )
        } else {
            (
                Color32::from_rgb(40, 40, 44),
                Color32::from_rgb(68, 68, 74),
                Color32::from_rgb(240, 240, 245),
                Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                Color32::from_rgb(60, 60, 66),
            )
        };

        let mut close = false;
        let can_paste = !self.clipboard_paths.is_empty() || get_clipboard_files().is_some();
        let area_resp = egui::Area::new(egui::Id::new("bg_context_menu"))
            .fixed_pos(pos)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(menu_bg)
                    .stroke(Stroke::new(1.0_f32, menu_border))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::same(6.0))
                    .shadow(egui::Shadow {
                        offset: Vec2::new(0.0, 6.0),
                        blur: 18.0,
                        spread: 0.0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, if th.light { 28 } else { 80 }),
                    })
                    .show(ui, |ui| {
                        ui.set_min_width(196.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if can_paste && clean_menu_item(ui, "Paste (Ctrl+V)", menu_text, hover_bg) {
                            self.paste_clipboard(ctx);
                            close = true;
                        }
                        if clean_menu_item(ui, "New folder (Ctrl+Shift+N)", menu_text, hover_bg) {
                            self.create_new_folder();
                            close = true;
                        }
                        if clean_menu_item(ui, "Refresh (F5)", menu_text, hover_bg) {
                            self.refresh();
                            close = true;
                        }
                        let (sep_r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 7.0), Sense::hover());
                        ui.painter().line_segment(
                            [egui::pos2(sep_r.left() + 6.0, sep_r.center().y), egui::pos2(sep_r.right() - 6.0, sep_r.center().y)],
                            Stroke::new(1.0_f32, sep_col),
                        );
                        if clean_menu_item(ui, "Open in Terminal", menu_text, hover_bg) {
                            open_in_terminal(&self.current_path);
                            close = true;
                        }
                        if clean_menu_item(ui, "Open in Windows Explorer", menu_text, hover_bg) {
                            open_in_windows_explorer(&self.current_path);
                            close = true;
                        }
                        if clean_menu_item(ui, "Properties", menu_text, hover_bg) {
                            show_properties_dialog(&self.current_path);
                            close = true;
                        }
                    });
            });

        if close
            || (ctx.input(|i| i.pointer.any_pressed())
                && !area_resp.response.rect.contains(
                    ctx.input(|i| i.pointer.interact_pos()).unwrap_or_default(),
                ))
        {
            self.bg_menu_pos = None;
        }
    }
}

