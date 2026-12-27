use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::Color32;

use crate::fs_worker::{format_size, FileEntry};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FileKind {
    Videos,
    Images,
    Pdfs,
    Documents,
    Installers,
    Archives,
    Audio,
    Other,
}

impl FileKind {
    pub fn label(self) -> &'static str {
        match self {
            FileKind::Videos => "Videos",
            FileKind::Images => "Images",
            FileKind::Pdfs => "PDFs",
            FileKind::Documents => "Documents",
            FileKind::Installers => "Installers",
            FileKind::Archives => "Archives",
            FileKind::Audio => "Audio",
            FileKind::Other => "Other",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            FileKind::Videos => "🎬",
            FileKind::Images => "🖼",
            FileKind::Pdfs => "📄",
            FileKind::Documents => "📝",
            FileKind::Installers => "📦",
            FileKind::Archives => "🗜",
            FileKind::Audio => "🎵",
            FileKind::Other => "•••",
        }
    }

    /// (back_tab_color, front_pocket_color)
    pub fn colors(self) -> (Color32, Color32) {
        match self {
            FileKind::Videos => (Color32::from_rgb(13, 122, 138), Color32::from_rgb(38, 168, 184)),
            FileKind::Images => (Color32::from_rgb(204, 110, 14), Color32::from_rgb(236, 150, 38)),
            FileKind::Pdfs => (Color32::from_rgb(184, 45, 45), Color32::from_rgb(223, 75, 75)),
            FileKind::Documents => (Color32::from_rgb(28, 106, 212), Color32::from_rgb(63, 142, 247)),
            FileKind::Installers => (Color32::from_rgb(86, 96, 110), Color32::from_rgb(132, 144, 158)),
            FileKind::Archives => (Color32::from_rgb(106, 79, 216), Color32::from_rgb(139, 116, 242)),
            FileKind::Audio => (Color32::from_rgb(189, 63, 127), Color32::from_rgb(226, 100, 164)),
            FileKind::Other => (Color32::from_rgb(108, 114, 125), Color32::from_rgb(149, 155, 166)),
        }
    }

    pub fn accent(self) -> Color32 {
        self.colors().1
    }
}

pub fn is_actively_downloading(path: &Path) -> bool {
    let name_lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if name_lower.starts_with("~$") || name_lower == "desktop.ini" || name_lower == "thumbs.db" {
        return true;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "crdownload" | "part" | "tmp" | "opdownload" | "download" | "!ut" | "aria2" | "partial"
    )
}

pub fn classify_file(path: &Path) -> FileKind {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" | "m4v" => FileKind::Videos,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "svg" | "heic" | "heif"
        | "tif" | "tiff" | "psd" | "avif" => FileKind::Images,
        "pdf" => FileKind::Pdfs,
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf" | "csv" | "odt"
        | "ods" | "odp" | "epub" | "json" | "xml" | "html" | "htm" => FileKind::Documents,
        "exe" | "msi" | "msix" | "msixbundle" | "appx" | "iso" | "img" | "bat" | "cmd" => {
            FileKind::Installers
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "xz" | "bz2" => FileKind::Archives,
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "wma" => FileKind::Audio,
        _ => FileKind::Other,
    }
}

#[derive(Clone)]
pub struct KindSummary {
    pub kind: FileKind,
    pub count: usize,
    pub bytes: u64,
}

#[derive(Clone)]
pub struct TidySuggestion {
    pub title: String,
    pub subtitle: String,
    pub paths: Vec<PathBuf>,
}

#[derive(Clone, Default)]
pub struct DeepFolderInsights {
    pub total_folders: usize,
    pub total_files: usize,
    pub total_bytes: u64,
    pub kinds: Vec<KindSummary>,
    pub done: bool,
}

fn build_kind_summaries(by_kind: &HashMap<FileKind, (usize, u64)>) -> Vec<KindSummary> {
    let mut kinds: Vec<KindSummary> = by_kind
        .iter()
        .map(|(&kind, &(count, bytes))| KindSummary { kind, count, bytes })
        .collect();
    kinds.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| b.count.cmp(&a.count)));
    kinds
}

/// Recursively walks an entire drive or folder tree on a background thread,
/// streaming progressive per-kind storage breakdowns without blocking the UI.
pub fn scan_folder_deep_progressive(
    root: &Path,
    seq: u64,
    active_seq: &AtomicU64,
    mut on_progress: impl FnMut(DeepFolderInsights),
) {
    let mut stack = vec![root.to_path_buf()];
    let mut total_folders = 0usize;
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;
    let mut by_kind: HashMap<FileKind, (usize, u64)> = HashMap::new();
    let mut last_emit = Instant::now();
    let mut visited_entries = 0usize;

    while let Some(dir) = stack.pop() {
        if active_seq.load(Ordering::Relaxed) != seq {
            return;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            visited_entries += 1;
            if visited_entries & 511 == 0 {
                if active_seq.load(Ordering::Relaxed) != seq {
                    return;
                }
                if last_emit.elapsed() >= Duration::from_millis(140) {
                    last_emit = Instant::now();
                    on_progress(DeepFolderInsights {
                        total_folders,
                        total_files,
                        total_bytes,
                        kinds: build_kind_summaries(&by_kind),
                        done: false,
                    });
                }
            }

            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if name.eq_ignore_ascii_case("$RECYCLE.BIN")
                        || name.eq_ignore_ascii_case("System Volume Information")
                    {
                        continue;
                    }
                }
                total_folders += 1;
                stack.push(path);
            } else if ft.is_file() {
                let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                total_files += 1;
                total_bytes = total_bytes.saturating_add(sz);
                let kind = classify_file(&path);
                let slot = by_kind.entry(kind).or_insert((0, 0));
                slot.0 += 1;
                slot.1 = slot.1.saturating_add(sz);
            }
        }
    }

    if active_seq.load(Ordering::Relaxed) == seq {
        on_progress(DeepFolderInsights {
            total_folders,
            total_files,
            total_bytes,
            kinds: build_kind_summaries(&by_kind),
            done: true,
        });
    }
}

#[derive(Clone, Default)]
pub struct FolderInsights {
    pub folder_count: usize,
    pub loose_file_count: usize,
    pub total_bytes: u64,
    pub active_downloads: usize,
    pub kinds: Vec<KindSummary>,
    pub suggestions: Vec<TidySuggestion>,
}

fn is_likely_duplicate_name(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    if lower.ends_with(" - copy") || lower.ends_with("_copy") {
        return true;
    }
    if let Some(open) = stem.rfind(" (") {
        if stem.ends_with(')') && open + 2 < stem.len() - 1 {
            let inside = &stem[open + 2..stem.len() - 1];
            if !inside.is_empty() && inside.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

pub fn analyze_folder(entries: &[FileEntry]) -> FolderInsights {
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let old_cutoff = now_secs - 90 * 86_400;

    let mut folder_count = 0usize;
    let mut loose_file_count = 0usize;
    let mut total_bytes = 0u64;
    let mut active_downloads = 0usize;
    let mut by_kind: HashMap<FileKind, (usize, u64)> = HashMap::new();

    let mut installers: Vec<&FileEntry> = Vec::new();
    let mut duplicates: Vec<&FileEntry> = Vec::new();
    let mut untouched_90d: Vec<&FileEntry> = Vec::new();
    let mut seen_size_ext: HashMap<(u64, String), usize> = HashMap::new();

    for e in entries {
        if e.is_dir {
            folder_count += 1;
            continue;
        }
        loose_file_count += 1;
        total_bytes = total_bytes.saturating_add(e.size);

        if is_actively_downloading(&e.path) {
            active_downloads += 1;
            continue;
        }

        let kind = classify_file(&e.path);
        let slot = by_kind.entry(kind).or_insert((0, 0));
        slot.0 += 1;
        slot.1 = slot.1.saturating_add(e.size);

        if kind == FileKind::Installers {
            installers.push(e);
        }

        let stem = e
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let ext = e
            .path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let dup_by_name = is_likely_duplicate_name(stem);
        let dup_by_size = if e.size >= 32 * 1024 {
            let c = seen_size_ext.entry((e.size, ext)).or_insert(0);
            *c += 1;
            *c > 1
        } else {
            false
        };
        if dup_by_name || dup_by_size {
            duplicates.push(e);
        }

        if e.modified_secs > 0 && e.modified_secs < old_cutoff {
            untouched_90d.push(e);
        }
    }

    let mut kinds: Vec<KindSummary> = by_kind
        .into_iter()
        .map(|(kind, (count, bytes))| KindSummary { kind, count, bytes })
        .collect();
    kinds.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| b.count.cmp(&a.count)));

    let mut suggestions = Vec::new();
    if !installers.is_empty() {
        let sz: u64 = installers.iter().map(|e| e.size).sum();
        let sample = installers
            .iter()
            .max_by_key(|e| e.size)
            .map(|e| e.name.as_str())
            .unwrap_or("");
        let title = format!(
            "{} installer{} · {}",
            installers.len(),
            if installers.len() > 1 { "s" } else { "" },
            format_size(sz)
        );
        let subtitle = if installers.len() == 1 {
            format!("{sample} — installer bisa dihapus jika sudah terpasang.")
        } else {
            format!("Termasuk {sample} dan lainnya.")
        };
        suggestions.push(TidySuggestion {
            title,
            subtitle,
            paths: installers.iter().map(|e| e.path.clone()).collect(),
        });
    }
    if !duplicates.is_empty() {
        let sz: u64 = duplicates.iter().map(|e| e.size).sum();
        let sample = duplicates[0].name.as_str();
        suggestions.push(TidySuggestion {
            title: format!(
                "{} likely duplicate{} · {}",
                duplicates.len(),
                if duplicates.len() > 1 { "s" } else { "" },
                format_size(sz)
            ),
            subtitle: format!("Misalnya {sample}"),
            paths: duplicates.iter().map(|e| e.path.clone()).collect(),
        });
    }
    if !untouched_90d.is_empty() {
        let sz: u64 = untouched_90d.iter().map(|e| e.size).sum();
        suggestions.push(TidySuggestion {
            title: format!("{} file > 90 hari · {}", untouched_90d.len(), format_size(sz)),
            subtitle: "File belum tersentuh lebih dari 90 hari.".to_string(),
            paths: untouched_90d.iter().map(|e| e.path.clone()).collect(),
        });
    }

    FolderInsights {
        folder_count,
        loose_file_count,
        total_bytes,
        active_downloads,
        kinds,
        suggestions,
    }
}

#[derive(Clone)]
pub struct TidyPlanItem {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub kind: FileKind,
    pub size: u64,
}

pub fn build_tidy_plan(dir: &Path, entries: &[FileEntry]) -> (Vec<TidyPlanItem>, usize) {
    let mut plan = Vec::new();
    let mut skipped_downloading = 0usize;
    let mut reserved_dsts: HashSet<PathBuf> = HashSet::new();

    for e in entries {
        if e.is_dir {
            continue;
        }
        if is_actively_downloading(&e.path) {
            skipped_downloading += 1;
            continue;
        }
        let kind = classify_file(&e.path);
        let kind_dir = dir.join(kind.label());
        let Some(fname) = e.path.file_name() else {
            continue;
        };
        let mut dst = kind_dir.join(fname);
        if dst.exists() || reserved_dsts.contains(&dst) {
            let stem = e.path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
            let ext = e
                .path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| format!(".{s}"))
                .unwrap_or_default();
            let mut idx = 2;
            loop {
                let cand = kind_dir.join(format!("{stem} ({idx}){ext}"));
                if !cand.exists() && !reserved_dsts.contains(&cand) {
                    dst = cand;
                    break;
                }
                idx += 1;
            }
        }
        reserved_dsts.insert(dst.clone());
        plan.push(TidyPlanItem {
            src: e.path.clone(),
            dst,
            kind,
            size: e.size,
        });
    }

    (plan, skipped_downloading)
}

pub fn execute_tidy_plan(plan: &[TidyPlanItem]) -> Vec<(PathBuf, PathBuf)> {
    let mut moved = Vec::new();
    for item in plan {
        if let Some(parent) = item.dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::rename(&item.src, &item.dst).is_ok() {
            moved.push((item.src.clone(), item.dst.clone()));
        }
    }
    moved
}

pub fn undo_tidy_moves(moves: &[(PathBuf, PathBuf)]) -> usize {
    let mut restored = 0usize;
    let mut parent_dirs: HashSet<PathBuf> = HashSet::new();
    for (orig_src, moved_dst) in moves.iter().rev() {
        if let Some(parent) = moved_dst.parent() {
            parent_dirs.insert(parent.to_path_buf());
        }
        if moved_dst.exists() && !orig_src.exists() {
            if std::fs::rename(moved_dst, orig_src).is_ok() {
                restored += 1;
            }
        }
    }
    for dir in parent_dirs {
        let _ = std::fs::remove_dir(&dir); // only removes if empty
    }
    restored
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn sdf_rounded_rect(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hx = (x1 - x0) * 0.5 - r;
    let hy = (y1 - y0) * 0.5 - r;
    let dx = (px - cx).abs() - hx;
    let dy = (py - cy).abs() - hy;
    let out = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inn = dx.max(dy).min(0.0);
    out + inn - r
}

#[inline]
fn sdf_rot_rounded_rect(
    px: f32,
    py: f32,
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    angle_rad: f32,
    r: f32,
) -> f32 {
    let (s, c) = angle_rad.sin_cos();
    let rx = px - cx;
    let ry = py - cy;
    let lx = rx * c + ry * s;
    let ly = -rx * s + ry * c;
    let dx = lx.abs() - (half_w - r);
    let dy = ly.abs() - (half_h - r);
    let out = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inn = dx.max(dy).min(0.0);
    out + inn - r
}

#[inline]
fn alpha_blend(dst: &mut [f32; 4], src: [f32; 4]) {
    let sa = src[3].clamp(0.0, 1.0);
    if sa <= 0.0001 {
        return;
    }
    let da = dst[3];
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0001 {
        *dst = [0.0; 4];
        return;
    }
    for c in 0..3 {
        dst[c] = (src[c] * sa + dst[c] * da * (1.0 - sa)) / out_a;
    }
    dst[3] = out_a;
}

fn box_blur_h(src: &[[f32; 4]], dst: &mut [[f32; 4]], w: usize, h: usize, radius: usize) {
    let denom = (radius * 2 + 1) as f32;
    for y in 0..h {
        let row = y * w;
        let mut acc = [0.0_f32; 4];
        for i in -(radius as isize)..=(radius as isize) {
            let x = i.clamp(0, (w - 1) as isize) as usize;
            let p = src[row + x];
            for c in 0..4 {
                acc[c] += p[c];
            }
        }
        for x in 0..w {
            for c in 0..4 {
                dst[row + x][c] = acc[c] / denom;
            }
            let x_out = (x as isize - radius as isize).clamp(0, (w - 1) as isize) as usize;
            let x_in = (x as isize + radius as isize + 1).clamp(0, (w - 1) as isize) as usize;
            let po = src[row + x_out];
            let pi = src[row + x_in];
            for c in 0..4 {
                acc[c] += pi[c] - po[c];
            }
        }
    }
}

fn box_blur_v(src: &[[f32; 4]], dst: &mut [[f32; 4]], w: usize, h: usize, radius: usize) {
    let denom = (radius * 2 + 1) as f32;
    for x in 0..w {
        let mut acc = [0.0_f32; 4];
        for i in -(radius as isize)..=(radius as isize) {
            let y = i.clamp(0, (h - 1) as isize) as usize;
            let p = src[y * w + x];
            for c in 0..4 {
                acc[c] += p[c];
            }
        }
        for y in 0..h {
            for c in 0..4 {
                dst[y * w + x][c] = acc[c] / denom;
            }
            let y_out = (y as isize - radius as isize).clamp(0, (h - 1) as isize) as usize;
            let y_in = (y as isize + radius as isize + 1).clamp(0, (h - 1) as isize) as usize;
            let po = src[y_out * w + x];
            let pi = src[y_in * w + x];
            for c in 0..4 {
                acc[c] += pi[c] - po[c];
            }
        }
    }
}

#[inline]
fn sdf_folder_back(
    px: f32,
    py: f32,
    x0: f32,
    x1: f32,
    tab_top: f32,
    body_top: f32,
    y1: f32,
) -> f32 {
    let r = 20.0_f32;
    let slope_x0 = 92.0_f32;
    let slope_x1 = 126.0_f32;
    let t = smoothstep(slope_x0, slope_x1, px);
    let top_y = tab_top + (body_top - tab_top) * t;

    // Exact tangent rounded corners at all 4 outer corners + smooth C1 S-curve top
    if px < x0 + r && py < tab_top + r {
        let dx = px - (x0 + r);
        let dy = py - (tab_top + r);
        return (dx * dx + dy * dy).sqrt() - r;
    }
    if px > x1 - r && py < body_top + r {
        let dx = px - (x1 - r);
        let dy = py - (body_top + r);
        return (dx * dx + dy * dy).sqrt() - r;
    }
    if px < x0 + r && py > y1 - r {
        let dx = px - (x0 + r);
        let dy = py - (y1 - r);
        return (dx * dx + dy * dy).sqrt() - r;
    }
    if px > x1 - r && py > y1 - r {
        let dx = px - (x1 - r);
        let dy = py - (y1 - r);
        return (dx * dx + dy * dy).sqrt() - r;
    }

    // Approximate perpendicular distance to the smooth sloped top curve
    let d_top = if px >= slope_x0 && px <= slope_x1 {
        let u = (px - slope_x0) / (slope_x1 - slope_x0);
        let dydx = (body_top - tab_top) * 6.0 * u * (1.0 - u) / (slope_x1 - slope_x0);
        (top_y - py) / (1.0 + dydx * dydx).sqrt()
    } else {
        top_y - py
    };
    let d_bot = py - y1;
    let d_left = x0 - px;
    let d_right = px - x1;
    d_top.max(d_bot).max(d_left).max(d_right)
}

/// Generate a 2x-retina Figma-style Glassmorphism folder texture with TRUE Gaussian backdrop blur.
/// Returns (width, height, rgba_bytes). Cached once per color on GPU for 144fps rendering.
pub fn render_glass_folder_rgba(back: Color32, front: Color32) -> (usize, usize, Vec<u8>) {
    let w = 248usize;
    let h = 224usize;
    let mut base = vec![[0.0_f32; 4]; w * h];

    let br = back.r() as f32 / 255.0;
    let bg = back.g() as f32 / 255.0;
    let bb = back.b() as f32 / 255.0;
    let fr = front.r() as f32 / 255.0;
    let fg = front.g() as f32 / 255.0;
    let fb = front.b() as f32 / 255.0;

    let x0 = 12.0_f32;
    let x1 = 236.0_f32;
    let tab_top = 10.0_f32;
    let body_top = 42.0_f32;
    let y1 = 208.0_f32;
    let flap_top = 84.0_f32;

    // Pass 1: Smooth continuous back folder silhouette + 3 fanned white peeking cards
    for y in 0..h {
        let py = y as f32 + 0.5;
        for x in 0..w {
            let px = x as f32 + 0.5;
            let idx = y * w + x;

            let d_back = sdf_folder_back(px, py, x0, x1, tab_top, body_top, y1);
            let back_cov = 1.0 - smoothstep(-0.8, 0.9, d_back);
            if back_cov > 0.001 {
                let vt = ((py - tab_top) / (y1 - tab_top)).clamp(0.0, 1.0);
                let shade = 1.04 - vt * 0.10;
                alpha_blend(
                    &mut base[idx],
                    [
                        (br * shade).clamp(0.0, 1.0),
                        (bg * shade).clamp(0.0, 1.0),
                        (bb * shade).clamp(0.0, 1.0),
                        back_cov,
                    ],
                );
            }

            // 3 Fanned tilted white cards cleanly tucked inside [x0+14 .. x1-14] (zero top clipping!)
            // Card A (back-right tilt)
            let d_c1 = sdf_rot_rounded_rect(px, py, 148.0, 122.0, 48.0, 52.0, 0.22, 14.0);
            let c1_cov = 1.0 - smoothstep(-0.8, 0.9, d_c1);
            if c1_cov > 0.001 {
                alpha_blend(&mut base[idx], [0.95, 0.96, 0.98, c1_cov]);
            }

            // Card B (left tilt)
            let d_c2 = sdf_rot_rounded_rect(px, py, 96.0, 124.0, 46.0, 52.0, -0.16, 14.0);
            let c2_sh = (1.0 - smoothstep(0.0, 7.0, d_c2)) * 0.14;
            if c2_sh > 0.001 && c1_cov > 0.01 {
                alpha_blend(&mut base[idx], [0.0, 0.0, 0.0, c2_sh]);
            }
            let c2_cov = 1.0 - smoothstep(-0.8, 0.9, d_c2);
            if c2_cov > 0.001 {
                alpha_blend(&mut base[idx], [0.98, 0.985, 0.995, c2_cov]);
            }

            // Card C (center hero card rising cleanly with soft gray inner thumbnail)
            let d_c3 = sdf_rot_rounded_rect(px, py, 118.0, 118.0, 50.0, 56.0, -0.32, 16.0);
            let c3_sh = (1.0 - smoothstep(0.0, 8.0, d_c3)) * 0.16;
            if c3_sh > 0.001 && (c1_cov > 0.01 || c2_cov > 0.01) {
                alpha_blend(&mut base[idx], [0.0, 0.0, 0.0, c3_sh]);
            }
            let c3_cov = 1.0 - smoothstep(-0.8, 0.9, d_c3);
            if c3_cov > 0.001 {
                alpha_blend(&mut base[idx], [1.0, 1.0, 1.0, c3_cov]);
                let d_in = sdf_rot_rounded_rect(px, py, 121.0, 127.0, 35.0, 40.0, -0.32, 11.0);
                let in_cov = (1.0 - smoothstep(-0.8, 0.9, d_in)) * c3_cov;
                if in_cov > 0.001 {
                    alpha_blend(&mut base[idx], [0.81, 0.83, 0.86, in_cov]);
                }
            }
        }
    }

    // Pass 2: TRUE 3-pass separable Gaussian blur of the backdrop (radius = 18px at 2x = real Figma frost!)
    let mut blur_a = base.clone();
    let mut blur_b = vec![[0.0_f32; 4]; w * h];
    for _ in 0..3 {
        box_blur_h(&blur_a, &mut blur_b, w, h, 18);
        box_blur_v(&blur_b, &mut blur_a, w, h, 18);
    }

    // Pass 3: Composite sharp upper folder + Gaussian-blurred frosted glass front pocket + specular glass rim + drop shadow
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let py = y as f32 + 0.5;
        for x in 0..w {
            let px = x as f32 + 0.5;
            let idx = y * w + x;
            let mut pix = [0.0_f32; 4];

            // Soft drop shadow underneath folder
            let d_sh = sdf_rounded_rect(px, py, x0 + 6.0, flap_top + 10.0, x1 - 6.0, y1 + 7.0, 24.0);
            let sh_a = (1.0 - smoothstep(-4.0, 12.0, d_sh)) * 0.22;
            if sh_a > 0.001 {
                alpha_blend(&mut pix, [0.0, 0.0, 0.0, sh_a]);
            }

            // Sharp back folder + peeking cards
            alpha_blend(&mut pix, base[idx]);

            // Frosted Glass Front Pocket
            let d_flap = sdf_rounded_rect(px, py, x0, flap_top, x1, y1, 22.0);
            let flap_cov = 1.0 - smoothstep(-0.8, 0.9, d_flap);
            if flap_cov > 0.001 {
                let bp = blur_a[idx];
                // Normalize blurred RGB if alpha < 1 so edges never darken
                let (mut gr, mut gg, mut gb) = if bp[3] > 0.05 {
                    (bp[0], bp[1], bp[2])
                } else {
                    (fr, fg, fb)
                };

                // Blend gentle colored glass tint near bottom & edges + milky frost highlight in upper-center
                let nx = ((px - x0) / (x1 - x0)).clamp(0.0, 1.0);
                let ny = ((py - flap_top) / (y1 - flap_top)).clamp(0.0, 1.0);
                // Distance from bottom/right warm color edge
                let edge_tint = (ny * 0.52 + (nx - 0.5).abs() * 0.42).clamp(0.0, 0.72);
                gr = gr * (1.0 - edge_tint * 0.55) + fr * (edge_tint * 0.55);
                gg = gg * (1.0 - edge_tint * 0.55) + fg * (edge_tint * 0.55);
                gb = gb * (1.0 - edge_tint * 0.55) + fb * (edge_tint * 0.55);

                // Frosted white sheen strongest in upper-left/center (like glass catching overhead light)
                let frost = (0.34 - ny * 0.22).clamp(0.06, 0.36);
                gr = gr * (1.0 - frost) + 1.0 * frost;
                gg = gg * (1.0 - frost) + 1.0 * frost;
                gb = gb * (1.0 - frost) + 1.0 * frost;

                // Replace inside pocket with frosted glass
                pix = [
                    gr * flap_cov + pix[0] * (1.0 - flap_cov),
                    gg * flap_cov + pix[1] * (1.0 - flap_cov),
                    gb * flap_cov + pix[2] * (1.0 - flap_cov),
                    (flap_cov + pix[3] * (1.0 - flap_cov)).clamp(0.0, 1.0),
                ];

                // Crisp luminous frosted glass rim (brighter along top lip!)
                if d_flap > -2.8 && d_flap < 0.8 {
                    let rim = 1.0 - smoothstep(0.0, 2.4, (d_flap + 1.1).abs());
                    let top_boost = if ny < 0.14 { 0.92 } else { 0.52 };
                    alpha_blend(&mut pix, [1.0, 1.0, 1.0, rim * top_boost * flap_cov]);
                }
            }

            let o = idx * 4;
            out[o] = (pix[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[o + 1] = (pix[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[o + 2] = (pix[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            out[o + 3] = (pix[3].clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }

    (w, h, out)
}
