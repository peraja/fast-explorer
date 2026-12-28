#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod fs_worker;
mod indexer;
mod persistence;
mod shell_win;
mod tidy;
mod types;
mod ui_chrome;
mod ui_home;
mod ui_preview_modals;
mod ui_views;
mod ui_widgets;

use std::path::PathBuf;

use eframe::egui;

use app::FastExplorerApp;
use persistence::load_app_settings;
use shell_win::{
    cleanup_old_exe_on_startup, disable_system_critical_error_popups,
    passthrough_to_windows_explorer_arg, run_uninstall_cleanup,
};
use types::HOME_PATH;

fn parse_startup_target() -> (PathBuf, Option<PathBuf>, bool) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut raw_target: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].trim();
        let lower = a.to_lowercase();
        if let Some(rest) = lower.strip_prefix("/select,") {
            let orig_rest = &a[a.len() - rest.len()..];
            raw_target = Some(orig_rest.trim_matches('"').to_string());
            break;
        } else if lower == "/select" && i + 1 < args.len() {
            raw_target = Some(args[i + 1].trim_matches('"').to_string());
            break;
        } else if !a.starts_with('/') && !a.starts_with('-') {
            raw_target = Some(a.trim_matches('"').to_string());
            break;
        }
        i += 1;
    }

    if let Some(t) = raw_target {
        let cleaned = if let Some(rest) = t.strip_prefix("file:///") {
            rest.replace('/', "\\").replace("%20", " ")
        } else {
            t
        };
        let p = PathBuf::from(&cleaned);
        if p.is_file() {
            let dir = p
                .parent()
                .map(|d| d.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("C:\\"));
            return (dir, Some(p), true);
        }
        if p.is_dir() {
            return (p, None, true);
        }
    }

    (PathBuf::from(HOME_PATH), None, false)
}

#[repr(C)]
struct ExceptionRecord {
    exception_code: u32,
}
#[repr(C)]
struct ExceptionPointers {
    exception_record: *const ExceptionRecord,
}
extern "system" fn seh_crash_handler(info: *const ExceptionPointers) -> i32 {
    let code = unsafe {
        if !info.is_null() && !(*info).exception_record.is_null() {
            (*(*info).exception_record).exception_code
        } else {
            0
        }
    };
    let log_path = std::env::temp_dir().join("fast-explorer-crash.log");
    let _ = std::fs::write(log_path, format!("SEH exception code: 0x{code:08X}\n"));
    0 // EXCEPTION_CONTINUE_SEARCH
}

fn main() -> eframe::Result<()> {
    extern "system" {
        fn SetUnhandledExceptionFilter(
            filter: Option<extern "system" fn(*const ExceptionPointers) -> i32>,
        ) -> usize;
    }
    unsafe {
        SetUnhandledExceptionFilter(Some(seh_crash_handler));
    }
    std::panic::set_hook(Box::new(|info| {
        let log_path = std::env::temp_dir().join("fast-explorer-crash.log");
        let _ = std::fs::write(log_path, format!("{info}\n"));
    }));

    disable_system_critical_error_popups();
    cleanup_old_exe_on_startup();
    if std::env::args().any(|a| a == "--uninstall") {
        run_uninstall_cleanup();
        return Ok(());
    }
    // Pass Windows virtual Shell namespaces (Control Panel, Recycle Bin, etc.) straight to explorer.exe
    for a in std::env::args().skip(1) {
        let trimmed = a.trim().trim_matches('"');
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.starts_with("::") || lower.starts_with("shell:") {
            passthrough_to_windows_explorer_arg(trimmed);
            return Ok(());
        }
    }

    let (initial_path, initial_select, has_cli_target) = parse_startup_target();
    let settings = load_app_settings();

    let icon = egui::IconData {
        rgba: include_bytes!("../assets/app_icon_64.rgba").to_vec(),
        width: 64,
        height: 64,
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_decorations(false)
        .with_title("Fast Explorer")
        .with_icon(icon);
    if settings.maximized {
        viewport = viewport.with_maximized(true);
    } else {
        viewport = viewport.with_inner_size([settings.width, settings.height]);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let res = eframe::run_native(
        "Fast Explorer",
        options,
        Box::new(move |cc| {
            Ok(Box::new(FastExplorerApp::new(
                cc,
                initial_path,
                initial_select,
                has_cli_target,
                settings,
            )))
        }),
    );
    if let Err(ref err) = res {
        let log_path = std::env::temp_dir().join("fast-explorer-crash.log");
        let _ = std::fs::write(log_path, format!("run_native error: {err:?}\n"));
    }
    res
}
