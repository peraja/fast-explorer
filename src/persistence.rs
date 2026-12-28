use std::collections::HashMap;
use std::path::PathBuf;

use crate::fs_worker::{SortCol, SortDir};
use crate::types::{AppSettings, FolderPref, GroupBy, SavedSession, ViewMode, WorkspacePreset};

pub(crate) fn pins_config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("FastExplorer").join("pinned.txt"))
}

pub(crate) fn load_custom_pins() -> Vec<PathBuf> {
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

pub(crate) fn save_custom_pins(pins: &[PathBuf]) {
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


pub(crate) fn app_settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("FastExplorer").join("app_settings.txt"))
}

pub(crate) fn load_app_settings() -> AppSettings {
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

pub(crate) fn save_app_settings(cfg: &AppSettings) {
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

pub(crate) fn session_file_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("FastExplorer").join("session.txt"))
}

pub(crate) fn save_session(sess: &SavedSession) {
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

pub(crate) fn load_saved_session() -> Option<SavedSession> {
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

pub(crate) fn workspaces_file_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("FastExplorer").join("workspaces.txt"))
}

pub(crate) fn load_workspaces() -> Vec<WorkspacePreset> {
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

pub(crate) fn save_workspaces(list: &[WorkspacePreset]) {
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

pub(crate) fn folder_prefs_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("FastExplorer").join("folder_prefs.txt"))
}

pub(crate) fn load_folder_prefs() -> HashMap<String, FolderPref> {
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

pub(crate) fn save_folder_prefs(map: &HashMap<String, FolderPref>) {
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

