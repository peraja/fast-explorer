use std::collections::VecDeque;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::UNIX_EPOCH;

use crossbeam_channel::{Receiver, Sender};

use crate::fs_worker::FileEntry;
use crate::shell_win::{get_drives, get_file_type_name};

#[derive(Clone)]
pub struct IndexedItem {
    pub name: String,
    pub name_lower: String,
    pub path: PathBuf,
    pub path_lower: String,
    pub is_dir: bool,
    pub is_hidden: bool,
    pub size: u64,
    pub modified_secs: i64,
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

                            let path_lower = path.to_string_lossy().to_lowercase();
                            local_batch.push(IndexedItem {
                                name,
                                name_lower,
                                path,
                                path_lower,
                                is_dir,
                                is_hidden,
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
                if !req.all_drives && !item.path_lower.starts_with(&scope_prefix) {
                    continue;
                }
                if item.path_lower == scope_lower {
                    continue;
                }

                let target = if match_full_path {
                    &item.path_lower
                } else {
                    &item.name_lower
                };

                if terms.iter().all(|t| target.contains(t)) {
                    total_matches += 1;
                    if matched.len() < MAX_RESULTS {
                        let rank = if item.name_lower == query_lower {
                            0
                        } else if item.name_lower.starts_with(terms[0]) {
                            1
                        } else if item.is_dir {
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
                    .then_with(|| a.1.name_lower.cmp(&b.1.name_lower))
            });

            let mut entries = Vec::with_capacity(matched.len());
            for (_, item) in matched {
                let ext_lower = if item.is_dir {
                    String::new()
                } else {
                    item.path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_lowercase())
                        .unwrap_or_default()
                };
                let type_name = if item.is_dir {
                    "File folder".to_string()
                } else {
                    get_file_type_name(&item.path, false)
                };
                let per_file_icon =
                    item.is_dir || matches!(ext_lower.as_str(), "exe" | "ico" | "lnk" | "");
                let small_icon_key = if item.is_dir {
                    format!("dir:{}", item.path.display())
                } else if per_file_icon {
                    format!("file:{}", item.path.display())
                } else {
                    format!("ext:{ext_lower}")
                };
                let large_icon_key = format!("l{small_icon_key}");
                let thumb_key = format!("thumb:{}", item.path.display());
                let preview_key = format!("prev:{}", item.path.display());

                entries.push(FileEntry {
                    name: item.name.clone(),
                    name_lower: item.name_lower.clone(),
                    path: item.path.clone(),
                    is_dir: item.is_dir,
                    is_hidden: item.is_hidden,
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
