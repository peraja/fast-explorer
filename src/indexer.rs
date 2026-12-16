use std::collections::VecDeque;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::UNIX_EPOCH;

use crossbeam_channel::{Receiver, Sender};

use crate::fs_worker::FileEntry;
use crate::shell_win::{get_drives, get_file_type_name};

#[derive(Clone, Copy)]
struct CompactItem {
    dir_id: u32,
    name_off: u32,
    name_len: u16,
    flags: u8, // bit 0 = is_dir, bit 1 = is_hidden_hint
    _pad: u8,
}

struct SearchIndex {
    dirs: Vec<Box<str>>,
    names: Vec<u8>,
    items: Vec<CompactItem>,
}

impl SearchIndex {
    fn new() -> Self {
        Self {
            dirs: Vec::with_capacity(4096),
            names: Vec::with_capacity(512 * 1024),
            items: Vec::with_capacity(32_768),
        }
    }

    #[inline]
    fn item_name(&self, item: &CompactItem) -> &str {
        let start = item.name_off as usize;
        let end = start + item.name_len as usize;
        std::str::from_utf8(&self.names[start..end]).unwrap_or("")
    }

    #[inline]
    fn item_dir(&self, item: &CompactItem) -> &str {
        &self.dirs[item.dir_id as usize]
    }

    fn full_path_string(&self, item: &CompactItem) -> String {
        let dir = self.item_dir(item);
        let name = self.item_name(item);
        let mut s = String::with_capacity(dir.len() + 1 + name.len());
        s.push_str(dir);
        if !dir.ends_with('\\') {
            s.push('\\');
        }
        s.push_str(name);
        s
    }

    fn shrink_to_fit(&mut self) {
        self.dirs.shrink_to_fit();
        self.names.shrink_to_fit();
        self.items.shrink_to_fit();
    }
}

struct DirBatch {
    dir_path: String,
    entries: Vec<(String, u8)>, // (file_name, flags)
}

#[inline]
fn contains_icase(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        return h.windows(n.len()).any(|w| {
            w.iter()
                .zip(n.iter())
                .all(|(&a, &b)| a.to_ascii_lowercase() == b)
        });
    }
    haystack.to_lowercase().contains(needle_lower)
}

#[inline]
fn starts_with_icase(haystack: &str, needle_lower: &str) -> bool {
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        return h.len() >= n.len()
            && h[..n.len()]
                .iter()
                .zip(n.iter())
                .all(|(&a, &b)| a.to_ascii_lowercase() == b);
    }
    haystack.to_lowercase().starts_with(needle_lower)
}

#[inline]
fn eq_icase(a: &str, b_lower: &str) -> bool {
    if a.is_ascii() && b_lower.is_ascii() {
        let ab = a.as_bytes();
        let bb = b_lower.as_bytes();
        return ab.len() == bb.len()
            && ab
                .iter()
                .zip(bb.iter())
                .all(|(&x, &y)| x.to_ascii_lowercase() == y);
    }
    a.to_lowercase() == b_lower
}

pub struct SearchReq {
    pub seq: u64,
    pub query: String,
    pub scope_path: PathBuf,
    pub all_drives: bool,
}

pub struct SearchResp {
    pub seq: u64,
    pub entries: Vec<FileEntry>,
    pub total_matches: usize,
}

pub struct IndexStats {
    pub count: AtomicUsize,
    pub indexing: AtomicBool,
}

fn should_skip_dir(path: &Path, name_lower: &str) -> bool {
    if matches!(
        name_lower,
        "$recycle.bin"
            | "system volume information"
            | "$windows.~bt"
            | "$windows.~ws"
            | "recovery"
            | "winsxs"
            | "node_modules"
            | ".git"
            | "__pycache__"
            | "cache"
            | "cache_data"
            | "code cache"
            | "gpucache"
            | "dawncache"
            | "temp"
            | "tmp"
    ) {
        return true;
    }
    let s = path.to_string_lossy();
    if s.eq_ignore_ascii_case(r"C:\Windows\WinSxS")
        || s.eq_ignore_ascii_case(r"C:\Windows\Servicing")
        || s.eq_ignore_ascii_case(r"C:\Windows\Installer")
        || s.eq_ignore_ascii_case(r"C:\Windows\SoftwareDistribution")
    {
        return true;
    }
    false
}

fn flush_batches(idx_ref: &Arc<RwLock<SearchIndex>>, batches: &mut Vec<DirBatch>) -> usize {
    let mut added = 0usize;
    if let Ok(mut w) = idx_ref.write() {
        for batch in batches.drain(..) {
            if batch.entries.is_empty() {
                continue;
            }
            let dir_id = w.dirs.len() as u32;
            w.dirs.push(batch.dir_path.into_boxed_str());
            for (name, flags) in batch.entries {
                let bytes = name.as_bytes();
                let name_len = bytes.len().min(u16::MAX as usize);
                if w.names.len() + name_len > u32::MAX as usize {
                    break;
                }
                let name_off = w.names.len() as u32;
                w.names.extend_from_slice(&bytes[..name_len]);
                w.items.push(CompactItem {
                    dir_id,
                    name_off,
                    name_len: name_len as u16,
                    flags,
                    _pad: 0,
                });
                added += 1;
            }
        }
    }
    added
}

pub fn spawn_indexer_and_search(
    search_rx: Receiver<SearchReq>,
    search_tx: Sender<SearchResp>,
    ctx: egui::Context,
) -> Arc<IndexStats> {
    let index: Arc<RwLock<SearchIndex>> = Arc::new(RwLock::new(SearchIndex::new()));
    let stats = Arc::new(IndexStats {
        count: AtomicUsize::new(0),
        indexing: AtomicBool::new(true),
    });

    // Background multi-threaded drive indexer (compact Parent-ID + Flat Arena)
    let index_bg = Arc::clone(&index);
    let stats_bg = Arc::clone(&stats);
    let ctx_bg = ctx.clone();

    std::thread::spawn(move || {
        let home_lower = std::env::var_os("USERPROFILE")
            .map(|h| PathBuf::from(h).to_string_lossy().to_lowercase());
        let queue: Arc<Mutex<VecDeque<PathBuf>>> = Arc::new(Mutex::new(VecDeque::new()));
        {
            let mut q = queue.lock().unwrap();
            // Prioritize User profile & non-C drives first so user files index in <1s
            if let Some(home) = std::env::var_os("USERPROFILE") {
                q.push_back(PathBuf::from(home));
            }
            for drv in get_drives() {
                if !drv.path.to_string_lossy().eq_ignore_ascii_case("C:\\") {
                    q.push_back(drv.path);
                }
            }
            q.push_back(PathBuf::from("C:\\"));
        }

        let active_workers = Arc::new(AtomicUsize::new(0));
        let num_threads = 4;
        let mut handles = Vec::with_capacity(num_threads);

        for _ in 0..num_threads {
            let q = Arc::clone(&queue);
            let idx_ref = Arc::clone(&index_bg);
            let st = Arc::clone(&stats_bg);
            let active = Arc::clone(&active_workers);
            let ctx_w = ctx_bg.clone();
            let home_skip = home_lower.clone();

            handles.push(std::thread::spawn(move || {
                let mut local_batches: Vec<DirBatch> = Vec::with_capacity(32);
                let mut local_count = 0usize;
                let mut local_dirs: Vec<PathBuf> = Vec::with_capacity(64);

                loop {
                    let next_dir = {
                        let mut lock = q.lock().unwrap();
                        if let Some(d) = lock.pop_front() {
                            active.fetch_add(1, Ordering::SeqCst);
                            Some(d)
                        } else {
                            None
                        }
                    };

                    let Some(dir) = next_dir else {
                        if active.load(Ordering::SeqCst) == 0 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(15));
                        continue;
                    };

                    if let Ok(rd) = std::fs::read_dir(&dir) {
                        let mut dir_entries: Vec<(String, u8)> = Vec::new();
                        for item in rd.flatten() {
                            let name = item.file_name().to_string_lossy().into_owned();
                            let ft = item.file_type().ok();
                            let is_dir = ft.as_ref().map(|t| t.is_dir()).unwrap_or(false);
                            let is_symlink = ft.as_ref().map(|t| t.is_symlink()).unwrap_or(false);

                            if is_dir && !is_symlink {
                                let path = item.path();
                                let name_lower = name.to_lowercase();
                                // Avoid re-indexing USERPROFILE when scanning C:\Users
                                let is_dup_home = home_skip
                                    .as_deref()
                                    .map(|h| path.to_string_lossy().eq_ignore_ascii_case(h))
                                    .unwrap_or(false);
                                if !is_dup_home && !should_skip_dir(&path, &name_lower) {
                                    local_dirs.push(path);
                                }
                            }

                            let mut flags = 0u8;
                            if is_dir {
                                flags |= 1;
                            }
                            if name.starts_with('.') {
                                flags |= 2;
                            }
                            dir_entries.push((name, flags));
                        }
                        if !dir_entries.is_empty() {
                            local_count += dir_entries.len();
                            local_batches.push(DirBatch {
                                dir_path: dir.to_string_lossy().into_owned(),
                                entries: dir_entries,
                            });
                        }
                    }

                    if !local_dirs.is_empty() {
                        let mut lock = q.lock().unwrap();
                        for d in local_dirs.drain(..) {
                            lock.push_back(d);
                        }
                    }

                    if local_count >= 1024 {
                        let added = flush_batches(&idx_ref, &mut local_batches);
                        local_count = 0;
                        if added > 0 {
                            st.count.fetch_add(added, Ordering::Relaxed);
                            ctx_w.request_repaint();
                        }
                    }

                    active.fetch_sub(1, Ordering::SeqCst);
                }

                if !local_batches.is_empty() {
                    let added = flush_batches(&idx_ref, &mut local_batches);
                    if added > 0 {
                        st.count.fetch_add(added, Ordering::Relaxed);
                        ctx_w.request_repaint();
                    }
                }
            }));
        }

        for h in handles {
            let _ = h.join();
        }
        if let Ok(mut w) = index_bg.write() {
            w.shrink_to_fit();
        }
        stats_bg.indexing.store(false, Ordering::Release);
        ctx_bg.request_repaint();
    });

    // Dedicated instant search thread
    std::thread::spawn(move || {
        while let Ok(mut req) = search_rx.recv() {
            while let Ok(newer) = search_rx.try_recv() {
                req = newer;
            }

            let query_lower = req.query.trim().to_lowercase();
            if query_lower.is_empty() {
                let _ = search_tx.send(SearchResp {
                    seq: req.seq,
                    entries: Vec::new(),
                    total_matches: 0,
                });
                ctx.request_repaint();
                continue;
            }

            let terms: Vec<&str> = query_lower.split_whitespace().collect();
            let scope_lower = req.scope_path.to_string_lossy().to_lowercase();
            let scope_trim = scope_lower.trim_end_matches('\\');
            let scope_prefix = format!("{scope_trim}\\");
            let match_full_path = query_lower.contains('\\') || query_lower.contains('/');

            const MAX_RESULTS: usize = 500;
            let mut matched: Vec<(u8, String, String, bool)> = Vec::new(); // (rank, name, full_path, is_dir)
            let mut total_matches = 0usize;

            {
                let guard = index.read().unwrap();
                let dir_in_scope: Vec<bool> = if req.all_drives {
                    Vec::new()
                } else {
                    guard
                        .dirs
                        .iter()
                        .map(|d| {
                            let dt = d.trim_end_matches('\\');
                            eq_icase(dt, scope_trim) || starts_with_icase(d, &scope_prefix)
                        })
                        .collect()
                };

                for item in &guard.items {
                    if !req.all_drives && !dir_in_scope[item.dir_id as usize] {
                        continue;
                    }

                    let name = guard.item_name(item);
                    let is_match = if match_full_path {
                        let full = guard.full_path_string(item);
                        terms.iter().all(|t| contains_icase(&full, t))
                    } else {
                        terms.iter().all(|t| contains_icase(name, t))
                    };

                    if is_match {
                        total_matches += 1;
                        if matched.len() < MAX_RESULTS {
                            let is_dir = (item.flags & 1) != 0;
                            let rank = if eq_icase(name, &query_lower) {
                                0
                            } else if starts_with_icase(name, terms[0]) {
                                1
                            } else if is_dir {
                                2
                            } else {
                                3
                            };
                            let full = guard.full_path_string(item);
                            matched.push((rank, name.to_string(), full, is_dir));
                        }
                    }
                }
            }

            matched.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
            });

            let mut entries = Vec::with_capacity(matched.len());
            for (_, name, full_path, is_dir) in matched {
                let item_path = PathBuf::from(&full_path);
                let meta = std::fs::metadata(&item_path).ok();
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

                let name_lower = name.to_lowercase();
                let ext_lower = if is_dir {
                    String::new()
                } else {
                    item_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_lowercase())
                        .unwrap_or_default()
                };
                let type_name = if is_dir {
                    "File folder".to_string()
                } else {
                    get_file_type_name(&item_path, false)
                };
                let per_file_icon =
                    is_dir || matches!(ext_lower.as_str(), "exe" | "ico" | "lnk" | "");
                let small_icon_key = if is_dir {
                    format!("dir:{full_path}")
                } else if per_file_icon {
                    format!("file:{full_path}")
                } else {
                    format!("ext:{ext_lower}")
                };
                let large_icon_key = format!("l{small_icon_key}");
                let thumb_key = format!("thumb:{full_path}");
                let preview_key = format!("prev:{full_path}");

                entries.push(FileEntry {
                    name,
                    name_lower,
                    path: item_path,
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

            let _ = search_tx.send(SearchResp {
                seq: req.seq,
                entries,
                total_matches,
            });
            ctx.request_repaint();
        }
    });

    stats
}
