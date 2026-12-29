use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Color32, Key, RichText, Rounding, Sense, Stroke, Vec2};

use crate::app::FastExplorerApp;
use crate::fs_worker::{format_size, IconReq};
use crate::persistence::save_custom_pins;
use crate::shell_win::{
    apply_window_backdrop, check_for_github_update, disable_win_e_handler, eject_drive,
    enable_win_e_handler, is_shell_namespace_path, minimize_active_window,
    open_in_windows_explorer, toggle_maximize_active_window,
};
use crate::types::{is_home_path, GroupBy, ThemeColors, UpdateEvent, ViewMode, APP_VERSION, HOME_PATH};
use crate::ui_widgets::{
    icon_theme_button, read_child_dirs, sidebar_drive_row, sidebar_kind_for_label, sidebar_row,
    sidebar_tree_folder_row, split_view_button, traffic_light_button, SidebarIconKind,
    WindowBtnKind,
};

impl FastExplorerApp {
    pub(crate) fn render_top_bar(&mut self, ctx: &egui::Context) {
        let th = self.theme();
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::none()
                    .fill(th.top_bar_fill)
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                    .stroke(Stroke::new(1.0_f32, th.top_bar_stroke)),
            )
            .show(ctx, |ui| {
                // Tab strip (Studio x | Documents x | +)
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let tab_count = self.tabs.len();
                    let mut switch_idx: Option<usize> = None;
                    let mut close_idx: Option<usize> = None;
                    let mut add_tab = false;
                    for i in 0..tab_count {
                        let is_cur = i == self.active_tab;
                        let tab_path = if is_cur {
                            &self.current_path
                        } else {
                            &self.tabs[i].current_path
                        };
                        let title = if is_home_path(tab_path) {
                            "Home".to_string()
                        } else if is_shell_namespace_path(tab_path) {
                            self.shell_display_names
                                .get(tab_path)
                                .cloned()
                                .or_else(|| {
                                    self.drives
                                        .iter()
                                        .find(|d| &d.path == tab_path)
                                        .map(|d| d.label.clone())
                                })
                                .unwrap_or_else(|| "USB Device".to_string())
                        } else {
                            tab_path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| tab_path.display().to_string())
                        };
                        let fill = if is_cur {
                            th.card_fill
                        } else {
                            Color32::TRANSPARENT
                        };
                        let stroke = if is_cur {
                            Stroke::new(1.0_f32, th.card_stroke)
                        } else {
                            Stroke::NONE
                        };
                        let mut close_hovered = false;
                        let frame_resp = egui::Frame::none()
                            .fill(fill)
                            .stroke(stroke)
                            .rounding(Rounding::same(6.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let lbl = ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(format!("📁 {title}"))
                                                    .size(12.0)
                                                    .color(if is_cur {
                                                        th.text_primary
                                                    } else {
                                                        th.text_secondary
                                                    }),
                                            )
                                            .selectable(false)
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if lbl.clicked() {
                                        switch_idx = Some(i);
                                    }
                                    if lbl.middle_clicked() && tab_count > 1 {
                                        close_idx = Some(i);
                                    }
                                    if tab_count > 1 {
                                        let (crect, cresp) = ui.allocate_exact_size(
                                            Vec2::splat(16.0),
                                            Sense::click(),
                                        );
                                        let cresp = cresp
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        close_hovered = cresp.hovered();
                                        if cresp.hovered() {
                                            ui.painter().circle_filled(
                                                crect.center(),
                                                7.5,
                                                th.sidebar_hover,
                                            );
                                        }
                                        let cc = crect.center();
                                        let cstroke = Stroke::new(
                                            1.4_f32,
                                            if cresp.hovered() {
                                                th.text_primary
                                            } else {
                                                th.text_muted
                                            },
                                        );
                                        ui.painter().line_segment(
                                            [
                                                egui::pos2(cc.x - 3.0, cc.y - 3.0),
                                                egui::pos2(cc.x + 3.0, cc.y + 3.0),
                                            ],
                                            cstroke,
                                        );
                                        ui.painter().line_segment(
                                            [
                                                egui::pos2(cc.x + 3.0, cc.y - 3.0),
                                                egui::pos2(cc.x - 3.0, cc.y + 3.0),
                                            ],
                                            cstroke,
                                        );
                                        if cresp.clicked() {
                                            close_idx = Some(i);
                                        }
                                    }
                                });
                            });
                        if ui.rect_contains_pointer(frame_resp.response.rect) {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            if !close_hovered && ui.input(|inp| inp.pointer.primary_clicked()) && switch_idx.is_none() {
                                switch_idx = Some(i);
                            }
                            if tab_count > 1 && ui.input(|inp| inp.pointer.button_clicked(egui::PointerButton::Middle)) {
                                close_idx = Some(i);
                            }
                        }
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("+").size(13.0))
                                .frame(false),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("New Tab (Ctrl+T)")
                        .clicked()
                    {
                        add_tab = true;
                    }
                    if let Some(i) = switch_idx {
                        self.switch_to_tab(i);
                    }
                    if let Some(i) = close_idx {
                        self.close_tab(i);
                    }
                    if add_tab {
                        self.open_new_tab(self.current_path.clone());
                    }

                    // Draggable titlebar spacer + window controls on the right
                    let drag_w = (ui.available_width() - 68.0).max(16.0);
                    let (_drag_rect, drag_resp) =
                        ui.allocate_exact_size(Vec2::new(drag_w, 22.0), Sense::click_and_drag());
                    if drag_resp.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag_resp.double_clicked() {
                        toggle_maximize_active_window();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        if traffic_light_button(
                            ui,
                            Color32::from_rgb(255, 95, 87),
                            WindowBtnKind::Close,
                        )
                        .on_hover_text("Close")
                        .clicked()
                        {
                            self.save_current_app_settings();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if traffic_light_button(
                            ui,
                            Color32::from_rgb(40, 200, 64),
                            WindowBtnKind::Maximize,
                        )
                        .on_hover_text("Maximize / Restore")
                        .clicked()
                        {
                            toggle_maximize_active_window();
                        }
                        if traffic_light_button(
                            ui,
                            Color32::from_rgb(254, 188, 46),
                            WindowBtnKind::Minimize,
                        )
                        .on_hover_text("Minimize")
                        .clicked()
                        {
                            minimize_active_window();
                        }
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let can_back = self.history_idx > 0;
                    let can_fwd = self.history_idx + 1 < self.history.len();
                    let can_up = self.current_path.parent().is_some();

                    if ui.add_enabled(can_back, egui::Button::new("⬅")).on_hover_text("Back (Alt+Left)").clicked() {
                        self.navigate_back();
                    }
                    if ui.add_enabled(can_fwd, egui::Button::new("➡")).on_hover_text("Forward (Alt+Right)").clicked() {
                        self.navigate_forward();
                    }
                    if ui.add_enabled(can_up, egui::Button::new("⬆")).on_hover_text("Up (Alt+Up)").clicked() {
                        self.navigate_up();
                    }
                    if ui.button("🔄").on_hover_text("Refresh (F5)").clicked() {
                        self.spawn_drives_refresh(ctx);
                        if is_home_path(&self.current_path) {
                            self.spawn_home_data_refresh(ctx);
                        } else {
                            self.refresh();
                        }
                    }

                    // Address bar
                    let on_home = is_home_path(&self.current_path) && !self.is_searching();
                    if !on_home {
                        if ui
                            .button("📁+")
                            .on_hover_text("Buat Folder Baru (Ctrl+Shift+N)")
                            .clicked()
                        {
                            self.create_new_folder();
                        }
                    }
                    if self.focus_search || !self.search_query.is_empty() {
                        self.search_open = true;
                    }
                    let search_extra = if self.search_open { 205.0 } else { 32.0 };
                    let extra_w = search_extra
                        + if self.split_enabled {
                            610.0
                        } else if on_home {
                            375.0
                        } else {
                            525.0
                        };
                    let avail = (ui.available_width() - extra_w).max(100.0);
                    let addr_resp = ui.add_sized(
                        [avail, 24.0],
                        egui::TextEdit::singleline(&mut self.address_input)
                            .hint_text("Path..."),
                    );
                    if self.focus_address {
                        addr_resp.request_focus();
                        self.focus_address = false;
                    }
                    if addr_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        let raw = self.address_input.trim().to_string();
                        if raw.eq_ignore_ascii_case("home") || raw.eq_ignore_ascii_case(HOME_PATH) {
                            self.load_dir(PathBuf::from(HOME_PATH), true);
                        } else if !raw.is_empty() {
                            let p = PathBuf::from(&raw);
                            if raw.starts_with("\\\\") || !p.is_file() {
                                self.load_dir(p, true);
                            } else {
                                self.open_file(ctx, p);
                            }
                        }
                    }

                    // Compact Search icon button (expands smoothly on click or Ctrl+F)
                    if self.search_open {
                        let search_resp = ui.add_sized(
                            [145.0, 24.0],
                            egui::TextEdit::singleline(&mut self.search_query)
                                .hint_text("Cari file..."),
                        );
                        if self.focus_search {
                            search_resp.request_focus();
                            self.focus_search = false;
                        }
                        if search_resp.changed() {
                            self.rebuild_filter();
                        }
                        let esc_pressed =
                            search_resp.has_focus() && ui.input(|i| i.key_pressed(Key::Escape));
                        let scope_label = if self.search_all_drives { "🌐 All" } else { "📁 Sub" };
                        if ui
                            .selectable_label(self.search_all_drives, scope_label)
                            .on_hover_text("Toggle search scope: Current folder + subfolders vs All Drives")
                            .clicked()
                        {
                            self.search_all_drives = !self.search_all_drives;
                            if self.is_searching() {
                                self.rebuild_filter();
                            }
                        }
                        if ui
                            .add(egui::Button::new(RichText::new("×").size(13.0)).frame(false))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Tutup pencarian (Esc)")
                            .clicked()
                            || esc_pressed
                        {
                            self.search_query.clear();
                            self.search_open = false;
                            self.rebuild_filter();
                        }
                    } else {
                        let (sr, sresp) =
                            ui.allocate_exact_size(Vec2::new(26.0, 24.0), Sense::click());
                        let sresp = sresp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Cari file (Ctrl+F)");
                        if sresp.hovered() {
                            ui.painter().rect_filled(sr, Rounding::same(6.0), th.sidebar_hover);
                        }
                        let ic = if sresp.hovered() {
                            th.text_primary
                        } else {
                            th.text_secondary
                        };
                        let st = Stroke::new(1.5_f32, ic);
                        let lens = egui::pos2(sr.center().x - 1.5, sr.center().y - 1.5);
                        ui.painter().circle_stroke(lens, 4.6, st);
                        ui.painter().line_segment(
                            [
                                egui::pos2(lens.x + 3.4, lens.y + 3.4),
                                egui::pos2(lens.x + 6.8, lens.y + 6.8),
                            ],
                            st,
                        );
                        if sresp.clicked() {
                            self.search_open = true;
                            self.focus_search = true;
                        }
                    }

                    // Dedicated View menu (Details, Tiles, Icons, Thumbnails + Show hidden items)
                    let view_label = match self.view_mode {
                        ViewMode::Details => "View: Details",
                        ViewMode::Tiles => "View: Tiles",
                        ViewMode::Icons => "View: Icons",
                        ViewMode::Thumbnails => "View: Thumbnails",
                    };
                    ui.menu_button(view_label, |ui| {
                        let modes = [
                            (ViewMode::Details, "Details"),
                            (ViewMode::Tiles, "Tiles"),
                            (ViewMode::Icons, "Icons"),
                            (ViewMode::Thumbnails, "Thumbnails"),
                        ];
                        for (m, label) in modes {
                            if ui.selectable_label(self.view_mode == m, label).clicked() {
                                self.view_mode = m;
                                self.save_current_folder_pref();
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui.checkbox(&mut self.show_hidden, "Show hidden items").changed() {
                            self.rebuild_filtered_indices();
                            self.rebuild_display_rows();
                        }
                        if ui
                            .checkbox(&mut self.light_mode, "Light mode")
                            .changed()
                        {
                            self.sync_visuals(ui.ctx());
                            apply_window_backdrop(self.light_mode);
                            self.save_current_app_settings();
                        }
                        ui.separator();
                        let mut want_win_e = self.win_e_enabled;
                        if ui
                            .checkbox(&mut want_win_e, "Buka dengan Win + E")
                            .on_hover_text(
                                "Jadikan Fast Explorer sebagai default saat menekan Win + E (bisa dimatikan kapan saja)",
                            )
                            .changed()
                        {
                            if want_win_e {
                                if enable_win_e_handler().is_ok() {
                                    self.win_e_enabled = true;
                                }
                            } else {
                                disable_win_e_handler();
                                self.win_e_enabled = false;
                            }
                        }
                        if ui
                            .button(format!("Cek Update (v{APP_VERSION})"))
                            .clicked()
                        {
                            if self.available_update.is_some() {
                                self.show_update_modal = true;
                            } else if !self.update_busy {
                                self.update_busy = true;
                                self.update_status =
                                    Some(("Mengecek update...".to_string(), Instant::now()));
                                let tx = self.update_tx.clone();
                                let upd_ctx = ui.ctx().clone();
                                std::thread::spawn(move || {
                                    let res = check_for_github_update(APP_VERSION);
                                    let _ = tx.send(UpdateEvent::CheckDone(res, true));
                                    upd_ctx.request_repaint();
                                });
                            }
                            ui.close_menu();
                        }
                    });
                    if !on_home {
                        let pill_bg = if th.light {
                            Color32::from_rgba_unmultiplied(226, 232, 240, 210)
                        } else {
                            Color32::from_rgba_unmultiplied(46, 48, 58, 225)
                        };
                        let active_bg = if th.light {
                            Color32::from_rgb(255, 255, 255)
                        } else {
                            Color32::from_rgb(76, 80, 96)
                        };
                        egui::Frame::none()
                            .fill(pill_bg)
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(3.0, 2.0))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for (g, label, tip) in [
                                    (GroupBy::None, "None", "Tanpa pengelompokan"),
                                    (
                                        GroupBy::Type,
                                        "Kind",
                                        "Kelompokkan per jenis file (folder warna virtual, file tidak dipindahkan)",
                                    ),
                                    (GroupBy::DateModified, "Date", "Kelompokkan berdasarkan tanggal"),
                                ] {
                                    let is_active = self.group_by == g;
                                    let btn = egui::Button::new(
                                        RichText::new(label)
                                            .size(11.5)
                                            .strong()
                                            .color(if is_active {
                                                th.text_primary
                                            } else {
                                                th.text_secondary
                                            }),
                                    )
                                    .fill(if is_active {
                                        active_bg
                                    } else {
                                        Color32::TRANSPARENT
                                    })
                                    .stroke(Stroke::NONE)
                                    .rounding(Rounding::same(6.0));
                                    if ui.add(btn).on_hover_text(tip).clicked() {
                                        self.group_by = g;
                                        self.active_kind_filter = None;
                                        self.collapsed_groups.clear();
                                        self.save_current_folder_pref();
                                        self.rebuild_display_rows();
                                    }
                                }
                            });
                    }
                    ui.separator();
                    if let Some(upd) = &self.available_update {
                        let btn = egui::Button::new(
                            RichText::new(format!("⬇ v{}", upd.version))
                                .size(11.5)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(Color32::from_rgb(29, 112, 236))
                        .rounding(Rounding::same(6.0));
                        if ui
                            .add(btn)
                            .on_hover_text("Update baru tersedia — klik untuk memperbarui")
                            .clicked()
                        {
                            self.show_update_modal = true;
                        }
                    }
                    if !on_home {
                        if split_view_button(ui, self.split_enabled, &th)
                            .on_hover_text("2 Folder Berdampingan / Split View (Ctrl+\\)")
                            .clicked()
                        {
                            self.toggle_split();
                        }
                        if self.split_enabled {
                            if ui
                                .selectable_label(self.compare_enabled, "⚖ Compare")
                                .on_hover_text("Bandingkan perbedaan file antara folder kiri dan kanan")
                                .clicked()
                            {
                                self.compare_enabled = !self.compare_enabled;
                                self.recompute_compare_maps();
                            }
                        }
                    }
                    if ui
                        .selectable_label(self.show_preview_pane, "👁 Preview")
                        .on_hover_text("Toggle Preview Pane (Space for Quick Look)")
                        .clicked()
                    {
                        self.show_preview_pane = !self.show_preview_pane;
                    }
                    if icon_theme_button(ui, self.light_mode)
                        .on_hover_text(if self.light_mode {
                            "Mode Terang (klik untuk Mode Gelap)"
                        } else {
                            "Mode Gelap (klik untuk Mode Terang)"
                        })
                        .clicked()
                    {
                        self.light_mode = !self.light_mode;
                        self.sync_visuals(ui.ctx());
                        apply_window_backdrop(self.light_mode);
                        self.save_current_app_settings();
                    }
                });
            });
    }

    pub(crate) fn is_custom_pinned(&self, path: &Path) -> bool {
        self.custom_pins.iter().any(|p| p == path)
    }

    pub(crate) fn toggle_pin_quick_access(&mut self, path: PathBuf) {
        if let Some(pos) = self.custom_pins.iter().position(|p| p == &path) {
            self.custom_pins.remove(pos);
        } else if path.is_dir() {
            let key = format!("dir:{}", path.display());
            if self.requested_icons.insert(key.clone()) {
                let _ = self.icon_tx.send(IconReq {
                    key,
                    path: path.clone(),
                    want_thumb: false,
                    large: false,
                    thumb_size: 0,
                    pdf_page: 0,
                    use_file_attrs: false,
                });
            }
            self.custom_pins.push(path);
        }
        save_custom_pins(&self.custom_pins);
    }

    pub(crate) fn render_sidebar(&mut self, ctx: &egui::Context) {
        let th = self.theme();
        let any_drag_active =
            !self.dragging_paths.is_empty() || ctx.input(|i| !i.raw.hovered_files.is_empty());
        egui::SidePanel::left("sidebar")
            .default_width(220.0)
            .resizable(true)
            .show_separator_line(false)
            .frame(
                egui::Frame::none()
                    .fill(th.outer_fill)
                    .inner_margin(egui::Margin {
                        left: 8.0,
                        right: 4.0,
                        top: 8.0,
                        bottom: 8.0,
                    }),
            )
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(th.sidebar_fill)
                    .stroke(Stroke::new(1.0_f32, th.sidebar_stroke))
                    .rounding(Rounding::same(16.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 12.0))
                    .show(ui, |ui| {
                        ui.set_min_height(ui.available_height());
                        egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut nav_target: Option<PathBuf> = None;
                    let mut unpin_target: Option<PathBuf> = None;

                    ui.label(
                        RichText::new("PLACES")
                            .size(10.5)
                            .strong()
                            .color(th.text_muted),
                    );
                    ui.add_space(4.0);

                    for place in &self.pinned_places {
                        let selected = self.current_path == place.path;
                        let (clicked, hovered, _resp) = sidebar_row(
                            ui,
                            &place.label,
                            sidebar_kind_for_label(&place.label),
                            selected,
                            any_drag_active,
                            false,
                            &th,
                        );
                        if hovered && !self.dragging_paths.contains(&place.path) {
                            self.drop_target_dir = Some(place.path.clone());
                        }
                        if clicked {
                            nav_target = Some(place.path.clone());
                        }
                    }

                    if !self.custom_pins.is_empty() {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("BOOKMARKS")
                                .size(10.5)
                                .strong()
                                .color(th.text_muted),
                        );
                        ui.add_space(4.0);
                    }

                    for pin_path in &self.custom_pins {
                        let selected = self.current_path == *pin_path;
                        let label = pin_path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| pin_path.display().to_string());
                        let (clicked, hovered, resp) = sidebar_row(
                            ui,
                            &label,
                            SidebarIconKind::Folder,
                            selected,
                            any_drag_active,
                            true,
                            &th,
                        );
                        if hovered && !self.dragging_paths.contains(pin_path) {
                            self.drop_target_dir = Some(pin_path.clone());
                        }
                        if clicked {
                            nav_target = Some(pin_path.clone());
                        }
                        resp.context_menu(|ui| {
                            if ui.button("Unpin from Quick access").clicked() {
                                unpin_target = Some(pin_path.clone());
                                ui.close_menu();
                            }
                        });
                    }

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("DRIVES")
                            .size(10.5)
                            .strong()
                            .color(th.text_muted),
                    );
                    ui.add_space(4.0);

                    let drives = self.drives.clone();
                    let mut toggle_tree: Option<PathBuf> = None;
                    let mut eject_target: Option<PathBuf> = None;
                    for drive in &drives {
                        let selected = self.current_path == drive.path;
                        let expanded =
                            !drive.is_portable && self.expanded_tree_dirs.contains(&drive.path);
                        let tex_id = if drive.is_portable {
                            None
                        } else {
                            self.get_sidebar_icon(&drive.path).map(|t| t.id())
                        };
                        let (clicked, toggle_clicked, hovered, resp) = sidebar_drive_row(
                            ui,
                            &drive.label,
                            tex_id,
                            drive.free_bytes,
                            drive.total_bytes,
                            drive.is_portable,
                            selected,
                            expanded,
                            any_drag_active,
                            &th,
                        );
                        resp.context_menu(|ui| {
                            if ui.button("Open").clicked() {
                                nav_target = Some(drive.path.clone());
                                ui.close_menu();
                            }
                            if drive.is_portable {
                                if ui.button("Open in Windows Explorer").clicked() {
                                    open_in_windows_explorer(&drive.path);
                                    ui.close_menu();
                                }
                            } else if ui.button("Eject").clicked() {
                                eject_target = Some(drive.path.clone());
                                ui.close_menu();
                            }
                        });
                        if hovered && !self.dragging_paths.contains(&drive.path) {
                            self.drop_target_dir = Some(drive.path.clone());
                        }
                        if toggle_clicked && !drive.is_portable {
                            toggle_tree = Some(drive.path.clone());
                        } else if clicked {
                            nav_target = Some(drive.path.clone());
                        }
                        if expanded {
                            self.render_sidebar_tree_children(
                                ui,
                                &drive.path,
                                1,
                                &th,
                                any_drag_active,
                                &mut nav_target,
                                &mut toggle_tree,
                            );
                        }
                        ui.add_space(2.0);
                    }

                    if let Some(tp) = toggle_tree {
                        if !self.expanded_tree_dirs.remove(&tp) {
                            self.expanded_tree_dirs.insert(tp.clone());
                            self.tree_children_cache
                                .entry(tp.clone())
                                .or_insert_with(|| read_child_dirs(&tp, self.show_hidden));
                        }
                    }

                    if let Some(target) = unpin_target {
                        self.toggle_pin_quick_access(target);
                    }
                    if let Some(ed) = eject_target {
                        let tx = self.update_tx.clone();
                        let ctx_c = ctx.clone();
                        std::thread::spawn(move || {
                            eject_drive(&ed);
                            let _ = tx.send(UpdateEvent::EjectDone);
                            ctx_c.request_repaint();
                        });
                    }
                    if let Some(target) = nav_target {
                        self.load_dir(target, true);
                    }
                        });
                    });
            });
    }

    pub(crate) fn render_sidebar_tree_children(
        &mut self,
        ui: &mut egui::Ui,
        parent: &Path,
        depth: usize,
        th: &ThemeColors,
        any_drag_active: bool,
        nav_target: &mut Option<PathBuf>,
        toggle_tree: &mut Option<PathBuf>,
    ) {
        if depth > 6 {
            return;
        }
        if !self.tree_children_cache.contains_key(parent) {
            self.tree_children_cache
                .insert(parent.to_path_buf(), read_child_dirs(parent, self.show_hidden));
        }
        let children = self
            .tree_children_cache
            .get(parent)
            .cloned()
            .unwrap_or_default();
        let folder_tex = self.textures.get("mac:folder").map(|t| t.id());
        for child in children {
            let selected = self.current_path == child;
            let expanded = self.expanded_tree_dirs.contains(&child);
            let label = child
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| child.display().to_string());
            let (clicked, tog_clicked, hovered) = sidebar_tree_folder_row(
                ui,
                &label,
                folder_tex,
                depth,
                selected,
                expanded,
                any_drag_active,
                th,
            );
            if hovered && !self.dragging_paths.contains(&child) {
                self.drop_target_dir = Some(child.clone());
            }
            if tog_clicked {
                *toggle_tree = Some(child.clone());
            } else if clicked {
                *nav_target = Some(child.clone());
            }
            if expanded {
                self.render_sidebar_tree_children(
                    ui,
                    &child,
                    depth + 1,
                    th,
                    any_drag_active,
                    nav_target,
                    toggle_tree,
                );
            }
        }
    }


    pub(crate) fn render_status_bar(&self, ctx: &egui::Context) {
        let th = self.theme();
        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                egui::Frame::none()
                    .fill(th.status_fill)
                    .inner_margin(egui::Margin::symmetric(10.0, 5.0))
                    .stroke(Stroke::new(1.0_f32, th.sidebar_stroke)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let count = self.filtered_indices.len();
                    if self.is_searching() {
                        let msg = if self.search_total_matches > count {
                            format!("{count} shown (of {} matches)", self.search_total_matches)
                        } else {
                            format!("{count} matches")
                        };
                        ui.label(
                            RichText::new(msg)
                                .size(12.0)
                                .color(th.text_secondary),
                        );
                    } else if is_home_path(&self.current_path) {
                        ui.label(
                            RichText::new("Home")
                                .size(12.0)
                                .color(th.text_secondary),
                        );
                    } else {
                        ui.label(
                            RichText::new(format!("{count} items"))
                                .size(12.0)
                                .color(th.text_secondary),
                        );
                        let cur_size_text = if self.current_path.parent().is_none() {
                            self.drives
                                .iter()
                                .find(|d| d.path == self.current_path)
                                .filter(|d| d.total_bytes > 0)
                                .map(|d| format_size(d.total_bytes.saturating_sub(d.free_bytes)))
                        } else if let Some(&(bytes, done)) =
                            self.folder_size_cache.get(&self.current_path)
                        {
                            if done {
                                Some(format_size(bytes))
                            } else {
                                Some(format!("{}...", format_size(bytes)))
                            }
                        } else {
                            Some("...".to_string())
                        };
                        if let Some(sz_str) = cur_size_text {
                            ui.separator();
                            ui.label(
                                RichText::new(sz_str)
                                    .size(12.0)
                                    .color(th.text_secondary),
                            );
                        }
                    }
                    if self.loading {
                        ui.separator();
                        ui.spinner();
                        ui.label(RichText::new("Loading...").size(12.0));
                    }
                    if self.active_file_ops > 0 {
                        ui.separator();
                        ui.spinner();
                        ui.label(
                            RichText::new(&self.active_op_label)
                                .size(12.0)
                                .color(Color32::from_rgb(29, 112, 236)),
                        );
                    }
                    if let Some((msg, at)) = &self.update_status {
                        if at.elapsed() < Duration::from_secs(5) {
                            ui.separator();
                            ui.label(
                                RichText::new(msg)
                                    .size(12.0)
                                    .color(Color32::from_rgb(29, 112, 236)),
                            );
                        }
                    }
                    if self.selected_paths.len() > 1 {
                        let total_bytes: u64 = self
                            .active_entries()
                            .iter()
                            .filter(|e| !e.is_dir && self.selected_paths.contains(&e.path))
                            .map(|e| e.size)
                            .sum();
                        ui.separator();
                        let sel_msg = if total_bytes > 0 {
                            format!("{} selected ({})", self.selected_paths.len(), format_size(total_bytes))
                        } else {
                            format!("{} selected", self.selected_paths.len())
                        };
                        ui.label(
                            RichText::new(sel_msg)
                                .size(12.0)
                                .color(th.text_primary),
                        );
                    } else if let Some(sel) = &self.selected_path {
                        if let Some(entry) = self.active_entries().iter().find(|e| &e.path == sel) {
                            ui.separator();
                            let info = if self.is_searching() {
                                entry.path.display().to_string()
                            } else if entry.is_dir {
                                if let Some(&(bytes, done)) =
                                    self.folder_size_cache.get(&entry.path)
                                {
                                    if done {
                                        format!("{} ({})", entry.name, format_size(bytes))
                                    } else {
                                        format!("{} ({}...)", entry.name, format_size(bytes))
                                    }
                                } else {
                                    entry.name.clone()
                                }
                            } else {
                                format!("{} ({})", entry.name, format_size(entry.size))
                            };
                            ui.label(RichText::new(info).size(12.0).color(th.text_primary));
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let idx_count = self.index_stats.count.load(Ordering::Relaxed);
                        let is_indexing = self.index_stats.indexing.load(Ordering::Relaxed);
                        let status = if is_indexing {
                            format!("Indexing: {idx_count} items...")
                        } else {
                            format!("Indexed: {idx_count} items")
                        };
                        ui.label(
                            RichText::new(status)
                                .size(11.5)
                                .color(Color32::from_rgb(142, 142, 147)),
                        );
                    });
                });
            });
    }
}

