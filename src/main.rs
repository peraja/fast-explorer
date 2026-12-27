#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod fs_worker;
mod indexer;
mod shell_win;
mod tidy;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use egui::{
    Color32, ColorImage, Key, Modifiers, RichText, Rounding, Sense, Stroke, TextureHandle,
    TextureOptions, Vec2,
};

use fs_worker::{
    format_size, format_timestamp, sort_entries, spawn_dir_worker, spawn_folder_size_worker,
    spawn_icon_worker, FileEntry, FolderSizeReq, FolderSizeResp, IconReq, IconResp, LoadDirReq,
    LoadDirResp, SortCol, SortDir,
};
use indexer::{spawn_indexer_and_search, IndexStats, SearchReq, SearchResp};
use tidy::{
    analyze_folder, build_tidy_plan, classify_file, execute_tidy_plan, is_actively_downloading,
    undo_tidy_moves, FileKind, TidyPlanItem,
};
use shell_win::{
    apply_window_backdrop, check_for_github_update, cleanup_old_exe_on_startup, compress_to_zip, disable_system_critical_error_popups,
    disable_win_e_handler, download_and_install_update, eject_drive, enable_win_e_handler,
    extract_archive, find_notepad_pp, get_clipboard_files, get_drives, get_known_folders,
    get_primary_screen_size, is_active_window_maximized, is_archive_path, is_disk_image_path,
    is_image_path, is_vk_down, is_win_e_enabled, load_blurred_wallpaper, maximize_active_window,
    minimize_active_window, mount_and_open_disk_image, move_many_to_recycle_bin,
    open_in_notepad_pp, open_in_terminal, open_in_windows_explorer, open_with_dialog,
    open_with_shell, passthrough_to_windows_explorer_arg, permanently_delete_many,
    preview_with_peek, run_uninstall_cleanup,
    set_clipboard_files, set_desktop_background, show_properties_dialog, spawn_dir_watcher,
    start_os_files_drag, sync_win_e_copy_if_enabled, toggle_maximize_active_window,
    transfer_items_with_shell, IconRgba, SidebarPlace, UpdateInfo,
};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const HOME_PATH: &str = "home://";

#[inline]
fn is_home_path(path: &Path) -> bool {
    path == Path::new(HOME_PATH)
}

#[inline]
fn fit_aspect_size(tex_sz: Vec2, max_w: f32, max_h: f32) -> Vec2 {
    let w = tex_sz.x.max(1.0);
    let h = tex_sz.y.max(1.0);
    let scale = (max_w / w).min(max_h / h);
    Vec2::new((w * scale).max(1.0), (h * scale).max(1.0))
}

#[allow(clippy::too_many_arguments)]
fn pill_vector_btn<F>(
    ui: &mut egui::Ui,
    size: Vec2,
    active: bool,
    enabled: bool,
    active_bg: Color32,
    th: &ThemeColors,
    draw_icon: F,
) -> egui::Response
where
    F: FnOnce(&egui::Painter, egui::Rect, Color32),
{
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    let rounding = Rounding::same((size.y * 0.5).min(12.0));
    if active {
        ui.painter().rect_filled(rect, rounding, active_bg);
    } else if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, rounding, th.sidebar_hover);
    }
    let col = if !enabled {
        th.text_muted
    } else if active || resp.hovered() {
        th.text_primary
    } else {
        th.text_secondary
    };
    draw_icon(ui.painter(), rect, col);
    resp
}

fn draw_mini_folder_icon(p: &egui::Painter, r: egui::Rect, back: Color32, front: Color32) {
    let tab = egui::Rect::from_min_max(
        r.min,
        egui::pos2(r.left() + r.width() * 0.45, r.top() + 4.5),
    );
    p.rect_filled(tab, Rounding::same(2.0), back);
    let body = egui::Rect::from_min_max(egui::pos2(r.left(), r.top() + 2.0), r.max);
    p.rect_filled(body, Rounding::same(2.5), back);
    let peek = egui::Rect::from_min_max(
        egui::pos2(r.left() + 1.5, r.top() + 3.0),
        egui::pos2(r.right() - 1.5, r.top() + 5.5),
    );
    p.rect_filled(peek, Rounding::same(1.0), Color32::from_rgba_unmultiplied(255, 255, 255, 220));
    let pocket = egui::Rect::from_min_max(egui::pos2(r.left(), r.top() + 4.5), r.max);
    p.rect_filled(pocket, Rounding::same(2.5), front);
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{out}…")
    } else {
        out
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FolderIconKind {
    Folder,
    Video,
    Image,
    Pdf,
    Document,
    Installer,
    Archive,
    Audio,
    Code,
    Other,
}

impl From<FileKind> for FolderIconKind {
    fn from(k: FileKind) -> Self {
        match k {
            FileKind::Videos => FolderIconKind::Video,
            FileKind::Images => FolderIconKind::Image,
            FileKind::Pdfs => FolderIconKind::Pdf,
            FileKind::Documents => FolderIconKind::Document,
            FileKind::Installers => FolderIconKind::Installer,
            FileKind::Archives => FolderIconKind::Archive,
            FileKind::Audio => FolderIconKind::Audio,
            FileKind::Other => FolderIconKind::Other,
        }
    }
}

fn folder_style_for_name(name: &str) -> (Color32, Color32, FolderIconKind) {
    let lower = name.to_ascii_lowercase();
    if lower.contains("video")
        || lower.contains("movie")
        || lower.contains("film")
        || lower.contains("rekam")
        || lower.contains("clip")
    {
        (Color32::from_rgb(70, 82, 218), Color32::from_rgb(98, 112, 245), FolderIconKind::Video)
    } else if lower.contains("gambar")
        || lower.contains("image")
        || lower.contains("photo")
        || lower.contains("foto")
        || lower.contains("picture")
        || lower.contains("wallpaper")
        || lower.contains("screenshot")
        || lower.contains("desain")
        || lower.contains("design")
    {
        (Color32::from_rgb(38, 152, 224), Color32::from_rgb(66, 178, 244), FolderIconKind::Image)
    } else if lower.contains("pdf")
        || lower.contains("invoice")
        || lower.contains("receipt")
        || lower.contains("faktur")
        || lower.contains("nota")
        || lower.contains("shop")
    {
        (Color32::from_rgb(228, 92, 78), Color32::from_rgb(248, 120, 106), FolderIconKind::Pdf)
    } else if lower.contains("doc")
        || lower.contains("surat")
        || lower.contains("kantor")
        || lower.contains("kerja")
        || lower.contains("work")
        || lower.contains("note")
        || lower.contains("catatan")
        || lower.contains("laporan")
    {
        (Color32::from_rgb(224, 168, 30), Color32::from_rgb(246, 196, 62), FolderIconKind::Document)
    } else if lower.contains("music")
        || lower.contains("audio")
        || lower.contains("lagu")
        || lower.contains("sound")
    {
        (Color32::from_rgb(210, 62, 128), Color32::from_rgb(238, 96, 160), FolderIconKind::Audio)
    } else if lower.contains("archive")
        || lower.contains("backup")
        || lower.contains("zip")
        || lower.contains("old")
    {
        (Color32::from_rgb(34, 178, 206), Color32::from_rgb(64, 206, 232), FolderIconKind::Archive)
    } else if lower.contains("download")
        || lower.contains("game")
        || lower.contains("xbox")
        || lower.contains("setup")
        || lower.contains("install")
        || lower.contains("app")
        || lower.contains("program")
    {
        (Color32::from_rgb(226, 124, 48), Color32::from_rgb(246, 154, 78), FolderIconKind::Installer)
    } else if lower.contains("code")
        || lower.contains("dev")
        || lower.contains("project")
        || lower.contains("mastah")
        || lower.contains("repo")
    {
        (Color32::from_rgb(36, 178, 102), Color32::from_rgb(64, 210, 132), FolderIconKind::Code)
    } else {
        (Color32::from_rgb(98, 86, 224), Color32::from_rgb(130, 118, 246), FolderIconKind::Folder)
    }
}

fn kind_vibrant_colors(kind: FileKind) -> (Color32, Color32) {
    match kind {
        FileKind::Videos => (Color32::from_rgb(70, 82, 218), Color32::from_rgb(98, 112, 245)),
        FileKind::Images => (Color32::from_rgb(38, 152, 224), Color32::from_rgb(66, 178, 244)),
        FileKind::Pdfs => (Color32::from_rgb(228, 92, 78), Color32::from_rgb(248, 120, 106)),
        FileKind::Documents => (Color32::from_rgb(224, 168, 30), Color32::from_rgb(246, 196, 62)),
        FileKind::Installers => (Color32::from_rgb(226, 124, 48), Color32::from_rgb(246, 154, 78)),
        FileKind::Archives => (Color32::from_rgb(34, 178, 206), Color32::from_rgb(64, 206, 232)),
        FileKind::Audio => (Color32::from_rgb(210, 62, 128), Color32::from_rgb(238, 96, 160)),
        FileKind::Other => (Color32::from_rgb(106, 116, 134), Color32::from_rgb(136, 148, 166)),
    }
}

fn lerp_rgb(a: Color32, b: Color32, t: f32, alpha: u8) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let r = (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8;
    let g = (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8;
    let bl = (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(r, g, bl, alpha)
}

fn draw_folder_pocket_artwork(p: &egui::Painter, flap: egui::Rect, kind: FolderIconKind) {
    let white_hi = Color32::from_rgba_unmultiplied(255, 255, 255, 230);
    let white_mid = Color32::from_rgba_unmultiplied(255, 255, 255, 135);
    let white_soft = Color32::from_rgba_unmultiplied(255, 255, 255, 62);
    match kind {
        FolderIconKind::Archive => {
            // Horizontal metallic zipper track across upper pocket + ZIP tag
            let zy = flap.top() + 14.0;
            let zrect = egui::Rect::from_min_max(
                egui::pos2(flap.left() + 8.0, zy - 4.0),
                egui::pos2(flap.right() - 8.0, zy + 4.0),
            );
            p.rect_filled(zrect, Rounding::same(3.0), Color32::from_rgba_unmultiplied(0, 0, 0, 34));
            let mut x = zrect.left() + 4.0;
            let mut idx = 0;
            while x < zrect.right() - 18.0 {
                let ty = if idx % 2 == 0 { zy - 3.0 } else { zy };
                p.rect_filled(
                    egui::Rect::from_min_size(egui::pos2(x, ty), Vec2::new(3.0, 3.0)),
                    Rounding::same(0.8),
                    white_hi,
                );
                x += 4.5;
                idx += 1;
            }
            // Zipper pull handle on right
            let pull_x = zrect.right() - 13.0;
            p.rect_filled(
                egui::Rect::from_center_size(egui::pos2(pull_x, zy + 5.0), Vec2::new(9.0, 16.0)),
                Rounding::same(4.0),
                Color32::WHITE,
            );
            p.circle_filled(
                egui::pos2(pull_x, zy + 9.0),
                2.0,
                Color32::from_rgba_unmultiplied(30, 150, 175, 220),
            );
            // Tiny "ZIP" tag on left
            let tag = egui::Rect::from_min_size(egui::pos2(flap.left() + 14.0, zy + 5.0), Vec2::new(22.0, 12.0));
            p.rect_filled(tag, Rounding::same(2.5), Color32::from_rgba_unmultiplied(255, 255, 255, 215));
            p.text(
                tag.center(),
                egui::Align2::CENTER_CENTER,
                "ZIP",
                egui::FontId::proportional(7.5),
                Color32::from_rgb(24, 130, 155),
            );
        }
        FolderIconKind::Code => {
            // GitHub-style contribution heatmap grid
            let cols = 13;
            let rows = 4;
            let cell = 6.8_f32;
            let gap = 2.4_f32;
            let grid_w = cols as f32 * cell + (cols - 1) as f32 * gap;
            let x0 = flap.center().x - grid_w * 0.5;
            let y0 = flap.top() + 13.0;
            for r in 0..rows {
                for c in 0..cols {
                    let h = ((r * 17 + c * 31 + 7) % 10) as usize;
                    let alpha = match h {
                        0..=2 => 42,
                        3..=5 => 95,
                        6..=7 => 155,
                        _ => 225,
                    };
                    let cr = egui::Rect::from_min_size(
                        egui::pos2(x0 + c as f32 * (cell + gap), y0 + r as f32 * (cell + gap)),
                        Vec2::splat(cell),
                    );
                    p.rect_filled(
                        cr,
                        Rounding::same(1.8),
                        Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
                    );
                }
            }
        }
        FolderIconKind::Document => {
            // Spiral notebook binding rings along top + crisp ruled notebook lines
            let ring_count = 11;
            let span = flap.width() - 28.0;
            for i in 0..ring_count {
                let rx = flap.left() + 14.0 + i as f32 * (span / (ring_count - 1) as f32);
                p.circle_filled(
                    egui::pos2(rx, flap.top() + 7.0),
                    2.1,
                    Color32::from_rgba_unmultiplied(120, 82, 10, 120),
                );
                p.line_segment(
                    [egui::pos2(rx - 1.2, flap.top() - 2.5), egui::pos2(rx + 0.8, flap.top() + 6.5)],
                    Stroke::new(1.7_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 232)),
                );
            }
            for row in 0..4 {
                let ly = flap.top() + 20.0 + row as f32 * 13.0;
                p.line_segment(
                    [egui::pos2(flap.left() + 10.0, ly), egui::pos2(flap.right() - 10.0, ly)],
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(150, 102, 12, 62)),
                );
            }
        }
        FolderIconKind::Image => {
            // Dashed screenshot crop marquee with handles + dimension badge
            let box_r = egui::Rect::from_min_max(
                egui::pos2(flap.left() + 30.0, flap.top() + 11.0),
                egui::pos2(flap.right() - 22.0, flap.top() + 49.0),
            );
            p.rect_filled(box_r, Rounding::same(2.0), Color32::from_rgba_unmultiplied(255, 255, 255, 36));
            // Dashed outline
            let dash = 5.0_f32;
            let mut x = box_r.left();
            while x < box_r.right() - 2.0 {
                let x2 = (x + dash).min(box_r.right());
                p.line_segment([egui::pos2(x, box_r.top()), egui::pos2(x2, box_r.top())], Stroke::new(1.2_f32, white_hi));
                p.line_segment([egui::pos2(x, box_r.bottom()), egui::pos2(x2, box_r.bottom())], Stroke::new(1.2_f32, white_hi));
                x += dash * 1.8;
            }
            let mut y = box_r.top();
            while y < box_r.bottom() - 2.0 {
                let y2 = (y + dash).min(box_r.bottom());
                p.line_segment([egui::pos2(box_r.left(), y), egui::pos2(box_r.left(), y2)], Stroke::new(1.2_f32, white_hi));
                p.line_segment([egui::pos2(box_r.right(), y), egui::pos2(box_r.right(), y2)], Stroke::new(1.2_f32, white_hi));
                y += dash * 1.8;
            }
            for pt in [box_r.left_top(), box_r.right_top(), box_r.left_bottom(), box_r.right_bottom()] {
                p.rect_filled(egui::Rect::from_center_size(pt, Vec2::splat(4.5)), Rounding::same(1.0), Color32::WHITE);
            }
            let badge = egui::Rect::from_center_size(
                egui::pos2(box_r.center().x, box_r.bottom() + 1.0),
                Vec2::new(50.0, 12.0),
            );
            p.rect_filled(badge, Rounding::same(3.0), Color32::from_rgba_unmultiplied(20, 26, 36, 220));
            p.text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                "1920 × 1080",
                egui::FontId::proportional(7.5),
                Color32::WHITE,
            );
        }
        FolderIconKind::Installer => {
            // Shipping box tape strip at top center + white shipping barcode label on right
            let tape = egui::Rect::from_min_max(
                egui::pos2(flap.center().x - 12.0, flap.top() - 4.0),
                egui::pos2(flap.center().x + 12.0, flap.top() + 24.0),
            );
            p.rect_filled(tape, Rounding::same(2.0), Color32::from_rgba_unmultiplied(255, 255, 255, 72));
            // Subtle corrugated vertical ribs
            let mut rx = flap.left() + 8.0;
            while rx < flap.right() - 8.0 {
                p.line_segment(
                    [egui::pos2(rx, flap.top() + 8.0), egui::pos2(rx, flap.bottom() - 8.0)],
                    Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 16)),
                );
                rx += 5.0;
            }
            // Crisp white parcel label with barcode on right
            let lbl = egui::Rect::from_min_max(
                egui::pos2(flap.right() - 56.0, flap.top() + 20.0),
                egui::pos2(flap.right() - 11.0, flap.top() + 58.0),
            );
            p.rect_filled(lbl, Rounding::same(4.0), Color32::from_rgba_unmultiplied(255, 255, 255, 240));
            p.rect_filled(
                egui::Rect::from_min_size(egui::pos2(lbl.left() + 4.0, lbl.top() + 4.0), Vec2::splat(9.0)),
                Rounding::same(2.0),
                Color32::from_rgb(35, 38, 46),
            );
            p.line_segment(
                [egui::pos2(lbl.left() + 4.0, lbl.top() + 18.0), egui::pos2(lbl.right() - 4.0, lbl.top() + 18.0)],
                Stroke::new(0.8_f32, Color32::from_rgb(180, 184, 192)),
            );
            // Barcode bars
            let mut bx = lbl.left() + 5.0;
            let mut bi = 0;
            while bx < lbl.right() - 5.0 {
                let bw = if bi % 3 == 0 { 2.0 } else { 1.1 };
                p.rect_filled(
                    egui::Rect::from_min_size(egui::pos2(bx, lbl.bottom() - 13.0), Vec2::new(bw, 9.0)),
                    Rounding::ZERO,
                    Color32::from_rgb(32, 34, 42),
                );
                bx += bw + 1.4;
                bi += 1;
            }
        }
        FolderIconKind::Pdf => {
            // Crisp white PDF card badge on upper right + subtle lines
            let card = egui::Rect::from_min_max(
                egui::pos2(flap.right() - 50.0, flap.top() + 12.0),
                egui::pos2(flap.right() - 12.0, flap.top() + 54.0),
            );
            p.rect_filled(card, Rounding::same(5.0), Color32::from_rgba_unmultiplied(255, 255, 255, 238));
            let hdr = egui::Rect::from_min_max(
                egui::pos2(card.left() + 4.0, card.top() + 4.0),
                egui::pos2(card.right() - 4.0, card.top() + 17.0),
            );
            p.rect_filled(hdr, Rounding::same(2.5), Color32::from_rgb(220, 62, 54));
            p.text(
                hdr.center(),
                egui::Align2::CENTER_CENTER,
                "PDF",
                egui::FontId::proportional(8.5),
                Color32::WHITE,
            );
            for li in 0..3 {
                let ly = card.top() + 23.0 + li as f32 * 5.5;
                let lw = if li == 2 { 16.0 } else { 26.0 };
                p.line_segment(
                    [egui::pos2(card.left() + 6.0, ly), egui::pos2(card.left() + 6.0 + lw, ly)],
                    Stroke::new(1.5_f32, Color32::from_rgb(200, 206, 216)),
                );
            }
        }
        FolderIconKind::Video => {
            // Sleek cinema player card + play triangle + timeline scrub bar
            let scr = egui::Rect::from_min_max(
                egui::pos2(flap.left() + 16.0, flap.top() + 12.0),
                egui::pos2(flap.right() - 16.0, flap.top() + 48.0),
            );
            p.rect_filled(scr, Rounding::same(6.0), Color32::from_rgba_unmultiplied(255, 255, 255, 36));
            p.rect_stroke(scr, Rounding::same(6.0), Stroke::new(1.0_f32, white_soft));
            // Play triangle
            let pc = egui::pos2(scr.center().x, scr.center().y - 3.0);
            p.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(pc.x - 5.0, pc.y - 7.0),
                    egui::pos2(pc.x + 8.0, pc.y),
                    egui::pos2(pc.x - 5.0, pc.y + 7.0),
                ],
                white_hi,
                Stroke::NONE,
            ));
            // Scrub bar
            let sy = scr.bottom() - 6.0;
            p.line_segment([egui::pos2(scr.left() + 8.0, sy), egui::pos2(scr.right() - 8.0, sy)], Stroke::new(2.0_f32, white_soft));
            let knob_x = scr.left() + scr.width() * 0.48;
            p.line_segment([egui::pos2(scr.left() + 8.0, sy), egui::pos2(knob_x, sy)], Stroke::new(2.2_f32, white_hi));
            p.circle_filled(egui::pos2(knob_x, sy), 3.0, Color32::WHITE);
        }
        FolderIconKind::Audio => {
            // Sleek audio waveform equalizer bars
            let heights: [f32; 15] = [10.0, 18.0, 28.0, 16.0, 32.0, 24.0, 14.0, 34.0, 22.0, 28.0, 15.0, 26.0, 18.0, 12.0, 9.0];
            let bar_w = 4.5_f32;
            let gap = 4.2_f32;
            let total_w = heights.len() as f32 * bar_w + (heights.len() - 1) as f32 * gap;
            let x0 = flap.center().x - total_w * 0.5;
            let cy = flap.top() + 31.0;
            for (i, &h) in heights.iter().enumerate() {
                let br = egui::Rect::from_center_size(
                    egui::pos2(x0 + i as f32 * (bar_w + gap) + bar_w * 0.5, cy),
                    Vec2::new(bar_w, h),
                );
                p.rect_filled(br, Rounding::same(2.2), if i % 3 == 0 { white_hi } else { white_mid });
            }
        }
        FolderIconKind::Other | FolderIconKind::Folder => {
            // Subtle frosted badge pill on upper-right (inspired by Image 2)
            let pill = egui::Rect::from_min_size(
                egui::pos2(flap.right() - 44.0, flap.top() + 12.0),
                Vec2::new(32.0, 15.0),
            );
            p.rect_filled(pill, Rounding::same(7.5), Color32::from_rgba_unmultiplied(255, 255, 255, 58));
            for dx in [-6.0_f32, 0.0, 6.0] {
                p.circle_filled(egui::pos2(pill.center().x + dx, pill.center().y), 1.8, white_hi);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_frosted_folder_card(
    p: &egui::Painter,
    rect: egui::Rect,
    back_color: Color32,
    front_color: Color32,
    icon_kind: FolderIconKind,
    title: &str,
    subtitle: &str,
    hovered: bool,
) {
    // 1. Soft multi-layer drop shadow underneath
    let shadow_far = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 6.0, rect.bottom() - 16.0),
        egui::pos2(rect.right() - 6.0, rect.bottom() + 6.0),
    );
    p.rect_filled(
        shadow_far,
        Rounding::same(14.0),
        Color32::from_rgba_unmultiplied(0, 0, 0, if hovered { 42 } else { 26 }),
    );
    let shadow_near = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 4.0, rect.bottom() - 10.0),
        egui::pos2(rect.right() - 4.0, rect.bottom() + 2.5),
    );
    p.rect_filled(
        shadow_near,
        Rounding::same(12.0),
        Color32::from_rgba_unmultiplied(0, 0, 0, if hovered { 55 } else { 38 }),
    );

    let lift = if hovered { -3.0_f32 } else { 0.0 };
    let r = rect.translate(Vec2::new(0.0, lift));

    let tab_top = r.top();
    let body_top = r.top() + 13.0;
    let tab_w = r.width() * 0.35;

    // 2. Back folder tab + smooth curved shoulder
    let tab_rect = egui::Rect::from_min_max(
        egui::pos2(r.left(), tab_top),
        egui::pos2(r.left() + tab_w, body_top + 12.0),
    );
    p.rect_filled(
        tab_rect,
        Rounding {
            nw: 12.0,
            ne: 9.0,
            sw: 0.0,
            se: 0.0,
        },
        front_color,
    );
    p.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(r.left() + tab_w - 5.0, tab_top + 1.5),
            egui::pos2(r.left() + tab_w + 15.0, body_top + 0.5),
            egui::pos2(r.left() + tab_w + 15.0, body_top + 12.0),
            egui::pos2(r.left() + tab_w - 5.0, body_top + 12.0),
        ],
        front_color,
        Stroke::NONE,
    ));

    let back_body = egui::Rect::from_min_max(
        egui::pos2(r.left(), body_top),
        r.max,
    );
    p.rect_filled(
        back_body,
        Rounding {
            nw: 4.0,
            ne: 14.0,
            sw: 16.0,
            se: 16.0,
        },
        front_color,
    );

    // 3. Peeking crisp white document cards on PDF / Folder / Other styles (inspired by Image 2)
    if matches!(icon_kind, FolderIconKind::Pdf | FolderIconKind::Folder | FolderIconKind::Other) {
        let p_lift = if hovered { -3.0_f32 } else { 0.0 };
        p.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(r.left() + 20.0, body_top + 3.0 + p_lift),
                egui::pos2(r.center().x + 12.0, body_top + 0.0 + p_lift),
                egui::pos2(r.center().x + 16.0, body_top + 28.0),
                egui::pos2(r.left() + 24.0, body_top + 28.0),
            ],
            Color32::from_rgba_unmultiplied(245, 247, 252, 245),
            Stroke::NONE,
        ));
        p.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(r.center().x - 8.0, body_top + 2.0 + p_lift),
                egui::pos2(r.right() - 18.0, body_top + 6.0 + p_lift),
                egui::pos2(r.right() - 22.0, body_top + 30.0),
                egui::pos2(r.center().x - 10.0, body_top + 30.0),
            ],
            Color32::WHITE,
            Stroke::NONE,
        ));
    }

    // 4. Glossy plump front pocket with smooth 16-band vertical gradient
    let flap_top = body_top + 15.0;
    let flap = egui::Rect::from_min_max(
        egui::pos2(r.left(), flap_top),
        r.max,
    );
    let flap_r = 15.0_f32;
    let top_col = lerp_rgb(front_color, Color32::WHITE, if hovered { 0.28 } else { 0.20 }, 255);
    let mid_col = lerp_rgb(front_color, Color32::WHITE, if hovered { 0.06 } else { 0.02 }, 255);
    let bot_col = lerp_rgb(front_color, back_color, 0.55, 255);

    p.rect_filled(flap, Rounding::same(flap_r), bot_col);

    let steps = 16usize;
    let band_h = flap.height() / steps as f32;
    for i in 0..steps {
        let t = (i as f32 + 0.5) / steps as f32;
        let col = if t < 0.45 {
            lerp_rgb(top_col, mid_col, t / 0.45, 255)
        } else {
            lerp_rgb(mid_col, bot_col, (t - 0.45) / 0.55, 255)
        };
        let y0 = flap.top() + i as f32 * band_h;
        let y1 = (y0 + band_h + 0.8).min(flap.bottom());
        let inset = if i == 0 || i == steps - 1 {
            7.0
        } else if i == 1 || i == steps - 2 {
            3.0
        } else if i == 2 || i == steps - 3 {
            1.0
        } else {
            0.0
        };
        let band = egui::Rect::from_min_max(
            egui::pos2(flap.left() + inset, y0),
            egui::pos2(flap.right() - inset, y1),
        );
        let r_band = if i == 0 {
            Rounding { nw: flap_r, ne: flap_r, sw: 0.0, se: 0.0 }
        } else if i == steps - 1 {
            Rounding { nw: 0.0, ne: 0.0, sw: flap_r, se: flap_r }
        } else {
            Rounding::ZERO
        };
        p.rect_filled(band, r_band, col);
    }

    // 5. Contextual tactile micro-graphic on upper pocket
    draw_folder_pocket_artwork(p, flap, icon_kind);

    // 6. Glossy top highlight edge + inner bevel rim
    p.rect_stroke(
        flap,
        Rounding::same(flap_r),
        Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 110)),
    );
    p.line_segment(
        [
            egui::pos2(flap.left() + flap_r, flap.top() + 1.2),
            egui::pos2(flap.right() - flap_r, flap.top() + 1.2),
        ],
        Stroke::new(1.4_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 175)),
    );
    p.line_segment(
        [
            egui::pos2(flap.left() + flap_r, flap.bottom() - 1.2),
            egui::pos2(flap.right() - flap_r, flap.bottom() - 1.2),
        ],
        Stroke::new(1.4_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 34)),
    );

    // 7. Bold Title & Subtitle anchored at bottom-left inside the pocket (exact Image 1 layout)
    let title_pos = egui::pos2(flap.left() + 14.0, flap.bottom() - 28.0);
    let sub_pos = egui::pos2(flap.left() + 14.0, flap.bottom() - 13.0);
    // Subtle text shadow for crisp contrast on bright yellow/cyan
    p.text(
        title_pos + Vec2::new(0.0, 1.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.5),
        Color32::from_rgba_unmultiplied(0, 0, 0, 48),
    );
    p.text(
        title_pos,
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.5),
        Color32::WHITE,
    );
    p.text(
        sub_pos,
        egui::Align2::LEFT_CENTER,
        subtitle,
        egui::FontId::proportional(10.5),
        Color32::from_rgba_unmultiplied(255, 255, 255, 224),
    );
}

#[derive(Clone, Default)]
struct HomeDashboardData {
    downloads_path: Option<PathBuf>,
    downloads_new_week: usize,
    downloads_preview: Vec<FileEntry>,
    recent_files: Vec<FileEntry>,
    added_this_week: Vec<FileEntry>,
    large_files: Vec<FileEntry>,
}

enum UpdateEvent {
    CheckDone(Result<Option<UpdateInfo>, String>, bool),
    InstallDone(Result<(), String>),
    MountDone(Result<PathBuf, String>, PathBuf),
    EjectDone,
    DrivesUpdated(Vec<SidebarPlace>),
    HomeDataLoaded(HomeDashboardData),
    FileOpDone {
        op_name: String,
        ok: bool,
        clear_cut_paths: Vec<PathBuf>,
        deleted_paths: Vec<PathBuf>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompareDiff {
    OnlyHere,
    Newer,
    DiffSize,
}

#[derive(Clone)]
struct WorkspacePreset {
    name: String,
    tabs: Vec<PathBuf>,
    active_tab: usize,
    split_enabled: bool,
    split_path: Option<PathBuf>,
}

struct SavedSession {
    tabs: Vec<PathBuf>,
    active_tab: usize,
    split_enabled: bool,
    split_path: Option<PathBuf>,
}

#[derive(Clone, Copy)]
struct ThemeColors {
    light: bool,
    top_bar_fill: Color32,
    top_bar_stroke: Color32,
    sidebar_fill: Color32,
    sidebar_stroke: Color32,
    outer_fill: Color32,
    card_fill: Color32,
    card_stroke: Color32,
    header_fill: Color32,
    status_fill: Color32,
    preview_fill: Color32,
    text_primary: Color32,
    text_secondary: Color32,
    text_muted: Color32,
    row_selected: Color32,
    row_selected_stroke: Color32,
    row_selected_text: Color32,
    row_hover: Color32,
    row_zebra: Color32,
    sidebar_selected: Color32,
    sidebar_hover: Color32,
    modal_fill: Color32,
    modal_stroke: Color32,
}

impl ThemeColors {
    fn for_mode(light: bool) -> Self {
        if light {
            Self {
                light: true,
                top_bar_fill: Color32::from_rgba_unmultiplied(246, 248, 252, 185),
                top_bar_stroke: Color32::from_rgba_unmultiplied(255, 255, 255, 195),
                sidebar_fill: Color32::from_rgba_unmultiplied(242, 246, 252, 165),
                sidebar_stroke: Color32::from_rgba_unmultiplied(255, 255, 255, 185),
                outer_fill: Color32::from_rgba_unmultiplied(244, 247, 252, 175),
                card_fill: Color32::from_rgba_unmultiplied(255, 255, 255, 232),
                card_stroke: Color32::from_rgba_unmultiplied(255, 255, 255, 225),
                header_fill: Color32::from_rgba_unmultiplied(250, 251, 254, 238),
                status_fill: Color32::from_rgba_unmultiplied(246, 248, 252, 200),
                preview_fill: Color32::from_rgba_unmultiplied(238, 242, 248, 215),
                text_primary: Color32::from_rgb(22, 24, 30),
                text_secondary: Color32::from_rgb(84, 92, 106),
                text_muted: Color32::from_rgb(108, 116, 130),
                row_selected: Color32::from_rgb(29, 112, 236),
                row_selected_stroke: Color32::from_rgb(29, 112, 236),
                row_selected_text: Color32::WHITE,
                row_hover: Color32::from_rgba_unmultiplied(15, 23, 42, 11),
                row_zebra: Color32::TRANSPARENT,
                sidebar_selected: Color32::from_rgba_unmultiplied(255, 255, 255, 215),
                sidebar_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 115),
                modal_fill: Color32::from_rgb(255, 255, 255),
                modal_stroke: Color32::from_rgb(218, 222, 230),
            }
        } else {
            Self {
                light: false,
                top_bar_fill: Color32::from_rgba_unmultiplied(22, 24, 28, 202),
                top_bar_stroke: Color32::from_rgba_unmultiplied(255, 255, 255, 26),
                sidebar_fill: Color32::from_rgba_unmultiplied(16, 18, 22, 188),
                sidebar_stroke: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                outer_fill: Color32::from_rgba_unmultiplied(20, 22, 26, 205),
                card_fill: Color32::from_rgba_unmultiplied(28, 29, 34, 236),
                card_stroke: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                header_fill: Color32::from_rgba_unmultiplied(33, 34, 40, 240),
                status_fill: Color32::from_rgba_unmultiplied(22, 24, 28, 210),
                preview_fill: Color32::from_rgba_unmultiplied(26, 28, 34, 224),
                text_primary: Color32::from_rgb(238, 240, 245),
                text_secondary: Color32::from_rgb(162, 166, 176),
                text_muted: Color32::from_rgb(140, 144, 154),
                row_selected: Color32::from_rgb(29, 112, 236),
                row_selected_stroke: Color32::from_rgb(80, 165, 255),
                row_selected_text: Color32::WHITE,
                row_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                row_zebra: Color32::TRANSPARENT,
                sidebar_selected: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                sidebar_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 12),
                modal_fill: Color32::from_rgb(36, 38, 44),
                modal_stroke: Color32::from_rgb(68, 70, 80),
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Details,
    Icons,
    Thumbnails,
    Tiles,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GroupBy {
    None,
    Name,
    DateModified,
    Type,
    Size,
}

#[derive(Clone, Copy)]
struct FolderPref {
    sort_col: SortCol,
    sort_dir: SortDir,
    view_mode: ViewMode,
    group_by: GroupBy,
}

#[derive(Clone)]
enum DisplayRow {
    GroupHeader { title: String, count: usize },
    Entry(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IconKind {
    Small,
    LargeIcon,
    Thumbnail,
    Preview,
}

struct PaneSnapshot {
    current_path: PathBuf,
    address_input: String,
    search_query: String,
    history: Vec<PathBuf>,
    history_idx: usize,
    all_entries: Vec<FileEntry>,
    filtered_indices: Vec<usize>,
    search_results: Vec<FileEntry>,
    search_total_matches: usize,
    search_seq: u64,
    last_indexed_count_for_search: usize,
    selected_path: Option<PathBuf>,
    selected_paths: HashSet<PathBuf>,
    selection_anchor: Option<PathBuf>,
    loading: bool,
    error_msg: Option<String>,
    dir_seq: u64,
    sort_col: SortCol,
    sort_dir: SortDir,
    group_by: GroupBy,
    collapsed_groups: HashSet<String>,
    display_rows: Vec<DisplayRow>,
    view_mode: ViewMode,
    zoom_scale: f32,
    pinch_accum: f32,
    scroll_to_selected: bool,
    last_grid_cols: usize,
    last_scroll_y: f32,
    last_scroll_view_h: f32,
}

impl PaneSnapshot {
    fn empty(path: PathBuf) -> Self {
        let addr = path.display().to_string();
        Self {
            current_path: path.clone(),
            address_input: addr,
            search_query: String::new(),
            history: vec![path],
            history_idx: 0,
            all_entries: Vec::new(),
            filtered_indices: Vec::new(),
            search_results: Vec::new(),
            search_total_matches: 0,
            search_seq: 0,
            last_indexed_count_for_search: 0,
            selected_path: None,
            selected_paths: HashSet::new(),
            selection_anchor: None,
            loading: false,
            error_msg: None,
            dir_seq: 0,
            sort_col: SortCol::Name,
            sort_dir: SortDir::Asc,
            group_by: GroupBy::None,
            collapsed_groups: HashSet::new(),
            display_rows: Vec::new(),
            view_mode: ViewMode::Details,
            zoom_scale: 1.0,
            pinch_accum: 1.0,
            scroll_to_selected: false,
            last_grid_cols: 1,
            last_scroll_y: 0.0,
            last_scroll_view_h: 0.0,
        }
    }
}

struct FastExplorerApp {
    current_path: PathBuf,
    address_input: String,
    focus_address: bool,
    address_editing: bool,
    search_query: String,
    focus_search: bool,

    history: Vec<PathBuf>,
    history_idx: usize,

    pinned_places: Vec<SidebarPlace>,
    custom_pins: Vec<PathBuf>,
    drives: Vec<SidebarPlace>,

    all_entries: Vec<FileEntry>,
    filtered_indices: Vec<usize>,
    search_results: Vec<FileEntry>,
    search_total_matches: usize,
    search_all_drives: bool,
    search_seq: u64,
    last_indexed_count_for_search: usize,
    selected_path: Option<PathBuf>,
    selected_paths: HashSet<PathBuf>,
    selection_anchor: Option<PathBuf>,
    loading: bool,
    error_msg: Option<String>,
    dir_seq: u64,
    next_dir_seq: u64,
    next_search_seq: u64,
    tabs: Vec<PaneSnapshot>,
    active_tab: usize,
    split_enabled: bool,
    active_pane: usize,
    split_pane: PaneSnapshot,
    compare_enabled: bool,
    compare_pane_id: usize,
    compare_maps: [HashMap<String, CompareDiff>; 2],
    compare_diff_count: usize,
    workspaces: Vec<WorkspacePreset>,
    workspace_name_buf: String,
    has_cli_target: bool,
    active_file_ops: usize,
    active_op_label: String,
    home_data: HomeDashboardData,
    home_search_buf: String,

    sort_col: SortCol,
    sort_dir: SortDir,
    group_by: GroupBy,
    collapsed_groups: HashSet<String>,
    display_rows: Vec<DisplayRow>,
    view_mode: ViewMode,
    show_hidden: bool,
    zoom_scale: f32,
    pinch_accum: f32,
    show_preview_pane: bool,
    show_quick_look: bool,
    text_preview_cache: HashMap<PathBuf, String>,
    ql_edit_path: Option<PathBuf>,
    ql_edit_buf: String,
    ql_edit_dirty: bool,
    ql_saved_notice: Option<Instant>,
    pdf_page: u32,
    pdf_total_pages: HashMap<PathBuf, u32>,

    // Resizable Details columns
    col_modified_w: f32,
    col_type_w: f32,
    col_size_w: f32,

    // Inline rename state
    renaming_path: Option<PathBuf>,
    rename_buf: String,
    focus_rename: bool,

    // Sidebar tree state
    expanded_tree_dirs: HashSet<PathBuf>,
    tree_children_cache: HashMap<PathBuf, Vec<PathBuf>>,

    // Drag & drop state
    dragging_paths: Vec<PathBuf>,
    pending_os_drag: Vec<PathBuf>,
    drop_target_dir: Option<PathBuf>,
    light_mode: bool,
    backdrop_applied: bool,
    last_maximized: bool,
    last_win_size: [f32; 2],
    setup_done: bool,
    win_e_enabled: bool,
    setup_status_err: Option<String>,
    update_tx: Sender<UpdateEvent>,
    update_rx: Receiver<UpdateEvent>,
    available_update: Option<UpdateInfo>,
    show_update_modal: bool,
    update_busy: bool,
    update_status: Option<(String, Instant)>,
    update_err: Option<String>,

    // Marquee rubber-band selection state
    marquee_start: Option<egui::Pos2>,
    marquee_base: HashSet<PathBuf>,
    marquee_any_item_hovered: bool,

    // Type-ahead prefix jump state
    type_ahead_buf: String,
    type_ahead_at: Instant,
    scroll_to_selected: bool,
    last_grid_cols: usize,
    last_scroll_y: f32,
    last_scroll_view_h: f32,

    pending_select_path: Option<PathBuf>,
    folder_prefs: HashMap<String, FolderPref>,

    // Clipboard & background refresh
    clipboard_paths: Vec<PathBuf>,
    clipboard_cut: bool,
    has_notepad_pp: bool,
    bg_refresh_tx: Sender<()>,
    bg_refresh_rx: Receiver<()>,
    watch_tx: Sender<PathBuf>,
    was_focused: bool,
    bg_menu_pos: Option<egui::Pos2>,
    was_ctrl_v_down: bool,
    was_del_down: bool,

    // Channels
    dir_tx: Sender<LoadDirReq>,
    dir_rx: Receiver<LoadDirResp>,
    icon_tx: Sender<IconReq>,
    icon_rx: Receiver<IconResp>,
    search_tx: Sender<SearchReq>,
    search_rx: Receiver<SearchResp>,
    index_stats: Arc<IndexStats>,
    folder_size_tx: Sender<FolderSizeReq>,
    folder_size_rx: Receiver<FolderSizeResp>,
    folder_size_seq: Arc<AtomicU64>,
    folder_size_cache: HashMap<PathBuf, (u64, bool)>,
    last_folder_size_req: Option<PathBuf>,

    // GPU Texture Cache
    textures: HashMap<String, TextureHandle>,
    requested_icons: HashSet<String>,
    wallpaper_rx: Receiver<IconRgba>,
    wallpaper_tex: Option<TextureHandle>,
    screen_size: (f32, f32),

    // By-Kind virtual view, Folder Insights & 1-click Tidy with Undo
    active_kind_filter: Option<FileKind>,
    preview_show_insights: bool,
    tidy_plan: Option<(PathBuf, Vec<TidyPlanItem>, usize)>,
    last_tidy_undo: Option<(PathBuf, Vec<(PathBuf, PathBuf)>)>,
}

impl FastExplorerApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        initial_path: PathBuf,
        initial_select: Option<PathBuf>,
        has_cli_target: bool,
        settings: AppSettings,
    ) -> Self {
        Self::apply_fluent_dark_theme(&cc.egui_ctx);

        let (dir_tx, dir_worker_rx) = unbounded();
        let (dir_worker_tx, dir_rx) = unbounded();
        spawn_dir_worker(dir_worker_rx, dir_worker_tx, cc.egui_ctx.clone());

        let (icon_tx, icon_worker_rx) = unbounded();
        let (icon_worker_tx, icon_rx) = unbounded();
        spawn_icon_worker(icon_worker_rx, icon_worker_tx, cc.egui_ctx.clone());

        let (search_tx, search_worker_rx) = unbounded();
        let (search_worker_tx, search_rx) = unbounded();
        let index_stats = spawn_indexer_and_search(
            search_worker_rx,
            search_worker_tx,
            cc.egui_ctx.clone(),
        );
        let (folder_size_tx, folder_size_worker_rx) = unbounded();
        let (folder_size_worker_tx, folder_size_rx) = unbounded();
        let folder_size_seq = Arc::new(AtomicU64::new(0));
        spawn_folder_size_worker(
            folder_size_worker_rx,
            folder_size_worker_tx,
            Arc::clone(&folder_size_seq),
            cc.egui_ctx.clone(),
        );
        let (bg_refresh_tx, bg_refresh_rx) = unbounded();
        let (update_tx, update_rx) = unbounded();
        {
            let tx = update_tx.clone();
            let upd_ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(1500));
                let res = check_for_github_update(APP_VERSION);
                let _ = tx.send(UpdateEvent::CheckDone(res, false));
                upd_ctx.request_repaint();
            });
        }
        let (wallpaper_tx, wallpaper_rx) = unbounded();
        let wp_ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            if let Some(wp) = load_blurred_wallpaper() {
                let _ = wallpaper_tx.send(wp);
                wp_ctx.request_repaint();
            }
        });
        let screen_size = get_primary_screen_size();
        let repaint_ctx = cc.egui_ctx.clone();
        let watch_tx = spawn_dir_watcher(bg_refresh_tx.clone(), move || {
            repaint_ctx.request_repaint();
        });
        let _ = watch_tx.send(initial_path.clone());
        let has_notepad_pp = find_notepad_pp().is_some();
        let win_e_enabled = is_win_e_enabled();
        if win_e_enabled {
            std::thread::spawn(sync_win_e_copy_if_enabled);
        }
        let folder_prefs = load_folder_prefs();
        let workspaces = load_workspaces();

        let pinned_places = get_known_folders();
        let custom_pins = load_custom_pins();
        let drives = Vec::new();

        let mut app = Self {
            current_path: initial_path.clone(),
            address_input: initial_path.display().to_string(),
            focus_address: false,
            address_editing: false,
            search_query: String::new(),
            focus_search: false,

            history: vec![initial_path.clone()],
            history_idx: 0,

            pinned_places,
            custom_pins,
            drives,

            all_entries: Vec::new(),
            filtered_indices: Vec::new(),
            search_results: Vec::new(),
            search_total_matches: 0,
            search_all_drives: false,
            search_seq: 0,
            last_indexed_count_for_search: 0,
            selected_path: None,
            selected_paths: HashSet::new(),
            selection_anchor: None,
            loading: false,
            error_msg: None,
            dir_seq: 0,
            next_dir_seq: 0,
            next_search_seq: 0,
            tabs: vec![PaneSnapshot::empty(initial_path.clone())],
            active_tab: 0,
            split_enabled: false,
            active_pane: 0,
            split_pane: PaneSnapshot::empty(initial_path.clone()),
            compare_enabled: false,
            compare_pane_id: 0,
            compare_maps: [HashMap::new(), HashMap::new()],
            compare_diff_count: 0,
            workspaces,
            workspace_name_buf: String::new(),
            has_cli_target,
            active_file_ops: 0,
            active_op_label: String::new(),
            home_data: HomeDashboardData::default(),
            home_search_buf: String::new(),

            sort_col: SortCol::Name,
            sort_dir: SortDir::Asc,
            group_by: GroupBy::None,
            collapsed_groups: HashSet::new(),
            display_rows: Vec::new(),
            view_mode: ViewMode::Details,
            show_hidden: false,
            zoom_scale: 1.0,
            pinch_accum: 1.0,
            show_preview_pane: false,
            show_quick_look: false,
            text_preview_cache: HashMap::new(),
            ql_edit_path: None,
            ql_edit_buf: String::new(),
            ql_edit_dirty: false,
            ql_saved_notice: None,
            pdf_page: 0,
            pdf_total_pages: HashMap::new(),

            col_modified_w: 145.0,
            col_type_w: 145.0,
            col_size_w: 88.0,

            renaming_path: None,
            rename_buf: String::new(),
            focus_rename: false,

            expanded_tree_dirs: HashSet::new(),
            tree_children_cache: HashMap::new(),

            dragging_paths: Vec::new(),
            pending_os_drag: Vec::new(),
            drop_target_dir: None,
            light_mode: settings.light_mode,
            backdrop_applied: false,
            last_maximized: settings.maximized,
            last_win_size: [settings.width, settings.height],
            setup_done: settings.setup_done,
            win_e_enabled,
            setup_status_err: None,
            update_tx,
            update_rx,
            available_update: None,
            show_update_modal: false,
            update_busy: false,
            update_status: None,
            update_err: None,

            marquee_start: None,
            marquee_base: HashSet::new(),
            marquee_any_item_hovered: false,

            type_ahead_buf: String::new(),
            type_ahead_at: Instant::now(),
            scroll_to_selected: false,
            last_grid_cols: 1,
            last_scroll_y: 0.0,
            last_scroll_view_h: 0.0,

            pending_select_path: initial_select,
            folder_prefs,

            clipboard_paths: Vec::new(),
            clipboard_cut: false,
            has_notepad_pp,
            bg_refresh_tx,
            bg_refresh_rx,
            watch_tx,
            was_focused: true,
            bg_menu_pos: None,
            was_ctrl_v_down: false,
            was_del_down: false,

            dir_tx,
            dir_rx,
            icon_tx,
            icon_rx,
            search_tx,
            search_rx,
            index_stats,
            folder_size_tx,
            folder_size_rx,
            folder_size_seq,
            folder_size_cache: HashMap::new(),
            last_folder_size_req: None,

            textures: HashMap::new(),
            requested_icons: HashSet::new(),
            wallpaper_rx,
            wallpaper_tex: None,
            screen_size,

            active_kind_filter: None,
            preview_show_insights: true,
            tidy_plan: None,
            last_tidy_undo: None,
        };

        // Load embedded macOS-style folder & drive icons (zero external dependencies)
        let embedded_icons: [(&str, &[u8]); 9] = [
            ("mac:folder", include_bytes!("../assets/mac_folder.rgba")),
            ("mac:home", include_bytes!("../assets/mac_home.rgba")),
            ("mac:desktop", include_bytes!("../assets/mac_desktop.rgba")),
            ("mac:downloads", include_bytes!("../assets/mac_downloads.rgba")),
            ("mac:documents", include_bytes!("../assets/mac_documents.rgba")),
            ("mac:pictures", include_bytes!("../assets/mac_pictures.rgba")),
            ("mac:music", include_bytes!("../assets/mac_music.rgba")),
            ("mac:videos", include_bytes!("../assets/mac_videos.rgba")),
            ("mac:drive", include_bytes!("../assets/mac_drive.rgba")),
        ];
        for (key, bytes) in embedded_icons {
            let img = ColorImage::from_rgba_unmultiplied([128, 128], bytes);
            let tex = cc.egui_ctx.load_texture(key, img, TextureOptions::LINEAR);
            app.textures.insert(key.to_string(), tex);
        }

        app.sync_visuals(&cc.egui_ctx);
        app.spawn_drives_refresh(&cc.egui_ctx);
        app.spawn_home_data_refresh(&cc.egui_ctx);
        app.load_dir(initial_path, false);
        app
    }

    fn spawn_home_data_refresh(&self, ctx: &egui::Context) {
        let tx = self.update_tx.clone();
        let ctx_c = ctx.clone();
        let places = self.pinned_places.clone();
        std::thread::spawn(move || {
            let data = collect_home_dashboard_data(&places);
            let _ = tx.send(UpdateEvent::HomeDataLoaded(data));
            ctx_c.request_repaint();
        });
    }

    fn spawn_drives_refresh(&self, ctx: &egui::Context) {
        let tx = self.update_tx.clone();
        let ctx_c = ctx.clone();
        std::thread::spawn(move || {
            let drives = get_drives();
            let _ = tx.send(UpdateEvent::DrivesUpdated(drives));
            ctx_c.request_repaint();
        });
    }

    fn apply_saved_session(&mut self, sess: SavedSession) {
        if sess.tabs.is_empty() {
            let p = self.current_path.clone();
            self.load_dir(p, false);
            return;
        }
        self.split_enabled = false;
        self.active_pane = 0;
        self.compare_enabled = false;

        let active_idx = sess.active_tab.min(sess.tabs.len() - 1);
        let panes: Vec<PaneSnapshot> = sess
            .tabs
            .iter()
            .map(|p| PaneSnapshot::empty(p.clone()))
            .collect();
        self.tabs = panes;
        self.active_tab = active_idx;

        let active_path = self.tabs[active_idx].current_path.clone();
        self.current_path = active_path.clone();
        self.address_input = active_path.display().to_string();
        self.history = vec![active_path.clone()];
        self.history_idx = 0;

        for idx in 0..self.tabs.len() {
            if idx != active_idx {
                let tp = self.tabs[idx].current_path.clone();
                self.swap_tab_pane(idx);
                self.load_dir(tp, false);
                self.swap_tab_pane(idx);
            }
        }
        self.load_dir(active_path, false);

        if sess.split_enabled {
            if let Some(sp) = sess.split_path {
                self.split_pane = PaneSnapshot::empty(sp.clone());
                self.split_enabled = true;
                self.active_pane = 0;
                self.swap_split_pane();
                self.load_dir(sp, false);
                self.swap_split_pane();
            }
        }
    }

    fn current_session_snapshot(&self) -> SavedSession {
        let mut tab_paths = Vec::with_capacity(self.tabs.len());
        let left_path = if self.split_enabled && self.active_pane == 1 {
            &self.split_pane.current_path
        } else {
            &self.current_path
        };
        for i in 0..self.tabs.len() {
            if i == self.active_tab {
                tab_paths.push(left_path.clone());
            } else {
                tab_paths.push(self.tabs[i].current_path.clone());
            }
        }
        let split_path = if self.split_enabled {
            Some(if self.active_pane == 1 {
                self.current_path.clone()
            } else {
                self.split_pane.current_path.clone()
            })
        } else {
            None
        };
        SavedSession {
            tabs: tab_paths,
            active_tab: self.active_tab,
            split_enabled: self.split_enabled,
            split_path,
        }
    }

    fn save_session_now(&self) {
        if !self.has_cli_target {
            save_session(&self.current_session_snapshot());
        }
    }

    fn save_workspace_preset(&mut self, name: String) {
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let sess = self.current_session_snapshot();
        self.workspaces.retain(|w| !w.name.eq_ignore_ascii_case(&trimmed));
        self.workspaces.push(WorkspacePreset {
            name: trimmed,
            tabs: sess.tabs,
            active_tab: sess.active_tab,
            split_enabled: sess.split_enabled,
            split_path: sess.split_path,
        });
        save_workspaces(&self.workspaces);
    }

    fn recompute_compare_maps(&mut self) {
        self.compare_maps = [HashMap::new(), HashMap::new()];
        self.compare_diff_count = 0;
        if !self.split_enabled || !self.compare_enabled {
            return;
        }
        let (left_entries, right_entries) = if self.active_pane == 0 {
            (&self.all_entries, &self.split_pane.all_entries)
        } else {
            (&self.split_pane.all_entries, &self.all_entries)
        };
        let mut left_by_name: HashMap<String, (bool, u64, i64)> = HashMap::new();
        for e in left_entries {
            left_by_name.insert(e.name_lower.clone(), (e.is_dir, e.size, e.modified_secs));
        }
        let mut right_by_name: HashMap<String, (bool, u64, i64)> = HashMap::new();
        for e in right_entries {
            right_by_name.insert(e.name_lower.clone(), (e.is_dir, e.size, e.modified_secs));
        }

        let mut diffs = 0usize;
        for e in left_entries {
            match right_by_name.get(&e.name_lower) {
                None => {
                    self.compare_maps[0].insert(e.name_lower.clone(), CompareDiff::OnlyHere);
                    diffs += 1;
                }
                Some(&(r_dir, r_size, r_mod)) => {
                    if e.is_dir != r_dir {
                        self.compare_maps[0].insert(e.name_lower.clone(), CompareDiff::DiffSize);
                        diffs += 1;
                    } else if !e.is_dir {
                        if e.modified_secs > r_mod + 1 {
                            self.compare_maps[0].insert(e.name_lower.clone(), CompareDiff::Newer);
                            diffs += 1;
                        } else if e.size != r_size {
                            self.compare_maps[0].insert(e.name_lower.clone(), CompareDiff::DiffSize);
                            diffs += 1;
                        }
                    }
                }
            }
        }
        for e in right_entries {
            match left_by_name.get(&e.name_lower) {
                None => {
                    self.compare_maps[1].insert(e.name_lower.clone(), CompareDiff::OnlyHere);
                    diffs += 1;
                }
                Some(&(l_dir, l_size, l_mod)) => {
                    if e.is_dir != l_dir {
                        self.compare_maps[1].insert(e.name_lower.clone(), CompareDiff::DiffSize);
                    } else if !e.is_dir {
                        if e.modified_secs > l_mod + 1 {
                            self.compare_maps[1].insert(e.name_lower.clone(), CompareDiff::Newer);
                        } else if e.size != l_size {
                            self.compare_maps[1].insert(e.name_lower.clone(), CompareDiff::DiffSize);
                        }
                    }
                }
            }
        }
        self.compare_diff_count = diffs;
    }

    fn save_current_app_settings(&self) {
        save_app_settings(&AppSettings {
            light_mode: self.light_mode,
            maximized: self.last_maximized,
            width: self.last_win_size[0],
            height: self.last_win_size[1],
            setup_done: self.setup_done,
        });
    }

    fn apply_fluent_dark_theme(ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        // macOS Finder Dark Mode signature gray palette
        visuals.panel_fill = Color32::from_rgb(30, 30, 32);       // #1E1E20 main content
        visuals.window_fill = Color32::from_rgb(40, 40, 42);      // #28282A toolbar/menus
        visuals.extreme_bg_color = Color32::from_rgb(24, 24, 26); // #18181A inputs
        visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(40, 40, 42);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(56, 56, 58));
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(52, 52, 54);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(66, 66, 70);
        visuals.widgets.active.bg_fill = Color32::from_rgb(80, 80, 84);
        visuals.selection.bg_fill = Color32::from_rgb(10, 132, 255); // macOS Finder accent blue
        visuals.widgets.inactive.rounding = Rounding::same(6.0);
        visuals.widgets.hovered.rounding = Rounding::same(6.0);
        visuals.widgets.active.rounding = Rounding::same(6.0);
        ctx.set_visuals(visuals);
    }

    fn sync_visuals(&self, ctx: &egui::Context) {
        let mut visuals = if self.light_mode {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        visuals.window_rounding = Rounding::same(10.0);
        visuals.menu_rounding = Rounding::same(10.0);
        visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        if self.light_mode {
            visuals.window_fill = Color32::from_rgb(255, 255, 255);
            visuals.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(222, 226, 234));
            visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(255, 255, 255);
            visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(17, 17, 20));
            visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 210);
            visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(17, 17, 20));
            visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(0, 0, 0, 12);
            visuals.widgets.hovered.weak_bg_fill = Color32::from_rgba_unmultiplied(0, 0, 0, 12);
            visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(10, 10, 14));
            visuals.extreme_bg_color = Color32::from_rgba_unmultiplied(255, 255, 255, 238);
            visuals.popup_shadow = egui::Shadow {
                offset: Vec2::new(0.0, 6.0),
                blur: 18.0,
                spread: 0.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 28),
            };
        }
        ctx.set_visuals(visuals);
    }

    fn theme(&self) -> ThemeColors {
        ThemeColors::for_mode(self.light_mode)
    }

    fn load_dir(&mut self, path: PathBuf, push_history: bool) {
        if push_history && self.current_path != path {
            self.history.truncate(self.history_idx + 1);
            self.history.push(path.clone());
            self.history_idx = self.history.len() - 1;
        }
        self.current_path = path.clone();
        self.address_input = if is_home_path(&path) {
            "Home".to_string()
        } else {
            path.display().to_string()
        };
        self.search_query.clear();
        self.active_kind_filter = None;
        self.selected_path = None;
        self.selected_paths.clear();
        self.selection_anchor = None;
        self.renaming_path = None;
        self.error_msg = None;
        self.next_dir_seq += 1;
        self.dir_seq = self.next_dir_seq;

        if is_home_path(&path) {
            if self.split_enabled {
                if self.active_pane == 1 {
                    self.swap_split_pane();
                }
                self.split_enabled = false;
                self.active_pane = 0;
                self.compare_enabled = false;
            }
            self.loading = false;
            self.all_entries.clear();
            self.filtered_indices.clear();
            self.display_rows.clear();
            self.save_session_now();
            return;
        }
        self.loading = true;

        if self.textures.len() > 400 {
            self.textures.retain(|k, _| {
                k.starts_with("mac:") || k.starts_with("ext:") || k.starts_with("lext:")
            });
            self.requested_icons.retain(|k| self.textures.contains_key(k));
        }
        if self.text_preview_cache.len() > 48 {
            self.text_preview_cache.clear();
        }

        let keep_kind_mode = self.group_by == GroupBy::Type;
        let key = path.to_string_lossy().to_lowercase();
        if let Some(pref) = self.folder_prefs.get(&key).copied() {
            self.sort_col = pref.sort_col;
            self.sort_dir = pref.sort_dir;
            self.view_mode = pref.view_mode;
            if !keep_kind_mode {
                self.group_by = pref.group_by;
            }
        } else {
            self.sort_col = SortCol::Name;
            self.sort_dir = SortDir::Asc;
            self.view_mode = ViewMode::Details;
            if !keep_kind_mode {
                self.group_by = GroupBy::None;
            }
        }
        self.collapsed_groups.clear();

        let _ = self.watch_tx.send(path.clone());
        let _ = self.dir_tx.send(LoadDirReq {
            seq: self.dir_seq,
            path,
        });
        self.save_session_now();
    }

    fn silent_refresh(&mut self) {
        if self.loading
            || is_home_path(&self.current_path)
            || self.is_searching()
            || self.renaming_path.is_some()
            || !self.dragging_paths.is_empty()
            || self.marquee_start.is_some()
        {
            return;
        }
        self.next_dir_seq += 1;
        self.dir_seq = self.next_dir_seq;
        self.folder_size_cache.remove(&self.current_path);
        if self.last_folder_size_req.as_ref() == Some(&self.current_path) {
            self.last_folder_size_req = None;
        }
        let _ = self.dir_tx.send(LoadDirReq {
            seq: self.dir_seq,
            path: self.current_path.clone(),
        });
    }

    fn ensure_folder_size_requested(&mut self) {
        if self.is_searching() || is_home_path(&self.current_path) {
            return;
        }
        // Prefer calculating selected folder size if a single subfolder is selected; otherwise current folder
        let target = if self.selected_paths.len() <= 1 {
            self.selected_path
                .as_ref()
                .filter(|p| p.is_dir() && p.parent().is_some())
                .cloned()
                .or_else(|| {
                    if self.current_path.parent().is_some() {
                        Some(self.current_path.clone())
                    } else {
                        None
                    }
                })
        } else if self.current_path.parent().is_some() {
            Some(self.current_path.clone())
        } else {
            None
        };

        // Ensure current folder is queued first if neither cached nor requested
        let cur_needs = self.current_path.parent().is_some()
            && !self.folder_size_cache.contains_key(&self.current_path);
        let req_path = if cur_needs {
            Some(self.current_path.clone())
        } else if let Some(t) = target {
            if !self.folder_size_cache.contains_key(&t) {
                Some(t)
            } else {
                None
            }
        } else {
            None
        };

        if let Some(p) = req_path {
            if self.last_folder_size_req.as_ref() != Some(&p) {
                if self.folder_size_cache.len() > 256 {
                    self.folder_size_cache.clear();
                }
                let seq = self.folder_size_seq.fetch_add(1, Ordering::Relaxed) + 1;
                self.last_folder_size_req = Some(p.clone());
                let _ = self.folder_size_tx.send(FolderSizeReq { seq, path: p });
            }
        }
    }

    fn swap_tab_pane(&mut self, idx: usize) {
        let pane = &mut self.tabs[idx];
        std::mem::swap(&mut self.current_path, &mut pane.current_path);
        std::mem::swap(&mut self.address_input, &mut pane.address_input);
        std::mem::swap(&mut self.search_query, &mut pane.search_query);
        std::mem::swap(&mut self.history, &mut pane.history);
        std::mem::swap(&mut self.history_idx, &mut pane.history_idx);
        std::mem::swap(&mut self.all_entries, &mut pane.all_entries);
        std::mem::swap(&mut self.filtered_indices, &mut pane.filtered_indices);
        std::mem::swap(&mut self.search_results, &mut pane.search_results);
        std::mem::swap(&mut self.search_total_matches, &mut pane.search_total_matches);
        std::mem::swap(&mut self.search_seq, &mut pane.search_seq);
        std::mem::swap(
            &mut self.last_indexed_count_for_search,
            &mut pane.last_indexed_count_for_search,
        );
        std::mem::swap(&mut self.selected_path, &mut pane.selected_path);
        std::mem::swap(&mut self.selected_paths, &mut pane.selected_paths);
        std::mem::swap(&mut self.selection_anchor, &mut pane.selection_anchor);
        std::mem::swap(&mut self.loading, &mut pane.loading);
        std::mem::swap(&mut self.error_msg, &mut pane.error_msg);
        std::mem::swap(&mut self.dir_seq, &mut pane.dir_seq);
        std::mem::swap(&mut self.sort_col, &mut pane.sort_col);
        std::mem::swap(&mut self.sort_dir, &mut pane.sort_dir);
        std::mem::swap(&mut self.group_by, &mut pane.group_by);
        std::mem::swap(&mut self.collapsed_groups, &mut pane.collapsed_groups);
        std::mem::swap(&mut self.display_rows, &mut pane.display_rows);
        std::mem::swap(&mut self.view_mode, &mut pane.view_mode);
        std::mem::swap(&mut self.zoom_scale, &mut pane.zoom_scale);
        std::mem::swap(&mut self.pinch_accum, &mut pane.pinch_accum);
        std::mem::swap(&mut self.scroll_to_selected, &mut pane.scroll_to_selected);
        std::mem::swap(&mut self.last_grid_cols, &mut pane.last_grid_cols);
        std::mem::swap(&mut self.last_scroll_y, &mut pane.last_scroll_y);
        std::mem::swap(&mut self.last_scroll_view_h, &mut pane.last_scroll_view_h);
    }

    fn swap_split_pane(&mut self) {
        let pane = &mut self.split_pane;
        std::mem::swap(&mut self.current_path, &mut pane.current_path);
        std::mem::swap(&mut self.address_input, &mut pane.address_input);
        std::mem::swap(&mut self.search_query, &mut pane.search_query);
        std::mem::swap(&mut self.history, &mut pane.history);
        std::mem::swap(&mut self.history_idx, &mut pane.history_idx);
        std::mem::swap(&mut self.all_entries, &mut pane.all_entries);
        std::mem::swap(&mut self.filtered_indices, &mut pane.filtered_indices);
        std::mem::swap(&mut self.search_results, &mut pane.search_results);
        std::mem::swap(&mut self.search_total_matches, &mut pane.search_total_matches);
        std::mem::swap(&mut self.search_seq, &mut pane.search_seq);
        std::mem::swap(
            &mut self.last_indexed_count_for_search,
            &mut pane.last_indexed_count_for_search,
        );
        std::mem::swap(&mut self.selected_path, &mut pane.selected_path);
        std::mem::swap(&mut self.selected_paths, &mut pane.selected_paths);
        std::mem::swap(&mut self.selection_anchor, &mut pane.selection_anchor);
        std::mem::swap(&mut self.loading, &mut pane.loading);
        std::mem::swap(&mut self.error_msg, &mut pane.error_msg);
        std::mem::swap(&mut self.dir_seq, &mut pane.dir_seq);
        std::mem::swap(&mut self.sort_col, &mut pane.sort_col);
        std::mem::swap(&mut self.sort_dir, &mut pane.sort_dir);
        std::mem::swap(&mut self.group_by, &mut pane.group_by);
        std::mem::swap(&mut self.collapsed_groups, &mut pane.collapsed_groups);
        std::mem::swap(&mut self.display_rows, &mut pane.display_rows);
        std::mem::swap(&mut self.view_mode, &mut pane.view_mode);
        std::mem::swap(&mut self.zoom_scale, &mut pane.zoom_scale);
        std::mem::swap(&mut self.pinch_accum, &mut pane.pinch_accum);
        std::mem::swap(&mut self.scroll_to_selected, &mut pane.scroll_to_selected);
        std::mem::swap(&mut self.last_grid_cols, &mut pane.last_grid_cols);
        std::mem::swap(&mut self.last_scroll_y, &mut pane.last_scroll_y);
        std::mem::swap(&mut self.last_scroll_view_h, &mut pane.last_scroll_view_h);
    }

    fn switch_to_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() || idx == self.active_tab {
            return;
        }
        if self.split_enabled && self.active_pane == 1 {
            self.swap_split_pane();
            self.active_pane = 0;
        }
        self.swap_tab_pane(self.active_tab);
        self.active_tab = idx;
        self.swap_tab_pane(self.active_tab);
        let _ = self.watch_tx.send(self.current_path.clone());
        self.recompute_compare_maps();
        self.save_session_now();
    }

    fn open_new_tab(&mut self, path: PathBuf) {
        self.tabs.push(PaneSnapshot::empty(path.clone()));
        let new_idx = self.tabs.len() - 1;
        self.switch_to_tab(new_idx);
        self.load_dir(path, false);
    }

    fn close_tab(&mut self, idx: usize) {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return;
        }
        if idx == self.active_tab {
            let next_idx = if idx > 0 { idx - 1 } else { 1 };
            self.switch_to_tab(next_idx);
        }
        self.tabs.remove(idx);
        if idx < self.active_tab {
            self.active_tab -= 1;
        }
        self.save_session_now();
    }

    fn toggle_split(&mut self) {
        if is_home_path(&self.current_path) && !self.split_enabled {
            return;
        }
        if self.split_enabled {
            if self.active_pane == 1 {
                self.swap_split_pane();
            }
            self.split_enabled = false;
            self.active_pane = 0;
            self.compare_enabled = false;
            self.recompute_compare_maps();
            self.save_session_now();
        } else {
            let path = self.current_path.clone();
            self.split_pane = PaneSnapshot::empty(path.clone());
            self.split_enabled = true;
            self.active_pane = 0;
            self.swap_split_pane();
            self.load_dir(path, false);
            self.swap_split_pane();
            self.recompute_compare_maps();
            self.save_session_now();
        }
    }

    fn save_current_folder_pref(&mut self) {
        let key = self.current_path.to_string_lossy().to_lowercase();
        self.folder_prefs.insert(
            key,
            FolderPref {
                sort_col: self.sort_col,
                sort_dir: self.sort_dir,
                view_mode: self.view_mode,
                group_by: self.group_by,
            },
        );
        save_folder_prefs(&self.folder_prefs);
    }

    fn navigate_back(&mut self) {
        if self.history_idx > 0 {
            self.history_idx -= 1;
            let p = self.history[self.history_idx].clone();
            self.load_dir(p, false);
        }
    }

    fn navigate_forward(&mut self) {
        if self.history_idx + 1 < self.history.len() {
            self.history_idx += 1;
            let p = self.history[self.history_idx].clone();
            self.load_dir(p, false);
        }
    }

    fn open_file(&mut self, ctx: &egui::Context, path: PathBuf) {
        if is_disk_image_path(&path) {
            self.update_status = Some(("Mounting disk image...".to_string(), Instant::now()));
            let tx = self.update_tx.clone();
            let ctx_c = ctx.clone();
            let orig = path.clone();
            std::thread::spawn(move || {
                let res = mount_and_open_disk_image(&orig);
                let _ = tx.send(UpdateEvent::MountDone(res, orig));
                ctx_c.request_repaint();
            });
        } else {
            open_with_shell(&path);
        }
    }

    fn navigate_up(&mut self) {
        if let Some(parent) = self.current_path.parent() {
            self.load_dir(parent.to_path_buf(), true);
        }
    }

    fn refresh(&mut self) {
        let p = self.current_path.clone();
        self.folder_size_cache.remove(&p);
        if self.last_folder_size_req.as_ref() == Some(&p) {
            self.last_folder_size_req = None;
        }
        self.load_dir(p, false);
    }

    fn start_file_transfer(
        &mut self,
        ctx: &egui::Context,
        srcs: Vec<PathBuf>,
        dst_dir: PathBuf,
        is_copy: bool,
        clear_cut_on_ok: bool,
    ) {
        if srcs.is_empty() {
            return;
        }
        let op_name = if is_copy {
            format!("Menyalin {} item...", srcs.len())
        } else {
            format!("Memindahkan {} item...", srcs.len())
        };
        self.active_file_ops += 1;
        self.active_op_label = op_name.clone();
        let tx = self.update_tx.clone();
        let ctx_c = ctx.clone();
        let clear_cut_paths = if clear_cut_on_ok {
            srcs.clone()
        } else {
            Vec::new()
        };
        std::thread::spawn(move || {
            let ok = transfer_items_with_shell(&srcs, &dst_dir, is_copy);
            let _ = tx.send(UpdateEvent::FileOpDone {
                op_name,
                ok,
                clear_cut_paths,
                deleted_paths: Vec::new(),
            });
            ctx_c.request_repaint();
        });
    }

    fn is_searching(&self) -> bool {
        !self.search_query.trim().is_empty()
    }

    fn active_entries(&self) -> &[FileEntry] {
        if self.is_searching() {
            &self.search_results
        } else {
            &self.all_entries
        }
    }

    fn rebuild_filtered_indices(&mut self) {
        let show_hidden = self.show_hidden;
        let entries = self.active_entries();
        self.filtered_indices = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| show_hidden || !e.is_hidden)
            .map(|(i, _)| i)
            .collect();
    }

    fn rebuild_filter(&mut self) {
        let q = self.search_query.trim().to_string();
        if q.is_empty() {
            self.search_results.clear();
            self.search_total_matches = 0;
            self.rebuild_filtered_indices();
            self.rebuild_display_rows();
        } else {
            self.filtered_indices = (0..self.search_results.len()).collect();
            self.rebuild_display_rows();
            self.next_search_seq += 1;
            self.search_seq = self.next_search_seq;
            let _ = self.search_tx.send(SearchReq {
                seq: self.search_seq,
                query: q,
                scope_path: self.current_path.clone(),
                all_drives: self.search_all_drives,
            });
        }
    }

    fn rebuild_display_rows(&mut self) {
        if self.group_by == GroupBy::None {
            self.display_rows = self
                .filtered_indices
                .iter()
                .map(|&i| DisplayRow::Entry(i))
                .collect();
            return;
        }

        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let mut groups: Vec<(String, i64, Vec<usize>)> = Vec::new();
        let mut group_map: HashMap<String, usize> = HashMap::new();

        {
            let entries = self.active_entries();
            for &idx in &self.filtered_indices {
                let Some(entry) = entries.get(idx) else {
                    continue;
                };
                let (label, order) = group_key_for_entry(entry, self.group_by, now_secs);
                if let Some(&g_idx) = group_map.get(&label) {
                    groups[g_idx].2.push(idx);
                } else {
                    let g_idx = groups.len();
                    group_map.insert(label.clone(), g_idx);
                    groups.push((label, order, vec![idx]));
                }
            }
        }

        groups.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

        let mut rows = Vec::with_capacity(self.filtered_indices.len() + groups.len());
        for (title, _, indices) in groups {
            let count = indices.len();
            let collapsed = self.collapsed_groups.contains(&title);
            rows.push(DisplayRow::GroupHeader {
                title: title.clone(),
                count,
            });
            if !collapsed {
                for idx in indices {
                    rows.push(DisplayRow::Entry(idx));
                }
            }
        }
        self.display_rows = rows;
    }

    fn change_sort(&mut self, col: SortCol) {
        if self.sort_col == col {
            self.sort_dir = match self.sort_dir {
                SortDir::Asc => SortDir::Desc,
                SortDir::Desc => SortDir::Asc,
            };
        } else {
            self.sort_col = col;
            self.sort_dir = SortDir::Asc;
        }
        if self.is_searching() {
            sort_entries(&mut self.search_results, self.sort_col, self.sort_dir);
            self.rebuild_filtered_indices();
        } else {
            sort_entries(&mut self.all_entries, self.sort_col, self.sort_dir);
            self.rebuild_filtered_indices();
            self.save_current_folder_pref();
        }
        self.rebuild_display_rows();
    }

    fn poll_workers(&mut self, ctx: &egui::Context) {
        while let Ok(resp) = self.dir_rx.try_recv() {
            if resp.seq == self.dir_seq {
                self.loading = false;
                self.error_msg = resp.error;
                self.all_entries = resp.entries;
                sort_entries(&mut self.all_entries, self.sort_col, self.sort_dir);
                if !self.is_searching() {
                    self.rebuild_filtered_indices();
                    self.rebuild_display_rows();
                }
                if let Some(target_file) = self.pending_select_path.take() {
                    self.select_single(target_file);
                    self.scroll_to_selected = true;
                }
                self.recompute_compare_maps();
            } else if self.split_enabled && resp.seq == self.split_pane.dir_seq {
                self.swap_split_pane();
                self.loading = false;
                self.error_msg = resp.error;
                self.all_entries = resp.entries;
                sort_entries(&mut self.all_entries, self.sort_col, self.sort_dir);
                if !self.is_searching() {
                    self.rebuild_filtered_indices();
                    self.rebuild_display_rows();
                }
                self.swap_split_pane();
                self.recompute_compare_maps();
            } else {
                for tab_idx in 0..self.tabs.len() {
                    if tab_idx != self.active_tab && self.tabs[tab_idx].dir_seq == resp.seq {
                        self.swap_tab_pane(tab_idx);
                        self.loading = false;
                        self.error_msg = resp.error;
                        self.all_entries = resp.entries;
                        sort_entries(&mut self.all_entries, self.sort_col, self.sort_dir);
                        if !self.is_searching() {
                            self.rebuild_filtered_indices();
                            self.rebuild_display_rows();
                        }
                        self.swap_tab_pane(tab_idx);
                        break;
                    }
                }
            }
        }

        while let Ok(resp) = self.search_rx.try_recv() {
            if resp.seq == self.search_seq && self.is_searching() {
                self.search_results = resp.entries;
                self.search_total_matches = resp.total_matches;
                self.rebuild_filtered_indices();
                self.rebuild_display_rows();
            } else if self.split_enabled && resp.seq == self.split_pane.search_seq {
                self.swap_split_pane();
                if self.is_searching() {
                    self.search_results = resp.entries;
                    self.search_total_matches = resp.total_matches;
                    self.rebuild_filtered_indices();
                    self.rebuild_display_rows();
                }
                self.swap_split_pane();
            }
        }

        let mut need_refresh = false;
        while self.bg_refresh_rx.try_recv().is_ok() {
            need_refresh = true;
        }
        if need_refresh {
            self.silent_refresh();
            if self.split_enabled {
                self.swap_split_pane();
                self.silent_refresh();
                self.swap_split_pane();
            }
        }

        // If user is searching while background indexing is still running, refresh results as index grows
        if self.is_searching() && self.index_stats.indexing.load(Ordering::Relaxed) {
            let cur_count = self.index_stats.count.load(Ordering::Relaxed);
            if cur_count > self.last_indexed_count_for_search + 2000 {
                self.last_indexed_count_for_search = cur_count;
                self.rebuild_filter();
            }
        }

        if let Ok(wp) = self.wallpaper_rx.try_recv() {
            let img = ColorImage::from_rgba_unmultiplied([wp.width, wp.height], &wp.pixels);
            self.wallpaper_tex = Some(ctx.load_texture(
                "liquid_glass_wallpaper",
                img,
                TextureOptions::LINEAR,
            ));
        }

        while let Ok(resp) = self.folder_size_rx.try_recv() {
            if resp.seq == self.folder_size_seq.load(Ordering::Relaxed) || resp.done {
                self.folder_size_cache
                    .insert(resp.path, (resp.bytes, resp.done));
            }
        }

        while let Ok(ev) = self.update_rx.try_recv() {
            match ev {
                UpdateEvent::CheckDone(res, manual) => {
                    self.update_busy = false;
                    match res {
                        Ok(Some(info)) => {
                            self.available_update = Some(info);
                            self.update_err = None;
                            if manual {
                                self.show_update_modal = true;
                            }
                        }
                        Ok(None) => {
                            self.available_update = None;
                            if manual {
                                self.update_status = Some((
                                    format!("Sudah versi terbaru (v{APP_VERSION})"),
                                    Instant::now(),
                                ));
                            }
                        }
                        Err(e) => {
                            if manual {
                                self.update_status = Some((e, Instant::now()));
                            }
                        }
                    }
                }
                UpdateEvent::InstallDone(res) => {
                    self.update_busy = false;
                    match res {
                        Ok(()) => {
                            self.save_current_app_settings();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            std::process::exit(0);
                        }
                        Err(e) => {
                            self.update_err = Some(e);
                        }
                    }
                }
                UpdateEvent::MountDone(res, orig_path) => {
                    self.spawn_drives_refresh(ctx);
                    match res {
                        Ok(drive_root) => {
                            self.update_status = None;
                            self.load_dir(drive_root, true);
                        }
                        Err(_) => {
                            self.update_status = None;
                            open_with_shell(&orig_path);
                        }
                    }
                }
                UpdateEvent::EjectDone => {
                    self.spawn_drives_refresh(ctx);
                    let p = self.current_path.clone();
                    self.load_dir(p, false);
                }
                UpdateEvent::DrivesUpdated(drives) => {
                    self.drives = drives;
                }
                UpdateEvent::HomeDataLoaded(data) => {
                    self.home_data = data;
                }
                UpdateEvent::FileOpDone {
                    op_name: _,
                    ok,
                    clear_cut_paths,
                    deleted_paths,
                } => {
                    self.active_file_ops = self.active_file_ops.saturating_sub(1);
                    if self.active_file_ops == 0 {
                        self.active_op_label.clear();
                    }
                    if ok {
                        if !clear_cut_paths.is_empty() {
                            let cleared: HashSet<PathBuf> = clear_cut_paths.into_iter().collect();
                            self.clipboard_paths.retain(|p| !cleared.contains(p));
                            if self.clipboard_paths.is_empty() {
                                self.clipboard_cut = false;
                            }
                        }
                        if !deleted_paths.is_empty() {
                            let cur_pos = self.selected_path.as_ref().and_then(|sel| {
                                let entries = self.active_entries();
                                self.filtered_indices.iter().position(|&idx| {
                                    entries.get(idx).map(|e| &e.path == sel).unwrap_or(false)
                                })
                            });
                            let deleted_set: HashSet<PathBuf> = deleted_paths.into_iter().collect();
                            self.all_entries.retain(|e| !deleted_set.contains(&e.path));
                            self.search_results.retain(|e| !deleted_set.contains(&e.path));
                            self.clipboard_paths.retain(|p| !deleted_set.contains(p));
                            if self.clipboard_paths.is_empty() {
                                self.clipboard_cut = false;
                            }
                            self.selected_paths.retain(|p| !deleted_set.contains(p));
                            self.rebuild_filtered_indices();
                            self.rebuild_display_rows();

                            let entries = self.active_entries();
                            if entries.is_empty() {
                                self.selected_path = None;
                                self.selection_anchor = None;
                                self.show_quick_look = false;
                            } else if let Some(pos) = cur_pos {
                                let next_idx = pos.min(entries.len() - 1);
                                let next_p = entries[next_idx].path.clone();
                                self.select_single(next_p);
                            } else {
                                let next_p = entries[0].path.clone();
                                self.select_single(next_p);
                            }
                        }
                        self.silent_refresh();
                        if self.split_enabled {
                            self.swap_split_pane();
                            self.silent_refresh();
                            self.swap_split_pane();
                        }
                        self.recompute_compare_maps();
                    }
                }
            }
        }

        // Upload up to 32 new icon/thumbnail textures per frame so UI stays 120fps
        let mut uploaded = 0;
        while uploaded < 32 {
            match self.icon_rx.try_recv() {
                Ok(IconResp {
                    key,
                    rgba,
                    pdf_info,
                }) => {
                    if let Some((p, count)) = pdf_info {
                        self.pdf_total_pages.insert(p, count);
                    }
                    let img = ColorImage::from_rgba_unmultiplied(
                        [rgba.width, rgba.height],
                        &rgba.pixels,
                    );
                    let tex = ctx.load_texture(&key, img, TextureOptions::LINEAR);
                    self.textures.insert(key, tex);
                    if self.textures.len() > 750 {
                        self.textures.retain(|k, _| {
                            !k.starts_with("prev:")
                        });
                        self.requested_icons.retain(|k| self.textures.contains_key(k));
                    }
                    uploaded += 1;
                }
                Err(_) => break,
            }
        }
    }

    fn mac_icon_key_for_dir(&self, path: &Path) -> &'static str {
        for place in &self.pinned_places {
            if place.path == path {
                return match place.label.as_str() {
                    "Home" => "mac:home",
                    "Desktop" => "mac:desktop",
                    "Downloads" => "mac:downloads",
                    "Documents" => "mac:documents",
                    "Pictures" => "mac:pictures",
                    "Music" => "mac:music",
                    "Videos" => "mac:videos",
                    _ => "mac:folder",
                };
            }
        }
        if path.parent().is_none() || self.drives.iter().any(|d| d.path == path) {
            return "mac:drive";
        }
        "mac:folder"
    }

    fn get_or_request_icon(&mut self, entry: &FileEntry, kind: IconKind) -> Option<&TextureHandle> {
        if entry.is_dir {
            return self.textures.get(self.mac_icon_key_for_dir(&entry.path));
        }

        let is_pdf = entry
            .path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("pdf"))
            .unwrap_or(false);

        let pdf_key;
        let (key, want_thumb, large, thumb_size, pdf_page) = match kind {
            IconKind::Small => (&entry.small_icon_key, false, false, 0, 0),
            IconKind::LargeIcon => (&entry.large_icon_key, false, true, 0, 0),
            IconKind::Thumbnail => (&entry.thumb_key, true, true, 192, 0),
            IconKind::Preview => {
                if is_pdf {
                    pdf_key = format!("prev:{}:p{}", entry.path.display(), self.pdf_page);
                    (&pdf_key, true, true, 512, self.pdf_page)
                } else {
                    (&entry.preview_key, true, true, 512, 0)
                }
            }
        };

        if self.textures.contains_key(key) {
            return self.textures.get(key);
        }
        if self.requested_icons.insert(key.clone()) {
            let _ = self.icon_tx.send(IconReq {
                key: key.clone(),
                path: entry.path.clone(),
                want_thumb,
                large,
                thumb_size,
                pdf_page,
                use_file_attrs: entry.use_file_attrs_for_icon,
            });
        }
        self.textures.get(key)
    }

    fn get_or_request_pdf_page(&mut self, path: &Path, page: u32) -> Option<(egui::TextureId, Vec2)> {
        let key = format!("prev:{}:p{}", path.display(), page);
        if !self.textures.contains_key(&key) && self.requested_icons.insert(key.clone()) {
            let _ = self.icon_tx.send(IconReq {
                key: key.clone(),
                path: path.to_path_buf(),
                want_thumb: true,
                large: true,
                thumb_size: 512,
                pdf_page: page,
                use_file_attrs: false,
            });
        }
        self.textures.get(&key).map(|t| (t.id(), t.size_vec2()))
    }

    fn select_single(&mut self, path: PathBuf) {
        self.selected_paths.clear();
        self.selected_paths.insert(path.clone());
        if self.selected_path.as_ref() != Some(&path) {
            self.pdf_page = 0;
        }
        self.selected_path = Some(path.clone());
        self.selection_anchor = Some(path);
    }

    fn select_all(&mut self) {
        let paths: Vec<PathBuf> = {
            let entries = self.active_entries();
            self.filtered_indices
                .iter()
                .filter_map(|&idx| entries.get(idx).map(|e| e.path.clone()))
                .collect()
        };
        self.selected_paths.clear();
        for p in &paths {
            self.selected_paths.insert(p.clone());
        }
        if let Some(first) = paths.first() {
            if self.selected_path.is_none() {
                self.selected_path = Some(first.clone());
            }
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(first.clone());
            }
        }
    }

    fn select_item_with_modifiers(&mut self, path: &Path, ctrl: bool, shift: bool) {
        if shift {
            let anchor = self
                .selection_anchor
                .clone()
                .or_else(|| self.selected_path.clone())
                .unwrap_or_else(|| path.to_path_buf());
            let range_paths: Option<Vec<PathBuf>> = {
                let entries = self.active_entries();
                let a_pos = self
                    .filtered_indices
                    .iter()
                    .position(|&idx| entries.get(idx).map(|e| e.path == anchor).unwrap_or(false));
                let b_pos = self
                    .filtered_indices
                    .iter()
                    .position(|&idx| entries.get(idx).map(|e| e.path == path).unwrap_or(false));
                if let (Some(a), Some(b)) = (a_pos, b_pos) {
                    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                    Some(
                        (lo..=hi)
                            .filter_map(|pos| entries.get(self.filtered_indices[pos]).map(|e| e.path.clone()))
                            .collect(),
                    )
                } else {
                    None
                }
            };
            if let Some(paths) = range_paths {
                if !ctrl {
                    self.selected_paths.clear();
                }
                for p in paths {
                    self.selected_paths.insert(p);
                }
                self.selected_path = Some(path.to_path_buf());
                self.selection_anchor = Some(anchor);
                return;
            }
        }
        if ctrl {
            if self.selected_paths.contains(path) {
                self.selected_paths.remove(path);
                if self.selected_path.as_deref() == Some(path) {
                    self.selected_path = self.selected_paths.iter().next().cloned();
                }
            } else {
                self.selected_paths.insert(path.to_path_buf());
                self.selected_path = Some(path.to_path_buf());
            }
            self.selection_anchor = Some(path.to_path_buf());
        } else {
            self.select_single(path.to_path_buf());
        }
    }

    fn step_selection(&mut self, delta: isize, extend_range: bool) {
        if self.filtered_indices.is_empty() {
            return;
        }
        let cur_pos = {
            let entries = self.active_entries();
            self.selected_path.as_ref().and_then(|sel| {
                self.filtered_indices
                    .iter()
                    .position(|&idx| entries.get(idx).map(|e| &e.path == sel).unwrap_or(false))
            })
        };
        let len = self.filtered_indices.len();
        let next_pos = match cur_pos {
            Some(p) => {
                let n = p as isize + delta;
                if extend_range {
                    n.clamp(0, (len - 1) as isize) as usize
                } else if n < 0 {
                    let step = delta.unsigned_abs();
                    if step <= 1 {
                        len - 1
                    } else {
                        let col = p % step;
                        let last_row = (len - 1) / step;
                        let cand = last_row * step + col;
                        if cand < len {
                            cand
                        } else if last_row > 0 {
                            (last_row - 1) * step + col
                        } else {
                            len - 1
                        }
                    }
                } else if n >= len as isize {
                    let step = delta.unsigned_abs();
                    if step <= 1 {
                        0
                    } else {
                        (p % step).min(len - 1)
                    }
                } else {
                    n as usize
                }
            }
            None => 0,
        };
        let entry_idx = self.filtered_indices[next_pos];
        let Some(next_path) = self.active_entries().get(entry_idx).map(|e| e.path.clone()) else {
            return;
        };

        if extend_range {
            let anchor = self
                .selection_anchor
                .clone()
                .or_else(|| self.selected_path.clone())
                .unwrap_or_else(|| next_path.clone());
            let range_paths: Vec<PathBuf> = {
                let entries = self.active_entries();
                let a_pos = self
                    .filtered_indices
                    .iter()
                    .position(|&idx| entries.get(idx).map(|e| e.path == anchor).unwrap_or(false))
                    .unwrap_or(next_pos);
                let (lo, hi) = if a_pos <= next_pos {
                    (a_pos, next_pos)
                } else {
                    (next_pos, a_pos)
                };
                (lo..=hi)
                    .filter_map(|pos| entries.get(self.filtered_indices[pos]).map(|e| e.path.clone()))
                    .collect()
            };
            self.selected_paths.clear();
            for p in range_paths {
                self.selected_paths.insert(p);
            }
            self.selected_path = Some(next_path);
            self.selection_anchor = Some(anchor);
            self.scroll_to_selected = true;
        } else {
            self.select_single(next_path);
            self.scroll_to_selected = true;
        }
    }

    fn jump_by_type_ahead(&mut self, typed: &str) {
        let lower = typed.to_lowercase();
        if self.type_ahead_at.elapsed() > Duration::from_millis(900) {
            self.type_ahead_buf.clear();
        }
        self.type_ahead_buf.push_str(&lower);
        self.type_ahead_at = Instant::now();

        let entries = self.active_entries();
        if self.filtered_indices.is_empty() {
            return;
        }

        // First try matching the full accumulated prefix
        let found = self.filtered_indices.iter().find(|&&idx| {
            entries
                .get(idx)
                .map(|e| e.name_lower.starts_with(&self.type_ahead_buf))
                .unwrap_or(false)
        });

        if let Some(&idx) = found {
            if let Some(p) = entries.get(idx).map(|e| e.path.clone()) {
                self.select_single(p);
                self.scroll_to_selected = true;
            }
            return;
        }

        // If user pressed the same single key repeatedly (e.g. "mm"), cycle through matches for that letter
        let single_char = self.type_ahead_buf.chars().next();
        if let Some(ch) = single_char {
            if self.type_ahead_buf.chars().all(|c| c == ch) {
                self.type_ahead_buf = ch.to_string();
                let prefix = self.type_ahead_buf.as_str();
                let entries = self.active_entries();
                let cur_pos = self
                    .selected_path
                    .as_ref()
                    .and_then(|sel| {
                        self.filtered_indices
                            .iter()
                            .position(|&idx| entries.get(idx).map(|e| &e.path == sel).unwrap_or(false))
                    });
                let len = self.filtered_indices.len();
                let start = cur_pos.map(|p| (p + 1) % len).unwrap_or(0);
                for offset in 0..len {
                    let pos = (start + offset) % len;
                    let idx = self.filtered_indices[pos];
                    if let Some(entry) = entries.get(idx) {
                        if entry.name_lower.starts_with(prefix) {
                            let p = entry.path.clone();
                            self.select_single(p);
                            self.scroll_to_selected = true;
                            return;
                        }
                    }
                }
            }
        }
    }

    fn get_or_load_text_preview(&mut self, path: &Path) -> Option<String> {
        if !is_text_editable(path) {
            return None;
        }
        if let Some(cached) = self.text_preview_cache.get(path) {
            return Some(cached.clone());
        }
        if let Ok(bytes) = std::fs::read(path) {
            let slice = &bytes[..bytes.len().min(16 * 1024)];
            let mut text = String::from_utf8_lossy(slice).into_owned();
            if bytes.len() > 16 * 1024 {
                text.push_str("\n\n... (truncated at 16 KB)");
            }
            self.text_preview_cache.insert(path.to_path_buf(), text.clone());
            return Some(text);
        }
        None
    }

    fn ensure_text_edit_loaded(&mut self, path: &Path) {
        if self.ql_edit_path.as_ref() != Some(&path.to_path_buf()) {
            let txt = std::fs::read(path)
                .map(|b| {
                    let slice = &b[..b.len().min(512 * 1024)];
                    String::from_utf8_lossy(slice).into_owned()
                })
                .unwrap_or_default();
            self.ql_edit_path = Some(path.to_path_buf());
            self.ql_edit_buf = txt;
            self.ql_edit_dirty = false;
            self.ql_saved_notice = None;
        }
    }

    fn save_text_edit(&mut self, path: &Path) {
        if std::fs::write(path, self.ql_edit_buf.as_bytes()).is_ok() {
            self.ql_edit_dirty = false;
            self.ql_saved_notice = Some(Instant::now());
            self.text_preview_cache
                .insert(path.to_path_buf(), self.ql_edit_buf.clone());
        }
    }

    fn get_sidebar_icon(&self, path: &Path) -> Option<&TextureHandle> {
        self.textures.get(self.mac_icon_key_for_dir(path))
    }

    fn create_new_folder(&mut self) {
        let mut idx = 1;
        loop {
            let name = if idx == 1 {
                "New folder".to_string()
            } else {
                format!("New folder ({idx})")
            };
            let candidate = self.current_path.join(&name);
            if !candidate.exists() {
                if std::fs::create_dir(&candidate).is_ok() {
                    self.refresh();
                    self.renaming_path = Some(candidate);
                    self.rename_buf = name;
                    self.focus_rename = true;
                }
                break;
            }
            idx += 1;
        }
    }

    fn create_new_text_file(&mut self) {
        let mut idx = 1;
        loop {
            let name = if idx == 1 {
                "New Document.txt".to_string()
            } else {
                format!("New Document ({idx}).txt")
            };
            let candidate = self.current_path.join(&name);
            if !candidate.exists() {
                if std::fs::write(&candidate, "").is_ok() {
                    self.refresh();
                    self.renaming_path = Some(candidate);
                    self.rename_buf = name;
                    self.focus_rename = true;
                }
                break;
            }
            idx += 1;
        }
    }

    fn commit_rename(&mut self) {
        if let Some(old_path) = self.renaming_path.take() {
            let new_name = self.rename_buf.trim();
            if !new_name.is_empty() {
                if let Some(parent) = old_path.parent() {
                    let new_path = parent.join(new_name);
                    if new_path != old_path && std::fs::rename(&old_path, &new_path).is_ok() {
                        self.select_single(new_path);
                        self.refresh();
                    }
                }
            }
        }
    }

    fn current_target_paths(&self) -> Vec<PathBuf> {
        if !self.selected_paths.is_empty() {
            self.selected_paths.iter().cloned().collect()
        } else if let Some(sel) = &self.selected_path {
            vec![sel.clone()]
        } else {
            Vec::new()
        }
    }

    fn paste_clipboard(&mut self, ctx: &egui::Context) {
        let (paths, is_cut) = if let Some((sys_paths, sys_cut)) = get_clipboard_files() {
            (sys_paths, sys_cut)
        } else if !self.clipboard_paths.is_empty() {
            (self.clipboard_paths.clone(), self.clipboard_cut)
        } else {
            return;
        };

        let dst = self.current_path.clone();
        self.start_file_transfer(ctx, paths, dst, !is_cut, is_cut);
    }

    fn delete_selected_and_advance(&mut self, ctx: &egui::Context, permanent: bool) {
        let targets: Vec<PathBuf> = if !self.selected_paths.is_empty() && !self.show_quick_look {
            self.selected_paths.iter().cloned().collect()
        } else if let Some(sel) = self.selected_path.clone() {
            vec![sel]
        } else {
            return;
        };

        let op_name = if permanent {
            format!("Menghapus permanen {} item...", targets.len())
        } else {
            format!("Memindahkan {} item ke Recycle Bin...", targets.len())
        };
        self.active_file_ops += 1;
        self.active_op_label = op_name.clone();
        let tx = self.update_tx.clone();
        let ctx_c = ctx.clone();
        std::thread::spawn(move || {
            let ok = if permanent {
                permanently_delete_many(&targets)
            } else {
                move_many_to_recycle_bin(&targets)
            };
            let _ = tx.send(UpdateEvent::FileOpDone {
                op_name,
                ok,
                clear_cut_paths: Vec::new(),
                deleted_paths: if ok { targets } else { Vec::new() },
            });
            ctx_c.request_repaint();
        });
    }

    fn move_paths_to_trash_async(&mut self, ctx: &egui::Context, targets: Vec<PathBuf>) {
        if targets.is_empty() {
            return;
        }
        let op_name = format!("Memindahkan {} item ke Recycle Bin...", targets.len());
        self.active_file_ops += 1;
        self.active_op_label = op_name.clone();
        let tx = self.update_tx.clone();
        let ctx_c = ctx.clone();
        std::thread::spawn(move || {
            let ok = move_many_to_recycle_bin(&targets);
            let _ = tx.send(UpdateEvent::FileOpDone {
                op_name,
                ok,
                clear_cut_paths: Vec::new(),
                deleted_paths: if ok { targets } else { Vec::new() },
            });
            ctx_c.request_repaint();
        });
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let zoom_delta = ctx.input(|i| i.zoom_delta());
        if (zoom_delta - 1.0).abs() > 0.001 {
            if self.view_mode == ViewMode::Thumbnails && self.zoom_scale > 1.02 && zoom_delta < 1.0
            {
                self.zoom_scale = (self.zoom_scale * zoom_delta).max(1.0);
                self.pinch_accum = 1.0;
            } else if self.view_mode == ViewMode::Thumbnails && zoom_delta > 1.0 && self.pinch_accum >= 1.18
            {
                self.zoom_scale = (self.zoom_scale * zoom_delta).clamp(1.0, 1.85);
            } else {
                self.pinch_accum = (self.pinch_accum * zoom_delta).clamp(0.5, 2.0);
                let mut changed_mode = false;
                if self.pinch_accum >= 1.18 {
                    self.view_mode = match self.view_mode {
                        ViewMode::Details => {
                            changed_mode = true;
                            ViewMode::Tiles
                        }
                        ViewMode::Tiles => {
                            changed_mode = true;
                            ViewMode::Icons
                        }
                        ViewMode::Icons => {
                            changed_mode = true;
                            ViewMode::Thumbnails
                        }
                        ViewMode::Thumbnails => {
                            self.zoom_scale = (self.zoom_scale * 1.12).clamp(1.0, 1.85);
                            ViewMode::Thumbnails
                        }
                    };
                    self.pinch_accum = 1.0;
                } else if self.pinch_accum <= 0.85 {
                    self.view_mode = match self.view_mode {
                        ViewMode::Thumbnails => {
                            changed_mode = true;
                            self.zoom_scale = 1.0;
                            ViewMode::Icons
                        }
                        ViewMode::Icons => {
                            changed_mode = true;
                            ViewMode::Tiles
                        }
                        ViewMode::Tiles => {
                            changed_mode = true;
                            ViewMode::Details
                        }
                        ViewMode::Details => ViewMode::Details,
                    };
                    self.pinch_accum = 1.0;
                }
                if changed_mode {
                    self.save_current_folder_pref();
                }
            }
        }

        let input = ctx.input(|i| i.clone());
        if input.modifiers.ctrl && input.key_pressed(Key::Num0) {
            self.zoom_scale = 1.0;
            self.pinch_accum = 1.0;
        }

        if input.modifiers.alt && input.key_pressed(Key::ArrowLeft) {
            self.navigate_back();
        }
        if input.modifiers.alt && input.key_pressed(Key::ArrowRight) {
            self.navigate_forward();
        }
        if input.modifiers.alt && input.key_pressed(Key::ArrowUp) {
            self.navigate_up();
        }
        if input.key_pressed(Key::F5) {
            self.refresh();
        }
        if (input.modifiers.ctrl && input.key_pressed(Key::L))
            || (input.modifiers.alt && input.key_pressed(Key::D))
        {
            self.focus_address = true;
        }
        if input.modifiers.ctrl && input.key_pressed(Key::F) {
            self.focus_search = true;
        }
        if input.modifiers.ctrl && input.key_pressed(Key::T) && !ctx.wants_keyboard_input() {
            self.open_new_tab(self.current_path.clone());
        }
        if input.modifiers.ctrl && input.key_pressed(Key::W) && !ctx.wants_keyboard_input() {
            self.close_tab(self.active_tab);
        }
        if input.modifiers.ctrl && input.key_pressed(Key::Backslash) && !ctx.wants_keyboard_input() {
            self.toggle_split();
        }
        if input.modifiers == (Modifiers::CTRL | Modifiers::SHIFT) && input.key_pressed(Key::N) {
            self.create_new_folder();
        }
        let ctrl_down = is_vk_down(0x11); // VK_CONTROL
        let shift_down = is_vk_down(0x10); // VK_SHIFT
        let del_down = is_vk_down(0x2E); // VK_DELETE
        let shift_del_edge = shift_down && del_down && !self.was_del_down;
        self.was_del_down = del_down;

        let mut do_copy = false;
        let mut do_cut = false;
        let mut do_paste = false;
        if !ctx.wants_keyboard_input() {
            for ev in &input.events {
                match ev {
                    egui::Event::Copy => do_copy = true,
                    // egui-winit maps Shift+Delete to Event::Cut on Windows; only treat as Cut when Shift/Delete aren't held
                    egui::Event::Cut if !shift_down && !del_down => do_cut = true,
                    egui::Event::Paste(_) => do_paste = true,
                    _ => {}
                }
            }
        }
        if input.modifiers == (Modifiers::CTRL | Modifiers::SHIFT) && input.key_pressed(Key::C) {
            if let Some(sel) = &self.selected_path {
                ctx.copy_text(sel.display().to_string());
            }
        } else if (do_copy || (input.modifiers.ctrl && input.key_pressed(Key::C)))
            && !ctx.wants_keyboard_input()
        {
            let paths = self.current_target_paths();
            if !paths.is_empty() {
                set_clipboard_files(&paths, false);
                self.clipboard_paths = paths;
                self.clipboard_cut = false;
            }
        }
        if (do_cut || (input.modifiers.ctrl && input.key_pressed(Key::X)))
            && !ctx.wants_keyboard_input()
        {
            let paths = self.current_target_paths();
            if !paths.is_empty() {
                set_clipboard_files(&paths, true);
                self.clipboard_paths = paths;
                self.clipboard_cut = true;
            }
        }
        let v_down = is_vk_down(0x56); // VK_V
        let ctrl_v_edge = ctrl_down && !shift_down && v_down && !self.was_ctrl_v_down;
        self.was_ctrl_v_down = ctrl_down && v_down;

        if (do_paste || ctrl_v_edge || (input.modifiers.ctrl && input.key_pressed(Key::V)))
            && input.focused
            && !ctx.wants_keyboard_input()
        {
            self.paste_clipboard(ctx);
        }
        if input.modifiers.alt && input.key_pressed(Key::Enter) && self.renaming_path.is_none() {
            if let Some(sel) = &self.selected_path {
                show_properties_dialog(sel);
            }
        }
        if input.key_pressed(Key::F2) && self.renaming_path.is_none() {
            if let Some(sel) = self.selected_path.clone() {
                let fname = sel
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.renaming_path = Some(sel);
                self.rename_buf = fname;
                self.focus_rename = true;
            }
        }
        if input.focused && self.renaming_path.is_none() && !ctx.wants_keyboard_input() {
            if shift_del_edge {
                self.delete_selected_and_advance(ctx, true);
            } else if !shift_down && input.key_pressed(Key::Delete) {
                self.delete_selected_and_advance(ctx, false);
            }
        }
        if input.key_pressed(Key::Backspace)
            && self.renaming_path.is_none()
            && !ctx.wants_keyboard_input()
        {
            if self.show_quick_look {
                self.show_quick_look = false;
            } else if self.history_idx > 0 {
                self.navigate_back();
            } else {
                self.navigate_up();
            }
        }
        if self.show_quick_look {
            if input.key_pressed(Key::Escape)
                || (input.key_pressed(Key::Space) && !ctx.wants_keyboard_input())
            {
                self.show_quick_look = false;
            } else if !ctx.wants_keyboard_input() {
                if input.key_pressed(Key::ArrowLeft) || input.key_pressed(Key::ArrowUp) {
                    self.step_selection(-1, false);
                } else if input.key_pressed(Key::ArrowRight) || input.key_pressed(Key::ArrowDown) {
                    self.step_selection(1, false);
                }
            }
        } else if self.renaming_path.is_none() && !ctx.wants_keyboard_input() {
            let shift = input.modifiers.shift;
            if input.modifiers.ctrl && input.key_pressed(Key::A) {
                self.select_all();
            } else if input.key_pressed(Key::Space) && self.selected_path.is_some() {
                self.show_quick_look = true;
            } else if input.key_pressed(Key::ArrowDown) {
                let cols = if self.view_mode == ViewMode::Details {
                    1
                } else {
                    self.last_grid_cols.max(1) as isize
                };
                self.step_selection(cols, shift);
            } else if input.key_pressed(Key::ArrowUp) {
                let cols = if self.view_mode == ViewMode::Details {
                    1
                } else {
                    self.last_grid_cols.max(1) as isize
                };
                self.step_selection(-cols, shift);
            } else if input.key_pressed(Key::ArrowRight) && self.view_mode != ViewMode::Details {
                self.step_selection(1, shift);
            } else if input.key_pressed(Key::ArrowLeft) && self.view_mode != ViewMode::Details {
                self.step_selection(-1, shift);
            } else if input.key_pressed(Key::Enter) {
                if let Some(sel) = self.selected_path.clone() {
                    if sel.is_dir() {
                        self.load_dir(sel, true);
                    } else {
                        self.open_file(ctx, sel);
                    }
                }
            } else if !input.modifiers.ctrl && !input.modifiers.alt {
                let mut typed = String::new();
                for ev in &input.events {
                    if let egui::Event::Text(t) = ev {
                        if !t.trim().is_empty() {
                            typed.push_str(t);
                        }
                    }
                }
                if !typed.is_empty() {
                    self.jump_by_type_ahead(&typed);
                }
            }
        }
    }

    fn render_top_bar(&mut self, ctx: &egui::Context) {
        let th = self.theme();
        let on_home = is_home_path(&self.current_path) && !self.is_searching();
        let pill_bg = if th.light {
            Color32::from_rgba_unmultiplied(232, 237, 244, 232)
        } else {
            Color32::from_rgba_unmultiplied(44, 46, 54, 240)
        };
        let pill_stroke = if th.light {
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(203, 213, 225, 195))
        } else {
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 22))
        };
        let active_pill_bg = if th.light {
            Color32::WHITE
        } else {
            Color32::from_rgb(76, 79, 92)
        };
        let hairline = if th.light {
            Color32::from_rgba_unmultiplied(203, 213, 225, 165)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 18)
        };
        let current_title = if is_home_path(&self.current_path) {
            "Home".to_string()
        } else if self.current_path.parent().is_none() {
            self.drives
                .iter()
                .find(|d| d.path == self.current_path)
                .map(|d| d.label.clone())
                .unwrap_or_else(|| self.current_path.display().to_string())
        } else {
            self.current_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| self.current_path.display().to_string())
        };

        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::none()
                    .fill(th.top_bar_fill)
                    .inner_margin(egui::Margin {
                        left: 14.0,
                        right: 14.0,
                        top: 8.0,
                        bottom: 6.0,
                    })
                    .stroke(Stroke::new(1.0_f32, th.top_bar_stroke)),
            )
            .show(ctx, |ui| {
                // ROW 1: Uniform 30px capsule pills + Title + Window Controls on the FAR RIGHT
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), 32.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let can_back = self.history_idx > 0;
                        let can_fwd = self.history_idx + 1 < self.history.len();
                        let can_up = !on_home && self.current_path.parent().is_some();

                        // Left Navigation Capsule (< > ↑)
                        egui::Frame::none()
                            .fill(pill_bg)
                            .stroke(pill_stroke)
                            .rounding(Rounding::same(15.0))
                            .inner_margin(egui::Margin::symmetric(5.0, 2.0))
                            .show(ui, |ui| {
                                ui.with_layout(
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;
                                        if pill_vector_btn(
                                            ui,
                                            Vec2::new(24.0, 24.0),
                                            false,
                                            can_back,
                                            active_pill_bg,
                                            &th,
                                            |p, r, c| {
                                                let st = Stroke::new(1.6_f32, c);
                                                let cx = r.center().x;
                                                let cy = r.center().y;
                                                p.line_segment([egui::pos2(cx + 2.5, cy - 4.5), egui::pos2(cx - 2.5, cy)], st);
                                                p.line_segment([egui::pos2(cx - 2.5, cy), egui::pos2(cx + 2.5, cy + 4.5)], st);
                                            },
                                        )
                                        .on_hover_text("Back (Alt+Left)")
                                        .clicked()
                                        {
                                            self.navigate_back();
                                        }
                                        if pill_vector_btn(
                                            ui,
                                            Vec2::new(24.0, 24.0),
                                            false,
                                            can_fwd,
                                            active_pill_bg,
                                            &th,
                                            |p, r, c| {
                                                let st = Stroke::new(1.6_f32, c);
                                                let cx = r.center().x;
                                                let cy = r.center().y;
                                                p.line_segment([egui::pos2(cx - 2.5, cy - 4.5), egui::pos2(cx + 2.5, cy)], st);
                                                p.line_segment([egui::pos2(cx + 2.5, cy), egui::pos2(cx - 2.5, cy + 4.5)], st);
                                            },
                                        )
                                        .on_hover_text("Forward (Alt+Right)")
                                        .clicked()
                                        {
                                            self.navigate_forward();
                                        }
                                        if can_up {
                                            if pill_vector_btn(
                                                ui,
                                                Vec2::new(24.0, 24.0),
                                                false,
                                                true,
                                                active_pill_bg,
                                                &th,
                                                |p, r, c| {
                                                    let st = Stroke::new(1.5_f32, c);
                                                    let cx = r.center().x;
                                                    let cy = r.center().y;
                                                    p.line_segment([egui::pos2(cx, cy + 4.5), egui::pos2(cx, cy - 4.5)], st);
                                                    p.line_segment([egui::pos2(cx - 3.5, cy - 1.0), egui::pos2(cx, cy - 4.5)], st);
                                                    p.line_segment([egui::pos2(cx + 3.5, cy - 1.0), egui::pos2(cx, cy - 4.5)], st);
                                                },
                                            )
                                            .on_hover_text("Up (Alt+Up)")
                                            .clicked()
                                            {
                                                self.navigate_up();
                                            }
                                        }
                                    },
                                );
                            });

                        // Bold Current Folder Title
                        ui.label(
                            RichText::new(truncate_chars(&current_title, 26))
                                .size(15.5)
                                .strong()
                                .color(th.text_primary),
                        );

                        // Right-aligned capsule controls + window buttons on FAR RIGHT
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;

                            // Window controls on FAR RIGHT (Close, Maximize, Minimize)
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

                            ui.add_space(4.0);

                            // Theme toggle circle (30x30)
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

                            // Clear Preview & Insights capsule button (icon + "Preview" label)
                            let prev_fill = if self.show_preview_pane {
                                Color32::from_rgb(76, 118, 244)
                            } else {
                                pill_bg
                            };
                            let (pr, presp) =
                                ui.allocate_exact_size(Vec2::new(82.0, 30.0), Sense::click());
                            let presp = presp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            ui.painter().rect_filled(
                                pr,
                                Rounding::same(15.0),
                                if presp.hovered() && !self.show_preview_pane {
                                    active_pill_bg
                                } else {
                                    prev_fill
                                },
                            );
                            if !self.show_preview_pane {
                                ui.painter().rect_stroke(pr, Rounding::same(15.0), pill_stroke);
                            }
                            let pic_col = if self.show_preview_pane {
                                Color32::WHITE
                            } else {
                                th.text_primary
                            };
                            let pr_in = egui::Rect::from_center_size(
                                egui::pos2(pr.left() + 17.0, pr.center().y),
                                Vec2::new(13.0, 10.5),
                            );
                            ui.painter().rect_stroke(
                                pr_in,
                                Rounding::same(2.0),
                                Stroke::new(1.3_f32, pic_col),
                            );
                            ui.painter().line_segment(
                                [
                                    egui::pos2(pr_in.right() - 4.5, pr_in.top()),
                                    egui::pos2(pr_in.right() - 4.5, pr_in.bottom()),
                                ],
                                Stroke::new(1.3_f32, pic_col),
                            );
                            ui.painter().text(
                                egui::pos2(pr.left() + 29.0, pr.center().y),
                                egui::Align2::LEFT_CENTER,
                                "Preview",
                                egui::FontId::proportional(12.0),
                                pic_col,
                            );
                            if presp
                                .on_hover_text("Toggle Preview & Folder Insights (Space untuk Quick Look)")
                                .clicked()
                            {
                                self.show_preview_pane = !self.show_preview_pane;
                            }

                            // Update badge if available
                            if let Some(upd) = &self.available_update {
                                let btn = egui::Button::new(
                                    RichText::new(format!("⬇ v{}", upd.version))
                                        .size(11.5)
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(29, 112, 236))
                                .min_size(Vec2::new(54.0, 28.0))
                                .rounding(Rounding::same(14.0));
                                if ui
                                    .add(btn)
                                    .on_hover_text("Update baru tersedia — klik untuk memperbarui")
                                    .clicked()
                                {
                                    self.show_update_modal = true;
                                }
                            }

                            // View & Split Capsule (List | Grid | Split | More ...)
                            egui::Frame::none()
                                .fill(pill_bg)
                                .stroke(pill_stroke)
                                .rounding(Rounding::same(15.0))
                                .inner_margin(egui::Margin::symmetric(5.0, 2.0))
                                .show(ui, |ui| {
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 2.0;
                                            if !on_home {
                                                // Details / List icon
                                                let list_act = self.group_by != GroupBy::Type
                                                    && self.view_mode == ViewMode::Details;
                                                if pill_vector_btn(
                                                    ui,
                                                    Vec2::new(26.0, 24.0),
                                                    list_act,
                                                    true,
                                                    active_pill_bg,
                                                    &th,
                                                    |p, r, c| {
                                                        let st = Stroke::new(1.4_f32, c);
                                                        let cx = r.center().x;
                                                        let cy = r.center().y;
                                                        for dy in [-4.0_f32, 0.0, 4.0] {
                                                            p.circle_filled(egui::pos2(cx - 5.5, cy + dy), 1.0, c);
                                                            p.line_segment(
                                                                [egui::pos2(cx - 2.5, cy + dy), egui::pos2(cx + 6.0, cy + dy)],
                                                                st,
                                                            );
                                                        }
                                                    },
                                                )
                                                .on_hover_text("Details")
                                                .clicked()
                                                {
                                                    self.view_mode = ViewMode::Details;
                                                    if self.group_by == GroupBy::Type {
                                                        self.group_by = GroupBy::None;
                                                        self.active_kind_filter = None;
                                                        self.rebuild_display_rows();
                                                    }
                                                    self.save_current_folder_pref();
                                                }

                                                // Grid / Thumbnails icon (2x2 squares)
                                                let grid_act = self.group_by != GroupBy::Type
                                                    && matches!(self.view_mode, ViewMode::Thumbnails | ViewMode::Icons);
                                                if pill_vector_btn(
                                                    ui,
                                                    Vec2::new(26.0, 24.0),
                                                    grid_act,
                                                    true,
                                                    active_pill_bg,
                                                    &th,
                                                    |p, r, c| {
                                                        let st = Stroke::new(1.3_f32, c);
                                                        let cx = r.center().x;
                                                        let cy = r.center().y;
                                                        for dx in [-3.2_f32, 3.2] {
                                                            for dy in [-3.2_f32, 3.2] {
                                                                p.rect_stroke(
                                                                    egui::Rect::from_center_size(
                                                                        egui::pos2(cx + dx, cy + dy),
                                                                        Vec2::splat(4.4),
                                                                    ),
                                                                    Rounding::same(1.0),
                                                                    st,
                                                                );
                                                            }
                                                        }
                                                    },
                                                )
                                                .on_hover_text("Thumbnails / Grid")
                                                .clicked()
                                                {
                                                    self.view_mode = ViewMode::Thumbnails;
                                                    if self.group_by == GroupBy::Type {
                                                        self.group_by = GroupBy::None;
                                                        self.active_kind_filter = None;
                                                        self.rebuild_display_rows();
                                                    }
                                                    self.save_current_folder_pref();
                                                }

                                                // Split View icon (columns)
                                                if pill_vector_btn(
                                                    ui,
                                                    Vec2::new(26.0, 24.0),
                                                    self.split_enabled,
                                                    true,
                                                    Color32::from_rgb(76, 118, 244),
                                                    &th,
                                                    |p, r, c| {
                                                        let col = if self.split_enabled { Color32::WHITE } else { c };
                                                        let st = Stroke::new(1.3_f32, col);
                                                        let box_r = egui::Rect::from_center_size(r.center(), Vec2::new(12.5, 10.5));
                                                        p.rect_stroke(box_r, Rounding::same(2.0), st);
                                                        p.line_segment(
                                                            [egui::pos2(box_r.center().x, box_r.top()), egui::pos2(box_r.center().x, box_r.bottom())],
                                                            st,
                                                        );
                                                    },
                                                )
                                                .on_hover_text("Split View 2 Folder (Ctrl+\\)")
                                                .clicked()
                                                {
                                                    self.toggle_split();
                                                }

                                                if self.split_enabled {
                                                    if pill_vector_btn(
                                                        ui,
                                                        Vec2::new(24.0, 24.0),
                                                        self.compare_enabled,
                                                        true,
                                                        Color32::from_rgb(122, 108, 246),
                                                        &th,
                                                        |p, r, c| {
                                                            let col = if self.compare_enabled { Color32::WHITE } else { c };
                                                            p.text(r.center(), egui::Align2::CENTER_CENTER, "⚖", egui::FontId::proportional(11.5), col);
                                                        },
                                                    )
                                                    .on_hover_text("Bandingkan perbedaan 2 folder")
                                                    .clicked()
                                                    {
                                                        self.compare_enabled = !self.compare_enabled;
                                                        self.recompute_compare_maps();
                                                    }
                                                }
                                            }

                                            ui.menu_button(
                                                RichText::new("⋯").size(13.0).color(th.text_secondary),
                                                |ui| {
                                                    for (m, label) in [
                                                        (ViewMode::Details, "Details"),
                                                        (ViewMode::Tiles, "Tiles"),
                                                        (ViewMode::Icons, "Icons"),
                                                        (ViewMode::Thumbnails, "Thumbnails"),
                                                    ] {
                                                        if ui
                                                            .selectable_label(self.view_mode == m, label)
                                                            .clicked()
                                                        {
                                                            self.view_mode = m;
                                                            self.save_current_folder_pref();
                                                            ui.close_menu();
                                                        }
                                                    }
                                                    ui.separator();
                                                    if ui
                                                        .checkbox(
                                                            &mut self.show_hidden,
                                                            "Show hidden items",
                                                        )
                                                        .changed()
                                                    {
                                                        self.rebuild_filtered_indices();
                                                        self.rebuild_display_rows();
                                                    }
                                                    let mut want_win_e = self.win_e_enabled;
                                                    if ui
                                                        .checkbox(
                                                            &mut want_win_e,
                                                            "Default Explorer (Win + E & Browser)",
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
                                                            self.update_status = Some((
                                                                "Mengecek update...".to_string(),
                                                                Instant::now(),
                                                            ));
                                                            let tx = self.update_tx.clone();
                                                            let upd_ctx = ui.ctx().clone();
                                                            std::thread::spawn(move || {
                                                                let res = check_for_github_update(
                                                                    APP_VERSION,
                                                                );
                                                                let _ = tx.send(
                                                                    UpdateEvent::CheckDone(
                                                                        res, true,
                                                                    ),
                                                                );
                                                                upd_ctx.request_repaint();
                                                            });
                                                        }
                                                        ui.close_menu();
                                                    }
                                                },
                                            );
                                        },
                                    );
                                });

                            // Segmented Grouping Capsule: None | Kind | Date
                            if !on_home {
                                egui::Frame::none()
                                    .fill(pill_bg)
                                    .stroke(pill_stroke)
                                    .rounding(Rounding::same(15.0))
                                    .inner_margin(egui::Margin::symmetric(4.0, 2.0))
                                    .show(ui, |ui| {
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                for (g, label, tip) in [
                                                    (GroupBy::None, "None", "Tanpa pengelompokan"),
                                                    (
                                                        GroupBy::Type,
                                                        "Kind",
                                                        "Kelompokkan per jenis file (folder warna virtual)",
                                                    ),
                                                    (
                                                        GroupBy::DateModified,
                                                        "Date",
                                                        "Kelompokkan berdasarkan tanggal",
                                                    ),
                                                ] {
                                                    let is_active = self.group_by == g;
                                                    let btn = egui::Button::new(
                                                        RichText::new(label)
                                                            .size(12.0)
                                                            .strong()
                                                            .color(if is_active {
                                                                th.text_primary
                                                            } else {
                                                                th.text_secondary
                                                            }),
                                                    )
                                                    .fill(if is_active {
                                                        active_pill_bg
                                                    } else {
                                                        Color32::TRANSPARENT
                                                    })
                                                    .stroke(Stroke::NONE)
                                                    .min_size(Vec2::new(42.0, 24.0))
                                                    .rounding(Rounding::same(12.0));
                                                    if ui.add(btn).on_hover_text(tip).clicked() {
                                                        self.group_by = g;
                                                        self.active_kind_filter = None;
                                                        self.collapsed_groups.clear();
                                                        self.save_current_folder_pref();
                                                        self.rebuild_display_rows();
                                                    }
                                                }
                                            },
                                        );
                                    });

                                // Create Capsule: [New Folder | New File | Refresh] with crisp vector icons
                                egui::Frame::none()
                                    .fill(pill_bg)
                                    .stroke(pill_stroke)
                                    .rounding(Rounding::same(15.0))
                                    .inner_margin(egui::Margin::symmetric(5.0, 2.0))
                                    .show(ui, |ui| {
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                // New Folder vector icon
                                                if pill_vector_btn(
                                                    ui,
                                                    Vec2::new(26.0, 24.0),
                                                    false,
                                                    true,
                                                    active_pill_bg,
                                                    &th,
                                                    |p, r, c| {
                                                        let st = Stroke::new(1.35_f32, c);
                                                        let fr = egui::Rect::from_center_size(
                                                            egui::pos2(r.center().x, r.center().y + 1.0),
                                                            Vec2::new(14.0, 10.5),
                                                        );
                                                        p.rect_stroke(fr, Rounding::same(2.0), st);
                                                        p.line_segment(
                                                            [
                                                                egui::pos2(fr.left() + 1.0, fr.top() - 2.0),
                                                                egui::pos2(fr.left() + 6.0, fr.top() - 2.0),
                                                            ],
                                                            st,
                                                        );
                                                        // '+' inside folder
                                                        let pc = fr.center();
                                                        p.line_segment([egui::pos2(pc.x - 2.5, pc.y), egui::pos2(pc.x + 2.5, pc.y)], st);
                                                        p.line_segment([egui::pos2(pc.x, pc.y - 2.5), egui::pos2(pc.x, pc.y + 2.5)], st);
                                                    },
                                                )
                                                .on_hover_text("Buat Folder Baru (Ctrl+Shift+N)")
                                                .clicked()
                                                {
                                                    self.create_new_folder();
                                                }

                                                // New File vector icon
                                                if pill_vector_btn(
                                                    ui,
                                                    Vec2::new(26.0, 24.0),
                                                    false,
                                                    true,
                                                    active_pill_bg,
                                                    &th,
                                                    |p, r, c| {
                                                        let st = Stroke::new(1.35_f32, c);
                                                        let dr = egui::Rect::from_center_size(r.center(), Vec2::new(11.0, 13.5));
                                                        p.rect_stroke(dr, Rounding::same(2.0), st);
                                                        let pc = egui::pos2(dr.center().x, dr.center().y + 1.0);
                                                        p.line_segment([egui::pos2(pc.x - 2.3, pc.y), egui::pos2(pc.x + 2.3, pc.y)], st);
                                                        p.line_segment([egui::pos2(pc.x, pc.y - 2.3), egui::pos2(pc.x, pc.y + 2.3)], st);
                                                    },
                                                )
                                                .on_hover_text("Buat File Teks Baru")
                                                .clicked()
                                                {
                                                    self.create_new_text_file();
                                                }

                                                // Refresh vector icon
                                                if pill_vector_btn(
                                                    ui,
                                                    Vec2::new(24.0, 24.0),
                                                    false,
                                                    true,
                                                    active_pill_bg,
                                                    &th,
                                                    |p, r, c| {
                                                        let st = Stroke::new(1.35_f32, c);
                                                        p.circle_stroke(r.center(), 4.8, st);
                                                        let top = egui::pos2(r.center().x + 3.5, r.center().y - 3.5);
                                                        p.line_segment([top, egui::pos2(top.x, top.y - 3.0)], st);
                                                        p.line_segment([top, egui::pos2(top.x - 3.0, top.y)], st);
                                                    },
                                                )
                                                .on_hover_text("Refresh (F5)")
                                                .clicked()
                                                {
                                                    self.spawn_drives_refresh(ctx);
                                                    self.refresh();
                                                }
                                            },
                                        );
                                    });
                            } else if pill_vector_btn(
                                ui,
                                Vec2::new(30.0, 30.0),
                                false,
                                true,
                                pill_bg,
                                &th,
                                |p, r, c| {
                                    let st = Stroke::new(1.4_f32, c);
                                    p.circle_stroke(r.center(), 5.0, st);
                                    let top = egui::pos2(r.center().x + 3.5, r.center().y - 3.5);
                                    p.line_segment([top, egui::pos2(top.x, top.y - 3.0)], st);
                                    p.line_segment([top, egui::pos2(top.x - 3.0, top.y)], st);
                                },
                            )
                            .on_hover_text("Refresh Home (F5)")
                            .clicked()
                            {
                                self.spawn_drives_refresh(ctx);
                                self.spawn_home_data_refresh(ctx);
                            }

                            // Draggable spacer between Title and pills
                            let drag_w = ui.available_width().max(12.0);
                            let (_drag_rect, drag_resp) = ui.allocate_exact_size(
                                Vec2::new(drag_w, 28.0),
                                Sense::click_and_drag(),
                            );
                            if drag_resp.drag_started() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                            }
                            if drag_resp.double_clicked() {
                                toggle_maximize_active_window();
                            }
                        });
                    },
                );

                // Subtle hairline divider between Row 1 and Row 2
                let (d1, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 7.0), Sense::hover());
                ui.painter().line_segment(
                    [egui::pos2(d1.left(), d1.center().y), egui::pos2(d1.right(), d1.center().y)],
                    Stroke::new(1.0_f32, hairline),
                );

                // ROW 2: Tab Strip (Color-tinted active tab + clean borderless inactive tabs + '+' + Workspace)
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), 28.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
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
                            } else {
                                tab_path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| tab_path.display().to_string())
                            };
                            let (f_back, f_front, _) = if is_home_path(tab_path) {
                                (Color32::from_rgb(82, 74, 214), Color32::from_rgb(112, 102, 245), FolderIconKind::Folder)
                            } else {
                                folder_style_for_name(&title)
                            };
                            let (fill, stroke) = if is_cur {
                                let tint_bg = if th.light {
                                    Color32::from_rgba_unmultiplied(f_front.r(), f_front.g(), f_front.b(), 36)
                                } else {
                                    Color32::from_rgba_unmultiplied(f_back.r(), f_back.g(), f_back.b(), 88)
                                };
                                let tint_border = Color32::from_rgba_unmultiplied(
                                    f_front.r(),
                                    f_front.g(),
                                    f_front.b(),
                                    if th.light { 165 } else { 195 },
                                );
                                (tint_bg, Stroke::new(1.1_f32, tint_border))
                            } else {
                                (Color32::TRANSPARENT, Stroke::NONE)
                            };

                            let mut close_hovered = false;
                            let frame_resp = egui::Frame::none()
                                .fill(fill)
                                .stroke(stroke)
                                .rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(9.0, 4.0))
                                .show(ui, |ui| {
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let (fr, _) = ui.allocate_exact_size(
                                                Vec2::new(15.0, 12.0),
                                                Sense::hover(),
                                            );
                                            draw_mini_folder_icon(ui.painter(), fr, f_back, f_front);
                                            let lbl = ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new(truncate_chars(&title, 18))
                                                            .size(12.0)
                                                            .strong()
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
                                            if tab_count > 1 && is_cur {
                                                let (crect, cresp) = ui.allocate_exact_size(
                                                    Vec2::splat(14.0),
                                                    Sense::click(),
                                                );
                                                let cresp = cresp.on_hover_cursor(
                                                    egui::CursorIcon::PointingHand,
                                                );
                                                close_hovered = cresp.hovered();
                                                if cresp.hovered() {
                                                    ui.painter().circle_filled(
                                                        crect.center(),
                                                        6.5,
                                                        th.sidebar_hover,
                                                    );
                                                }
                                                let cc = crect.center();
                                                let cstroke = Stroke::new(
                                                    1.3_f32,
                                                    if cresp.hovered() {
                                                        th.text_primary
                                                    } else {
                                                        th.text_secondary
                                                    },
                                                );
                                                ui.painter().line_segment(
                                                    [
                                                        egui::pos2(cc.x - 2.6, cc.y - 2.6),
                                                        egui::pos2(cc.x + 2.6, cc.y + 2.6),
                                                    ],
                                                    cstroke,
                                                );
                                                ui.painter().line_segment(
                                                    [
                                                        egui::pos2(cc.x + 2.6, cc.y - 2.6),
                                                        egui::pos2(cc.x - 2.6, cc.y + 2.6),
                                                    ],
                                                    cstroke,
                                                );
                                                if cresp.clicked() {
                                                    close_idx = Some(i);
                                                }
                                            }
                                        },
                                    );
                                });
                            if ui.rect_contains_pointer(frame_resp.response.rect) {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                if !is_cur {
                                    ui.painter().rect_stroke(
                                        frame_resp.response.rect,
                                        Rounding::same(8.0),
                                        pill_stroke,
                                    );
                                }
                                if !close_hovered
                                    && ui.input(|inp| inp.pointer.primary_clicked())
                                    && switch_idx.is_none()
                                {
                                    switch_idx = Some(i);
                                }
                                if tab_count > 1
                                    && ui.input(|inp| {
                                        inp.pointer.button_clicked(egui::PointerButton::Middle)
                                    })
                                {
                                    close_idx = Some(i);
                                }
                            }
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("+").size(15.0).color(th.text_secondary),
                                )
                                .frame(false),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Tab Baru (Ctrl+T)")
                            .clicked()
                        {
                            add_tab = true;
                        }

                        // Right side of tab row: Workspace menu + Ctrl+L shortcut on root drives
                        let mut load_ws_idx: Option<usize> = None;
                        let mut del_ws_idx: Option<usize> = None;
                        let mut save_ws_name: Option<String> = None;
                        let mut restore_last_session = false;
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.menu_button(
                                RichText::new("Workspace ▾")
                                    .size(11.5)
                                    .color(th.text_secondary),
                                |ui| {
                                    if ui.button("↺ Buka Sesi Terakhir").clicked() {
                                        restore_last_session = true;
                                        ui.close_menu();
                                    }
                                    ui.separator();
                                    ui.label(
                                        RichText::new("Simpan Tab & Split Saat Ini")
                                            .size(11.5)
                                            .strong()
                                            .color(th.text_primary),
                                    );
                                    ui.horizontal(|ui| {
                                        let te = ui.add_sized(
                                            [120.0, 22.0],
                                            egui::TextEdit::singleline(
                                                &mut self.workspace_name_buf,
                                            )
                                            .hint_text("Nama workspace..."),
                                        );
                                        let enter = te.lost_focus()
                                            && ui.input(|i| i.key_pressed(Key::Enter));
                                        if (ui.button("Simpan").clicked() || enter)
                                            && !self.workspace_name_buf.trim().is_empty()
                                        {
                                            save_ws_name =
                                                Some(self.workspace_name_buf.trim().to_string());
                                            self.workspace_name_buf.clear();
                                            ui.close_menu();
                                        }
                                    });
                                    if !self.workspaces.is_empty() {
                                        ui.separator();
                                        for (wi, ws) in self.workspaces.iter().enumerate() {
                                            ui.horizontal(|ui| {
                                                let split_tag =
                                                    if ws.split_enabled { " ◫" } else { "" };
                                                let lbl = format!(
                                                    "{} ({} tab{})",
                                                    ws.name,
                                                    ws.tabs.len(),
                                                    split_tag
                                                );
                                                if ui.button(lbl).clicked() {
                                                    load_ws_idx = Some(wi);
                                                    ui.close_menu();
                                                }
                                                if ui
                                                    .small_button("×")
                                                    .on_hover_text("Hapus workspace")
                                                    .clicked()
                                                {
                                                    del_ws_idx = Some(wi);
                                                }
                                            });
                                        }
                                    }
                                },
                            );
                            if !on_home
                                && self.current_path.parent().is_none()
                                && !self.address_editing
                            {
                                ui.add_space(6.0);
                                let hint_lbl = ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new("Ctrl+L path")
                                                .size(11.0)
                                                .color(th.text_muted),
                                        )
                                        .selectable(false)
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::Text);
                                if hint_lbl.clicked() {
                                    self.address_editing = true;
                                    self.focus_address = true;
                                }
                            }
                        });

                        if restore_last_session {
                            if let Some(sess) = load_saved_session() {
                                self.apply_saved_session(sess);
                            }
                        }
                        if let Some(name) = save_ws_name {
                            self.save_workspace_preset(name);
                        }
                        if let Some(wi) = load_ws_idx {
                            if let Some(ws) = self.workspaces.get(wi).cloned() {
                                self.apply_saved_session(SavedSession {
                                    tabs: ws.tabs,
                                    active_tab: ws.active_tab,
                                    split_enabled: ws.split_enabled,
                                    split_path: ws.split_path,
                                });
                            }
                        }
                        if let Some(wi) = del_ws_idx {
                            if wi < self.workspaces.len() {
                                self.workspaces.remove(wi);
                                save_workspaces(&self.workspaces);
                            }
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
                    },
                );

                // ROW 3: Hairline Divider + Breadcrumb (only when path has >1 depth or editing via Ctrl+L)
                let show_breadcrumb_row =
                    (!on_home && self.current_path.parent().is_some())
                        || self.focus_address
                        || self.address_editing;
                if show_breadcrumb_row {
                    let (d2, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
                    ui.painter().line_segment(
                        [egui::pos2(d2.left(), d2.center().y), egui::pos2(d2.right(), d2.center().y)],
                        Stroke::new(1.0_f32, hairline),
                    );
                    if self.focus_address {
                        self.address_editing = true;
                    }
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 22.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            if self.address_editing {
                                let w = (ui.available_width() - 10.0).max(160.0);
                                let addr_resp = ui.add_sized(
                                    [w, 22.0],
                                    egui::TextEdit::singleline(&mut self.address_input)
                                        .hint_text("Ketik path lalu tekan Enter..."),
                                );
                                if self.focus_address {
                                    addr_resp.request_focus();
                                    self.focus_address = false;
                                }
                                if ui.input(|i| i.key_pressed(Key::Escape)) {
                                    self.address_editing = false;
                                    self.address_input = self.current_path.display().to_string();
                                } else if addr_resp.lost_focus() {
                                    if ui.input(|i| i.key_pressed(Key::Enter)) {
                                        let raw = self.address_input.trim().to_string();
                                        if raw.eq_ignore_ascii_case("home")
                                            || raw.eq_ignore_ascii_case(HOME_PATH)
                                        {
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
                                    self.address_editing = false;
                                }
                            } else {
                                let mut ancestors: Vec<PathBuf> = Vec::new();
                                let mut cur_opt = Some(self.current_path.as_path());
                                while let Some(p) = cur_opt {
                                    ancestors.push(p.to_path_buf());
                                    cur_opt = p.parent();
                                }
                                ancestors.reverse();
                                let total = ancestors.len();
                                let mut jump_to: Option<PathBuf> = None;
                                ui.spacing_mut().item_spacing.x = 5.0;
                                for (idx, anc) in ancestors.iter().enumerate() {
                                    let is_last = idx + 1 == total;
                                    let seg = anc
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or_else(|| {
                                            anc.display()
                                                .to_string()
                                                .trim_end_matches('\\')
                                                .to_string()
                                        });
                                    let txt = if is_last {
                                        RichText::new(seg).size(12.0).strong().color(th.text_primary)
                                    } else {
                                        RichText::new(seg).size(12.0).color(th.text_secondary)
                                    };
                                    let lbl = ui
                                        .add(
                                            egui::Label::new(txt)
                                                .selectable(false)
                                                .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if lbl.clicked() && !is_last {
                                        jump_to = Some(anc.clone());
                                    }
                                    if !is_last {
                                        ui.label(
                                            RichText::new("›").size(12.0).color(th.text_muted),
                                        );
                                    }
                                }
                                if let Some(target) = jump_to {
                                    self.load_dir(target, true);
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let hint_lbl = ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new("Ctrl+L to type a path")
                                                        .size(11.0)
                                                        .color(th.text_muted),
                                                )
                                                .selectable(false)
                                                .sense(Sense::click()),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::Text);
                                        if hint_lbl.clicked() {
                                            self.address_editing = true;
                                            self.focus_address = true;
                                        }
                                    },
                                );
                            }
                        },
                    );
                }
            });
    }

    fn is_custom_pinned(&self, path: &Path) -> bool {
        self.custom_pins.iter().any(|p| p == path)
    }

    fn toggle_pin_quick_access(&mut self, path: PathBuf) {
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

    fn render_sidebar(&mut self, ctx: &egui::Context) {
        let th = self.theme();
        let any_drag_active =
            !self.dragging_paths.is_empty() || ctx.input(|i| !i.raw.hovered_files.is_empty());
        egui::SidePanel::left("sidebar")
            .default_width(210.0)
            .resizable(true)
            .frame(
                egui::Frame::none()
                    .fill(th.sidebar_fill)
                    .inner_margin(egui::Margin::symmetric(10.0, 10.0))
                    .stroke(Stroke::new(1.0_f32, th.sidebar_stroke)),
            )
            .show(ctx, |ui| {
                // Full-height separated sidebar header (App branding + Home & Search bar)
                ui.horizontal(|ui| {
                    let (badge_r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    ui.painter().rect_filled(
                        badge_r,
                        Rounding::same(6.0),
                        Color32::from_rgb(108, 96, 244),
                    );
                    ui.painter().text(
                        badge_r.center(),
                        egui::Align2::CENTER_CENTER,
                        "⚡",
                        egui::FontId::proportional(12.5),
                        Color32::WHITE,
                    );
                    ui.label(
                        RichText::new("Fast Explorer")
                            .size(14.0)
                            .strong()
                            .color(th.text_primary),
                    );
                    let drag_w = ui.available_width().max(8.0);
                    let (_dr, dresp) =
                        ui.allocate_exact_size(Vec2::new(drag_w, 22.0), Sense::click_and_drag());
                    if dresp.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if dresp.double_clicked() {
                        toggle_maximize_active_window();
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let on_home_now = is_home_path(&self.current_path) && !self.is_searching();
                    let home_btn = egui::Button::new(
                        RichText::new("🏠").size(13.0).color(if on_home_now {
                            Color32::WHITE
                        } else {
                            th.text_primary
                        }),
                    )
                    .fill(if on_home_now {
                        Color32::from_rgb(108, 96, 244)
                    } else if th.light {
                        Color32::from_rgba_unmultiplied(226, 232, 240, 210)
                    } else {
                        Color32::from_rgba_unmultiplied(52, 54, 66, 225)
                    })
                    .stroke(Stroke::NONE)
                    .min_size(Vec2::new(28.0, 26.0))
                    .rounding(Rounding::same(8.0));
                    if ui.add(home_btn).on_hover_text("Home").clicked() {
                        self.load_dir(PathBuf::from(HOME_PATH), true);
                    }

                    let sw = ui.available_width().max(90.0);
                    let search_resp = ui.add_sized(
                        [sw, 26.0],
                        egui::TextEdit::singleline(&mut self.search_query)
                            .hint_text("🔍 Search (Ctrl+F)"),
                    );
                    if self.focus_search {
                        search_resp.request_focus();
                        self.focus_search = false;
                    }
                    if search_resp.changed() {
                        self.rebuild_filter();
                    }
                });
                if self.is_searching() {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let scope_label = if self.search_all_drives {
                            "🌐 All Drives"
                        } else {
                            "📁 Folder Ini"
                        };
                        if ui
                            .selectable_label(self.search_all_drives, scope_label)
                            .on_hover_text("Ubah cakupan pencarian: Folder ini vs Semua Drive")
                            .clicked()
                        {
                            self.search_all_drives = !self.search_all_drives;
                            self.rebuild_filter();
                        }
                        if ui.small_button("✕ Clear").clicked() {
                            self.search_query.clear();
                            self.rebuild_filter();
                        }
                    });
                }
                ui.add_space(10.0);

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
                        if place.label.eq_ignore_ascii_case("Home") {
                            continue;
                        }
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
                        let expanded = self.expanded_tree_dirs.contains(&drive.path);
                        let tex_id = self.get_sidebar_icon(&drive.path).map(|t| t.id());
                        let (clicked, toggle_clicked, hovered, resp) = sidebar_drive_row(
                            ui,
                            &drive.label,
                            tex_id,
                            drive.free_bytes,
                            drive.total_bytes,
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
                            if ui.button("Eject").clicked() {
                                eject_target = Some(drive.path.clone());
                                ui.close_menu();
                            }
                        });
                        if hovered && !self.dragging_paths.contains(&drive.path) {
                            self.drop_target_dir = Some(drive.path.clone());
                        }
                        if toggle_clicked {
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
    }

    fn render_sidebar_tree_children(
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

    fn render_pane_card(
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
                    if self.group_by == GroupBy::Type && !self.is_searching() {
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

    fn render_by_kind_view(&mut self, ui: &mut egui::Ui) {
        let th = self.theme();
        let mut nav_dir: Option<PathBuf> = None;
        let mut open_file_path: Option<PathBuf> = None;
        let mut select_file_path: Option<PathBuf> = None;
        let mut set_kind_filter: Option<Option<FileKind>> = None;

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
                            let is_sel = self.selected_path.as_ref() == Some(&e.path);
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
                            let p = ui.painter();
                            p.text(
                                egui::pos2(rect.left() + 10.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                format!("{}  {}", active_kind.glyph(), truncate_chars(&e.name, 58)),
                                egui::FontId::proportional(13.0),
                                th.text_primary,
                            );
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
                            if resp.clicked() {
                                select_file_path = Some(e.path.clone());
                            }
                            if resp.double_clicked() {
                                open_file_path = Some(e.path.clone());
                            }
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
                    ui.add_space(6.0);
                    let avail_w = (ui.available_width() - 12.0).max(200.0);
                    let gap = 16.0_f32;
                    let cols = ((avail_w + gap) / (164.0 + gap)).floor().max(1.0) as usize;
                    let card_w = ((avail_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32)
                        .clamp(144.0, 210.0);
                    let card_h = (card_w * 0.74).clamp(112.0, 148.0);
                    let tile_h = card_h + 6.0;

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
                                let (f_back, f_front, f_icon) =
                                    folder_style_for_name(&folder.name);
                                let title = truncate_chars(&folder.name, 16);
                                draw_frosted_folder_card(
                                    ui.painter(),
                                    folder_rect,
                                    f_back,
                                    f_front,
                                    f_icon,
                                    &title,
                                    &size_str,
                                    resp.hovered(),
                                );
                                if resp.clicked() {
                                    nav_dir = Some(folder.path.clone());
                                }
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
                                let sub_label = format!(
                                    "{} file{} · {}",
                                    ks.count,
                                    if ks.count == 1 { "" } else { "s" },
                                    format_size(ks.bytes)
                                );
                                draw_frosted_folder_card(
                                    ui.painter(),
                                    folder_rect,
                                    back_c,
                                    front_c,
                                    FolderIconKind::from(ks.kind),
                                    ks.kind.label(),
                                    &sub_label,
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
    }

    fn render_home_dashboard(&mut self, ui: &mut egui::Ui) {
        let th = self.theme();
        let mut nav_target: Option<PathBuf> = None;
        let mut open_file_target: Option<PathBuf> = None;
        let mut quick_search: Option<String> = None;
        let mut show_custom_list: Option<(String, Vec<FileEntry>)> = None;
        let mut open_ws_idx: Option<usize> = None;

        let (year, month, day, weekday, hour, min) = local_calendar_now();
        let greeting = if hour < 11 {
            "Selamat Pagi"
        } else if hour < 15 {
            "Selamat Siang"
        } else if hour < 18 {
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
            Color32::from_rgba_unmultiplied(245, 247, 252, 238)
        } else {
            Color32::from_rgba_unmultiplied(38, 40, 48, 232)
        };
        let card_border = if th.light {
            Color32::from_rgba_unmultiplied(214, 220, 232, 220)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 24)
        };
        let pill_bg = if th.light {
            Color32::from_rgba_unmultiplied(240, 243, 250, 240)
        } else {
            Color32::from_rgba_unmultiplied(44, 46, 56, 240)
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
                                    format!("{hour:02}:{min:02} WITA"),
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
                                    .filter(|d| d.total_bytes > 0)
                                    .take(3)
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
                                q_ui.spacing_mut().item_spacing.y = 7.0;
                                let mut shown = 0;
                                for (wi, ws) in ws_list.iter().take(2).enumerate() {
                                    let resp = q_ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(format!("◫  {}", ws.name))
                                                    .size(12.5)
                                                    .color(th.text_primary),
                                            )
                                            .truncate()
                                            .selectable(false)
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if resp.clicked() {
                                        open_ws_idx = Some(wi);
                                    }
                                    shown += 1;
                                }
                                for pin in pins_list.iter().take(4 - shown) {
                                    let name = pin
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| pin.display().to_string());
                                    let resp = q_ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(format!("📌  {name}"))
                                                    .size(12.5)
                                                    .color(th.text_primary),
                                            )
                                            .truncate()
                                            .selectable(false)
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if resp.clicked() {
                                        nav_target = Some(pin.clone());
                                    }
                                    shown += 1;
                                }
                                for drv in &extra_drives {
                                    if shown >= 4 {
                                        break;
                                    }
                                    let resp = q_ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(format!(
                                                    "💾  {}  ({})",
                                                    drv.label,
                                                    format_drive_gb(drv.free_bytes)
                                                ))
                                                .size(12.0)
                                                .color(th.text_secondary),
                                            )
                                            .truncate()
                                            .selectable(false)
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if resp.clicked() {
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

    fn render_central_panel(&mut self, ctx: &egui::Context) {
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

    fn render_details_view(&mut self, ui: &mut egui::Ui) {
        self.last_grid_cols = 1;
        let th = self.theme();
        let avail_w = ui.available_width();
        let divider_w = 6.0;
        let min_name_w = 140.0;
        let fixed_w = self.col_modified_w + self.col_type_w + self.col_size_w + divider_w * 3.0;
        let name_w = (avail_w - fixed_w).max(min_name_w);

        // Resizable column headers (Finder List view style)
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
                    if resp.drag_started() && self.marquee_start.is_none() {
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
                        let edit = child_ui.add_sized(
                            [name_text_w, 20.0],
                            egui::TextEdit::singleline(&mut self.rename_buf),
                        );
                        if self.focus_rename {
                            edit.request_focus();
                            self.focus_rename = false;
                        }
                        if edit.lost_focus() {
                            if child_ui.input(|i| i.key_pressed(Key::Enter)) {
                                self.commit_rename();
                            } else {
                                self.renaming_path = None;
                            }
                        }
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

                    if resp.clicked() {
                        let (ctrl, shift) = ui.input(|i| (i.modifiers.ctrl, i.modifiers.shift));
                        self.select_item_with_modifiers(&entry.path, ctrl, shift);
                    }
                    if resp.double_clicked() {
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

    fn render_grid_view(&mut self, ui: &mut egui::Ui, use_thumbnails: bool) {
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

                            // Draw filename centered horizontally (up to 2 lines with ellipsis)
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
                            ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)).galley(text_pos, galley, text_color);

                            if resp.clicked() {
                                let (ctrl, shift) =
                                    ui.input(|i| (i.modifiers.ctrl, i.modifiers.shift));
                                self.select_item_with_modifiers(&entry.path, ctrl, shift);
                            }
                            if resp.double_clicked() {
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

    fn render_tiles_view(&mut self, ui: &mut egui::Ui) {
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

                            tile_ui.vertical(|ui| {
                                ui.add_space(6.0);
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

                            if resp.clicked() {
                                let (ctrl, shift) =
                                    ui.input(|i| (i.modifiers.ctrl, i.modifiers.shift));
                                self.select_item_with_modifiers(&entry.path, ctrl, shift);
                            }
                            if resp.double_clicked() {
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

    fn apply_context_action(&mut self, act: ContextAction, ctx: &egui::Context) {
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
            ContextAction::Rename(p, name) => {
                self.renaming_path = Some(p);
                self.rename_buf = name;
                self.focus_rename = true;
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

    fn render_preview_pane(&mut self, ctx: &egui::Context) {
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
                if !on_home {
                    let pill_bg = if th.light {
                        Color32::from_rgba_unmultiplied(226, 232, 240, 210)
                    } else {
                        Color32::from_rgba_unmultiplied(44, 46, 56, 225)
                    };
                    let active_bg = if th.light {
                        Color32::WHITE
                    } else {
                        Color32::from_rgb(76, 80, 96)
                    };
                    ui.horizontal(|ui| {
                        egui::Frame::none()
                            .fill(pill_bg)
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(3.0, 2.0))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for (is_ins, label) in [(true, "Insights"), (false, "File")] {
                                    let active = self.preview_show_insights == is_ins;
                                    let btn = egui::Button::new(
                                        RichText::new(label)
                                            .size(11.5)
                                            .strong()
                                            .color(if active {
                                                th.text_primary
                                            } else {
                                                th.text_secondary
                                            }),
                                    )
                                    .fill(if active {
                                        active_bg
                                    } else {
                                        Color32::TRANSPARENT
                                    })
                                    .stroke(Stroke::NONE)
                                    .rounding(Rounding::same(6.0));
                                    if ui.add(btn).clicked() {
                                        self.preview_show_insights = is_ins;
                                    }
                                }
                            });
                    });
                    ui.add_space(8.0);
                }

                let show_insights = !on_home
                    && (self.preview_show_insights || self.selected_path.is_none());
                if show_insights {
                    let insights = analyze_folder(&self.all_entries);
                    let folder_name = self
                        .current_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| self.current_path.display().to_string());
                    let mut trash_targets: Option<Vec<PathBuf>> = None;
                    let mut open_tidy = false;
                    let mut do_undo = false;
                    let mut jump_kind: Option<FileKind> = None;

                    egui::ScrollArea::vertical()
                        .id_salt("preview_insights_scroll")
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(&folder_name)
                                    .size(16.0)
                                    .strong()
                                    .color(th.text_primary),
                            );
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format_size(insights.total_bytes))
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
                                    "{} folders · {} loose files",
                                    insights.folder_count, insights.loose_file_count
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

                            if insights.kinds.is_empty() {
                                ui.label(
                                    RichText::new("Belum ada file lepas di folder ini.")
                                        .size(12.0)
                                        .color(th.text_secondary),
                                );
                            } else {
                                let max_bytes = insights.total_bytes.max(1) as f32;
                                let bar_track = if th.light {
                                    Color32::from_rgba_unmultiplied(210, 218, 230, 180)
                                } else {
                                    Color32::from_rgba_unmultiplied(64, 68, 82, 180)
                                };
                                for ks in insights.kinds.iter().take(6) {
                                    let row_w = ui.available_width().max(160.0);
                                    let (rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(row_w, 30.0),
                                        Sense::click(),
                                    );
                                    if resp.hovered() {
                                        ui.painter().rect_filled(
                                            rect.expand2(Vec2::new(4.0, 2.0)),
                                            Rounding::same(6.0),
                                            th.row_hover,
                                        );
                                    }
                                    let accent = ks.kind.accent();
                                    ui.painter().circle_filled(
                                        egui::pos2(rect.left() + 6.0, rect.top() + 9.0),
                                        4.0,
                                        accent,
                                    );
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 17.0, rect.top() + 9.0),
                                        egui::Align2::LEFT_CENTER,
                                        ks.kind.label(),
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
                                    if resp.clicked() {
                                        jump_kind = Some(ks.kind);
                                    }
                                    ui.add_space(4.0);
                                }
                            }

                            if !insights.suggestions.is_empty() {
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new("SUGGESTIONS")
                                        .size(10.5)
                                        .strong()
                                        .color(th.text_secondary),
                                );
                                ui.add_space(6.0);
                                let card_bg = if th.light {
                                    Color32::from_rgba_unmultiplied(240, 244, 250, 230)
                                } else {
                                    Color32::from_rgba_unmultiplied(46, 48, 58, 220)
                                };
                                let card_stroke = if th.light {
                                    Color32::from_rgba_unmultiplied(200, 210, 225, 190)
                                } else {
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 24)
                                };
                                for sug in &insights.suggestions {
                                    egui::Frame::none()
                                        .fill(card_bg)
                                        .stroke(Stroke::new(1.0_f32, card_stroke))
                                        .rounding(Rounding::same(10.0))
                                        .inner_margin(egui::Margin::same(10.0))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(&sug.title)
                                                    .size(12.5)
                                                    .strong()
                                                    .color(th.text_primary),
                                            );
                                            ui.add_space(2.0);
                                            ui.label(
                                                RichText::new(&sug.subtitle)
                                                    .size(11.0)
                                                    .color(th.text_secondary),
                                            );
                                            ui.add_space(7.0);
                                            let trash_btn = egui::Button::new(
                                                RichText::new("Move to Trash...")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(th.text_primary),
                                            )
                                            .fill(if th.light {
                                                Color32::from_rgb(226, 232, 240)
                                            } else {
                                                Color32::from_rgb(68, 70, 82)
                                            })
                                            .rounding(Rounding::same(7.0));
                                            if ui.add(trash_btn).clicked() {
                                                trash_targets = Some(sug.paths.clone());
                                            }
                                        });
                                    ui.add_space(8.0);
                                }
                            }

                            if insights.active_downloads > 0 {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "⏳ {} file sedang diunduh — tidak disentuh Tidy",
                                        insights.active_downloads
                                    ))
                                    .size(11.0)
                                    .color(th.text_secondary),
                                );
                            }

                            ui.add_space(12.0);
                            let tidy_enabled = insights.loose_file_count > insights.active_downloads;
                            let tidy_btn = egui::Button::new(
                                RichText::new(format!("✨ Tidy {}...", truncate_chars(&folder_name, 16)))
                                    .size(13.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(if tidy_enabled {
                                Color32::from_rgb(122, 108, 246)
                            } else {
                                Color32::from_rgb(100, 100, 115)
                            })
                            .min_size(Vec2::new(ui.available_width(), 34.0))
                            .rounding(Rounding::same(9.0));
                            if ui.add_enabled(tidy_enabled, tidy_btn).clicked() {
                                open_tidy = true;
                            }

                            if let Some((undo_dir, moves)) = &self.last_tidy_undo {
                                if undo_dir == &self.current_path && !moves.is_empty() {
                                    ui.add_space(6.0);
                                    let undo_btn = egui::Button::new(
                                        RichText::new(format!("↺ Undo Tidy ({} files)", moves.len()))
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
                        });

                    if let Some(k) = jump_kind {
                        self.group_by = GroupBy::Type;
                        self.active_kind_filter = Some(k);
                        self.save_current_folder_pref();
                        self.rebuild_display_rows();
                    }
                    if let Some(paths) = trash_targets {
                        self.move_paths_to_trash_async(ctx, paths);
                    }
                    if open_tidy {
                        let (plan, skipped) =
                            build_tidy_plan(&self.current_path, &self.all_entries);
                        self.tidy_plan = Some((self.current_path.clone(), plan, skipped));
                    }
                    if do_undo {
                        if let Some((_, moves)) = self.last_tidy_undo.take() {
                            let restored = undo_tidy_moves(&moves);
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

    fn render_quick_look(&mut self, ctx: &egui::Context) {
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

    fn render_status_bar(&self, ctx: &egui::Context) {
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

fn format_drive_gb(bytes: u64) -> String {
    const TB: f64 = 1024.0 * 1024.0 * 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.1} TB", b / TB)
    } else if b >= 100.0 * GB {
        format!("{:.0} GB", b / GB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else {
        format!("{:.0} MB", b / MB)
    }
}

fn draw_tree_chevron(p: &egui::Painter, center: egui::Pos2, expanded: bool, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    if expanded {
        p.line_segment(
            [egui::pos2(center.x - 3.5, center.y - 1.5), egui::pos2(center.x, center.y + 2.0)],
            stroke,
        );
        p.line_segment(
            [egui::pos2(center.x, center.y + 2.0), egui::pos2(center.x + 3.5, center.y - 1.5)],
            stroke,
        );
    } else {
        p.line_segment(
            [egui::pos2(center.x - 1.5, center.y - 3.5), egui::pos2(center.x + 2.0, center.y)],
            stroke,
        );
        p.line_segment(
            [egui::pos2(center.x + 2.0, center.y), egui::pos2(center.x - 1.5, center.y + 3.5)],
            stroke,
        );
    }
}

fn read_child_dirs(path: &Path, show_hidden: bool) -> Vec<PathBuf> {
    use std::os::windows::fs::MetadataExt;
    let mut dirs: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(path) {
        for entry in rd.flatten() {
            if let Ok(ft) = entry.file_type() {
                if !ft.is_dir() {
                    continue;
                }
            } else {
                continue;
            }
            if !show_hidden {
                if let Ok(meta) = entry.metadata() {
                    if (meta.file_attributes() & (0x2 | 0x4)) != 0 {
                        continue;
                    }
                }
            }
            let p = entry.path();
            let name_lower = entry.file_name().to_string_lossy().to_lowercase();
            dirs.push((name_lower, p));
            if dirs.len() >= 250 {
                break;
            }
        }
    }
    dirs.sort_by(|a, b| a.0.cmp(&b.0));
    dirs.into_iter().map(|(_, p)| p).collect()
}

fn sidebar_tree_folder_row(
    ui: &mut egui::Ui,
    label: &str,
    tex_id: Option<egui::TextureId>,
    depth: usize,
    selected: bool,
    expanded: bool,
    is_dragging: bool,
    th: &ThemeColors,
) -> (bool, bool, bool) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
    let hovered = resp.hovered();
    if is_dragging && hovered {
        ui.painter().rect(
            rect,
            Rounding::same(6.0),
            Color32::from_rgba_unmultiplied(10, 132, 255, 60),
            Stroke::new(1.5_f32, Color32::from_rgb(10, 132, 255)),
        );
    } else if selected {
        let pill_stroke = if th.light {
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 245))
        } else {
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 58))
        };
        ui.painter()
            .rect(rect, Rounding::same(8.0), th.sidebar_selected, pill_stroke);
    } else if hovered {
        ui.painter()
            .rect_filled(rect, Rounding::same(8.0), th.sidebar_hover);
    }

    let indent = (depth as f32 * 13.0).min(78.0);
    let chev_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left() + indent, rect.top()),
        Vec2::new(18.0, rect.height()),
    );
    let chev_resp = ui.interact(chev_rect, resp.id.with("chev"), Sense::click());
    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    draw_tree_chevron(&p, chev_rect.center(), expanded, th.text_secondary);

    let icon_left = chev_rect.right() + 2.0;
    if let Some(id) = tex_id {
        let icon_rect = egui::Rect::from_min_size(
            egui::pos2(icon_left, rect.center().y - 8.0),
            Vec2::splat(16.0),
        );
        p.image(
            id,
            icon_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    let text_left = icon_left + 21.0;
    let label_rect = egui::Rect::from_min_max(
        egui::pos2(text_left, rect.top()),
        egui::pos2((rect.right() - 4.0).max(text_left + 8.0), rect.bottom()),
    );
    let mut lbl_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(label_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    lbl_ui.set_clip_rect(ui.clip_rect().intersect(label_rect));
    let tree_label_color = if selected {
        if th.light {
            Color32::from_rgb(15, 23, 42)
        } else {
            Color32::WHITE
        }
    } else {
        th.text_primary
    };
    lbl_ui.add(
        egui::Label::new(
            RichText::new(label)
                .size(12.5)
                .color(tree_label_color),
        )
        .truncate()
        .selectable(false),
    );

    (resp.clicked(), chev_resp.clicked(), hovered)
}

fn sidebar_drive_row(
    ui: &mut egui::Ui,
    label: &str,
    tex_id: Option<egui::TextureId>,
    free_bytes: u64,
    total_bytes: u64,
    selected: bool,
    expanded: bool,
    is_dragging: bool,
    th: &ThemeColors,
) -> (bool, bool, bool, egui::Response) {
    let has_space = total_bytes > 0;
    let h = if has_space { 48.0 } else { 26.0 };
    let w = ui.available_width();
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let hovered = resp.hovered();

    if is_dragging && hovered {
        ui.painter().rect(
            rect,
            Rounding::same(6.0),
            Color32::from_rgba_unmultiplied(10, 132, 255, 60),
            Stroke::new(1.5_f32, Color32::from_rgb(10, 132, 255)),
        );
    } else if selected {
        let pill_stroke = if th.light {
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 245))
        } else {
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 58))
        };
        ui.painter()
            .rect(rect, Rounding::same(8.0), th.sidebar_selected, pill_stroke);
    } else if hovered {
        ui.painter()
            .rect_filled(rect, Rounding::same(8.0), th.sidebar_hover);
    }

    let chev_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 1.0, rect.top() + 3.0),
        Vec2::new(16.0, 20.0),
    );
    let chev_resp = ui.interact(chev_rect, resp.id.with("dchev"), Sense::click());

    let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    draw_tree_chevron(&p, chev_rect.center(), expanded, th.text_secondary);

    // Top row: icon + drive label
    let icon_rect = egui::Rect::from_min_size(
        egui::pos2(chev_rect.right() + 2.0, rect.top() + 5.0),
        Vec2::splat(17.0),
    );
    if let Some(id) = tex_id {
        p.image(
            id,
            icon_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    let text_left = icon_rect.right() + 6.0;
    let label_rect = egui::Rect::from_min_max(
        egui::pos2(text_left, rect.top() + 3.0),
        egui::pos2((rect.right() - 6.0).max(text_left + 10.0), rect.top() + 23.0),
    );
    let mut lbl_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(label_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    lbl_ui.set_clip_rect(ui.clip_rect().intersect(label_rect));
    let drive_label_color = if selected {
        if th.light {
            Color32::from_rgb(15, 23, 42)
        } else {
            Color32::WHITE
        }
    } else {
        th.text_primary
    };
    lbl_ui.add(
        egui::Label::new(
            RichText::new(label)
                .size(13.0)
                .color(drive_label_color),
        )
        .truncate()
        .selectable(false),
    );

    if has_space {
        let used_bytes = total_bytes.saturating_sub(free_bytes);
        let used_frac = (used_bytes as f32 / total_bytes as f32).clamp(0.0, 1.0);
        let pct = (used_frac * 100.0).round() as u32;

        // Bar track aligned with label
        let bar_left = text_left;
        let bar_right = (rect.right() - 8.0).max(bar_left + 20.0);
        let bar_top = rect.top() + 25.0;
        let bar_h = 5.0;
        let track_rect = egui::Rect::from_min_max(
            egui::pos2(bar_left, bar_top),
            egui::pos2(bar_right, bar_top + bar_h),
        );
        let track_col = if th.light {
            Color32::from_rgba_unmultiplied(0, 0, 0, 26)
        } else {
            Color32::from_rgb(64, 64, 70)
        };
        p.rect_filled(track_rect, Rounding::same(2.5), track_col);

        let fill_w = (track_rect.width() * used_frac).max(if used_frac > 0.0 { 3.0 } else { 0.0 });
        if fill_w > 0.0 {
            let fill_color = if used_frac >= 0.90 {
                Color32::from_rgb(235, 77, 61) // Red when >= 90% full
            } else if used_frac >= 0.80 {
                Color32::from_rgb(245, 166, 35) // Amber when 80-90% full
            } else {
                Color32::from_rgb(38, 154, 248) // Clean blue normal
            };
            let fill_rect = egui::Rect::from_min_size(
                track_rect.min,
                Vec2::new(fill_w.min(track_rect.width()), bar_h),
            );
            p.rect_filled(fill_rect, Rounding::same(2.5), fill_color);
        }

        // Caption below bar: e.g. "42.5 GB free of 118 GB"
        let info_str = format!(
            "{} free of {}",
            format_drive_gb(free_bytes),
            format_drive_gb(total_bytes)
        );
        p.text(
            egui::pos2(bar_left, bar_top + bar_h + 3.0),
            egui::Align2::LEFT_TOP,
            &info_str,
            egui::FontId::proportional(10.5),
            th.text_muted,
        );

        resp = resp.on_hover_text(format!("{label}\n{info_str} ({pct}% used)"));
    }

    (resp.clicked(), chev_resp.clicked(), hovered, resp)
}

#[derive(Clone, Copy)]
enum SidebarIconKind {
    Home,
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Music,
    Videos,
    Folder,
}

fn sidebar_kind_for_label(label: &str) -> SidebarIconKind {
    match label.to_ascii_lowercase().as_str() {
        "home" => SidebarIconKind::Home,
        "desktop" => SidebarIconKind::Desktop,
        "documents" => SidebarIconKind::Documents,
        "downloads" => SidebarIconKind::Downloads,
        "pictures" => SidebarIconKind::Pictures,
        "music" => SidebarIconKind::Music,
        "videos" => SidebarIconKind::Videos,
        _ => SidebarIconKind::Folder,
    }
}

fn paint_sidebar_outline_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    kind: SidebarIconKind,
    color: Color32,
) {
    let s = Stroke::new(1.4_f32, color);
    let c = rect.center();
    let p = |dx: f32, dy: f32| egui::pos2(c.x + dx, c.y + dy);
    match kind {
        SidebarIconKind::Home => {
            painter.line_segment([p(-6.0, 0.0), p(0.0, -5.5)], s);
            painter.line_segment([p(0.0, -5.5), p(6.0, 0.0)], s);
            painter.line_segment([p(-4.5, -1.0), p(-4.5, 5.5)], s);
            painter.line_segment([p(4.5, -1.0), p(4.5, 5.5)], s);
            painter.line_segment([p(-4.5, 5.5), p(4.5, 5.5)], s);
            painter.rect_stroke(
                egui::Rect::from_min_max(p(-1.5, 1.5), p(1.5, 5.5)),
                Rounding::ZERO,
                s,
            );
        }
        SidebarIconKind::Desktop => {
            painter.rect_stroke(
                egui::Rect::from_min_max(p(-6.0, -5.0), p(6.0, 2.5)),
                Rounding::same(1.5),
                s,
            );
            painter.line_segment([p(0.0, 2.5), p(0.0, 5.0)], s);
            painter.line_segment([p(-3.5, 5.0), p(3.5, 5.0)], s);
        }
        SidebarIconKind::Documents => {
            painter.rect_stroke(
                egui::Rect::from_min_max(p(-4.5, -5.5), p(4.5, 5.5)),
                Rounding::same(1.5),
                s,
            );
            painter.line_segment([p(-2.5, -1.5), p(2.5, -1.5)], s);
            painter.line_segment([p(-2.5, 1.5), p(2.5, 1.5)], s);
        }
        SidebarIconKind::Downloads => {
            painter.line_segment([p(0.0, -5.5), p(0.0, 2.0)], s);
            painter.line_segment([p(-3.0, -1.0), p(0.0, 2.2)], s);
            painter.line_segment([p(3.0, -1.0), p(0.0, 2.2)], s);
            painter.line_segment([p(-5.5, 2.5), p(-5.5, 5.0)], s);
            painter.line_segment([p(-5.5, 5.0), p(5.5, 5.0)], s);
            painter.line_segment([p(5.5, 2.5), p(5.5, 5.0)], s);
        }
        SidebarIconKind::Pictures => {
            painter.rect_stroke(
                egui::Rect::from_min_max(p(-5.5, -4.5), p(5.5, 4.5)),
                Rounding::same(1.5),
                s,
            );
            painter.circle_filled(p(-2.5, -1.8), 1.1, color);
            painter.line_segment([p(-4.5, 3.2), p(-1.0, 0.2)], s);
            painter.line_segment([p(-1.0, 0.2), p(1.5, 2.2)], s);
            painter.line_segment([p(1.5, 2.2), p(4.5, -0.5)], s);
        }
        SidebarIconKind::Music => {
            painter.circle_stroke(p(-2.5, 3.5), 1.8, s);
            painter.circle_stroke(p(3.5, 2.5), 1.8, s);
            painter.line_segment([p(-0.7, 3.5), p(-0.7, -4.5)], s);
            painter.line_segment([p(5.3, 2.5), p(5.3, -5.5)], s);
            painter.line_segment([p(-0.7, -4.5), p(5.3, -5.5)], s);
        }
        SidebarIconKind::Videos => {
            painter.rect_stroke(
                egui::Rect::from_min_max(p(-5.5, -4.5), p(5.5, 4.5)),
                Rounding::same(1.5),
                s,
            );
            painter.line_segment([p(-1.5, -2.2), p(2.5, 0.0)], s);
            painter.line_segment([p(2.5, 0.0), p(-1.5, 2.2)], s);
            painter.line_segment([p(-1.5, -2.2), p(-1.5, 2.2)], s);
        }
        SidebarIconKind::Folder => {
            painter.rect_stroke(
                egui::Rect::from_min_max(p(-5.5, -3.0), p(5.5, 4.5)),
                Rounding::same(1.5),
                s,
            );
            painter.line_segment([p(-5.5, -3.0), p(-4.5, -5.0)], s);
            painter.line_segment([p(-4.5, -5.0), p(-1.0, -5.0)], s);
            painter.line_segment([p(-1.0, -5.0), p(0.5, -3.0)], s);
        }
    }
}

fn sidebar_row(
    ui: &mut egui::Ui,
    label: &str,
    icon_kind: SidebarIconKind,
    selected: bool,
    is_dragging: bool,
    show_pin_badge: bool,
    th: &ThemeColors,
) -> (bool, bool, egui::Response) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    let hovered = resp.hovered();
    if is_dragging && hovered {
        ui.painter().rect(
            rect,
            Rounding::same(6.0),
            Color32::from_rgba_unmultiplied(10, 132, 255, 60),
            Stroke::new(1.5_f32, Color32::from_rgb(10, 132, 255)),
        );
    } else if selected {
        let pill_stroke = if th.light {
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 245))
        } else {
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 58))
        };
        ui.painter()
            .rect(rect, Rounding::same(8.0), th.sidebar_selected, pill_stroke);
    } else if hovered {
        ui.painter()
            .rect_filled(rect, Rounding::same(8.0), th.sidebar_hover);
    }
    let text_right_pad = if show_pin_badge { 22.0 } else { 4.0 };
    let content_rect = egui::Rect::from_min_max(
        rect.min,
        egui::pos2((rect.right() - text_right_pad).max(rect.left() + 24.0), rect.bottom()),
    );
    let mut row_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(content_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row_ui.set_clip_rect(ui.clip_rect().intersect(content_rect));
    row_ui.add_space(7.0);
    let (icon_rect, _) = row_ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
    let icon_color = if selected {
        if th.light {
            Color32::from_rgb(29, 112, 236)
        } else {
            Color32::from_rgb(130, 185, 255)
        }
    } else {
        th.text_secondary
    };
    paint_sidebar_outline_icon(row_ui.painter(), icon_rect, icon_kind, icon_color);
    row_ui.add_space(7.0);
    let label_color = if selected {
        if th.light {
            Color32::from_rgb(15, 23, 42)
        } else {
            Color32::WHITE
        }
    } else {
        th.text_primary
    };
    row_ui.add(
        egui::Label::new(
            RichText::new(label)
                .size(13.0)
                .color(label_color),
        )
        .truncate()
        .selectable(false),
    );
    if show_pin_badge {
        // Draw crisp diagonal pushpin icon on the right (like Windows Explorer)
        let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        let cx = rect.right() - 12.0;
        let cy = rect.center().y;
        let pin_color = if selected {
            Color32::from_rgb(210, 225, 245)
        } else {
            Color32::from_rgb(150, 154, 162)
        };
        // Pin head
        p.line_segment(
            [egui::pos2(cx - 1.0, cy - 4.0), egui::pos2(cx + 4.0, cy + 1.0)],
            Stroke::new(2.0_f32, pin_color),
        );
        // Pin body
        p.line_segment(
            [egui::pos2(cx + 1.5, cy - 1.5), egui::pos2(cx - 2.0, cy + 2.0)],
            Stroke::new(2.4_f32, pin_color),
        );
        // Pin crossguard
        p.line_segment(
            [egui::pos2(cx - 4.0, cy + 0.0), egui::pos2(cx + 0.0, cy + 4.0)],
            Stroke::new(1.8_f32, pin_color),
        );
        // Pin needle
        p.line_segment(
            [egui::pos2(cx - 2.0, cy + 2.0), egui::pos2(cx - 4.5, cy + 4.5)],
            Stroke::new(1.3_f32, pin_color),
        );
    }
    (resp.clicked(), hovered, resp)
}

fn header_cell(
    ui: &mut egui::Ui,
    title: &str,
    width: f32,
    is_sorted: bool,
    sort_dir: SortDir,
    left_align: bool,
    th: &ThemeColors,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, Rounding::same(4.0), th.row_hover);
    }
    let color = if is_sorted {
        th.text_primary
    } else {
        th.text_secondary
    };
    let galley = ui.fonts(|f| {
        f.layout_no_wrap(
            title.to_string(),
            egui::FontId::proportional(12.0),
            color,
        )
    });
    let text_w = galley.size().x;
    let text_h = galley.size().y;
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
    let (text_x, arrow_cx) = if left_align {
        let tx = rect.left() + 6.0;
        (tx, tx + text_w + 10.0)
    } else {
        let tx = rect.right() - 8.0 - text_w;
        (tx, tx - 10.0)
    };
    painter.galley(
        egui::pos2(text_x, rect.center().y - text_h * 0.5),
        galley,
        color,
    );
    if is_sorted {
        let cy = rect.center().y;
        let stroke = Stroke::new(1.5_f32, Color32::from_rgb(190, 195, 205));
        match sort_dir {
            SortDir::Asc => {
                painter.line_segment(
                    [egui::pos2(arrow_cx - 3.5, cy + 1.5), egui::pos2(arrow_cx, cy - 2.0)],
                    stroke,
                );
                painter.line_segment(
                    [egui::pos2(arrow_cx, cy - 2.0), egui::pos2(arrow_cx + 3.5, cy + 1.5)],
                    stroke,
                );
            }
            SortDir::Desc => {
                painter.line_segment(
                    [egui::pos2(arrow_cx - 3.5, cy - 1.5), egui::pos2(arrow_cx, cy + 2.0)],
                    stroke,
                );
                painter.line_segment(
                    [egui::pos2(arrow_cx, cy + 2.0), egui::pos2(arrow_cx + 3.5, cy - 1.5)],
                    stroke,
                );
            }
        }
    }
    resp.clicked()
}

fn column_splitter(ui: &mut egui::Ui, id_salt: &str, width: f32) -> Option<f32> {
    let id = ui.make_persistent_id(id_salt);
    let (rect, _resp) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::drag());
    let resp = ui.interact(rect, id, Sense::drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    let line_color = if resp.hovered() || resp.dragged() {
        Color32::from_rgb(10, 132, 255)
    } else {
        Color32::from_rgb(58, 58, 60)
    };
    ui.painter().line_segment(
        [
            egui::pos2(rect.center().x, rect.top() + 3.0),
            egui::pos2(rect.center().x, rect.bottom() - 3.0),
        ],
        Stroke::new(1.0_f32, line_color),
    );
    if resp.dragged() {
        Some(resp.drag_delta().x)
    } else {
        None
    }
}

fn draw_cell_text(
    ui: &mut egui::Ui,
    text: &str,
    width: f32,
    height: f32,
    color: Color32,
    halign: egui::Align,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_string(),
        egui::FontId::proportional(12.5),
        color,
    );
    job.wrap.max_width = (width - 8.0).max(10.0);
    job.wrap.max_rows = 1;
    job.halign = halign;
    let galley = ui.fonts(|f| f.layout_job(job));
    let x = match halign {
        egui::Align::RIGHT => rect.right() - 4.0,
        egui::Align::Center => rect.center().x,
        egui::Align::LEFT => rect.left() + 4.0,
    };
    let y = rect.center().y - galley.size().y * 0.5;
    ui.painter()
        .with_clip_rect(rect)
        .galley(egui::pos2(x, y), galley, color);
}

#[derive(Clone, Copy)]
enum WindowBtnKind {
    Minimize,
    Maximize,
    Close,
}

fn traffic_light_button(
    ui: &mut egui::Ui,
    fill: Color32,
    kind: WindowBtnKind,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::click());
    let c = rect.center();
    let p = ui.painter();
    p.circle_filled(c, 6.0, fill);
    p.circle_stroke(
        c,
        6.0,
        Stroke::new(0.6_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 45)),
    );
    if resp.hovered() {
        let icon_stroke = Stroke::new(1.3_f32, Color32::from_rgba_unmultiplied(30, 20, 10, 200));
        match kind {
            WindowBtnKind::Minimize => {
                p.line_segment([egui::pos2(c.x - 3.0, c.y), egui::pos2(c.x + 3.0, c.y)], icon_stroke);
            }
            WindowBtnKind::Maximize => {
                p.line_segment([egui::pos2(c.x - 2.8, c.y), egui::pos2(c.x + 2.8, c.y)], icon_stroke);
                p.line_segment([egui::pos2(c.x, c.y - 2.8), egui::pos2(c.x, c.y + 2.8)], icon_stroke);
            }
            WindowBtnKind::Close => {
                p.line_segment(
                    [egui::pos2(c.x - 2.5, c.y - 2.5), egui::pos2(c.x + 2.5, c.y + 2.5)],
                    icon_stroke,
                );
                p.line_segment(
                    [egui::pos2(c.x + 2.5, c.y - 2.5), egui::pos2(c.x - 2.5, c.y + 2.5)],
                    icon_stroke,
                );
            }
        }
    }
    resp
}

fn split_view_button(ui: &mut egui::Ui, active: bool, th: &ThemeColors) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(82.0, 22.0), Sense::click());
    let fill = if active {
        Color32::from_rgb(29, 112, 236)
    } else if resp.hovered() {
        th.sidebar_hover
    } else {
        th.card_fill
    };
    let stroke = if active {
        Stroke::new(1.0_f32, Color32::from_rgb(29, 112, 236))
    } else {
        Stroke::new(1.0_f32, th.card_stroke)
    };
    ui.painter().rect(rect, Rounding::same(6.0), fill, stroke);

    let fg = if active {
        Color32::WHITE
    } else {
        th.text_primary
    };
    // Crisp 2-column split icon on the left
    let icon_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 7.0, rect.center().y - 5.5),
        Vec2::new(13.0, 11.0),
    );
    let icon_stroke = Stroke::new(1.3_f32, fg);
    ui.painter()
        .rect_stroke(icon_rect, Rounding::same(2.0), icon_stroke);
    ui.painter().line_segment(
        [
            egui::pos2(icon_rect.center().x, icon_rect.top() + 1.0),
            egui::pos2(icon_rect.center().x, icon_rect.bottom() - 1.0),
        ],
        icon_stroke,
    );

    let galley = ui.painter().layout_no_wrap(
        "Split View".to_string(),
        egui::FontId::proportional(11.5),
        fg,
    );
    let text_pos = egui::pos2(
        icon_rect.right() + 5.0,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);
    resp
}

fn icon_theme_button(ui: &mut egui::Ui, light_mode: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, 22.0), Sense::click());
    if resp.hovered() {
        let bg = if light_mode {
            Color32::from_rgba_unmultiplied(0, 0, 0, 16)
        } else {
            Color32::from_rgb(66, 66, 72)
        };
        ui.painter().rect_filled(rect, Rounding::same(5.0), bg);
    }
    let p = ui.painter();
    let c = rect.center();
    if light_mode {
        // Sun icon (warm amber)
        let sun_col = Color32::from_rgb(235, 145, 15);
        p.circle_filled(c, 4.2, sun_col);
        let stroke = Stroke::new(1.5_f32, sun_col);
        for i in 0..8 {
            let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
            let (s, co) = ang.sin_cos();
            p.line_segment(
                [
                    egui::pos2(c.x + co * 6.2, c.y + s * 6.2),
                    egui::pos2(c.x + co * 8.4, c.y + s * 8.4),
                ],
                stroke,
            );
        }
    } else {
        // Crescent moon icon (cool soft silver-blue)
        let moon_col = Color32::from_rgb(210, 222, 245);
        let cut_col = if resp.hovered() {
            Color32::from_rgb(66, 66, 72)
        } else {
            Color32::from_rgb(38, 38, 42)
        };
        p.circle_filled(egui::pos2(c.x - 0.5, c.y), 6.5, moon_col);
        p.circle_filled(egui::pos2(c.x + 2.8, c.y - 2.0), 5.4, cut_col);
    }
    resp
}

fn icon_close_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), Sense::click());
    let bg = if resp.hovered() {
        Color32::from_rgb(190, 55, 55)
    } else {
        Color32::from_rgb(56, 56, 60)
    };
    ui.painter().rect_filled(rect, Rounding::same(5.0), bg);
    let c = rect.center();
    let stroke = Stroke::new(1.6_f32, Color32::from_rgb(235, 235, 240));
    ui.painter().line_segment([egui::pos2(c.x - 4.0, c.y - 4.0), egui::pos2(c.x + 4.0, c.y + 4.0)], stroke);
    ui.painter().line_segment([egui::pos2(c.x + 4.0, c.y - 4.0), egui::pos2(c.x - 4.0, c.y + 4.0)], stroke);
    resp
}

fn icon_trash_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), Sense::click());
    let bg = if resp.hovered() {
        Color32::from_rgb(160, 52, 52)
    } else {
        Color32::from_rgb(56, 56, 60)
    };
    ui.painter().rect_filled(rect, Rounding::same(5.0), bg);
    let c = rect.center();
    let stroke = Stroke::new(1.3_f32, Color32::from_rgb(235, 235, 240));
    // Lid + handle
    ui.painter().line_segment([egui::pos2(c.x - 5.0, c.y - 4.0), egui::pos2(c.x + 5.0, c.y - 4.0)], stroke);
    ui.painter().line_segment([egui::pos2(c.x - 2.0, c.y - 6.0), egui::pos2(c.x + 2.0, c.y - 6.0)], stroke);
    // Bin body
    let bin = egui::Rect::from_min_max(egui::pos2(c.x - 4.0, c.y - 2.0), egui::pos2(c.x + 4.0, c.y + 6.0));
    ui.painter().rect_stroke(bin, Rounding::same(1.0), stroke);
    resp
}

fn is_text_editable(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "txt"
            | "md"
            | "json"
            | "toml"
            | "yaml"
            | "yml"
            | "ini"
            | "cfg"
            | "conf"
            | "log"
            | "csv"
            | "xml"
            | "html"
            | "htm"
            | "css"
            | "scss"
            | "js"
            | "ts"
            | "jsx"
            | "tsx"
            | "php"
            | "py"
            | "rs"
            | "c"
            | "cpp"
            | "h"
            | "hpp"
            | "java"
            | "kt"
            | "kts"
            | "go"
            | "sql"
            | "sh"
            | "bat"
            | "cmd"
            | "ps1"
            | "gitignore"
            | "env"
    )
}

fn ensure_row_visible(
    ui: &egui::Ui,
    row_idx: usize,
    row_height: f32,
    cur_scroll_y: f32,
    cur_view_h: f32,
) -> Option<f32> {
    let view_h = if cur_view_h > 10.0 {
        cur_view_h
    } else {
        ui.available_height().max(1.0)
    };
    let row_step = row_height + ui.spacing().item_spacing.y;
    let target_top = row_idx as f32 * row_step;
    let target_bottom = target_top + row_height + 16.0;

    if target_top < cur_scroll_y {
        Some(target_top.max(0.0))
    } else if target_bottom > cur_scroll_y + view_h {
        Some((target_bottom - view_h).max(0.0))
    } else {
        None
    }
}

fn group_key_for_entry(entry: &FileEntry, group_by: GroupBy, now_secs: i64) -> (String, i64) {
    match group_by {
        GroupBy::None => (String::new(), 0),
        GroupBy::Type => {
            if entry.is_dir {
                ("Folders".to_string(), 0)
            } else {
                (entry.type_name.clone(), 1)
            }
        }
        GroupBy::DateModified => {
            let age = (now_secs - entry.modified_secs).max(0);
            if age < 86_400 {
                ("Today".to_string(), 0)
            } else if age < 2 * 86_400 {
                ("Yesterday".to_string(), 1)
            } else if age < 7 * 86_400 {
                ("Earlier this week".to_string(), 2)
            } else if age < 30 * 86_400 {
                ("Earlier this month".to_string(), 3)
            } else {
                ("Older".to_string(), 4)
            }
        }
        GroupBy::Size => {
            if entry.is_dir {
                ("Folders".to_string(), 0)
            } else if entry.size == 0 {
                ("Empty (0 KB)".to_string(), 1)
            } else if entry.size < 100 * 1024 {
                ("Tiny (< 100 KB)".to_string(), 2)
            } else if entry.size < 1024 * 1024 {
                ("Small (< 1 MB)".to_string(), 3)
            } else if entry.size < 16 * 1024 * 1024 {
                ("Medium (< 16 MB)".to_string(), 4)
            } else {
                ("Large (>= 16 MB)".to_string(), 5)
            }
        }
        GroupBy::Name => {
            let ch = entry.name_lower.chars().next().unwrap_or('#');
            if ch.is_ascii_alphabetic() {
                (ch.to_ascii_uppercase().to_string(), 1)
            } else if ch.is_ascii_digit() {
                ("0 - 9".to_string(), 0)
            } else {
                ("Symbols".to_string(), 2)
            }
        }
    }
}

enum ContextAction {
    Open(PathBuf, bool),
    OpenFolder(PathBuf),
    Preview(PathBuf),
    OpenWith(PathBuf),
    SetBackground(PathBuf),
    EditNotepadPP(PathBuf),
    OpenTerminal(PathBuf),
    TogglePin(PathBuf),
    Extract(PathBuf, bool),
    CompressZip(PathBuf),
    Cut(PathBuf),
    Copy(PathBuf),
    Paste,
    CopyPath(PathBuf),
    Rename(PathBuf, String),
    Delete(PathBuf),
    Properties(PathBuf),
    OpenInExplorer(PathBuf),
}

fn show_item_context_menu(
    ui: &mut egui::Ui,
    entry: &FileEntry,
    has_notepad_pp: bool,
    can_paste: bool,
    is_searching: bool,
    is_pinned: bool,
    is_builtin_pin: bool,
) -> Option<ContextAction> {
    let mut act = None;
    let open_label = if !entry.is_dir && is_disk_image_path(&entry.path) {
        "Mount & Open"
    } else {
        "Open"
    };
    if ui.button(open_label).clicked() {
        act = Some(ContextAction::Open(entry.path.clone(), entry.is_dir));
        ui.close_menu();
    }
    if ui.button("Preview (Space)").clicked() {
        act = Some(ContextAction::Preview(entry.path.clone()));
        ui.close_menu();
    }
    if !entry.is_dir && ui.button("Open with...").clicked() {
        act = Some(ContextAction::OpenWith(entry.path.clone()));
        ui.close_menu();
    }
    if !entry.is_dir && is_image_path(&entry.path) && ui.button("Set as desktop background").clicked() {
        act = Some(ContextAction::SetBackground(entry.path.clone()));
        ui.close_menu();
    }

    ui.separator();
    if !entry.is_dir
        && has_notepad_pp
        && is_text_editable(&entry.path)
        && ui.button("Edit with Notepad++").clicked()
    {
        act = Some(ContextAction::EditNotepadPP(entry.path.clone()));
        ui.close_menu();
    }
    if entry.is_dir && ui.button("Open in Terminal").clicked() {
        act = Some(ContextAction::OpenTerminal(entry.path.clone()));
        ui.close_menu();
    }
    if entry.is_dir && !is_builtin_pin {
        let pin_label = if is_pinned {
            "Unpin from Quick access"
        } else {
            "Pin to Quick access"
        };
        if ui.button(pin_label).clicked() {
            act = Some(ContextAction::TogglePin(entry.path.clone()));
            ui.close_menu();
        }
    }
    if !entry.is_dir && is_archive_path(&entry.path) {
        if ui.button("Extract Here").clicked() {
            act = Some(ContextAction::Extract(entry.path.clone(), false));
            ui.close_menu();
        }
        let stem = entry
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Extracted");
        if ui.button(format!("Extract to \"{stem}\\\"")).clicked() {
            act = Some(ContextAction::Extract(entry.path.clone(), true));
            ui.close_menu();
        }
    } else if ui.button("Compress to ZIP").clicked() {
        act = Some(ContextAction::CompressZip(entry.path.clone()));
        ui.close_menu();
    }
    if is_searching && ui.button("Open containing folder").clicked() {
        act = Some(ContextAction::OpenFolder(entry.path.clone()));
        ui.close_menu();
    }

    ui.separator();
    if ui.button("Cut (Ctrl+X)").clicked() {
        act = Some(ContextAction::Cut(entry.path.clone()));
        ui.close_menu();
    }
    if ui.button("Copy (Ctrl+C)").clicked() {
        act = Some(ContextAction::Copy(entry.path.clone()));
        ui.close_menu();
    }
    if can_paste && ui.button("Paste (Ctrl+V)").clicked() {
        act = Some(ContextAction::Paste);
        ui.close_menu();
    }
    if ui.button("Copy as path").clicked() {
        act = Some(ContextAction::CopyPath(entry.path.clone()));
        ui.close_menu();
    }

    ui.separator();
    if ui.button("Rename (F2)").clicked() {
        act = Some(ContextAction::Rename(entry.path.clone(), entry.name.clone()));
        ui.close_menu();
    }
    if ui.button("Delete (Del)").clicked() {
        act = Some(ContextAction::Delete(entry.path.clone()));
        ui.close_menu();
    }

    ui.separator();
    if ui.button("Properties (Alt+Enter)").clicked() {
        act = Some(ContextAction::Properties(entry.path.clone()));
        ui.close_menu();
    }
    if ui.button("Open in Windows Explorer").clicked() {
        act = Some(ContextAction::OpenInExplorer(entry.path.clone()));
        ui.close_menu();
    }
    act
}

impl eframe::App for FastExplorerApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.light_mode {
            [236.0 / 255.0, 241.0 / 255.0, 248.0 / 255.0, 1.0]
        } else {
            [18.0 / 255.0, 20.0 / 255.0, 24.0 / 255.0, 1.0]
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.backdrop_applied {
            self.sync_visuals(ctx);
            apply_window_backdrop(self.light_mode);
            if self.last_maximized {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                maximize_active_window();
            }
            self.backdrop_applied = true;
        }
        // Paint screen-aligned blurred desktop wallpaper behind all panels (Liquid Glass / Mica effect without leaking windows behind)
        if let Some(tex) = &self.wallpaper_tex {
            let screen_rect = ctx.screen_rect();
            let ppp = ctx.pixels_per_point().max(0.5);
            let uv = ctx.input(|i| i.viewport().outer_rect).map(|outer| {
                let sw = (self.screen_size.0 / ppp).max(1.0);
                let sh = (self.screen_size.1 / ppp).max(1.0);
                let u0 = (outer.left() / sw).clamp(0.0, 1.0);
                let v0 = (outer.top() / sh).clamp(0.0, 1.0);
                let u1 = (outer.right() / sw).clamp(0.0, 1.0);
                let v1 = (outer.bottom() / sh).clamp(0.0, 1.0);
                egui::Rect::from_min_max(egui::pos2(u0, v0), egui::pos2(u1.max(u0 + 0.05), v1.max(v0 + 0.05)))
            }).unwrap_or(egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)));
            ctx.layer_painter(egui::LayerId::background()).image(
                tex.id(),
                screen_rect,
                uv,
                Color32::WHITE,
            );
        }
        let (vp_max, inner_sz, close_req) = ctx.input(|i| {
            (
                i.viewport().maximized,
                i.viewport().inner_rect.map(|r| [r.width(), r.height()]),
                i.viewport().close_requested(),
            )
        });
        let is_max = is_active_window_maximized()
            .or(vp_max)
            .unwrap_or(self.last_maximized);
        let mut settings_dirty = false;
        if is_max != self.last_maximized {
            self.last_maximized = is_max;
            settings_dirty = true;
        }
        if !is_max {
            if let Some(sz) = inner_sz {
                if sz[0] >= 300.0
                    && sz[1] >= 200.0
                    && ((sz[0] - self.last_win_size[0]).abs() > 2.0
                        || (sz[1] - self.last_win_size[1]).abs() > 2.0)
                {
                    self.last_win_size = sz;
                    if close_req {
                        settings_dirty = true;
                    }
                }
            }
        }
        if settings_dirty || close_req {
            self.save_current_app_settings();
            if close_req {
                self.save_session_now();
            }
        }
        self.drop_target_dir = None;
        let is_focused = ctx.input(|i| i.focused);
        if is_focused && !self.was_focused {
            self.silent_refresh();
            if self.split_enabled {
                self.swap_split_pane();
                self.silent_refresh();
                self.swap_split_pane();
            }
        }
        self.was_focused = is_focused;
        self.poll_workers(ctx);
        self.ensure_folder_size_requested();
        self.handle_shortcuts(ctx);
        self.render_sidebar(ctx);
        self.render_top_bar(ctx);
        self.render_preview_pane(ctx);
        self.render_status_bar(ctx);
        self.render_central_panel(ctx);
        self.render_quick_look(ctx);
        self.render_bg_context_menu(ctx);
        self.render_welcome_setup(ctx);
        self.render_update_modal(ctx);
        self.render_tidy_modal(ctx);
        self.handle_drag_and_drop(ctx);
    }
}

impl FastExplorerApp {
    fn render_tidy_modal(&mut self, ctx: &egui::Context) {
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
            .unwrap_or("Folder");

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

                // Group plan items by FileKind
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
            self.update_status = Some((
                format!("✨ Tidy selesai: {moved_count} file dirapikan."),
                Instant::now(),
            ));
            self.refresh();
        } else if close_modal {
            self.tidy_plan = None;
        }
    }

    fn render_update_modal(&mut self, ctx: &egui::Context) {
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

    fn render_welcome_setup(&mut self, ctx: &egui::Context) {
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

    fn handle_drag_and_drop(&mut self, ctx: &egui::Context) {
        // 1. External / OLE files dropped into Fast Explorer
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            let dst_dir = self
                .drop_target_dir
                .clone()
                .unwrap_or_else(|| self.current_path.clone());
            let is_move = ctx.input(|i| i.modifiers.shift);
            let explicit_copy = ctx.input(|i| i.modifiers.ctrl);
            let paths: Vec<PathBuf> = dropped
                .into_iter()
                .filter_map(|f| f.path)
                .filter(|p| {
                    // Never drop a folder into itself or its own descendant
                    if p == &dst_dir || dst_dir.starts_with(p) {
                        return false;
                    }
                    // Dropping onto the same parent folder is a no-op unless Ctrl is explicitly held
                    if p.parent() == Some(dst_dir.as_path()) && !explicit_copy {
                        return false;
                    }
                    true
                })
                .collect();
            if !paths.is_empty() {
                self.start_file_transfer(ctx, paths, dst_dir, !is_move, false);
            }
        }

        // Visual indicator for external drag hover
        let hovered_external = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovered_external {
            let dst_name = self
                .drop_target_dir
                .as_ref()
                .unwrap_or(&self.current_path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.current_path.display().to_string());
            let is_move = ctx.input(|i| i.modifiers.shift);
            let msg = if is_move {
                format!("Drop to move into {dst_name}")
            } else {
                format!("Drop to copy into {dst_name}")
            };
            if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
                egui::Area::new(egui::Id::new("ext_drop_hint"))
                    .fixed_pos(pos + Vec2::new(14.0, 14.0))
                    .order(egui::Order::Tooltip)
                    .interactable(false)
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(Color32::from_rgb(10, 102, 204))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 5.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(msg).color(Color32::WHITE).size(12.0));
                            });
                    });
            }
        }

        // 2. Native Windows OLE SHDoDragDrop immediately when drag begins (supports Alt+Tab, Taskbar hover, external apps)
        if !self.pending_os_drag.is_empty() {
            let srcs = std::mem::take(&mut self.pending_os_drag);
            self.dragging_paths.clear();
            if start_os_files_drag(&srcs) {
                self.refresh();
            }
            return;
        }

        // 3. Fallback internal drag & drop overlay
        if !self.dragging_paths.is_empty() {
            let srcs = self.dragging_paths.clone();
            let is_copy = ctx.input(|i| i.modifiers.ctrl);
            if ctx.input(|i| i.pointer.any_released()) {
                if let Some(dst) = self.drop_target_dir.clone() {
                    self.start_file_transfer(ctx, srcs, dst, is_copy, false);
                }
                self.dragging_paths.clear();
            } else if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
                if !ctx.screen_rect().contains(pos) {
                    self.dragging_paths.clear();
                    if start_os_files_drag(&srcs) {
                        self.refresh();
                    }
                    return;
                }
                let summary = if srcs.len() == 1 {
                    srcs[0]
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                } else {
                    format!("{} items", srcs.len())
                };
                let label = if let Some(dst) = &self.drop_target_dir {
                    let dst_name = dst
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| dst.display().to_string());
                    if is_copy {
                        format!("Copy {summary} -> {dst_name}")
                    } else {
                        format!("Move {summary} -> {dst_name}")
                    }
                } else if is_copy {
                    format!("Copy: {summary}")
                } else {
                    format!("Move: {summary}")
                };
                egui::Area::new(egui::Id::new("drag_ghost"))
                    .fixed_pos(pos + Vec2::new(14.0, 14.0))
                    .order(egui::Order::Tooltip)
                    .interactable(false)
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(Color32::from_rgb(42, 42, 46))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 5.0))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(10, 132, 255)))
                            .show(ui, |ui| {
                                ui.label(RichText::new(label).color(Color32::WHITE).size(12.0));
                            });
                    });
            }
        }
    }

    fn active_marquee_rect(&self, ctx: &egui::Context) -> Option<egui::Rect> {
        let start = self.marquee_start?;
        let cur = ctx.input(|i| i.pointer.hover_pos())?;
        Some(egui::Rect::from_two_pos(start, cur))
    }

    fn update_marquee_selection(&mut self, ui: &egui::Ui, view_rect: egui::Rect, scroll_id_salt: &str) {
        let ctx = ui.ctx();
        if self.show_quick_look || self.bg_menu_pos.is_some() || ctx.memory(|m| m.any_popup_open()) {
            self.marquee_start = None;
            return;
        }
        if ctx.input(|i| i.pointer.any_released()) {
            self.marquee_start = None;
        }

        if self.marquee_start.is_none()
            && self.dragging_paths.is_empty()
            && !self.marquee_any_item_hovered
            && ui.rect_contains_pointer(view_rect)
            && ctx.input(|i| i.pointer.primary_pressed())
        {
            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                if view_rect.contains(pos) {
                    self.marquee_base = if ctx.input(|i| i.modifiers.ctrl) {
                        self.selected_paths.clone()
                    } else {
                        HashSet::new()
                    };
                    if !ctx.input(|i| i.modifiers.ctrl) {
                        self.selected_paths.clear();
                        self.selected_path = None;
                    }
                    self.marquee_start = Some(pos);
                }
            }
        }

        if let Some(m_rect) = self.active_marquee_rect(ctx) {
            let draw_rect = m_rect.intersect(view_rect);
            ui.painter().rect(
                draw_rect,
                Rounding::same(2.0),
                Color32::from_rgba_unmultiplied(10, 132, 255, 45),
                Stroke::new(1.0_f32, Color32::from_rgb(10, 132, 255)),
            );

            // Auto-scroll when dragging marquee near top/bottom edge of scroll area
            if let Some(cur) = ctx.input(|i| i.pointer.hover_pos()) {
                let scroll_id = ui.make_persistent_id(scroll_id_salt);
                if let Some(mut state) = egui::scroll_area::State::load(ctx, scroll_id) {
                    let mut delta_y = 0.0_f32;
                    if cur.y < view_rect.top() + 28.0 {
                        delta_y = -10.0;
                    } else if cur.y > view_rect.bottom() - 28.0 {
                        delta_y = 10.0;
                    }
                    if delta_y != 0.0 && view_rect.top() <= view_rect.bottom() {
                        state.offset.y = (state.offset.y + delta_y).max(0.0);
                        state.store(ctx, scroll_id);
                        if let Some(s) = &mut self.marquee_start {
                            s.y = (s.y - delta_y).clamp(view_rect.top(), view_rect.bottom());
                        }
                        ctx.request_repaint();
                    }
                }
            }
        }

        // Empty-space background context menu trigger (works anywhere on empty space)
        if !self.marquee_any_item_hovered
            && self.dragging_paths.is_empty()
            && ui.rect_contains_pointer(view_rect)
            && ctx.input(|i| i.pointer.secondary_clicked())
        {
            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                if view_rect.contains(pos) {
                    self.bg_menu_pos = Some(pos);
                }
            }
        }
    }

    fn render_bg_context_menu(&mut self, ctx: &egui::Context) {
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

fn clean_menu_item(ui: &mut egui::Ui, label: &str, text_color: Color32, hover_bg: Color32) -> bool {
    let w = ui.available_width().max(160.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, Rounding::same(7.0), hover_bg);
    }
    ui.painter().text(
        egui::pos2(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        text_color,
    );
    resp.clicked()
}

fn pins_config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("FastExplorer").join("pinned.txt"))
}

fn load_custom_pins() -> Vec<PathBuf> {
    let Some(cfg) = pins_config_path() else {
        return Vec::new();
    };
    let Ok(content) = std::fs::read_to_string(cfg) else {
        return Vec::new();
    };
    content
        .lines()
        .map(|l| PathBuf::from(l.trim()))
        .filter(|p| !p.as_os_str().is_empty() && p.is_dir())
        .collect()
}

fn save_custom_pins(pins: &[PathBuf]) {
    let Some(cfg) = pins_config_path() else {
        return;
    };
    if let Some(parent) = cfg.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body: String = pins
        .iter()
        .map(|p| format!("{}\n", p.display()))
        .collect();
    let _ = std::fs::write(cfg, body);
}

#[derive(Clone, Copy)]
struct AppSettings {
    light_mode: bool,
    maximized: bool,
    width: f32,
    height: f32,
    setup_done: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            light_mode: true,
            maximized: false,
            width: 1120.0,
            height: 720.0,
            setup_done: false,
        }
    }
}

fn app_settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("FastExplorer").join("app_settings.txt"))
}

fn load_app_settings() -> AppSettings {
    let mut cfg = AppSettings::default();
    let Some(path) = app_settings_path() else {
        return cfg;
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return cfg;
    };
    for line in content.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "light_mode" => cfg.light_mode = v.trim() != "false",
                "maximized" => cfg.maximized = v.trim() == "true",
                "setup_done" => cfg.setup_done = v.trim() == "true",
                "width" => {
                    if let Ok(w) = v.trim().parse::<f32>() {
                        if w >= 400.0 {
                            cfg.width = w;
                        }
                    }
                }
                "height" => {
                    if let Ok(h) = v.trim().parse::<f32>() {
                        if h >= 300.0 {
                            cfg.height = h;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    cfg
}

fn save_app_settings(cfg: &AppSettings) {
    let Some(path) = app_settings_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = format!(
        "light_mode={}\nmaximized={}\nwidth={:.0}\nheight={:.0}\nsetup_done={}\n",
        cfg.light_mode, cfg.maximized, cfg.width, cfg.height, cfg.setup_done
    );
    let _ = std::fs::write(path, body);
}

fn session_file_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("FastExplorer").join("session.txt"))
}

fn save_session(sess: &SavedSession) {
    let Some(path) = session_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut out = format!(
        "active={}\nsplit={}\nsplit_path={}\n",
        sess.active_tab,
        sess.split_enabled,
        sess.split_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    );
    for t in &sess.tabs {
        out.push_str(&format!("tab={}\n", t.display()));
    }
    let _ = std::fs::write(path, out);
}

fn load_saved_session() -> Option<SavedSession> {
    let path = session_file_path()?;
    let content = std::fs::read_to_string(path).ok()?;
    let mut active_tab = 0usize;
    let mut split_enabled = false;
    let mut split_path = None;
    let mut tabs = Vec::new();
    for line in content.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let val = v.trim();
            match k.trim() {
                "active" => active_tab = val.parse().unwrap_or(0),
                "split" => split_enabled = val == "true",
                "split_path" => {
                    if !val.is_empty() {
                        split_path = Some(PathBuf::from(val));
                    }
                }
                "tab" => {
                    if !val.is_empty() {
                        tabs.push(PathBuf::from(val));
                    }
                }
                _ => {}
            }
        }
    }
    if tabs.is_empty() {
        return None;
    }
    let active_tab = active_tab.min(tabs.len() - 1);
    Some(SavedSession {
        tabs,
        active_tab,
        split_enabled,
        split_path,
    })
}

fn workspaces_file_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("FastExplorer").join("workspaces.txt"))
}

fn load_workspaces() -> Vec<WorkspacePreset> {
    let mut out = Vec::new();
    let Some(path) = workspaces_file_path() else {
        return out;
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return out;
    };
    for line in content.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 5 {
            continue;
        }
        let name = parts[0].trim().to_string();
        if name.is_empty() {
            continue;
        }
        let active_tab = parts[1].parse().unwrap_or(0);
        let split_enabled = parts[2] == "true";
        let split_path = if parts[3].is_empty() {
            None
        } else {
            Some(PathBuf::from(parts[3]))
        };
        let tabs: Vec<PathBuf> = parts[4..]
            .iter()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .collect();
        if !tabs.is_empty() {
            out.push(WorkspacePreset {
                name,
                tabs,
                active_tab,
                split_enabled,
                split_path,
            });
        }
    }
    out
}

fn save_workspaces(list: &[WorkspacePreset]) {
    let Some(path) = workspaces_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut out = String::new();
    for w in list {
        let clean_name = w.name.replace(['\t', '\n', '\r'], " ");
        let sp = w
            .split_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        out.push_str(&format!(
            "{}\t{}\t{}\t{}",
            clean_name, w.active_tab, w.split_enabled, sp
        ));
        for t in &w.tabs {
            out.push('\t');
            out.push_str(&t.display().to_string());
        }
        out.push('\n');
    }
    let _ = std::fs::write(path, out);
}

fn folder_prefs_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("FastExplorer").join("folder_prefs.txt"))
}

fn load_folder_prefs() -> HashMap<String, FolderPref> {
    let mut map = HashMap::new();
    let Some(cfg) = folder_prefs_path() else {
        return map;
    };
    let Ok(content) = std::fs::read_to_string(cfg) else {
        return map;
    };
    for line in content.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() != 5 {
            continue;
        }
        let sort_col = match parts[1] {
            "modified" => SortCol::Modified,
            "type" => SortCol::Type,
            "size" => SortCol::Size,
            _ => SortCol::Name,
        };
        let sort_dir = match parts[2] {
            "desc" => SortDir::Desc,
            _ => SortDir::Asc,
        };
        let view_mode = match parts[3] {
            "icons" => ViewMode::Icons,
            "thumbnails" => ViewMode::Thumbnails,
            "tiles" => ViewMode::Tiles,
            _ => ViewMode::Details,
        };
        let group_by = match parts[4] {
            "name" => GroupBy::Name,
            "modified" => GroupBy::DateModified,
            "type" => GroupBy::Type,
            "size" => GroupBy::Size,
            _ => GroupBy::None,
        };
        map.insert(
            parts[0].to_string(),
            FolderPref {
                sort_col,
                sort_dir,
                view_mode,
                group_by,
            },
        );
    }
    map
}

fn save_folder_prefs(map: &HashMap<String, FolderPref>) {
    let Some(cfg) = folder_prefs_path() else {
        return;
    };
    if let Some(parent) = cfg.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut out = String::new();
    for (k, v) in map {
        let sc = match v.sort_col {
            SortCol::Name => "name",
            SortCol::Modified => "modified",
            SortCol::Type => "type",
            SortCol::Size => "size",
        };
        let sd = match v.sort_dir {
            SortDir::Asc => "asc",
            SortDir::Desc => "desc",
        };
        let vm = match v.view_mode {
            ViewMode::Details => "details",
            ViewMode::Icons => "icons",
            ViewMode::Thumbnails => "thumbnails",
            ViewMode::Tiles => "tiles",
        };
        let gb = match v.group_by {
            GroupBy::None => "none",
            GroupBy::Name => "name",
            GroupBy::DateModified => "modified",
            GroupBy::Type => "type",
            GroupBy::Size => "size",
        };
        out.push_str(&format!("{k}\t{sc}\t{sd}\t{vm}\t{gb}\n"));
    }
    let _ = std::fs::write(cfg, out);
}

fn local_calendar_now() -> (i64, i64, i64, i64, i64, i64) {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let local_secs = now_secs + 8 * 3600; // UTC+8
    let days = local_secs.div_euclid(86400);
    let rem = local_secs.rem_euclid(86400);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let weekday = (days + 4).rem_euclid(7); // 1970-01-01 was Thursday (4)
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d, weekday, hour, min)
}

fn paint_ring_gauge(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    frac: f32,
    light: bool,
    label: &str,
    text_col: Color32,
) {
    let track_col = if light {
        Color32::from_rgba_unmultiplied(0, 0, 0, 22)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 26)
    };
    painter.circle_stroke(center, radius, Stroke::new(5.0_f32, track_col));

    let segs = 36;
    let active_segs = ((frac.clamp(0.0, 1.0) * segs as f32).round() as usize).max(1);
    let fill_col = if frac >= 0.90 {
        Color32::from_rgb(235, 77, 61)
    } else if frac >= 0.80 {
        Color32::from_rgb(245, 166, 35)
    } else {
        Color32::from_rgb(122, 108, 248)
    };
    let start_ang = -std::f32::consts::FRAC_PI_2;
    let mut pts = Vec::with_capacity(active_segs + 1);
    for i in 0..=active_segs {
        let ang = start_ang + (i as f32 / segs as f32) * std::f32::consts::TAU;
        pts.push(egui::pos2(
            center.x + radius * ang.cos(),
            center.y + radius * ang.sin(),
        ));
    }
    if pts.len() >= 2 {
        painter.add(egui::Shape::line(pts, Stroke::new(5.0_f32, fill_col)));
    }
    painter.text(
        center,
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(11.0),
        text_col,
    );
}

fn collect_home_dashboard_data(places: &[SidebarPlace]) -> HomeDashboardData {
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

fn parse_startup_target() -> (PathBuf, Option<PathBuf>, bool) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut raw_target: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].trim();
        let lower = a.to_lowercase();
        if let Some(rest) = lower.strip_prefix("/select,") {
            let orig_rest = &a[a.len() - rest.len()..];
            raw_target = Some(orig_rest.trim_matches('"').to_string());
            break;
        } else if lower == "/select" && i + 1 < args.len() {
            raw_target = Some(args[i + 1].trim_matches('"').to_string());
            break;
        } else if !a.starts_with('/') && !a.starts_with('-') {
            raw_target = Some(a.trim_matches('"').to_string());
            break;
        }
        i += 1;
    }

    if let Some(t) = raw_target {
        let cleaned = if let Some(rest) = t.strip_prefix("file:///") {
            rest.replace('/', "\\").replace("%20", " ")
        } else {
            t
        };
        let p = PathBuf::from(&cleaned);
        if p.is_file() {
            let dir = p
                .parent()
                .map(|d| d.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("C:\\"));
            return (dir, Some(p), true);
        }
        if p.is_dir() {
            return (p, None, true);
        }
    }

    (PathBuf::from(HOME_PATH), None, false)
}

#[repr(C)]
struct ExceptionRecord {
    exception_code: u32,
}
#[repr(C)]
struct ExceptionPointers {
    exception_record: *const ExceptionRecord,
}
extern "system" fn seh_crash_handler(info: *const ExceptionPointers) -> i32 {
    let code = unsafe {
        if !info.is_null() && !(*info).exception_record.is_null() {
            (*(*info).exception_record).exception_code
        } else {
            0
        }
    };
    let log_path = std::env::temp_dir().join("fast-explorer-crash.log");
    let _ = std::fs::write(log_path, format!("SEH exception code: 0x{code:08X}\n"));
    0 // EXCEPTION_CONTINUE_SEARCH
}

fn main() -> eframe::Result<()> {
    extern "system" {
        fn SetUnhandledExceptionFilter(
            filter: Option<extern "system" fn(*const ExceptionPointers) -> i32>,
        ) -> usize;
    }
    unsafe {
        SetUnhandledExceptionFilter(Some(seh_crash_handler));
    }
    std::panic::set_hook(Box::new(|info| {
        let log_path = std::env::temp_dir().join("fast-explorer-crash.log");
        let _ = std::fs::write(log_path, format!("{info}\n"));
    }));

    disable_system_critical_error_popups();
    cleanup_old_exe_on_startup();
    if std::env::args().any(|a| a == "--uninstall") {
        run_uninstall_cleanup();
        return Ok(());
    }
    // Pass Windows virtual Shell namespaces (Control Panel, Recycle Bin, etc.) straight to explorer.exe
    for a in std::env::args().skip(1) {
        let trimmed = a.trim().trim_matches('"');
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.starts_with("::") || lower.starts_with("shell:") {
            passthrough_to_windows_explorer_arg(trimmed);
            return Ok(());
        }
    }

    let (initial_path, initial_select, has_cli_target) = parse_startup_target();
    let settings = load_app_settings();

    let icon = egui::IconData {
        rgba: include_bytes!("../assets/app_icon_64.rgba").to_vec(),
        width: 64,
        height: 64,
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_decorations(false)
        .with_title("Fast Explorer")
        .with_icon(icon);
    if settings.maximized {
        viewport = viewport.with_maximized(true);
    } else {
        viewport = viewport.with_inner_size([settings.width, settings.height]);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let res = eframe::run_native(
        "Fast Explorer",
        options,
        Box::new(move |cc| {
            Ok(Box::new(FastExplorerApp::new(
                cc,
                initial_path,
                initial_select,
                has_cli_target,
                settings,
            )))
        }),
    );
    if let Err(ref err) = res {
        let log_path = std::env::temp_dir().join("fast-explorer-crash.log");
        let _ = std::fs::write(log_path, format!("run_native error: {err:?}\n"));
    }
    res
}
