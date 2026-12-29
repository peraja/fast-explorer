use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crossbeam_channel::{unbounded, Receiver, Sender};
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
};

use crate::shell_win::{
    extract_shell_icon, extract_shell_large_icon, extract_shell_thumbnail, get_file_type_name,
    is_shell_namespace_path, list_shell_folder, render_pdf_page, IconRgba,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortCol {
    Name,
    Modified,
    Type,
    Size,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortDir {
    Asc,
    Desc,
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub name_lower: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_hidden: bool,
    pub size: u64,
    pub modified_secs: i64,
    pub type_name: String,
    pub small_icon_key: String,
    pub large_icon_key: String,
    pub thumb_key: String,
    pub preview_key: String,
    pub use_file_attrs_for_icon: bool,
}

pub struct LoadDirReq {
    pub seq: u64,
    pub path: PathBuf,
}

pub struct LoadDirResp {
    pub seq: u64,
    #[allow(dead_code)]
    pub path: PathBuf,
    pub entries: Vec<FileEntry>,
    pub error: Option<String>,
}

pub struct IconReq {
    pub key: String,
    pub path: PathBuf,
    pub want_thumb: bool,
    pub large: bool,
    pub thumb_size: i32,
    pub pdf_page: u32,
    pub use_file_attrs: bool,
}

pub struct IconResp {
    pub key: String,
    pub rgba: IconRgba,
    pub pdf_info: Option<(PathBuf, u32)>,
}

pub fn spawn_dir_worker(
    rx: Receiver<LoadDirReq>,
    tx: Sender<LoadDirResp>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        while let Ok(mut req) = rx.recv() {
            // Drain to latest request so rapid navigation never queues up stale work
            while let Ok(newer) = rx.try_recv() {
                req = newer;
            }

            let mut entries = Vec::new();
            let mut error = None;
            let mut type_cache: HashMap<String, String> = HashMap::new();

            if is_shell_namespace_path(&req.path) {
                match list_shell_folder(&req.path) {
                    Ok(shell_items) => {
                        for item in shell_items {
                            let name_lower = item.name.to_lowercase();
                            let ext_lower = if item.is_dir {
                                String::new()
                            } else {
                                Path::new(&item.name)
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .map(|e| e.to_lowercase())
                                    .unwrap_or_default()
                            };
                            let type_name = if item.is_dir {
                                "File folder".to_string()
                            } else if let Some(cached) = type_cache.get(&ext_lower) {
                                cached.clone()
                            } else {
                                let t = get_file_type_name(Path::new(&item.name), false);
                                type_cache.insert(ext_lower.clone(), t.clone());
                                t
                            };
                            let small_icon_key = if item.is_dir {
                                format!("dir:{}", item.path.display())
                            } else {
                                format!("file:{}", item.path.display())
                            };
                            let large_icon_key = format!("l{small_icon_key}");
                            let thumb_key = format!("thumb:{}", item.path.display());
                            let preview_key = format!("prev:{}", item.path.display());
                            entries.push(FileEntry {
                                name: item.name,
                                name_lower,
                                path: item.path,
                                is_dir: item.is_dir,
                                is_hidden: false,
                                size: item.size,
                                modified_secs: item.modified_secs,
                                type_name,
                                small_icon_key,
                                large_icon_key,
                                thumb_key,
                                preview_key,
                                use_file_attrs_for_icon: false,
                            });
                        }
                    }
                    Err(e) => {
                        error = Some(e);
                    }
                }
            } else {
                match std::fs::read_dir(&req.path) {
                Ok(rd) => {
                    for item in rd.flatten() {
                        let path = item.path();
                        let name = item.file_name().to_string_lossy().into_owned();
                        let name_lower = name.to_lowercase();
                        let meta = item.metadata().ok();
                        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                        let is_hidden = meta
                            .as_ref()
                            .map(|m| (m.file_attributes() & (0x2 | 0x4)) != 0)
                            .unwrap_or(false);
                        let size = if is_dir {
                            0
                        } else {
                            meta.as_ref().map(|m| m.len()).unwrap_or(0)
                        };
                        let modified_secs = meta
                            .as_ref()
                            .and_then(|m| m.modified().ok())
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0);

                        let ext_lower = if is_dir {
                            String::new()
                        } else {
                            path.extension()
                                .and_then(|e| e.to_str())
                                .map(|e| e.to_lowercase())
                                .unwrap_or_default()
                        };

                        let type_name = if is_dir {
                            "File folder".to_string()
                        } else if let Some(cached) = type_cache.get(&ext_lower) {
                            cached.clone()
                        } else {
                            let t = get_file_type_name(&path, false);
                            type_cache.insert(ext_lower.clone(), t.clone());
                            t
                        };

                        // Preserve per-file icons for .exe/.ico/.lnk and folders; cache other extensions by ext
                        let per_file_icon =
                            is_dir || matches!(ext_lower.as_str(), "exe" | "ico" | "lnk" | "");
                        let small_icon_key = if is_dir {
                            // Keep custom folder icons (Desktop, Downloads, etc.)
                            format!("dir:{}", path.display())
                        } else if per_file_icon {
                            format!("file:{}", path.display())
                        } else {
                            format!("ext:{ext_lower}")
                        };
                        let large_icon_key = format!("l{small_icon_key}");
                        let thumb_key = format!("thumb:{}", path.display());
                        let preview_key = format!("prev:{}", path.display());

                        entries.push(FileEntry {
                            name,
                            name_lower,
                            path,
                            is_dir,
                            is_hidden,
                            size,
                            modified_secs,
                            type_name,
                            small_icon_key,
                            large_icon_key,
                            thumb_key,
                            preview_key,
                            use_file_attrs_for_icon: !per_file_icon,
                        });
                    }
                }
                Err(e) => {
                    error = Some(match e.raw_os_error() {
                        Some(21) | Some(1117) => "__EMPTY_DRIVE__".to_string(),
                        Some(53) | Some(55) | Some(59) | Some(64) | Some(67) | Some(1203)
                        | Some(1222) | Some(1231) | Some(1236) | Some(1326) => {
                            "__NET_OFFLINE__".to_string()
                        }
                        Some(5) => "Akses ditolak untuk folder ini (Access denied).".to_string(),
                        _ => e.to_string(),
                    });
                }
            }
            }

            sort_entries(&mut entries, SortCol::Name, SortDir::Asc);

            let _ = tx.send(LoadDirResp {
                seq: req.seq,
                path: req.path,
                entries,
                error,
            });
            ctx.request_repaint();
        }
    });
}

pub fn sort_entries(entries: &mut [FileEntry], col: SortCol, dir: SortDir) {
    entries.sort_by(|a, b| {
        // Folders always first
        match (a.is_dir, b.is_dir) {
            (true, false) => return std::cmp::Ordering::Less,
            (false, true) => return std::cmp::Ordering::Greater,
            _ => {}
        }
        let ord = match col {
            SortCol::Name => a.name_lower.cmp(&b.name_lower),
            SortCol::Modified => a.modified_secs.cmp(&b.modified_secs),
            SortCol::Type => a.type_name.cmp(&b.type_name).then_with(|| a.name_lower.cmp(&b.name_lower)),
            SortCol::Size => a.size.cmp(&b.size).then_with(|| a.name_lower.cmp(&b.name_lower)),
        };
        match dir {
            SortDir::Asc => ord,
            SortDir::Desc => ord.reverse(),
        }
    });
}

pub fn spawn_icon_worker(
    rx: Receiver<IconReq>,
    tx: Sender<IconResp>,
    ctx: egui::Context,
) {
    // Dedicated MTA thread for WinRT Windows.Data.Pdf rendering
    let (pdf_tx, pdf_rx) = unbounded::<IconReq>();
    let tx_pdf = tx.clone();
    let ctx_pdf = ctx.clone();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        while let Ok(req) = pdf_rx.recv() {
            let mut pdf_info = None;
            let rgba = if let Some((img, count)) = render_pdf_page(&req.path, req.pdf_page, 760) {
                pdf_info = Some((req.path.clone(), count));
                Some(img)
            } else {
                extract_shell_large_icon(&req.path, 256)
            };
            if let Some(rgba) = rgba {
                let _ = tx_pdf.send(IconResp {
                    key: req.key,
                    rgba,
                    pdf_info,
                });
                ctx_pdf.request_repaint();
            }
        }
        unsafe {
            CoUninitialize();
        }
    });

    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }

        while let Ok(req) = rx.recv() {
            let is_pdf = req
                .path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("pdf"))
                .unwrap_or(false);

            if req.want_thumb && req.thumb_size >= 256 && is_pdf {
                let _ = pdf_tx.send(req);
                continue;
            }

            let rgba = if req.want_thumb {
                let sz = if req.thumb_size > 0 { req.thumb_size } else { 96 };
                extract_shell_thumbnail(&req.path, sz)
                    .or_else(|| extract_shell_large_icon(&req.path, sz.min(256)))
                    .or_else(|| extract_shell_icon(&req.path, true, req.use_file_attrs))
            } else if req.large {
                extract_shell_large_icon(&req.path, 64)
                    .or_else(|| extract_shell_icon(&req.path, true, req.use_file_attrs))
            } else {
                extract_shell_icon(&req.path, false, req.use_file_attrs)
            };

            if let Some(rgba) = rgba {
                let _ = tx.send(IconResp {
                    key: req.key,
                    rgba,
                    pdf_info: None,
                });
                ctx.request_repaint();
            }
        }

        unsafe {
            CoUninitialize();
        }
    });
}

pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.0} KB", (b / KB).ceil())
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

pub fn format_timestamp(secs: i64) -> String {
    if secs <= 0 {
        return String::new();
    }
    // Convert unix seconds to local-ish DD/MM/YYYY HH:MM (UTC+8)
    let local_secs = secs + 8 * 3600;
    let days_since_epoch = local_secs.div_euclid(86400);
    let rem = local_secs.rem_euclid(86400);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let (y, m, d) = civil_from_days(days_since_epoch);
    format!("{d:02}/{m:02}/{y:04} {hour:02}:{min:02}")
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

#[allow(dead_code)]
fn _now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub struct FolderSizeReq {
    pub seq: u64,
    pub path: PathBuf,
}

pub struct FolderSizeResp {
    pub seq: u64,
    pub path: PathBuf,
    pub bytes: u64,
    pub done: bool,
}

pub fn spawn_folder_size_worker(
    req_rx: Receiver<FolderSizeReq>,
    resp_tx: Sender<FolderSizeResp>,
    latest_seq: std::sync::Arc<std::sync::atomic::AtomicU64>,
    ctx: egui::Context,
) {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    std::thread::spawn(move || {
        while let Ok(mut req) = req_rx.recv() {
            while let Ok(newer) = req_rx.try_recv() {
                req = newer;
            }
            if req.seq != latest_seq.load(Ordering::Relaxed) {
                continue;
            }
            let mut total: u64 = 0;
            let mut stack: Vec<PathBuf> = vec![req.path.clone()];
            let mut visited: usize = 0;
            let mut last_emit = Instant::now();
            let mut cancelled = false;

            while let Some(dir) = stack.pop() {
                if latest_seq.load(Ordering::Relaxed) != req.seq {
                    cancelled = true;
                    break;
                }
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for entry in rd.flatten() {
                        visited += 1;
                        if (visited & 255) == 0 {
                            if latest_seq.load(Ordering::Relaxed) != req.seq {
                                cancelled = true;
                                break;
                            }
                            if last_emit.elapsed() >= Duration::from_millis(120) {
                                last_emit = Instant::now();
                                let _ = resp_tx.send(FolderSizeResp {
                                    seq: req.seq,
                                    path: req.path.clone(),
                                    bytes: total,
                                    done: false,
                                });
                                ctx.request_repaint();
                            }
                        }
                        if let Ok(ft) = entry.file_type() {
                            if ft.is_symlink() {
                                continue;
                            }
                            if ft.is_dir() {
                                stack.push(entry.path());
                            } else if let Ok(meta) = entry.metadata() {
                                total = total.saturating_add(meta.len());
                            }
                        }
                    }
                }
                if cancelled {
                    break;
                }
            }

            if !cancelled && latest_seq.load(Ordering::Relaxed) == req.seq {
                let _ = resp_tx.send(FolderSizeResp {
                    seq: req.seq,
                    path: req.path,
                    bytes: total,
                    done: true,
                });
                ctx.request_repaint();
            }
        }
    });
}
