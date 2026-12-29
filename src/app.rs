use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use egui::{
    Color32, ColorImage, Key, Modifiers, RichText, Rounding, Stroke, TextureHandle, TextureOptions,
    Vec2,
};

use crate::fs_worker::{
    sort_entries, spawn_dir_worker, spawn_folder_size_worker, spawn_icon_worker, FileEntry,
    FolderSizeReq, FolderSizeResp, IconReq, IconResp, LoadDirReq, LoadDirResp, SortCol, SortDir,
};
use crate::indexer::{spawn_indexer_and_search, IndexStats, SearchReq, SearchResp};
use crate::persistence::{
    load_custom_pins, load_folder_prefs, load_workspaces, save_app_settings, save_folder_prefs,
    save_session,
};
use crate::shell_win::{
    apply_window_backdrop, check_for_github_update, find_notepad_pp, get_clipboard_files,
    get_drives, get_known_folders, get_primary_screen_size, get_shell_display_name,
    get_shell_parent, is_active_window_maximized, is_disk_image_path, is_shell_namespace_path,
    is_vk_down, is_win_e_enabled, load_blurred_wallpaper, maximize_active_window,
    mount_and_open_disk_image, move_many_to_recycle_bin, open_with_shell, permanently_delete_many,
    rename_shell_item, set_clipboard_files, show_properties_dialog, spawn_dir_watcher,
    start_os_files_drag, sync_win_e_copy_if_enabled, transfer_items_with_shell, IconRgba,
    SidebarPlace, UpdateInfo,
};
use crate::tidy::{
    classify_file, is_actively_downloading, scan_folder_deep_progressive, DeepFolderInsights,
    FileKind, TidyPlanItem,
};
use crate::types::{
    is_home_path, AppSettings, CompareDiff, DisplayRow, FolderPref, GroupBy, HomeDashboardData,
    IconKind, PaneSnapshot, SavedSession, ThemeColors, UpdateEvent, ViewMode, WorkspacePreset,
    APP_VERSION,
};
use crate::ui_home::collect_home_dashboard_data;
use crate::ui_widgets::group_key_for_entry;

pub(crate) struct FastExplorerApp {
    pub(crate) current_path: PathBuf,
    pub(crate) address_input: String,
    pub(crate) shell_display_names: HashMap<PathBuf, String>,
    pub(crate) focus_address: bool,
    pub(crate) search_query: String,
    pub(crate) focus_search: bool,
    pub(crate) search_open: bool,

    pub(crate) history: Vec<PathBuf>,
    pub(crate) history_idx: usize,

    pub(crate) pinned_places: Vec<SidebarPlace>,
    pub(crate) custom_pins: Vec<PathBuf>,
    pub(crate) drives: Vec<SidebarPlace>,

    pub(crate) all_entries: Vec<FileEntry>,
    pub(crate) filtered_indices: Vec<usize>,
    pub(crate) search_results: Vec<FileEntry>,
    pub(crate) search_total_matches: usize,
    pub(crate) search_all_drives: bool,
    pub(crate) search_seq: u64,
    pub(crate) last_indexed_count_for_search: usize,
    pub(crate) selected_path: Option<PathBuf>,
    pub(crate) selected_paths: HashSet<PathBuf>,
    pub(crate) selection_anchor: Option<PathBuf>,
    pub(crate) loading: bool,
    pub(crate) error_msg: Option<String>,
    pub(crate) dir_seq: u64,
    pub(crate) next_dir_seq: u64,
    pub(crate) next_search_seq: u64,
    pub(crate) tabs: Vec<PaneSnapshot>,
    pub(crate) active_tab: usize,
    pub(crate) split_enabled: bool,
    pub(crate) active_pane: usize,
    pub(crate) split_pane: PaneSnapshot,
    pub(crate) compare_enabled: bool,
    pub(crate) compare_pane_id: usize,
    pub(crate) compare_maps: [HashMap<String, CompareDiff>; 2],
    pub(crate) compare_diff_count: usize,
    pub(crate) workspaces: Vec<WorkspacePreset>,
    pub(crate) has_cli_target: bool,
    pub(crate) active_file_ops: usize,
    pub(crate) active_op_label: String,
    pub(crate) home_data: HomeDashboardData,
    pub(crate) home_search_buf: String,

    pub(crate) sort_col: SortCol,
    pub(crate) sort_dir: SortDir,
    pub(crate) group_by: GroupBy,
    pub(crate) collapsed_groups: HashSet<String>,
    pub(crate) display_rows: Vec<DisplayRow>,
    pub(crate) view_mode: ViewMode,
    pub(crate) show_hidden: bool,
    pub(crate) zoom_scale: f32,
    pub(crate) pinch_accum: f32,
    pub(crate) show_preview_pane: bool,
    pub(crate) show_quick_look: bool,
    pub(crate) text_preview_cache: HashMap<PathBuf, String>,
    pub(crate) ql_edit_path: Option<PathBuf>,
    pub(crate) ql_edit_buf: String,
    pub(crate) ql_edit_dirty: bool,
    pub(crate) ql_saved_notice: Option<Instant>,
    pub(crate) pdf_page: u32,
    pub(crate) pdf_total_pages: HashMap<PathBuf, u32>,

    // Resizable Details columns
    pub(crate) col_modified_w: f32,
    pub(crate) col_type_w: f32,
    pub(crate) col_size_w: f32,

    // Inline rename state
    pub(crate) renaming_path: Option<PathBuf>,
    pub(crate) rename_buf: String,
    pub(crate) focus_rename: bool,

    // Sidebar tree state
    pub(crate) expanded_tree_dirs: HashSet<PathBuf>,
    pub(crate) tree_children_cache: HashMap<PathBuf, Vec<PathBuf>>,

    // Drag & drop state
    pub(crate) dragging_paths: Vec<PathBuf>,
    pub(crate) pending_os_drag: Vec<PathBuf>,
    pub(crate) drop_target_dir: Option<PathBuf>,
    pub(crate) light_mode: bool,
    pub(crate) backdrop_applied: bool,
    pub(crate) last_maximized: bool,
    pub(crate) last_win_size: [f32; 2],
    pub(crate) setup_done: bool,
    pub(crate) win_e_enabled: bool,
    pub(crate) setup_status_err: Option<String>,
    pub(crate) update_tx: Sender<UpdateEvent>,
    pub(crate) update_rx: Receiver<UpdateEvent>,
    pub(crate) available_update: Option<UpdateInfo>,
    pub(crate) show_update_modal: bool,
    pub(crate) update_busy: bool,
    pub(crate) update_status: Option<(String, Instant)>,
    pub(crate) update_err: Option<String>,

    // Marquee rubber-band selection state
    pub(crate) marquee_start: Option<egui::Pos2>,
    pub(crate) marquee_base: HashSet<PathBuf>,
    pub(crate) marquee_any_item_hovered: bool,

    // Type-ahead prefix jump state
    pub(crate) type_ahead_buf: String,
    pub(crate) type_ahead_at: Instant,
    pub(crate) scroll_to_selected: bool,
    pub(crate) last_grid_cols: usize,
    pub(crate) last_scroll_y: f32,
    pub(crate) last_scroll_view_h: f32,

    pub(crate) pending_select_paths: Vec<PathBuf>,
    pub(crate) folder_prefs: HashMap<String, FolderPref>,

    // Clipboard & background refresh
    pub(crate) clipboard_paths: Vec<PathBuf>,
    pub(crate) clipboard_cut: bool,
    pub(crate) has_notepad_pp: bool,
    pub(crate) bg_refresh_tx: Sender<()>,
    pub(crate) bg_refresh_rx: Receiver<()>,
    pub(crate) watch_tx: Sender<PathBuf>,
    pub(crate) was_focused: bool,
    pub(crate) bg_menu_pos: Option<egui::Pos2>,
    pub(crate) was_ctrl_v_down: bool,
    pub(crate) was_del_down: bool,

    // Channels
    pub(crate) dir_tx: Sender<LoadDirReq>,
    pub(crate) dir_rx: Receiver<LoadDirResp>,
    pub(crate) icon_tx: Sender<IconReq>,
    pub(crate) icon_rx: Receiver<IconResp>,
    pub(crate) search_tx: Sender<SearchReq>,
    pub(crate) search_rx: Receiver<SearchResp>,
    pub(crate) index_stats: Arc<IndexStats>,
    pub(crate) folder_size_tx: Sender<FolderSizeReq>,
    pub(crate) folder_size_rx: Receiver<FolderSizeResp>,
    pub(crate) folder_size_seq: Arc<AtomicU64>,
    pub(crate) folder_size_cache: HashMap<PathBuf, (u64, bool)>,
    pub(crate) last_folder_size_req: Option<PathBuf>,

    // GPU Texture Cache
    pub(crate) textures: HashMap<String, TextureHandle>,
    pub(crate) requested_icons: HashSet<String>,
    pub(crate) wallpaper_rx: Receiver<IconRgba>,
    pub(crate) wallpaper_tex: Option<TextureHandle>,
    pub(crate) screen_size: (f32, f32),

    // By-Kind virtual view, Folder Insights & Downloads-only Tidy with Undo
    pub(crate) active_kind_filter: Option<FileKind>,
    pub(crate) preview_show_insights: bool,
    pub(crate) deep_insights_seq: Arc<AtomicU64>,
    pub(crate) deep_insights_cache: HashMap<PathBuf, DeepFolderInsights>,
    pub(crate) last_deep_insights_req: Option<PathBuf>,
    pub(crate) tidy_plan: Option<(PathBuf, Vec<TidyPlanItem>, usize)>,
    pub(crate) last_tidy_undo: Option<(PathBuf, Vec<(PathBuf, PathBuf)>)>,
}


impl FastExplorerApp {
    pub(crate) fn new(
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
            shell_display_names: HashMap::new(),
            focus_address: false,
            search_query: String::new(),
            focus_search: false,
            search_open: false,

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

            pending_select_paths: initial_select.into_iter().collect(),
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
            deep_insights_seq: Arc::new(AtomicU64::new(0)),
            deep_insights_cache: HashMap::new(),
            last_deep_insights_req: None,
            tidy_plan: None,
            last_tidy_undo: None,
        };

        // Load embedded folder & drive icons (zero external dependencies)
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

    pub(crate) fn spawn_home_data_refresh(&self, ctx: &egui::Context) {
        let tx = self.update_tx.clone();
        let ctx_c = ctx.clone();
        let places = self.pinned_places.clone();
        std::thread::spawn(move || {
            let data = collect_home_dashboard_data(&places);
            let _ = tx.send(UpdateEvent::HomeDataLoaded(data));
            ctx_c.request_repaint();
        });
    }

    pub(crate) fn spawn_drives_refresh(&self, ctx: &egui::Context) {
        let tx = self.update_tx.clone();
        let ctx_c = ctx.clone();
        std::thread::spawn(move || {
            let drives = get_drives();
            let _ = tx.send(UpdateEvent::DrivesUpdated(drives));
            ctx_c.request_repaint();
        });
    }

    pub(crate) fn apply_saved_session(&mut self, sess: SavedSession) {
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

    pub(crate) fn current_session_snapshot(&self) -> SavedSession {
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

    pub(crate) fn save_session_now(&self) {
        if !self.has_cli_target {
            save_session(&self.current_session_snapshot());
        }
    }

    pub(crate) fn recompute_compare_maps(&mut self) {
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

    pub(crate) fn save_current_app_settings(&self) {
        save_app_settings(&AppSettings {
            light_mode: self.light_mode,
            maximized: self.last_maximized,
            width: self.last_win_size[0],
            height: self.last_win_size[1],
            setup_done: self.setup_done,
        });
    }

    pub(crate) fn apply_fluent_dark_theme(ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        // Dark Mode signature gray palette
        visuals.panel_fill = Color32::from_rgb(30, 30, 32);       // #1E1E20 main content
        visuals.window_fill = Color32::from_rgb(40, 40, 42);      // #28282A toolbar/menus
        visuals.extreme_bg_color = Color32::from_rgb(24, 24, 26); // #18181A inputs
        visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(40, 40, 42);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(56, 56, 58));
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(52, 52, 54);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(66, 66, 70);
        visuals.widgets.active.bg_fill = Color32::from_rgb(80, 80, 84);
        visuals.selection.bg_fill = Color32::from_rgb(10, 132, 255); // accent blue
        visuals.widgets.inactive.rounding = Rounding::same(6.0);
        visuals.widgets.hovered.rounding = Rounding::same(6.0);
        visuals.widgets.active.rounding = Rounding::same(6.0);
        ctx.set_visuals(visuals);
    }

    pub(crate) fn sync_visuals(&self, ctx: &egui::Context) {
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

    pub(crate) fn theme(&self) -> ThemeColors {
        ThemeColors::for_mode(self.light_mode)
    }

    pub(crate) fn load_dir(&mut self, path: PathBuf, push_history: bool) {
        if push_history && self.current_path != path {
            self.history.truncate(self.history_idx + 1);
            self.history.push(path.clone());
            self.history_idx = self.history.len() - 1;
        }
        self.current_path = path.clone();
        self.address_input = if is_home_path(&path) {
            "Home".to_string()
        } else if is_shell_namespace_path(&path) {
            let label = self
                .drives
                .iter()
                .find(|d| d.path == path)
                .map(|d| d.label.clone())
                .or_else(|| self.shell_display_names.get(&path).cloned())
                .or_else(|| get_shell_display_name(&path))
                .unwrap_or_else(|| "USB Device".to_string());
            self.shell_display_names.insert(path.clone(), label.clone());
            label
        } else {
            path.display().to_string()
        };
        self.search_query.clear();
        self.active_kind_filter = None;
        self.preview_show_insights = true;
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
                k.starts_with("mac:")
                    || k.starts_with("ext:")
                    || k.starts_with("lext:")
                    || k.starts_with("gfolder:")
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

        if !is_shell_namespace_path(&path) {
            let _ = self.watch_tx.send(path.clone());
        }
        let _ = self.dir_tx.send(LoadDirReq {
            seq: self.dir_seq,
            path,
        });
        self.save_session_now();
    }

    pub(crate) fn silent_refresh(&mut self) {
        if self.loading
            || is_home_path(&self.current_path)
            || self.is_searching()
            || self.renaming_path.is_some()
            || !self.dragging_paths.is_empty()
            || self.marquee_start.is_some()
        {
            return;
        }
        self.force_silent_refresh();
    }

    pub(crate) fn force_silent_refresh(&mut self) {
        if is_home_path(&self.current_path) || self.is_searching() {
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

    pub(crate) fn ensure_folder_size_requested(&mut self) {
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

    pub(crate) fn swap_tab_pane(&mut self, idx: usize) {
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

    pub(crate) fn swap_split_pane(&mut self) {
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

    pub(crate) fn switch_to_tab(&mut self, idx: usize) {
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

    pub(crate) fn open_new_tab(&mut self, path: PathBuf) {
        self.tabs.push(PaneSnapshot::empty(path.clone()));
        let new_idx = self.tabs.len() - 1;
        self.switch_to_tab(new_idx);
        self.load_dir(path, false);
    }

    pub(crate) fn close_tab(&mut self, idx: usize) {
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

    pub(crate) fn toggle_split(&mut self) {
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

    pub(crate) fn save_current_folder_pref(&mut self) {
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

    pub(crate) fn navigate_back(&mut self) {
        if self.history_idx > 0 {
            self.history_idx -= 1;
            let p = self.history[self.history_idx].clone();
            self.load_dir(p, false);
        }
    }

    pub(crate) fn navigate_forward(&mut self) {
        if self.history_idx + 1 < self.history.len() {
            self.history_idx += 1;
            let p = self.history[self.history_idx].clone();
            self.load_dir(p, false);
        }
    }

    pub(crate) fn open_file(&mut self, ctx: &egui::Context, path: PathBuf) {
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

    pub(crate) fn navigate_up(&mut self) {
        if is_shell_namespace_path(&self.current_path) {
            if let Some(parent) = get_shell_parent(&self.current_path) {
                self.load_dir(parent, true);
            }
        } else if let Some(parent) = self.current_path.parent() {
            self.load_dir(parent.to_path_buf(), true);
        }
    }

    pub(crate) fn refresh(&mut self) {
        let p = self.current_path.clone();
        self.folder_size_cache.remove(&p);
        if self.last_folder_size_req.as_ref() == Some(&p) {
            self.last_folder_size_req = None;
        }
        self.load_dir(p, false);
    }

    pub(crate) fn start_file_transfer(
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
            let is_shell_dst = is_shell_namespace_path(&dst_dir);
            let before_names: HashSet<String> = if !is_shell_dst {
                std::fs::read_dir(&dst_dir)
                    .ok()
                    .map(|rd| {
                        rd.flatten()
                            .map(|e| e.file_name().to_string_lossy().to_lowercase())
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                HashSet::new()
            };

            let ok = transfer_items_with_shell(&srcs, &dst_dir, is_copy);

            let pasted_paths: Vec<PathBuf> = if ok && !is_shell_dst {
                let mut created: Vec<PathBuf> = std::fs::read_dir(&dst_dir)
                    .ok()
                    .map(|rd| {
                        rd.flatten()
                            .filter(|e| {
                                !before_names
                                    .contains(&e.file_name().to_string_lossy().to_lowercase())
                            })
                            .map(|e| e.path())
                            .collect()
                    })
                    .unwrap_or_default();
                if created.is_empty() {
                    // Fallback when user replaced an existing file with the same name
                    for s in &srcs {
                        if let Some(fname) = s.file_name() {
                            let target = dst_dir.join(fname);
                            if target.exists() {
                                created.push(target);
                            }
                        }
                    }
                }
                created
            } else {
                Vec::new()
            };

            let _ = tx.send(UpdateEvent::FileOpDone {
                ok,
                clear_cut_paths,
                deleted_paths: Vec::new(),
                pasted_dst: Some(dst_dir),
                pasted_paths,
            });
            ctx_c.request_repaint();
        });
    }

    pub(crate) fn is_searching(&self) -> bool {
        !self.search_query.trim().is_empty()
    }

    pub(crate) fn active_entries(&self) -> &[FileEntry] {
        if self.is_searching() {
            &self.search_results
        } else {
            &self.all_entries
        }
    }

    pub(crate) fn rebuild_filtered_indices(&mut self) {
        let show_hidden = self.show_hidden;
        let entries = self.active_entries();
        self.filtered_indices = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| show_hidden || !e.is_hidden)
            .map(|(i, _)| i)
            .collect();
    }

    pub(crate) fn rebuild_filter(&mut self) {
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

    pub(crate) fn rebuild_display_rows(&mut self) {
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

    pub(crate) fn change_sort(&mut self, col: SortCol) {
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

    pub(crate) fn poll_workers(&mut self, ctx: &egui::Context) {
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
                if !self.pending_select_paths.is_empty() {
                    let targets = std::mem::take(&mut self.pending_select_paths);
                    let mut matched: Vec<PathBuf> = Vec::new();
                    for t in &targets {
                        let t_low = t.to_string_lossy().to_lowercase();
                        if let Some(e) = self
                            .all_entries
                            .iter()
                            .find(|e| e.path == *t || e.path.to_string_lossy().to_lowercase() == t_low)
                        {
                            matched.push(e.path.clone());
                        }
                    }
                    if !matched.is_empty() {
                        self.selected_paths.clear();
                        for p in &matched {
                            self.selected_paths.insert(p.clone());
                        }
                        self.selected_path = Some(matched[0].clone());
                        self.selection_anchor = Some(matched[0].clone());
                        self.preview_show_insights = false;
                        self.scroll_to_selected = true;
                    } else if let Some(first) = targets.into_iter().next() {
                        self.select_single(first);
                        self.scroll_to_selected = true;
                    }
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
                    ok,
                    clear_cut_paths,
                    deleted_paths,
                    pasted_dst,
                    pasted_paths,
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
                            if let Some(active_kind) = self.active_kind_filter {
                                let next_in_kind = entries.iter().find(|e| {
                                    !e.is_dir
                                        && !is_actively_downloading(&e.path)
                                        && classify_file(&e.path) == active_kind
                                });
                                if let Some(next_e) = next_in_kind {
                                    self.select_single(next_e.path.clone());
                                } else {
                                    self.selected_path = None;
                                    self.selected_paths.clear();
                                    self.selection_anchor = None;
                                    self.show_quick_look = false;
                                }
                            } else if entries.is_empty() {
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
                        self.deep_insights_cache.remove(&self.current_path);
                        self.last_deep_insights_req = None;
                        if !pasted_paths.is_empty()
                            && pasted_dst.as_ref() == Some(&self.current_path)
                        {
                            self.pending_select_paths = pasted_paths.clone();
                            self.force_silent_refresh();
                        } else {
                            self.silent_refresh();
                        }
                        if self.split_enabled {
                            self.swap_split_pane();
                            if !pasted_paths.is_empty()
                                && pasted_dst.as_ref() == Some(&self.current_path)
                            {
                                self.pending_select_paths = pasted_paths;
                                self.force_silent_refresh();
                            } else {
                                self.silent_refresh();
                            }
                            self.swap_split_pane();
                        }
                        self.recompute_compare_maps();
                    }
                }
                UpdateEvent::DeepInsightsUpdate { seq, path, data } => {
                    if seq == self.deep_insights_seq.load(Ordering::Relaxed) || data.done {
                        self.deep_insights_cache.insert(path, data);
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

    pub(crate) fn mac_icon_key_for_dir(&self, path: &Path) -> &'static str {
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

    pub(crate) fn get_or_request_icon(&mut self, entry: &FileEntry, kind: IconKind) -> Option<&TextureHandle> {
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

    pub(crate) fn get_or_request_pdf_page(&mut self, path: &Path, page: u32) -> Option<(egui::TextureId, Vec2)> {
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

    pub(crate) fn ensure_deep_insights_requested(&mut self, ctx: &egui::Context) {
        if !self.show_preview_pane
            || is_home_path(&self.current_path)
            || is_shell_namespace_path(&self.current_path)
            || self.is_searching()
        {
            return;
        }
        let target = self.current_path.clone();
        if self.last_deep_insights_req.as_ref() == Some(&target) {
            return;
        }
        self.last_deep_insights_req = Some(target.clone());
        if self
            .deep_insights_cache
            .get(&target)
            .map(|d| d.done)
            .unwrap_or(false)
        {
            return;
        }
        let seq = self.deep_insights_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let active_seq = Arc::clone(&self.deep_insights_seq);
        let tx = self.update_tx.clone();
        let ctx_c = ctx.clone();
        std::thread::spawn(move || {
            scan_folder_deep_progressive(&target, seq, &active_seq, |data| {
                let _ = tx.send(UpdateEvent::DeepInsightsUpdate {
                    seq,
                    path: target.clone(),
                    data,
                });
                ctx_c.request_repaint();
            });
        });
    }

    pub(crate) fn select_single(&mut self, path: PathBuf) {
        self.selected_paths.clear();
        self.selected_paths.insert(path.clone());
        if self.selected_path.as_ref() != Some(&path) {
            self.pdf_page = 0;
        }
        self.selected_path = Some(path.clone());
        self.selection_anchor = Some(path);
        self.preview_show_insights = false;
    }

    pub(crate) fn select_all(&mut self) {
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

    pub(crate) fn select_item_with_modifiers(&mut self, path: &Path, ctrl: bool, shift: bool) {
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

    pub(crate) fn step_selection(&mut self, delta: isize, extend_range: bool) {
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

    pub(crate) fn jump_by_type_ahead(&mut self, typed: &str) {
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

    pub(crate) fn ensure_text_edit_loaded(&mut self, path: &Path) {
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

    pub(crate) fn save_text_edit(&mut self, path: &Path) {
        if std::fs::write(path, self.ql_edit_buf.as_bytes()).is_ok() {
            self.ql_edit_dirty = false;
            self.ql_saved_notice = Some(Instant::now());
            self.text_preview_cache
                .insert(path.to_path_buf(), self.ql_edit_buf.clone());
        }
    }

    pub(crate) fn get_sidebar_icon(&self, path: &Path) -> Option<&TextureHandle> {
        self.textures.get(self.mac_icon_key_for_dir(path))
    }

    pub(crate) fn start_rename(&mut self, path: PathBuf) {
        let fname = self
            .active_entries()
            .iter()
            .find(|e| e.path == path)
            .map(|e| e.name.clone())
            .or_else(|| {
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .unwrap_or_default();
        if fname.is_empty() {
            return;
        }
        self.renaming_path = Some(path);
        self.rename_buf = fname;
        self.focus_rename = true;
        self.scroll_to_selected = true;
    }

    pub(crate) fn create_new_folder(&mut self) {
        if is_home_path(&self.current_path) || is_shell_namespace_path(&self.current_path) {
            return;
        }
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
                    self.pending_select_paths = vec![candidate.clone()];
                    self.renaming_path = Some(candidate);
                    self.rename_buf = name;
                    self.focus_rename = true;
                    self.force_silent_refresh();
                }
                break;
            }
            idx += 1;
        }
    }

    pub(crate) fn commit_rename(&mut self) {
        if let Some(old_path) = self.renaming_path.take() {
            let new_name = self.rename_buf.trim().to_string();
            if new_name.is_empty() {
                return;
            }
            if is_shell_namespace_path(&old_path) {
                if rename_shell_item(&old_path, &new_name) {
                    self.force_silent_refresh();
                } else {
                    self.update_status = Some((
                        "Gagal mengganti nama item di perangkat USB.".to_string(),
                        Instant::now(),
                    ));
                }
                return;
            }
            if let Some(parent) = old_path.parent() {
                let new_path = parent.join(&new_name);
                if new_path != old_path {
                    match std::fs::rename(&old_path, &new_path) {
                        Ok(()) => {
                            self.pending_select_paths = vec![new_path.clone()];
                            self.select_single(new_path);
                            self.force_silent_refresh();
                        }
                        Err(e) => {
                            self.update_status = Some((
                                format!("Gagal mengganti nama: {e}"),
                                Instant::now(),
                            ));
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn current_target_paths(&self) -> Vec<PathBuf> {
        if !self.selected_paths.is_empty() {
            self.selected_paths.iter().cloned().collect()
        } else if let Some(sel) = &self.selected_path {
            vec![sel.clone()]
        } else {
            Vec::new()
        }
    }

    pub(crate) fn paste_clipboard(&mut self, ctx: &egui::Context) {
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

    pub(crate) fn delete_selected_and_advance(&mut self, ctx: &egui::Context, permanent: bool) {
        let mut targets: Vec<PathBuf> = if !self.selected_paths.is_empty() && !self.show_quick_look {
            self.selected_paths.iter().cloned().collect()
        } else if let Some(sel) = self.selected_path.clone() {
            vec![sel]
        } else {
            return;
        };
        // Safety guard: never delete the current folder itself, any root drive,
        // or items outside the active By-Kind virtual category.
        targets.retain(|p| {
            if p == &self.current_path || p.parent().is_none() {
                return false;
            }
            if let Some(kind) = self.active_kind_filter {
                return p.is_file() && classify_file(p) == kind;
            }
            true
        });
        if targets.is_empty() {
            return;
        }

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
                ok,
                clear_cut_paths: Vec::new(),
                deleted_paths: if ok { targets } else { Vec::new() },
                pasted_dst: None,
                pasted_paths: Vec::new(),
            });
            ctx_c.request_repaint();
        });
    }

    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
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
        if input.key_pressed(Key::Escape) && self.renaming_path.is_some() {
            self.renaming_path = None;
        }
        if input.key_pressed(Key::F2)
            && input.focused
            && self.renaming_path.is_none()
            && !ctx.wants_keyboard_input()
        {
            if let Some(sel) = self.selected_path.clone() {
                self.start_rename(sel);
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
                    let is_dir = self
                        .all_entries
                        .iter()
                        .find(|e| e.path == sel)
                        .map(|e| e.is_dir)
                        .unwrap_or_else(|| sel.is_dir());
                    if is_dir {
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


    pub(crate) fn handle_drag_and_drop(&mut self, ctx: &egui::Context) {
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

    pub(crate) fn active_marquee_rect(&self, ctx: &egui::Context) -> Option<egui::Rect> {
        let start = self.marquee_start?;
        let cur = ctx.input(|i| i.pointer.hover_pos())?;
        Some(egui::Rect::from_two_pos(start, cur))
    }

    pub(crate) fn update_marquee_selection(&mut self, ui: &egui::Ui, view_rect: egui::Rect, scroll_id_salt: &str) {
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
            self.spawn_drives_refresh(ctx);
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
        self.render_top_bar(ctx);
        self.render_sidebar(ctx);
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

