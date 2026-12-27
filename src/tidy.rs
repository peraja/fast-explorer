use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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
