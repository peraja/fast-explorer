use std::collections::VecDeque;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::UNIX_EPOCH;

use crossbeam_channel::{Receiver, Sender};

use crate::fs_worker::FileEntry;
use crate::shell_win::{get_drives, get_file_type_name};

struct IndexedItem {
    path: Box<str>,
    name_off: u16,
    flags: u8, // bit 0 = is_dir, bit 1 = is_hidden
    size: u64,
    modified_secs: i64,
}

impl IndexedItem {
    #[inline]
    fn name(&self) -> &str {
        &self.path[self.name_off as usize..]
    }
    #[inline]
    fn is_dir(&self) -> bool {
        (self.flags & 1) != 0
    }
    #[inline]
    fn is_hidden(&self) -> bool {
        (self.flags & 2) != 0
    }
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
    ) {
        return true;
    }
    let s = path.to_string_lossy();
    if s.eq_ignore_ascii_case(r"C:\Windows\WinSxS")
        || s.eq_ignore_ascii_case(r"C:\Windows\Servicing")
        || s.eq_ignore_ascii_case(r"C:\Windows\Installer")
    {
        return true;
    }
    false
}

pub fn spawn_indexer_and_search(
    search_rx: Receiver<SearchReq>,
    search_tx: Sender<SearchResp>,
    ctx: egui::Context,
) -> Arc<IndexStats> {
    let index: Arc<RwLock<Vec<IndexedItem>>> = Arc::new(RwLock::new(Vec::with_capacity(64_000)));
    let stats = Arc::new(IndexStats {
        count: AtomicUsize::new(0),
        indexing: AtomicBool::new(true),
    });

    // Background multi-threaded drive indexer (Everything-style)
    let index_bg = Arc::clone(&index);
    let stats_bg = Arc::clone(&stats);
    let ctx_bg = ctx.clone();

    std::thread::spawn(move || {
        let queue: Arc<Mutex<VecDeque<PathBuf>>> = Arc::new(Mutex::new(VecDeque::new()));
        {
            let mut q = queue.lock().unwrap();
            // Prioritize non-C drives (like D:\) and User profile first so user files index in <1s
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

            handles.push(std::thread::spawn(move || {
                let mut local_batch: Vec<IndexedItem> = Vec::with_capacity(512);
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
                        for item in rd.flatten() {
                            let path = item.path();
                            let name = item.file_name().to_string_lossy().into_owned();
                            let name_lower = name.to_lowercase();
                            let ft = item.file_type().ok();
                            let is_dir = ft.as_ref().map(|t| t.is_dir()).unwrap_or(false);
                            let is_symlink = ft.as_ref().map(|t| t.is_symlink()).unwrap_or(false);

                            if is_dir && !is_symlink && !should_skip_dir(&path, &name_lower) {
                                local_dirs.push(path.clone());
                            }

                            let meta = item.metadata().ok();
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

                            let path_str = path.to_string_lossy().into_owned();
                            let name_off = path_str
                                .rfind(['\\', '/'])
                                .map(|i| i + 1)
                                .unwrap_or(0)
                                .min(u16::MAX as usize) as u16;
                            let mut flags = 0u8;
                            if is_dir {
                                flags |= 1;
                            }
                            if is_hidden {
                                flags |= 2;
                            }
                            local_batch.push(IndexedItem {
                                path: path_str.into_boxed_str(),
                                name_off,
                                flags,
                                size,
                                modified_secs,
                            });
                        }
                    }

                    if !local_dirs.is_empty() {
                        let mut lock = q.lock().unwrap();
                        for d in local_dirs.drain(..) {
                            lock.push_back(d);
                        }
                    }

                    if local_batch.len() >= 512 {
                        let added = local_batch.len();
                        if let Ok(mut w) = idx_ref.write() {
                            w.append(&mut local_batch);
                        }
                        st.count.fetch_add(added, Ordering::Relaxed);
                        ctx_w.request_repaint();
                    }

                    active.fetch_sub(1, Ordering::SeqCst);
                }

                if !local_batch.is_empty() {
                    let added = local_batch.len();
                    if let Ok(mut w) = idx_ref.write() {
                        w.append(&mut local_batch);
                    }
                    st.count.fetch_add(added, Ordering::Relaxed);
                    ctx_w.request_repaint();
                }
            }));
        }

        for h in handles {
            let _ = h.join();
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
            let scope_prefix = if scope_lower.ends_with('\\') {
                scope_lower.clone()
            } else {
                format!("{scope_lower}\\")
            };
            let match_full_path = query_lower.contains('\\') || query_lower.contains('/');

            let mut matched: Vec<(u8, &IndexedItem)> = Vec::new();
            let mut total_matches = 0usize;
            const MAX_RESULTS: usize = 2000;

            let guard = index.read().unwrap();
            for item in guard.iter() {
                if !req.all_drives && !starts_with_icase(&item.path, &scope_prefix) {
                    continue;
                }
                if eq_icase(&item.path, &scope_lower) {
                    continue;
                }

                let target = if match_full_path {
                    &*item.path
                } else {
                    item.name()
                };

                if terms.iter().all(|t| contains_icase(target, t)) {
                    total_matches += 1;
                    if matched.len() < MAX_RESULTS {
                        let name = item.name();
                        let rank = if eq_icase(name, &query_lower) {
                            0
                        } else if starts_with_icase(name, terms[0]) {
                            1
                        } else if item.is_dir() {
                            2
                        } else {
                            3
                        };
                        matched.push((rank, item));
                    }
                }
            }

            matched.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then_with(|| a.1.name().to_lowercase().cmp(&b.1.name().to_lowercase()))
            });

            let mut entries = Vec::with_capacity(matched.len());
            for (_, item) in matched {
                let item_path = PathBuf::from(&*item.path);
                let is_dir = item.is_dir();
                let name = item.name().to_string();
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
                    format!("dir:{}", item.path)
                } else if per_file_icon {
                    format!("file:{}", item.path)
                } else {
                    format!("ext:{ext_lower}")
                };
                let large_icon_key = format!("l{small_icon_key}");
                let thumb_key = format!("thumb:{}", item.path);
                let preview_key = format!("prev:{}", item.path);

                entries.push(FileEntry {
                    name,
                    name_lower,
                    path: item_path,
                    is_dir,
                    is_hidden: item.is_hidden(),
                    size: item.size,
                    modified_secs: item.modified_secs,
                    type_name,
                    small_icon_key,
                    large_icon_key,
                    thumb_key,
                    preview_key,
                    use_file_attrs_for_icon: !per_file_icon,
                });
            }
            drop(guard);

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
