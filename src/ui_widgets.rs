use std::path::{Path, PathBuf};

use eframe::egui;
use egui::{Color32, RichText, Rounding, Sense, Stroke, Vec2};

use crate::fs_worker::{FileEntry, SortDir};
use crate::shell_win::{is_archive_path, is_disk_image_path, is_image_path};
use crate::tidy::FileKind;
use crate::types::{ContextAction, GroupBy, ThemeColors};

#[inline]
pub(crate) fn fit_aspect_size(tex_sz: Vec2, max_w: f32, max_h: f32) -> Vec2 {
    let w = tex_sz.x.max(1.0);
    let h = tex_sz.y.max(1.0);
    let scale = (max_w / w).min(max_h / h);
    Vec2::new((w * scale).max(1.0), (h * scale).max(1.0))
}

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{out}…")
    } else {
        out
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FolderIconKind {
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

pub(crate) fn folder_style_for_name(name: &str) -> (Color32, Color32, FolderIconKind) {
    let lower = name.to_ascii_lowercase();
    if lower.contains("video")
        || lower.contains("movie")
        || lower.contains("film")
        || lower.contains("rekam")
        || lower.contains("clip")
    {
        (Color32::from_rgb(86, 126, 246), Color32::from_rgb(112, 148, 252), FolderIconKind::Video)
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
        (Color32::from_rgb(244, 134, 102), Color32::from_rgb(250, 152, 120), FolderIconKind::Image)
    } else if lower.contains("pdf")
        || lower.contains("invoice")
        || lower.contains("receipt")
        || lower.contains("faktur")
        || lower.contains("nota")
        || lower.contains("shop")
    {
        (Color32::from_rgb(236, 94, 112), Color32::from_rgb(246, 118, 134), FolderIconKind::Pdf)
    } else if lower.contains("doc")
        || lower.contains("surat")
        || lower.contains("office")
        || lower.contains("work")
        || lower.contains("note")
        || lower.contains("catatan")
        || lower.contains("laporan")
    {
        (Color32::from_rgb(242, 180, 62), Color32::from_rgb(250, 198, 88), FolderIconKind::Document)
    } else if lower.contains("music")
        || lower.contains("audio")
        || lower.contains("lagu")
        || lower.contains("sound")
    {
        (Color32::from_rgb(230, 102, 174), Color32::from_rgb(244, 128, 192), FolderIconKind::Audio)
    } else if lower.contains("archive")
        || lower.contains("backup")
        || lower.contains("zip")
        || lower.contains("old")
    {
        (Color32::from_rgb(56, 192, 212), Color32::from_rgb(84, 210, 228), FolderIconKind::Archive)
    } else if lower.contains("download")
        || lower.contains("game")
        || lower.contains("xbox")
        || lower.contains("setup")
        || lower.contains("install")
        || lower.contains("app")
        || lower.contains("program")
    {
        (Color32::from_rgb(242, 146, 72), Color32::from_rgb(250, 166, 98), FolderIconKind::Installer)
    } else if lower.contains("code")
        || lower.contains("dev")
        || lower.contains("project")
        || lower.contains("repo")
    {
        (Color32::from_rgb(52, 194, 134), Color32::from_rgb(78, 214, 156), FolderIconKind::Code)
    } else {
        // Varied harmonious glassmorphism palette by folder name hash
        let hash = lower.bytes().fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
        let palette: [(Color32, Color32); 6] = [
            (Color32::from_rgb(244, 134, 102), Color32::from_rgb(250, 152, 120)), // Coral Peach
            (Color32::from_rgb(96, 142, 248), Color32::from_rgb(124, 164, 252)),  // Sky Blue
            (Color32::from_rgb(142, 114, 244), Color32::from_rgb(166, 140, 250)), // Soft Lavender
            (Color32::from_rgb(64, 196, 146), Color32::from_rgb(92, 214, 168)),   // Mint Emerald
            (Color32::from_rgb(244, 178, 68), Color32::from_rgb(250, 196, 94)),   // Warm Gold
            (Color32::from_rgb(66, 192, 214), Color32::from_rgb(96, 210, 228)),   // Aqua Cyan
        ];
        let (b, f) = palette[hash % palette.len()];
        (b, f, FolderIconKind::Folder)
    }
}

pub(crate) fn kind_vibrant_colors(kind: FileKind) -> (Color32, Color32) {
    match kind {
        FileKind::Videos => (Color32::from_rgb(86, 126, 246), Color32::from_rgb(112, 148, 252)),
        FileKind::Images => (Color32::from_rgb(244, 134, 102), Color32::from_rgb(250, 152, 120)),
        FileKind::Pdfs => (Color32::from_rgb(236, 94, 112), Color32::from_rgb(246, 118, 134)),
        FileKind::Documents => (Color32::from_rgb(242, 180, 62), Color32::from_rgb(250, 198, 88)),
        FileKind::Installers => (Color32::from_rgb(242, 146, 72), Color32::from_rgb(250, 166, 98)),
        FileKind::Archives => (Color32::from_rgb(56, 192, 212), Color32::from_rgb(84, 210, 228)),
        FileKind::Audio => (Color32::from_rgb(230, 102, 174), Color32::from_rgb(244, 128, 192)),
        FileKind::Other => (Color32::from_rgb(138, 150, 174), Color32::from_rgb(162, 174, 196)),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_glass_folder_overlay(
    p: &egui::Painter,
    rect: egui::Rect,
    tex_id: egui::TextureId,
    title: &str,
    subtitle: &str,
    footer: &str,
    hovered: bool,
) {
    let lift = if hovered { -2.5_f32 } else { 0.0 };
    let r = rect.translate(Vec2::new(0.0, lift));

    p.image(
        tex_id,
        r,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );

    // Pocket geometry matches render_glass_folder_rgba (x0=12/248, x1=236/248, flap_top=84/224, y1=208/224)
    let flap = egui::Rect::from_min_max(
        egui::pos2(r.left() + r.width() * (12.0 / 248.0), r.top() + r.height() * (84.0 / 224.0)),
        egui::pos2(r.left() + r.width() * (236.0 / 248.0), r.top() + r.height() * (208.0 / 224.0)),
    );

    let ink_primary = Color32::from_rgb(26, 28, 34);
    let ink_secondary = Color32::from_rgba_unmultiplied(36, 38, 46, 205);
    let ink_muted = Color32::from_rgba_unmultiplied(40, 42, 50, 175);

    let title_sz = (r.width() * 0.108).clamp(11.5, 14.0);
    let sub_sz = (r.width() * 0.082).clamp(9.2, 11.0);
    let foot_sz = (r.width() * 0.068).clamp(8.0, 9.2);
    let pad_l = r.width() * 0.075;

    p.text(
        egui::pos2(flap.left() + pad_l, flap.top() + flap.height() * 0.22),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(title_sz),
        ink_primary,
    );
    p.text(
        egui::pos2(flap.left() + pad_l, flap.top() + flap.height() * 0.44),
        egui::Align2::LEFT_CENTER,
        subtitle,
        egui::FontId::proportional(sub_sz),
        ink_secondary,
    );

    // Delicate top-right (i) circle badge
    let ic = egui::pos2(flap.right() - pad_l - 3.0, flap.top() + flap.height() * 0.22);
    p.circle_stroke(
        ic,
        5.5,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(38, 40, 48, 165)),
    );
    p.text(
        ic,
        egui::Align2::CENTER_CENTER,
        "i",
        egui::FontId::proportional(8.0),
        ink_secondary,
    );

    // Bottom-left metadata caption
    p.text(
        egui::pos2(flap.left() + pad_l, flap.bottom() - flap.height() * 0.15),
        egui::Align2::LEFT_CENTER,
        footer,
        egui::FontId::proportional(foot_sz),
        ink_muted,
    );
}


pub(crate) fn format_drive_gb(bytes: u64) -> String {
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

pub(crate) fn draw_tree_chevron(p: &egui::Painter, center: egui::Pos2, expanded: bool, color: Color32) {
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

pub(crate) fn read_child_dirs(path: &Path, show_hidden: bool) -> Vec<PathBuf> {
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

pub(crate) fn sidebar_tree_folder_row(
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn sidebar_drive_row(
    ui: &mut egui::Ui,
    label: &str,
    tex_id: Option<egui::TextureId>,
    free_bytes: u64,
    total_bytes: u64,
    is_portable: bool,
    selected: bool,
    expanded: bool,
    is_dragging: bool,
    th: &ThemeColors,
) -> (bool, bool, bool, egui::Response) {
    let has_space = total_bytes > 0;
    let h = if has_space {
        48.0
    } else if is_portable {
        38.0
    } else {
        26.0
    };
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
    if !is_portable {
        draw_tree_chevron(&p, chev_rect.center(), expanded, th.text_secondary);
    }

    // Top row: icon + drive/device label
    let icon_rect = egui::Rect::from_min_size(
        egui::pos2(chev_rect.right() + 2.0, rect.top() + 5.0),
        Vec2::splat(17.0),
    );
    if is_portable {
        let ic = if selected {
            Color32::from_rgb(56, 152, 245)
        } else {
            th.text_secondary
        };
        let phone_r = egui::Rect::from_center_size(icon_rect.center(), Vec2::new(11.0, 15.5));
        p.rect_stroke(phone_r, Rounding::same(2.2), Stroke::new(1.3_f32, ic));
        p.line_segment(
            [
                egui::pos2(phone_r.center().x - 2.0, phone_r.bottom() - 2.5),
                egui::pos2(phone_r.center().x + 2.0, phone_r.bottom() - 2.5),
            ],
            Stroke::new(1.2_f32, ic),
        );
    } else if let Some(id) = tex_id {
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
    } else if is_portable {
        p.text(
            egui::pos2(text_left, rect.top() + 23.0),
            egui::Align2::LEFT_TOP,
            "USB Portable Device",
            egui::FontId::proportional(10.5),
            th.text_muted,
        );
        resp = resp.on_hover_text(format!("{label}\nPerangkat USB (MTP/PTP)"));
    }

    (resp.clicked(), chev_resp.clicked(), hovered, resp)
}

#[derive(Clone, Copy)]
pub(crate) enum SidebarIconKind {
    Home,
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Music,
    Videos,
    Folder,
}

pub(crate) fn sidebar_kind_for_label(label: &str) -> SidebarIconKind {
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

pub(crate) fn paint_sidebar_outline_icon(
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

pub(crate) fn sidebar_row(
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

pub(crate) fn header_cell(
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

pub(crate) fn column_splitter(ui: &mut egui::Ui, id_salt: &str, width: f32) -> Option<f32> {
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

pub(crate) fn draw_cell_text(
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
pub(crate) enum WindowBtnKind {
    Minimize,
    Maximize,
    Close,
}

pub(crate) fn traffic_light_button(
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

pub(crate) fn split_view_button(ui: &mut egui::Ui, active: bool, th: &ThemeColors) -> egui::Response {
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

pub(crate) fn icon_theme_button(ui: &mut egui::Ui, light_mode: bool) -> egui::Response {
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

pub(crate) fn icon_close_button(ui: &mut egui::Ui) -> egui::Response {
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

pub(crate) fn icon_trash_button(ui: &mut egui::Ui) -> egui::Response {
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

pub(crate) fn is_text_editable(path: &Path) -> bool {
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

pub(crate) fn ensure_row_visible(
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

pub(crate) fn group_key_for_entry(entry: &FileEntry, group_by: GroupBy, now_secs: i64) -> (String, i64) {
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


pub(crate) fn show_item_context_menu(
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


pub(crate) fn clean_menu_item(ui: &mut egui::Ui, label: &str, text_color: Color32, hover_bg: Color32) -> bool {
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


pub(crate) fn local_calendar_now() -> (i64, i64, i64, i64, i64, i64, String) {
    #[repr(C)]
    #[derive(Default)]
    struct WinSystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(st: *mut WinSystemTime);
        fn GetSystemTime(st: *mut WinSystemTime);
    }
    let mut lt = WinSystemTime::default();
    let mut ut = WinSystemTime::default();
    unsafe {
        GetLocalTime(&mut lt);
        GetSystemTime(&mut ut);
    }
    // Compute exact timezone offset in hours from local vs UTC (handles day rollover cleanly)
    let mut diff_min = (lt.hour as i32 * 60 + lt.minute as i32)
        - (ut.hour as i32 * 60 + ut.minute as i32);
    if diff_min > 14 * 60 {
        diff_min -= 24 * 60;
    } else if diff_min < -12 * 60 {
        diff_min += 24 * 60;
    }
    let tz_label = match diff_min {
        420 => "WIB".to_string(),
        480 => "WITA".to_string(),
        540 => "WIT".to_string(),
        m if m % 60 == 0 => format!("UTC{:+}", m / 60),
        m => format!("UTC{:+}:{:02}", m / 60, (m % 60).abs()),
    };
    (
        lt.year as i64,
        lt.month as i64,
        lt.day as i64,
        lt.day_of_week as i64,
        lt.hour as i64,
        lt.minute as i64,
        tz_label,
    )
}

pub(crate) fn paint_ring_gauge(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    frac: f32,
    light: bool,
    label: &str,
    text_col: Color32,
) {
    let track_col = if light {
        Color32::from_rgb(220, 224, 232)
    } else {
        Color32::from_rgb(54, 57, 68)
    };
    painter.circle_stroke(center, radius, Stroke::new(5.0_f32, track_col));

    let segs = 56;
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

