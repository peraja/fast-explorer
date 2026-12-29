use std::collections::HashSet;
use std::path::{Path, PathBuf};

use eframe::egui::Color32;

use crate::fs_worker::{FileEntry, SortCol, SortDir};
use crate::shell_win::{SidebarPlace, UpdateInfo};
use crate::tidy::DeepFolderInsights;

pub(crate) const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const HOME_PATH: &str = "home://";

#[inline]
pub(crate) fn is_home_path(path: &Path) -> bool {
    path == Path::new(HOME_PATH)
}


#[derive(Clone, Default)]
pub(crate) struct HomeDashboardData {
    pub(crate) downloads_path: Option<PathBuf>,
    pub(crate) downloads_new_week: usize,
    pub(crate) downloads_preview: Vec<FileEntry>,
    pub(crate) recent_files: Vec<FileEntry>,
    pub(crate) added_this_week: Vec<FileEntry>,
    pub(crate) large_files: Vec<FileEntry>,
}

pub(crate) enum UpdateEvent {
    CheckDone(Result<Option<UpdateInfo>, String>, bool),
    InstallDone(Result<(), String>),
    MountDone(Result<PathBuf, String>, PathBuf),
    EjectDone,
    DrivesUpdated(Vec<SidebarPlace>),
    HomeDataLoaded(HomeDashboardData),
    FileOpDone {
        ok: bool,
        clear_cut_paths: Vec<PathBuf>,
        deleted_paths: Vec<PathBuf>,
        pasted_dst: Option<PathBuf>,
        pasted_paths: Vec<PathBuf>,
    },
    DeepInsightsUpdate {
        seq: u64,
        path: PathBuf,
        data: DeepFolderInsights,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompareDiff {
    OnlyHere,
    Newer,
    DiffSize,
}

#[derive(Clone)]
pub(crate) struct WorkspacePreset {
    pub(crate) name: String,
    pub(crate) tabs: Vec<PathBuf>,
    pub(crate) active_tab: usize,
    pub(crate) split_enabled: bool,
    pub(crate) split_path: Option<PathBuf>,
}

pub(crate) struct SavedSession {
    pub(crate) tabs: Vec<PathBuf>,
    pub(crate) active_tab: usize,
    pub(crate) split_enabled: bool,
    pub(crate) split_path: Option<PathBuf>,
}

#[derive(Clone, Copy)]
pub(crate) struct ThemeColors {
    pub(crate) light: bool,
    pub(crate) top_bar_fill: Color32,
    pub(crate) top_bar_stroke: Color32,
    pub(crate) sidebar_fill: Color32,
    pub(crate) sidebar_stroke: Color32,
    pub(crate) outer_fill: Color32,
    pub(crate) card_fill: Color32,
    pub(crate) card_stroke: Color32,
    pub(crate) header_fill: Color32,
    pub(crate) status_fill: Color32,
    pub(crate) preview_fill: Color32,
    pub(crate) text_primary: Color32,
    pub(crate) text_secondary: Color32,
    pub(crate) text_muted: Color32,
    pub(crate) row_selected: Color32,
    pub(crate) row_selected_stroke: Color32,
    pub(crate) row_selected_text: Color32,
    pub(crate) row_hover: Color32,
    pub(crate) row_zebra: Color32,
    pub(crate) sidebar_selected: Color32,
    pub(crate) sidebar_hover: Color32,
    pub(crate) modal_fill: Color32,
    pub(crate) modal_stroke: Color32,
}

impl ThemeColors {
    pub(crate) fn for_mode(light: bool) -> Self {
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
                top_bar_fill: Color32::from_rgba_unmultiplied(22, 24, 28, 206),
                top_bar_stroke: Color32::from_rgb(44, 46, 54),
                sidebar_fill: Color32::from_rgba_unmultiplied(16, 18, 22, 196),
                sidebar_stroke: Color32::from_rgb(44, 46, 54),
                outer_fill: Color32::from_rgba_unmultiplied(20, 22, 26, 210),
                card_fill: Color32::from_rgb(26, 28, 33),
                card_stroke: Color32::from_rgb(46, 49, 58),
                header_fill: Color32::from_rgb(32, 34, 40),
                status_fill: Color32::from_rgba_unmultiplied(22, 24, 28, 214),
                preview_fill: Color32::from_rgb(24, 26, 32),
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
pub(crate) enum ViewMode {
    Details,
    Icons,
    Thumbnails,
    Tiles,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupBy {
    None,
    Name,
    DateModified,
    Type,
    Size,
}

#[derive(Clone, Copy)]
pub(crate) struct FolderPref {
    pub(crate) sort_col: SortCol,
    pub(crate) sort_dir: SortDir,
    pub(crate) view_mode: ViewMode,
    pub(crate) group_by: GroupBy,
}

#[derive(Clone)]
pub(crate) enum DisplayRow {
    GroupHeader { title: String, count: usize },
    Entry(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum IconKind {
    Small,
    LargeIcon,
    Thumbnail,
    Preview,
}

pub(crate) struct PaneSnapshot {
    pub(crate) current_path: PathBuf,
    pub(crate) address_input: String,
    pub(crate) search_query: String,
    pub(crate) history: Vec<PathBuf>,
    pub(crate) history_idx: usize,
    pub(crate) all_entries: Vec<FileEntry>,
    pub(crate) filtered_indices: Vec<usize>,
    pub(crate) search_results: Vec<FileEntry>,
    pub(crate) search_total_matches: usize,
    pub(crate) search_seq: u64,
    pub(crate) last_indexed_count_for_search: usize,
    pub(crate) selected_path: Option<PathBuf>,
    pub(crate) selected_paths: HashSet<PathBuf>,
    pub(crate) selection_anchor: Option<PathBuf>,
    pub(crate) loading: bool,
    pub(crate) error_msg: Option<String>,
    pub(crate) dir_seq: u64,
    pub(crate) sort_col: SortCol,
    pub(crate) sort_dir: SortDir,
    pub(crate) group_by: GroupBy,
    pub(crate) collapsed_groups: HashSet<String>,
    pub(crate) display_rows: Vec<DisplayRow>,
    pub(crate) view_mode: ViewMode,
    pub(crate) zoom_scale: f32,
    pub(crate) pinch_accum: f32,
    pub(crate) scroll_to_selected: bool,
    pub(crate) last_grid_cols: usize,
    pub(crate) last_scroll_y: f32,
    pub(crate) last_scroll_view_h: f32,
}

impl PaneSnapshot {
    pub(crate) fn empty(path: PathBuf) -> Self {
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


pub(crate) enum ContextAction {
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


#[derive(Clone, Copy)]
pub(crate) struct AppSettings {
    pub(crate) light_mode: bool,
    pub(crate) maximized: bool,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) setup_done: bool,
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

