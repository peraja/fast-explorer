use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;
use egui::{Color32, Key, RichText, Rounding, Sense, Stroke, Vec2};

use crate::app::FastExplorerApp;
use crate::fs_worker::{format_timestamp, FileEntry};
use crate::shell_win::SidebarPlace;
use crate::types::{HomeDashboardData, IconKind, SavedSession};
use crate::ui_widgets::{
    fit_aspect_size, format_drive_gb, local_calendar_now, paint_ring_gauge, truncate_chars,
};

impl FastExplorerApp {
    pub(crate) fn render_home_dashboard(&mut self, ui: &mut egui::Ui) {
        let th = self.theme();
        let mut nav_target: Option<PathBuf> = None;
        let mut open_file_target: Option<PathBuf> = None;
        let mut quick_search: Option<String> = None;
        let mut show_custom_list: Option<(String, Vec<FileEntry>)> = None;
        let mut open_ws_idx: Option<usize> = None;

        let (year, month, day, weekday, hour, min, tz_label) = local_calendar_now();
        let greeting = if (4..11).contains(&hour) {
            "Selamat Pagi"
        } else if (11..15).contains(&hour) {
            "Selamat Siang"
        } else if (15..18).contains(&hour) {
            "Selamat Sore"
        } else {
            "Selamat Malam"
        };
        let weekday_names = ["Minggu", "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu"];
        let month_names = [
            "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
        ];
        let day_name = weekday_names[weekday as usize % 7];
        let month_name = month_names[(month.saturating_sub(1) as usize).min(11)];

        let card_bg = if th.light {
            Color32::from_rgb(245, 247, 252)
        } else {
            Color32::from_rgb(35, 37, 45)
        };
        let card_border = if th.light {
            Color32::from_rgb(216, 222, 234)
        } else {
            Color32::from_rgb(54, 57, 68)
        };
        let pill_bg = if th.light {
            Color32::from_rgb(240, 243, 250)
        } else {
            Color32::from_rgb(41, 43, 52)
        };

        let find_place = |name: &str| -> Option<PathBuf> {
            self.pinned_places
                .iter()
                .find(|p| p.label.eq_ignore_ascii_case(name))
                .map(|p| p.path.clone())
        };
        let downloads_dir = find_place("Downloads");
        let desktop_dir = find_place("Desktop");

        egui::ScrollArea::vertical()
            .id_salt("home_dashboard_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                let content_w = avail_w.min(880.0).max(560.0);
                let side_pad = ((avail_w - content_w) * 0.5).max(16.0);

                ui.add_space(28.0);
                ui.horizontal(|ui| {
                    ui.add_space(side_pad);
                    ui.allocate_ui_with_layout(
                        Vec2::new(content_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            // 1. Centered Greeting
                            let (greet_r, _) = ui.allocate_exact_size(
                                Vec2::new(content_w, 42.0),
                                Sense::hover(),
                            );
                            ui.painter().text(
                                greet_r.center(),
                                egui::Align2::CENTER_CENTER,
                                greeting,
                                egui::FontId::proportional(34.0),
                                th.text_primary,
                            );
                            ui.add_space(16.0);

                            // 2. Centered Search Pill (exact symmetric margins)
                            let search_w = (content_w * 0.72).clamp(320.0, 580.0);
                            let search_pad = ((content_w - search_w) * 0.5).max(0.0);
                            ui.horizontal(|ui| {
                                ui.add_space(search_pad);
                                egui::Frame::none()
                                    .fill(pill_bg)
                                    .stroke(Stroke::new(1.2_f32, card_border))
                                    .rounding(Rounding::same(22.0))
                                    .inner_margin(egui::Margin::symmetric(16.0, 9.0))
                                    .show(ui, |ui| {
                                        ui.set_width(search_w - 32.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("🔍")
                                                    .size(15.0)
                                                    .color(Color32::from_rgb(108, 122, 245)),
                                            );
                                            let te = ui.add(
                                                egui::TextEdit::singleline(&mut self.home_search_buf)
                                                    .frame(false)
                                                    .desired_width((search_w - 150.0).max(120.0))
                                                    .hint_text("Try \"invoice\" or search files..."),
                                            );
                                            if te.lost_focus()
                                                && ui.input(|i| i.key_pressed(Key::Enter))
                                                && !self.home_search_buf.trim().is_empty()
                                            {
                                                quick_search =
                                                    Some(self.home_search_buf.trim().to_string());
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new("On this PC")
                                                            .size(11.5)
                                                            .color(th.text_muted),
                                                    );
                                                },
                                            );
                                        });
                                    });
                            });
                            ui.add_space(14.0);

                            // 3. Centered Quick Filter Pills (exact geometry matching reference)
                            let pills: [(&str, &str, Color32, f32, u8); 4] = [
                                ("+", "Added this week", Color32::from_rgb(112, 92, 245), 146.0, 0),
                                ("▣", "Screenshots", Color32::from_rgb(44, 148, 245), 124.0, 1),
                                ("▤", "Large files", Color32::from_rgb(235, 118, 45), 116.0, 2),
                                ("📄", "PDFs", Color32::from_rgb(228, 76, 88), 88.0, 3),
                            ];
                            let pill_gap = 10.0;
                            let pills_total_w: f32 =
                                pills.iter().map(|p| p.3).sum::<f32>() + pill_gap * 3.0;
                            let (pills_row_r, _) = ui.allocate_exact_size(
                                Vec2::new(content_w, 32.0),
                                Sense::hover(),
                            );
                            let mut px =
                                pills_row_r.left() + ((content_w - pills_total_w) * 0.5).max(0.0);
                            for (glyph, lbl, badge_col, pw, action_id) in pills {
                                let pr = egui::Rect::from_min_size(
                                    egui::pos2(px, pills_row_r.top()),
                                    Vec2::new(pw, 30.0),
                                );
                                let presp = ui
                                    .interact(pr, ui.id().with(("hpill", action_id)), Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                ui.painter().rect(
                                    pr,
                                    Rounding::same(15.0),
                                    if presp.hovered() {
                                        th.sidebar_hover
                                    } else {
                                        pill_bg
                                    },
                                    Stroke::new(1.0_f32, card_border),
                                );
                                let icon_r = egui::Rect::from_center_size(
                                    egui::pos2(pr.left() + 17.0, pr.center().y),
                                    Vec2::splat(18.0),
                                );
                                ui.painter().rect_filled(icon_r, Rounding::same(5.0), badge_col);
                                ui.painter().text(
                                    icon_r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    glyph,
                                    egui::FontId::proportional(10.5),
                                    Color32::WHITE,
                                );
                                ui.painter().text(
                                    egui::pos2(icon_r.right() + 8.0, pr.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    lbl,
                                    egui::FontId::proportional(12.0),
                                    th.text_primary,
                                );
                                if presp.clicked() {
                                    match action_id {
                                        0 => {
                                            show_custom_list = Some((
                                                "Added this week".to_string(),
                                                self.home_data.added_this_week.clone(),
                                            ));
                                        }
                                        1 => quick_search = Some("screenshot".to_string()),
                                        2 => {
                                            show_custom_list = Some((
                                                "Large files".to_string(),
                                                self.home_data.large_files.clone(),
                                            ));
                                        }
                                        3 => quick_search = Some(".pdf".to_string()),
                                        _ => {}
                                    }
                                }
                                px += pw + pill_gap;
                            }
                            ui.add_space(26.0);

                            // 4. WIDGETS Section — 4 Strictly Symmetric Equal-Sized Cards
                            ui.label(
                                RichText::new("WIDGETS")
                                    .size(11.0)
                                    .strong()
                                    .color(th.text_muted),
                            );
                            ui.add_space(10.0);

                            let w_gap = 14.0;
                            let card_w = (content_w - w_gap * 3.0) / 4.0;
                            let card_h = 164.0;
                            let (widgets_r, _) = ui.allocate_exact_size(
                                Vec2::new(content_w, card_h),
                                Sense::hover(),
                            );
                            let card_rects: [egui::Rect; 4] = std::array::from_fn(|i| {
                                egui::Rect::from_min_size(
                                    egui::pos2(
                                        widgets_r.left() + i as f32 * (card_w + w_gap),
                                        widgets_r.top(),
                                    ),
                                    Vec2::new(card_w, card_h),
                                )
                            });
                            for r in card_rects {
                                ui.painter().rect(
                                    r,
                                    Rounding::same(16.0),
                                    card_bg,
                                    Stroke::new(1.0_f32, card_border),
                                );
                            }

                            let accent_link = Color32::from_rgb(122, 134, 248);

                            // Card 1: TODAY
                            {
                                let r = card_rects[0].shrink(16.0);
                                let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
                                p.text(
                                    r.min,
                                    egui::Align2::LEFT_TOP,
                                    "TODAY",
                                    egui::FontId::proportional(10.5),
                                    Color32::from_rgb(232, 84, 112),
                                );
                                p.text(
                                    egui::pos2(r.left(), r.top() + 24.0),
                                    egui::Align2::LEFT_TOP,
                                    format!("{day:02}"),
                                    egui::FontId::proportional(38.0),
                                    th.text_primary,
                                );
                                p.text(
                                    egui::pos2(r.left() + 56.0, r.top() + 30.0),
                                    egui::Align2::LEFT_TOP,
                                    day_name,
                                    egui::FontId::proportional(13.0),
                                    th.text_primary,
                                );
                                p.text(
                                    egui::pos2(r.left() + 56.0, r.top() + 48.0),
                                    egui::Align2::LEFT_TOP,
                                    format!("{month_name} {year}"),
                                    egui::FontId::proportional(12.0),
                                    th.text_secondary,
                                );
                                p.text(
                                    egui::pos2(r.left(), r.bottom() - 16.0),
                                    egui::Align2::LEFT_TOP,
                                    format!("{hour:02}:{min:02} {tz_label}"),
                                    egui::FontId::proportional(12.0),
                                    th.text_muted,
                                );
                            }

                            // Card 2: DOWNLOADS INBOX
                            {
                                let r = card_rects[1].shrink(16.0);
                                let dl_count = self.home_data.downloads_new_week;
                                let dl_preview: Vec<FileEntry> =
                                    self.home_data.downloads_preview.clone();
                                {
                                    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
                                    p.text(
                                        r.min,
                                        egui::Align2::LEFT_TOP,
                                        "DOWNLOADS INBOX",
                                        egui::FontId::proportional(10.5),
                                        Color32::from_rgb(56, 152, 245),
                                    );
                                    p.text(
                                        egui::pos2(r.left(), r.top() + 22.0),
                                        egui::Align2::LEFT_TOP,
                                        format!("{dl_count}"),
                                        egui::FontId::proportional(28.0),
                                        th.text_primary,
                                    );
                                    let count_w = if dl_count >= 100 {
                                        56.0
                                    } else if dl_count >= 10 {
                                        40.0
                                    } else {
                                        24.0
                                    };
                                    p.text(
                                        egui::pos2(r.left() + count_w, r.top() + 33.0),
                                        egui::Align2::LEFT_TOP,
                                        "new this week",
                                        egui::FontId::proportional(11.5),
                                        th.text_secondary,
                                    );
                                }
                                // 4 mini file tiles aligned horizontally
                                let icon_y = r.top() + 66.0;
                                let tile_sz = 30.0;
                                let tile_gap = 7.0;
                                for (idx, item) in dl_preview.iter().take(4).enumerate() {
                                    let tr = egui::Rect::from_min_size(
                                        egui::pos2(
                                            r.left() + idx as f32 * (tile_sz + tile_gap),
                                            icon_y,
                                        ),
                                        Vec2::splat(tile_sz),
                                    );
                                    let tresp = ui
                                        .interact(tr, ui.id().with(("dl_mini", idx)), Sense::click())
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(&item.name);
                                    ui.painter().rect(
                                        tr,
                                        Rounding::same(7.0),
                                        pill_bg,
                                        Stroke::new(1.0_f32, card_border),
                                    );
                                    if let Some(tex) =
                                        self.get_or_request_icon(item, IconKind::Small)
                                    {
                                        ui.painter().image(
                                            tex.id(),
                                            tr.shrink(4.0),
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            Color32::WHITE,
                                        );
                                    }
                                    if tresp.clicked() {
                                        open_file_target = Some(item.path.clone());
                                    }
                                }
                                let link_r = egui::Rect::from_min_size(
                                    egui::pos2(r.left(), r.bottom() - 18.0),
                                    Vec2::new(r.width(), 18.0),
                                );
                                let lresp = ui
                                    .interact(link_r, ui.id().with("dl_open_link"), Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                ui.painter().text(
                                    link_r.min,
                                    egui::Align2::LEFT_TOP,
                                    "Open Downloads ›",
                                    egui::FontId::proportional(12.0),
                                    accent_link,
                                );
                                if lresp.clicked() {
                                    nav_target = downloads_dir.clone();
                                }
                            }

                            // Card 3: DISK SPACE
                            {
                                let r = card_rects[2].shrink(16.0);
                                let primary_drive = self
                                    .drives
                                    .iter()
                                    .find(|d| d.total_bytes > 0)
                                    .cloned();
                                let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(r));
                                p.text(
                                    r.min,
                                    egui::Align2::LEFT_TOP,
                                    "DISK SPACE",
                                    egui::FontId::proportional(10.5),
                                    Color32::from_rgb(138, 114, 248),
                                );
                                if let Some(drv) = &primary_drive {
                                    let used = drv.total_bytes.saturating_sub(drv.free_bytes);
                                    let frac =
                                        (used as f32 / drv.total_bytes as f32).clamp(0.0, 1.0);
                                    let pct = (frac * 100.0).round() as u32;
                                    let ring_center = egui::pos2(r.left() + 26.0, r.top() + 58.0);
                                    paint_ring_gauge(
                                        &p,
                                        ring_center,
                                        22.0,
                                        frac,
                                        th.light,
                                        &format!("{pct}%"),
                                        th.text_primary,
                                    );
                                    p.text(
                                        egui::pos2(r.left() + 62.0, r.top() + 40.0),
                                        egui::Align2::LEFT_TOP,
                                        format_drive_gb(drv.free_bytes),
                                        egui::FontId::proportional(15.0),
                                        th.text_primary,
                                    );
                                    p.text(
                                        egui::pos2(r.left() + 62.0, r.top() + 60.0),
                                        egui::Align2::LEFT_TOP,
                                        "free",
                                        egui::FontId::proportional(12.0),
                                        th.text_secondary,
                                    );
                                    let link_r = egui::Rect::from_min_size(
                                        egui::pos2(r.left(), r.bottom() - 18.0),
                                        Vec2::new(r.width(), 18.0),
                                    );
                                    let lresp = ui
                                        .interact(
                                            link_r,
                                            ui.id().with("disk_open_link"),
                                            Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    p.text(
                                        link_r.min,
                                        egui::Align2::LEFT_TOP,
                                        format!("Open {} ›", drv.label),
                                        egui::FontId::proportional(12.0),
                                        accent_link,
                                    );
                                    if lresp.clicked() {
                                        nav_target = Some(drv.path.clone());
                                    }
                                } else {
                                    p.text(
                                        egui::pos2(r.left(), r.top() + 36.0),
                                        egui::Align2::LEFT_TOP,
                                        "Loading...",
                                        egui::FontId::proportional(12.0),
                                        th.text_muted,
                                    );
                                }
                            }

                            // Card 4: QUICK ACCESS / DRIVES
                            {
                                let r = card_rects[3].shrink(16.0);
                                let ws_list = self.workspaces.clone();
                                let pins_list = self.custom_pins.clone();
                                let extra_drives: Vec<SidebarPlace> = self
                                    .drives
                                    .iter()
                                    .filter(|d| d.total_bytes > 0 || d.is_portable)
                                    .take(4)
                                    .cloned()
                                    .collect();
                                ui.painter()
                                    .with_clip_rect(ui.clip_rect().intersect(r))
                                    .text(
                                        r.min,
                                        egui::Align2::LEFT_TOP,
                                        "QUICK ACCESS",
                                        egui::FontId::proportional(10.5),
                                        Color32::from_rgb(238, 168, 46),
                                    );
                                let list_r = egui::Rect::from_min_max(
                                    egui::pos2(r.left(), r.top() + 24.0),
                                    r.max,
                                );
                                let mut q_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(list_r)
                                        .layout(egui::Layout::top_down(egui::Align::Min)),
                                );
                                q_ui.set_clip_rect(ui.clip_rect().intersect(list_r));
                                q_ui.spacing_mut().item_spacing.y = 4.0;
                                let qa_row = |ui: &mut egui::Ui,
                                              text: &str,
                                              right_hint: Option<&str>,
                                              accent: Color32,
                                              default_col: Color32|
                                 -> egui::Response {
                                    let rw = ui.available_width().max(80.0);
                                    let (rr, resp) = ui.allocate_exact_size(
                                        Vec2::new(rw, 24.0),
                                        Sense::click(),
                                    );
                                    let resp =
                                        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let hovered = resp.hovered();
                                    if hovered {
                                        let bg = if th.light {
                                            Color32::from_rgba_unmultiplied(
                                                accent.r(),
                                                accent.g(),
                                                accent.b(),
                                                30,
                                            )
                                        } else {
                                            Color32::from_rgba_unmultiplied(
                                                accent.r(),
                                                accent.g(),
                                                accent.b(),
                                                42,
                                            )
                                        };
                                        ui.painter().rect_filled(rr, Rounding::same(7.0), bg);
                                        let bar = egui::Rect::from_min_size(
                                            egui::pos2(rr.left() + 2.0, rr.top() + 5.0),
                                            Vec2::new(3.0, rr.height() - 10.0),
                                        );
                                        ui.painter().rect_filled(
                                            bar,
                                            Rounding::same(1.5),
                                            accent,
                                        );
                                    }
                                    let tc = if hovered {
                                        th.text_primary
                                    } else {
                                        default_col
                                    };
                                    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rr));
                                    let left_pad = if hovered { 10.0 } else { 4.0 };
                                    p.text(
                                        egui::pos2(rr.left() + left_pad, rr.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        text,
                                        egui::FontId::proportional(12.0),
                                        tc,
                                    );
                                    if hovered {
                                        p.text(
                                            egui::pos2(rr.right() - 6.0, rr.center().y),
                                            egui::Align2::RIGHT_CENTER,
                                            "›",
                                            egui::FontId::proportional(13.5),
                                            accent,
                                        );
                                    } else if let Some(hint) = right_hint {
                                        p.text(
                                            egui::pos2(rr.right() - 4.0, rr.center().y),
                                            egui::Align2::RIGHT_CENTER,
                                            hint,
                                            egui::FontId::proportional(10.5),
                                            th.text_muted,
                                        );
                                    }
                                    resp
                                };

                                let mut shown = 0;
                                for (wi, ws) in ws_list.iter().take(2).enumerate() {
                                    let lbl = format!("◫  {}", truncate_chars(&ws.name, 18));
                                    if qa_row(
                                        &mut q_ui,
                                        &lbl,
                                        None,
                                        Color32::from_rgb(122, 134, 248),
                                        th.text_primary,
                                    )
                                    .clicked()
                                    {
                                        open_ws_idx = Some(wi);
                                    }
                                    shown += 1;
                                }
                                for pin in pins_list.iter().take(4 - shown) {
                                    let name = pin
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| pin.display().to_string());
                                    let lbl = format!("📌  {}", truncate_chars(&name, 18));
                                    if qa_row(
                                        &mut q_ui,
                                        &lbl,
                                        None,
                                        Color32::from_rgb(238, 168, 46),
                                        th.text_primary,
                                    )
                                    .clicked()
                                    {
                                        nav_target = Some(pin.clone());
                                    }
                                    shown += 1;
                                }
                                for drv in &extra_drives {
                                    if shown >= 4 {
                                        break;
                                    }
                                    let (lbl, hint_str, accent) = if drv.is_portable {
                                        (
                                            format!("📱  {}", truncate_chars(&drv.label, 12)),
                                            "USB".to_string(),
                                            Color32::from_rgb(52, 194, 134),
                                        )
                                    } else {
                                        (
                                            format!("💾  {}", truncate_chars(&drv.label, 12)),
                                            format_drive_gb(drv.free_bytes),
                                            Color32::from_rgb(56, 152, 245),
                                        )
                                    };
                                    if qa_row(
                                        &mut q_ui,
                                        &lbl,
                                        Some(&hint_str),
                                        accent,
                                        th.text_secondary,
                                    )
                                    .clicked()
                                    {
                                        nav_target = Some(drv.path.clone());
                                    }
                                    shown += 1;
                                }
                                if shown == 0 {
                                    if let Some(desk) = &desktop_dir {
                                        let resp = q_ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new("🖥  Desktop ›")
                                                        .size(12.5)
                                                        .color(accent_link),
                                                )
                                                .selectable(false)
                                                .sense(Sense::click()),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        if resp.clicked() {
                                            nav_target = Some(desk.clone());
                                        }
                                    }
                                }
                            }

                            ui.add_space(26.0);

                            // 5. RECENT FILES Section — 6 Strictly Symmetric Cards
                            ui.label(
                                RichText::new("RECENT")
                                    .size(11.0)
                                    .strong()
                                    .color(th.text_muted),
                            );
                            ui.add_space(10.0);

                            let recents = self.home_data.recent_files.clone();
                            if recents.is_empty() {
                                ui.label(
                                    RichText::new("Belum ada file terbaru.")
                                        .size(12.5)
                                        .color(th.text_muted),
                                );
                            } else {
                                let tile_gap = 14.0;
                                let tile_cols = 6usize;
                                let tile_w = (content_w - tile_gap * (tile_cols as f32 - 1.0))
                                    / tile_cols as f32;
                                let thumb_h = (tile_w * 0.82).clamp(76.0, 108.0);
                                let tile_h = thumb_h + 44.0;
                                let (rec_row_r, _) = ui.allocate_exact_size(
                                    Vec2::new(content_w, tile_h),
                                    Sense::hover(),
                                );
                                for (idx, entry) in recents.iter().take(tile_cols).enumerate() {
                                    let rect = egui::Rect::from_min_size(
                                        egui::pos2(
                                            rec_row_r.left() + idx as f32 * (tile_w + tile_gap),
                                            rec_row_r.top(),
                                        ),
                                        Vec2::new(tile_w, tile_h),
                                    );
                                    let resp = ui
                                        .interact(
                                            rect,
                                            ui.id().with(("rec_tile", idx)),
                                            Sense::click(),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(entry.path.display().to_string());
                                    let thumb_rect = egui::Rect::from_min_size(
                                        rect.min,
                                        Vec2::new(tile_w, thumb_h),
                                    );
                                    ui.painter().rect(
                                        thumb_rect,
                                        Rounding::same(14.0),
                                        if resp.hovered() {
                                            th.sidebar_hover
                                        } else {
                                            card_bg
                                        },
                                        Stroke::new(1.0_f32, card_border),
                                    );
                                    if let Some(tex) =
                                        self.get_or_request_icon(entry, IconKind::Thumbnail)
                                    {
                                        let draw_sz = fit_aspect_size(
                                            tex.size_vec2(),
                                            (thumb_rect.width() - 18.0).max(40.0),
                                            (thumb_h - 14.0).max(40.0),
                                        );
                                        let img_r = egui::Rect::from_center_size(
                                            thumb_rect.center(),
                                            draw_sz,
                                        );
                                        ui.painter().image(
                                            tex.id(),
                                            img_r,
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            Color32::WHITE,
                                        );
                                    }
                                    let name_rect = egui::Rect::from_min_size(
                                        egui::pos2(rect.left() + 2.0, thumb_rect.bottom() + 7.0),
                                        Vec2::new(tile_w - 4.0, 16.0),
                                    );
                                    let mut n_ui = ui.new_child(
                                        egui::UiBuilder::new().max_rect(name_rect),
                                    );
                                    n_ui.set_clip_rect(ui.clip_rect().intersect(name_rect));
                                    n_ui.add(
                                        egui::Label::new(
                                            RichText::new(&entry.name)
                                                .size(12.0)
                                                .strong()
                                                .color(th.text_primary),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                    let time_str = format_timestamp(entry.modified_secs);
                                    ui.painter()
                                        .with_clip_rect(ui.clip_rect().intersect(rect))
                                        .text(
                                            egui::pos2(rect.left() + 2.0, thumb_rect.bottom() + 25.0),
                                            egui::Align2::LEFT_TOP,
                                            &time_str,
                                            egui::FontId::proportional(10.5),
                                            th.text_muted,
                                        );
                                    if resp.clicked() {
                                        open_file_target = Some(entry.path.clone());
                                    }
                                    resp.context_menu(|ui| {
                                        if ui.button("Open").clicked() {
                                            open_file_target = Some(entry.path.clone());
                                            ui.close_menu();
                                        }
                                        if ui.button("Buka folder lokasi").clicked() {
                                            if let Some(par) = entry.path.parent() {
                                                nav_target = Some(par.to_path_buf());
                                            }
                                            ui.close_menu();
                                        }
                                    });
                                }
                            }
                            ui.add_space(20.0);
                        },
                    );
                });
            });

        if let Some((label, list)) = show_custom_list {
            self.search_query = label;
            self.search_results = list;
            self.search_total_matches = self.search_results.len();
            self.rebuild_filtered_indices();
            self.rebuild_display_rows();
        } else if let Some(q) = quick_search {
            self.search_all_drives = true;
            self.search_query = q;
            self.rebuild_filter();
        }
        if let Some(wi) = open_ws_idx {
            if let Some(ws) = self.workspaces.get(wi).cloned() {
                self.apply_saved_session(SavedSession {
                    tabs: ws.tabs,
                    active_tab: ws.active_tab,
                    split_enabled: ws.split_enabled,
                    split_path: ws.split_path,
                });
            }
        }
        if let Some(dir) = nav_target {
            self.load_dir(dir, true);
        } else if let Some(file) = open_file_target {
            self.open_file(ui.ctx(), file);
        }
    }

}

pub(crate) fn collect_home_dashboard_data(places: &[SidebarPlace]) -> HomeDashboardData {
    use std::os::windows::fs::MetadataExt;
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let week_cutoff = now_secs - 7 * 86_400;

    let mut data = HomeDashboardData::default();
    let mut all_recent: Vec<FileEntry> = Vec::new();
    let mut dl_files: Vec<FileEntry> = Vec::new();

    for place in places {
        if !matches!(
            place.label.as_str(),
            "Downloads" | "Documents" | "Desktop" | "Pictures"
        ) {
            continue;
        }
        let is_dl = place.label == "Downloads";
        if is_dl {
            data.downloads_path = Some(place.path.clone());
        }
        let Ok(rd) = std::fs::read_dir(&place.path) else {
            continue;
        };
        for item in rd.flatten() {
            let Ok(meta) = item.metadata() else {
                continue;
            };
            if meta.is_dir() {
                continue;
            }
            let is_hidden = (meta.file_attributes() & (0x2 | 0x4)) != 0;
            if is_hidden {
                continue;
            }
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case("desktop.ini") || name.starts_with("~$") {
                continue;
            }
            let modified_secs = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if is_dl && modified_secs >= week_cutoff {
                data.downloads_new_week += 1;
            }
            let ext_lower = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_lowercase())
                .unwrap_or_default();
            let per_file_icon = matches!(ext_lower.as_str(), "exe" | "ico" | "lnk" | "");
            let small_icon_key = if per_file_icon {
                format!("file:{}", path.display())
            } else {
                format!("ext:{ext_lower}")
            };
            let large_icon_key = format!("l{small_icon_key}");
            let thumb_key = format!("thumb:{}", path.display());
            let preview_key = format!("prev:{}", path.display());
            let fe = FileEntry {
                name_lower: name.to_lowercase(),
                name,
                path,
                is_dir: false,
                is_hidden: false,
                size: meta.len(),
                modified_secs,
                type_name: ext_lower.to_uppercase(),
                small_icon_key,
                large_icon_key,
                thumb_key,
                preview_key,
                use_file_attrs_for_icon: !per_file_icon,
            };
            if is_dl {
                dl_files.push(fe.clone());
            }
            all_recent.push(fe);
        }
    }

    dl_files.sort_by(|a, b| b.modified_secs.cmp(&a.modified_secs));
    dl_files.truncate(4);
    data.downloads_preview = dl_files;

    let mut week_files: Vec<FileEntry> = all_recent
        .iter()
        .filter(|e| e.modified_secs >= week_cutoff)
        .cloned()
        .collect();
    week_files.sort_by(|a, b| b.modified_secs.cmp(&a.modified_secs));
    week_files.truncate(100);
    data.added_this_week = week_files;

    let mut large: Vec<FileEntry> = all_recent
        .iter()
        .filter(|e| e.size >= 5 * 1024 * 1024)
        .cloned()
        .collect();
    large.sort_by(|a, b| b.size.cmp(&a.size));
    large.truncate(100);
    data.large_files = large;

    all_recent.sort_by(|a, b| b.modified_secs.cmp(&a.modified_secs));
    all_recent.truncate(12);
    data.recent_files = all_recent;
    data
}

