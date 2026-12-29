use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use windows::core::{Interface, PCWSTR, HSTRING};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Win32::Foundation::{HANDLE, HWND, MAX_PATH, POINT, SIZE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE,
};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IDataObject, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{
    OleInitialize, CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE,
};
use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows::Win32::UI::Shell::{
    BHID_DataObject, BHID_EnumItems, DragQueryFileW, FileOperation, IEnumShellItems,
    IFileOperation, IShellItem, IShellItem2, IShellItemArray, IShellItemImageFactory,
    SHCreateItemFromIDList, SHCreateItemFromParsingName, SHCreateShellItemArrayFromIDLists,
    SHDoDragDrop, SHFileOperationW, SHGetFileInfoW, SHGetIDListFromObject, SHGetKnownFolderItem,
    SHGetKnownFolderPath, SHParseDisplayName, ShellExecuteExW, ShellExecuteW, DROPFILES,
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_RENAMEONCOLLISION, FOLDERID_ComputerFolder,
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Videos, FO_COPY, FO_DELETE, FO_MOVE, HDROP, ILCreateFromPathW, ILFree, ILGetSize,
    KF_FLAG_DEFAULT, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, SHFILEINFOW, SHFILEOPSTRUCTW,
    SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
    SIIGBF_THUMBNAILONLY,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetForegroundWindow, GetIconInfo, GetSystemMetrics, IsZoomed, MessageBoxW,
    ShowWindow, SystemParametersInfoW, HICON, ICONINFO, MB_ICONINFORMATION, MB_OK, SM_CXSCREEN,
    SM_CYSCREEN, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER,
    SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

#[derive(Clone, Debug)]
pub struct IconRgba {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct SidebarPlace {
    pub label: String,
    pub path: PathBuf,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub is_portable: bool,
}

#[derive(Clone, Debug)]
pub struct ShellDirItem {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified_secs: i64,
}

const THIS_PC_CLSID: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";

/// Cache of binary absolute PIDLs for Windows Shell namespace items (such as MTP/WPD USB phones).
/// Windows WPD's `SHCreateItemFromParsingName` returns E_INVALIDARG (0x80070057) for sub-items
/// inside MTP devices (e.g. `...\SID-{10001,,...}`), whereas `SHCreateItemFromIDList` always works.
static SHELL_PIDL_CACHE: OnceLock<Mutex<HashMap<PathBuf, Vec<u8>>>> = OnceLock::new();

fn shell_pidl_cache() -> &'static Mutex<HashMap<PathBuf, Vec<u8>>> {
    SHELL_PIDL_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_shell_item_pidl(path: &Path, item: &IShellItem) {
    unsafe {
        if let Ok(pidl) = SHGetIDListFromObject(item) {
            if !pidl.is_null() {
                let sz = ILGetSize(Some(pidl as *const ITEMIDLIST)) as usize;
                if sz > 0 && sz <= 65536 {
                    let bytes = std::slice::from_raw_parts(pidl as *const u8, sz).to_vec();
                    if let Ok(mut map) = shell_pidl_cache().lock() {
                        if map.len() > 25_000 {
                            map.clear();
                        }
                        map.insert(path.to_path_buf(), bytes);
                    }
                }
                ILFree(Some(pidl as *const ITEMIDLIST));
            }
        }
    }
}

fn get_cached_pidl_bytes(path: &Path) -> Option<Vec<u8>> {
    shell_pidl_cache()
        .lock()
        .ok()
        .and_then(|map| map.get(path).cloned())
}

fn resolve_shell_item(path: &Path) -> windows::core::Result<IShellItem> {
    if is_shell_namespace_path(path) {
        if let Some(bytes) = get_cached_pidl_bytes(path) {
            if let Ok(item) = unsafe {
                SHCreateItemFromIDList::<IShellItem>(bytes.as_ptr() as *const ITEMIDLIST)
            } {
                return Ok(item);
            }
        }
    }
    let wide = to_wide(path.as_os_str());
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)? };
    if is_shell_namespace_path(path) {
        cache_shell_item_pidl(path, &item);
    }
    Ok(item)
}

#[inline]
pub fn is_shell_namespace_path(path: &Path) -> bool {
    path.to_str().map(|s| s.starts_with("::{")).unwrap_or(false)
}

fn pwstr_to_string_and_free(pwstr: windows::core::PWSTR) -> Option<String> {
    if pwstr.is_null() {
        return None;
    }
    let s = unsafe { pwstr.to_string().ok() };
    unsafe {
        CoTaskMemFree(Some(pwstr.0 as *const _));
    }
    s
}

/// Enumerate USB-connected portable devices (MTP/PTP phones, tablets, cameras) visible under This PC.
fn append_portable_devices(out: &mut Vec<SidebarPlace>) {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    let res: windows::core::Result<()> = (|| unsafe {
        let computer: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_ComputerFolder, KF_FLAG_DEFAULT, None)?;
        let enum_items: IEnumShellItems = computer.BindToHandler(None, &BHID_EnumItems)?;
        let mut arr: [Option<IShellItem>; 1] = [None];
        let mut fetched = 0u32;
        while enum_items.Next(&mut arr, Some(&mut fetched)).is_ok() && fetched > 0 {
            if let Some(item) = arr[0].take() {
                let attrs = item
                    .GetAttributes(SFGAO_FOLDER | SFGAO_FILESYSTEM)
                    .unwrap_or_default();
                let is_folder = (attrs & SFGAO_FOLDER).0 != 0;
                let is_fs = (attrs & SFGAO_FILESYSTEM).0 != 0;
                if is_folder && !is_fs {
                    let display = item
                        .GetDisplayName(SIGDN_NORMALDISPLAY)
                        .ok()
                        .and_then(pwstr_to_string_and_free)
                        .unwrap_or_default();
                    let parsing = item
                        .GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)
                        .ok()
                        .and_then(pwstr_to_string_and_free)
                        .unwrap_or_default();
                    if !display.is_empty()
                        && parsing.starts_with(&format!("{THIS_PC_CLSID}\\"))
                    {
                        let p = PathBuf::from(parsing);
                        cache_shell_item_pidl(&p, &item);
                        out.push(SidebarPlace {
                            label: display,
                            path: p,
                            free_bytes: 0,
                            total_bytes: 0,
                            is_portable: true,
                        });
                    }
                }
            }
            fetched = 0;
        }
        Ok(())
    })();
    let _ = res;
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
}

/// List children of a Windows Shell namespace folder (such as an MTP/PTP USB phone or storage).
/// Must be called from a COM-initialized thread (or initializes COM automatically).
pub fn list_shell_folder(path: &Path) -> Result<Vec<ShellDirItem>, String> {
    const PKEY_SIZE: PROPERTYKEY = PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC),
        pid: 12,
    };
    const PKEY_DATE_MODIFIED: PROPERTYKEY = PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC),
        pid: 14,
    };

    let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    let result = (|| -> Result<Vec<ShellDirItem>, String> {
        let folder: IShellItem = resolve_shell_item(path)
            .map_err(|_| "Perangkat USB tidak ditemukan atau telah dicabut.".to_string())?;
        let enum_items: IEnumShellItems = unsafe {
            folder
                .BindToHandler(None, &BHID_EnumItems)
                .map_err(|_| {
                    "Tidak dapat membaca isi perangkat USB. Pastikan mode Transfer File (MTP) aktif di HP.".to_string()
                })?
        };
        let mut items = Vec::new();
        let mut arr: [Option<IShellItem>; 1] = [None];
        let mut fetched = 0u32;
        while unsafe { enum_items.Next(&mut arr, Some(&mut fetched)).is_ok() } && fetched > 0 {
            if let Some(item) = arr[0].take() {
                let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }
                    .ok()
                    .and_then(pwstr_to_string_and_free)
                    .unwrap_or_default();
                let parsing = unsafe { item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) }
                    .ok()
                    .and_then(pwstr_to_string_and_free)
                    .unwrap_or_default();
                if name.is_empty() || parsing.is_empty() {
                    fetched = 0;
                    continue;
                }
                let child_path = PathBuf::from(parsing);
                cache_shell_item_pidl(&child_path, &item);
                let attrs = unsafe { item.GetAttributes(SFGAO_FOLDER) }.unwrap_or_default();
                let is_dir = (attrs & SFGAO_FOLDER).0 != 0;
                let mut size = 0u64;
                let mut modified_secs = 0i64;
                if let Ok(item2) = item.cast::<IShellItem2>() {
                    if !is_dir {
                        size = unsafe { item2.GetUInt64(&PKEY_SIZE) }.unwrap_or(0);
                    }
                    if let Ok(ft) = unsafe { item2.GetFileTime(&PKEY_DATE_MODIFIED) } {
                        let ticks = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
                        let secs = ticks / 10_000_000;
                        if secs > 11_644_473_600 {
                            modified_secs = (secs - 11_644_473_600) as i64;
                        }
                    }
                }
                items.push(ShellDirItem {
                    name,
                    path: child_path,
                    is_dir,
                    size,
                    modified_secs,
                });
            }
            fetched = 0;
        }
        Ok(items)
    })();
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    result
}

pub fn get_shell_display_name(path: &Path) -> Option<String> {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    let name = resolve_shell_item(path)
        .ok()
        .and_then(|item| unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok())
        .and_then(pwstr_to_string_and_free);
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    name
}

pub fn get_shell_parent(path: &Path) -> Option<PathBuf> {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    let parent = resolve_shell_item(path)
        .ok()
        .and_then(|item| unsafe { item.GetParent() }.ok())
        .and_then(|p| {
            let s = unsafe { p.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) }
                .ok()
                .and_then(pwstr_to_string_and_free)?;
            if s.is_empty() || s.eq_ignore_ascii_case(THIS_PC_CLSID) {
                return None;
            }
            let pb = PathBuf::from(s);
            cache_shell_item_pidl(&pb, &p);
            Some(pb)
        });
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    parent
}

fn to_wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn to_wide_str(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn get_known_folders() -> Vec<SidebarPlace> {
    let mut out = vec![SidebarPlace {
        label: "Home".to_string(),
        path: PathBuf::from("home://"),
        free_bytes: 0,
        total_bytes: 0,
        is_portable: false,
    }];
    let defs = [
        ("Desktop", &FOLDERID_Desktop),
        ("Downloads", &FOLDERID_Downloads),
        ("Documents", &FOLDERID_Documents),
        ("Pictures", &FOLDERID_Pictures),
        ("Music", &FOLDERID_Music),
        ("Videos", &FOLDERID_Videos),
    ];

    for (label, id) in defs {
        unsafe {
            if let Ok(pwstr) = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) {
                let s = pwstr.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pwstr.0 as *const _));
                if !s.is_empty() {
                    out.push(SidebarPlace {
                        label: label.to_string(),
                        path: PathBuf::from(s),
                        free_bytes: 0,
                        total_bytes: 0,
                        is_portable: false,
                    });
                }
            }
        }
    }
    out
}

pub fn disable_system_critical_error_popups() {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetErrorMode(uMode: u32) -> u32;
    }
    const SEM_FAILCRITICALERRORS: u32 = 0x0001;
    const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX);
    }
}

pub fn get_drives() -> Vec<SidebarPlace> {
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26 {
        if (mask & (1 << i)) != 0 {
            let letter = (b'A' + i as u8) as char;
            let root = format!("{letter}:\\");
            let wide_root = to_wide_str(&root);
            let drive_type = unsafe { GetDriveTypeW(PCWSTR(wide_root.as_ptr())) };
            let default_kind = match drive_type {
                2 => "Removable Disk",
                4 => "Network Drive",
                5 => "DVD/CD Drive",
                _ => "Local Disk",
            };
            let mut vol_name = [0u16; MAX_PATH as usize];
            // Skip slow/blocking volume & space calls on Network Drives (type 4)
            let ok = if drive_type == 4 {
                Err(windows::core::Error::from_win32())
            } else {
                unsafe {
                    GetVolumeInformationW(
                        PCWSTR(wide_root.as_ptr()),
                        Some(&mut vol_name),
                        None,
                        None,
                        None,
                        None,
                    )
                }
            };
            let label = if ok.is_ok() {
                let len = vol_name.iter().position(|&c| c == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&vol_name[..len]);
                if name.is_empty() {
                    format!("{default_kind} ({letter}:)")
                } else {
                    format!("{name} ({letter}:)")
                }
            } else if drive_type == 5 {
                format!("DVD/CD Drive ({letter}:)")
            } else if drive_type == 2 {
                format!("Removable Drive ({letter}:)")
            } else if drive_type == 4 {
                format!("Network Drive ({letter}:)")
            } else {
                format!("Drive ({letter}:)")
            };
            let mut free_avail = 0u64;
            let mut total_bytes = 0u64;
            let mut total_free = 0u64;
            // Skip disk space query on empty optical/removable media or network drives so UI never stalls
            if (ok.is_ok() && drive_type != 4) || drive_type == 3 {
                let _ = unsafe {
                    GetDiskFreeSpaceExW(
                        PCWSTR(wide_root.as_ptr()),
                        Some(&mut free_avail),
                        Some(&mut total_bytes),
                        Some(&mut total_free),
                    )
                };
            }
            out.push(SidebarPlace {
                label,
                path: PathBuf::from(root),
                free_bytes: free_avail,
                total_bytes,
                is_portable: false,
            });
        }
    }
    append_portable_devices(&mut out);
    out
}

/// Extract the exact Windows Shell icon for a path (or extension if `use_file_attrs` is true).
pub fn extract_shell_icon(path: &Path, large: bool, use_file_attrs: bool) -> Option<IconRgba> {
    if is_shell_namespace_path(path) {
        return extract_shell_large_icon(path, if large { 32 } else { 20 });
    }
    let wide = to_wide(path.as_os_str());
    let mut shfi = SHFILEINFOW::default();
    let mut flags = SHGFI_ICON | if large { SHGFI_LARGEICON } else { SHGFI_SMALLICON };
    if use_file_attrs {
        flags |= SHGFI_USEFILEATTRIBUTES;
    }

    let res = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };

    if res == 0 || shfi.hIcon.is_invalid() {
        return None;
    }

    let rgba = hicon_to_rgba(shfi.hIcon);
    unsafe {
        let _ = DestroyIcon(shfi.hIcon);
    }
    rgba
}

pub fn get_file_type_name(path: &Path, is_dir: bool) -> String {
    if is_dir {
        return "File folder".to_string();
    }
    let wide = to_wide(path.as_os_str());
    let mut shfi = SHFILEINFOW::default();
    let res = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if res != 0 {
        let len = shfi.szTypeName.iter().position(|&c| c == 0).unwrap_or(0);
        let s = String::from_utf16_lossy(&shfi.szTypeName[..len]);
        if !s.is_empty() {
            return s;
        }
    }
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| format!("{} File", e.to_uppercase()))
        .unwrap_or_else(|| "File".to_string())
}

/// Extract a crisp large Windows Shell icon (without file content thumbnail) using IShellItemImageFactory.
pub fn extract_shell_large_icon(path: &Path, size: i32) -> Option<IconRgba> {
    let factory: IShellItemImageFactory = if is_shell_namespace_path(path) {
        resolve_shell_item(path).ok()?.cast().ok()?
    } else {
        let wide = to_wide(path.as_os_str());
        unsafe { SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()? }
    };

    let sz = SIZE { cx: size, cy: size };
    let hbmp = unsafe {
        factory
            .GetImage(sz, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
            .ok()?
    };

    let rgba = hbitmap_to_rgba(hbmp);
    unsafe {
        let _ = DeleteObject(hbmp);
    }
    rgba
}

/// Extract a real Windows Shell thumbnail (for images, PDFs, Office docs, videos, etc.)
/// using IShellItemImageFactory. Must be called from a COM-initialized thread.
pub fn extract_shell_thumbnail(path: &Path, size: i32) -> Option<IconRgba> {
    let factory: IShellItemImageFactory = if is_shell_namespace_path(path) {
        resolve_shell_item(path).ok()?.cast().ok()?
    } else {
        let wide = to_wide(path.as_os_str());
        unsafe { SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()? }
    };

    let sz = SIZE { cx: size, cy: size };
    let hbmp = unsafe {
        factory
            .GetImage(sz, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK)
            .or_else(|_| factory.GetImage(sz, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK))
            .ok()?
    };

    let rgba = hbitmap_to_rgba(hbmp);
    unsafe {
        let _ = DeleteObject(hbmp);
    }
    rgba
}

fn hicon_to_rgba(hicon: HICON) -> Option<IconRgba> {
    unsafe {
        let mut info = ICONINFO::default();
        if GetIconInfo(hicon, &mut info).is_err() {
            return None;
        }
        let color_bmp = info.hbmColor;
        let mask_bmp = info.hbmMask;

        let rgba = if !color_bmp.is_invalid() {
            hbitmap_to_rgba(color_bmp)
        } else {
            None
        };

        if !color_bmp.is_invalid() {
            let _ = DeleteObject(color_bmp);
        }
        if !mask_bmp.is_invalid() {
            let _ = DeleteObject(mask_bmp);
        }
        rgba
    }
}

fn hbitmap_to_rgba(hbmp: HBITMAP) -> Option<IconRgba> {
    unsafe {
        let mut bmp = BITMAP::default();
        if GetObjectW(
            hbmp,
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut _ as *mut _),
        ) == 0
        {
            return None;
        }
        let w = bmp.bmWidth;
        let h = bmp.bmHeight.abs();
        if w <= 0 || h <= 0 {
            return None;
        }

        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return None;
        }

        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };

        let mut buf = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(
            hdc,
            hbmp,
            0,
            h as u32,
            Some(buf.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(hdc);

        if lines == 0 {
            return None;
        }

        // Convert BGRA -> RGBA
        let mut any_alpha = false;
        for px in buf.chunks_exact_mut(4) {
            px.swap(0, 2);
            if px[3] != 0 {
                any_alpha = true;
            }
        }
        if !any_alpha {
            for px in buf.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }

        Some(IconRgba {
            width: w as usize,
            height: h as usize,
            pixels: buf,
        })
    }
}

pub fn is_disk_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_ascii_lowercase().as_str(), "iso" | "img" | "vhd" | "vhdx"))
        .unwrap_or(false)
}

pub fn mount_and_open_disk_image(path: &Path) -> Result<PathBuf, String> {
    use std::os::windows::process::CommandExt;
    let script = r#"
$p = $args[0]
$img = Get-DiskImage -ImagePath $p -ErrorAction SilentlyContinue
if (-not $img -or -not $img.Attached) {
    $img = Mount-DiskImage -ImagePath $p -PassThru -ErrorAction Stop
}
for ($i = 0; $i -lt 10; $i++) {
    $v = Get-DiskImage -ImagePath $p -ErrorAction SilentlyContinue | Get-Volume -ErrorAction SilentlyContinue | Where-Object { $_.DriveLetter } | Select-Object -First 1
    if ($v -and $v.DriveLetter) {
        Write-Output "$($v.DriveLetter):\"
        exit 0
    }
    Start-Sleep -Milliseconds 150
}
exit 2
"#;
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
            &path.display().to_string(),
        ])
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| e.to_string())?;

    if output.status.success() {
        let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !s.is_empty() {
            return Ok(PathBuf::from(s));
        }
    }
    Err("Tidak dapat me-mount file disk image.".to_string())
}

pub fn eject_drive(path: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    let drive_arg = path.display().to_string();
    let trimmed = drive_arg.trim_end_matches('\\');
    let script = format!(
        "(New-Object -ComObject Shell.Application).NameSpace(17).ParseName('{trimmed}').InvokeVerb('Eject')"
    );
    std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &script,
        ])
        .creation_flags(0x08000000)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn open_with_shell(path: &Path) {
    if is_shell_namespace_path(path) {
        let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
        let wide_op = to_wide_str("open");
        if let Some(pidl_bytes) = get_cached_pidl_bytes(path) {
            let mut sei = SHELLEXECUTEINFOW {
                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_INVOKEIDLIST,
                hwnd: unsafe { GetForegroundWindow() },
                lpVerb: PCWSTR(wide_op.as_ptr()),
                lpIDList: pidl_bytes.as_ptr() as *mut _,
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            unsafe {
                let _ = ShellExecuteExW(&mut sei);
            }
        } else {
            let wide_path = to_wide(path.as_os_str());
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            if unsafe {
                SHParseDisplayName(PCWSTR(wide_path.as_ptr()), None, &mut pidl, 0, None).is_ok()
            } && !pidl.is_null()
            {
                let mut sei = SHELLEXECUTEINFOW {
                    cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                    fMask: SEE_MASK_INVOKEIDLIST,
                    hwnd: unsafe { GetForegroundWindow() },
                    lpVerb: PCWSTR(wide_op.as_ptr()),
                    lpIDList: pidl as *mut _,
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                unsafe {
                    let _ = ShellExecuteExW(&mut sei);
                    ILFree(Some(pidl as *const _));
                }
            }
        }
        if com_ok {
            unsafe {
                CoUninitialize();
            }
        }
        return;
    }
    let wide_op = to_wide_str("open");
    let wide_path = to_wide(path.as_os_str());
    let ret = unsafe {
        ShellExecuteW(
            HWND::default(),
            PCWSTR(wide_op.as_ptr()),
            PCWSTR(wide_path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (ret.0 as isize) <= 32 && is_disk_image_path(path) {
        let wide_mount = to_wide_str("mount");
        unsafe {
            ShellExecuteW(
                HWND::default(),
                PCWSTR(wide_mount.as_ptr()),
                PCWSTR(wide_path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }
}

pub fn open_in_windows_explorer(path: &Path) {
    let wide_op = to_wide_str("open");
    let wide_exe = to_wide_str("explorer.exe");
    let arg = if path.is_dir() || is_shell_namespace_path(path) {
        format!("\"{}\"", path.display())
    } else {
        format!("/select,\"{}\"", path.display())
    };
    let wide_arg = to_wide_str(&arg);
    unsafe {
        ShellExecuteW(
            HWND::default(),
            PCWSTR(wide_op.as_ptr()),
            PCWSTR(wide_exe.as_ptr()),
            PCWSTR(wide_arg.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn rename_shell_item(path: &Path, new_name: &str) -> bool {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    let ok = (|| -> windows::core::Result<bool> {
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            let item: IShellItem = resolve_shell_item(path)?;
            let wname = to_wide_str(new_name);
            op.RenameItem(&item, PCWSTR(wname.as_ptr()), None)?;
            op.PerformOperations()?;
            Ok(!op.GetAnyOperationsAborted()?.as_bool())
        }
    })()
    .unwrap_or(false);
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    ok
}

fn delete_with_ifileoperation(paths: &[PathBuf], permanent: bool) -> bool {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    let ok = (|| -> windows::core::Result<bool> {
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            if !permanent {
                let _ = op.SetOperationFlags(windows::Win32::UI::Shell::FILEOPERATION_FLAGS(
                    FOF_ALLOWUNDO.0 as u32,
                ));
            }
            let mut added = 0usize;
            for p in paths {
                if let Ok(item) = resolve_shell_item(p) {
                    if op.DeleteItem(&item, None).is_ok() {
                        added += 1;
                    }
                }
            }
            if added == 0 {
                return Ok(false);
            }
            op.PerformOperations()?;
            Ok(!op.GetAnyOperationsAborted()?.as_bool())
        }
    })()
    .unwrap_or(false);
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    ok
}

fn transfer_with_ifileoperation(srcs: &[PathBuf], dst_dir: &Path, is_copy: bool) -> bool {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    let ok = (|| -> windows::core::Result<bool> {
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            let dst_item: IShellItem = resolve_shell_item(dst_dir)?;
            let mut added = 0usize;
            for p in srcs {
                if let Ok(src_item) = resolve_shell_item(p) {
                    let res = if is_copy {
                        op.CopyItem(&src_item, &dst_item, PCWSTR::null(), None)
                    } else {
                        op.MoveItem(&src_item, &dst_item, PCWSTR::null(), None)
                    };
                    if res.is_ok() {
                        added += 1;
                    }
                }
            }
            if added == 0 {
                return Ok(false);
            }
            op.PerformOperations()?;
            Ok(!op.GetAnyOperationsAborted()?.as_bool())
        }
    })()
    .unwrap_or(false);
    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
    ok
}

fn delete_many_with_shell(paths: &[PathBuf], permanent: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    if paths.iter().any(|p| is_shell_namespace_path(p)) {
        return delete_with_ifileoperation(paths, permanent);
    }
    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        wide.extend(p.as_os_str().encode_wide());
        wide.push(0);
    }
    wide.push(0);

    let (hwnd, f_flags) = if permanent {
        (unsafe { GetForegroundWindow() }, 0u16)
    } else {
        (
            HWND::default(),
            (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0) as u16,
        )
    };

    let mut op = SHFILEOPSTRUCTW {
        hwnd,
        wFunc: FO_DELETE,
        pFrom: PCWSTR(wide.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: f_flags,
        fAnyOperationsAborted: false.into(),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };

    let res = unsafe { SHFileOperationW(&mut op) };
    res == 0 && !op.fAnyOperationsAborted.as_bool()
}

pub fn move_many_to_recycle_bin(paths: &[PathBuf]) -> bool {
    delete_many_with_shell(paths, false)
}

pub fn permanently_delete_many(paths: &[PathBuf]) -> bool {
    delete_many_with_shell(paths, true)
}

pub fn transfer_items_with_shell(srcs: &[PathBuf], dst_dir: &Path, is_copy: bool) -> bool {
    if srcs.is_empty() {
        return false;
    }
    if is_shell_namespace_path(dst_dir) || srcs.iter().any(|p| is_shell_namespace_path(p)) {
        return transfer_with_ifileoperation(srcs, dst_dir, is_copy);
    }

    // Handle same-folder copies individually with "- Copy" naming to avoid SHFileOperationW DE_SAMEFILE (0x71)
    let mut external_srcs: Vec<PathBuf> = Vec::new();
    let mut any_ok = false;

    for src in srcs {
        let Some(file_name) = src.file_name() else {
            continue;
        };
        if src.parent() == Some(dst_dir) {
            if !is_copy {
                continue;
            }
            let stem = src
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Copy");
            let ext = src
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!(".{e}"))
                .unwrap_or_default();
            let mut candidate = dst_dir.join(format!("{stem} - Copy{ext}"));
            let mut idx = 2;
            while candidate.exists() {
                candidate = dst_dir.join(format!("{stem} - Copy ({idx}){ext}"));
                idx += 1;
            }
            if src.is_file() {
                if std::fs::copy(src, &candidate).is_ok() {
                    any_ok = true;
                }
            } else {
                let mut wf: Vec<u16> = src.as_os_str().encode_wide().collect();
                wf.push(0);
                wf.push(0);
                let mut wt: Vec<u16> = candidate.as_os_str().encode_wide().collect();
                wt.push(0);
                wt.push(0);
                let mut op = SHFILEOPSTRUCTW {
                    hwnd: HWND::default(),
                    wFunc: FO_COPY,
                    pFrom: PCWSTR(wf.as_ptr()),
                    pTo: PCWSTR(wt.as_ptr()),
                    fFlags: FOF_ALLOWUNDO.0 as u16,
                    fAnyOperationsAborted: false.into(),
                    hNameMappings: std::ptr::null_mut(),
                    lpszProgressTitle: PCWSTR::null(),
                };
                if unsafe { SHFileOperationW(&mut op) } == 0 && !op.fAnyOperationsAborted.as_bool() {
                    any_ok = true;
                }
            }
        } else {
            let _ = file_name;
            external_srcs.push(src.clone());
        }
    }

    if external_srcs.is_empty() {
        return any_ok;
    }

    let mut wide_from: Vec<u16> = Vec::new();
    for src in &external_srcs {
        wide_from.extend(src.as_os_str().encode_wide());
        wide_from.push(0);
    }
    wide_from.push(0);

    let mut wide_to: Vec<u16> = dst_dir.as_os_str().encode_wide().collect();
    wide_to.push(0);
    wide_to.push(0);

    let flags = if is_copy {
        (FOF_ALLOWUNDO.0 | FOF_RENAMEONCOLLISION.0) as u16
    } else {
        FOF_ALLOWUNDO.0 as u16
    };

    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: if is_copy { FO_COPY } else { FO_MOVE },
        pFrom: PCWSTR(wide_from.as_ptr()),
        pTo: PCWSTR(wide_to.as_ptr()),
        fFlags: flags,
        fAnyOperationsAborted: false.into(),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };

    let res = unsafe { SHFileOperationW(&mut op) };
    any_ok || (res == 0 && !op.fAnyOperationsAborted.as_bool())
}

/// Initiate a native Windows Shell drag-and-drop for one or more files so they can be
/// dropped onto external apps (Chrome, LocalSend, Discord, Desktop, Windows Explorer, etc.).
pub fn start_os_files_drag(paths: &[PathBuf]) -> bool {
    if paths.is_empty() {
        return false;
    }
    unsafe {
        let _ = OleInitialize(None);
        let mut owned_pidls: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len());
        let mut const_pidls: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
        for p in paths {
            let wide = to_wide(p.as_os_str());
            let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
            if !pidl.is_null() {
                owned_pidls.push(pidl);
                const_pidls.push(pidl as *const ITEMIDLIST);
            }
        }
        if const_pidls.is_empty() {
            return false;
        }
        let res = SHCreateShellItemArrayFromIDLists(&const_pidls)
            .and_then(|arr: IShellItemArray| arr.BindToHandler(None, &BHID_DataObject))
            .and_then(|data_obj: IDataObject| {
                SHDoDragDrop(
                    HWND::default(),
                    &data_obj,
                    None,
                    DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
                )
            })
            .is_ok();
        for pidl in owned_pidls {
            ILFree(Some(pidl as *const ITEMIDLIST));
        }
        res
    }
}

pub fn open_with_dialog(path: &Path) {
    let _ = std::process::Command::new("rundll32.exe")
        .arg("shell32.dll,OpenAs_RunDLL")
        .arg(path)
        .spawn();
}

pub fn show_properties_dialog(path: &Path) {
    let wide_verb = to_wide_str("properties");
    if is_shell_namespace_path(path) {
        if let Some(pidl_bytes) = get_cached_pidl_bytes(path) {
            let mut info = SHELLEXECUTEINFOW {
                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_INVOKEIDLIST,
                hwnd: HWND::default(),
                lpVerb: PCWSTR(wide_verb.as_ptr()),
                lpIDList: pidl_bytes.as_ptr() as *mut _,
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            unsafe {
                let _ = ShellExecuteExW(&mut info);
            }
            return;
        }
    }
    let wide_path = to_wide(path.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        hwnd: HWND::default(),
        lpVerb: PCWSTR(wide_verb.as_ptr()),
        lpFile: PCWSTR(wide_path.as_ptr()),
        lpParameters: PCWSTR::null(),
        lpDirectory: PCWSTR::null(),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        let _ = ShellExecuteExW(&mut info);
    }
}

pub fn find_notepad_pp() -> Option<PathBuf> {
    [
        r"C:\Program Files\Notepad++\notepad++.exe",
        r"C:\Program Files (x86)\Notepad++\notepad++.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
}

pub fn open_in_notepad_pp(path: &Path) {
    if let Some(exe) = find_notepad_pp() {
        let _ = std::process::Command::new(exe).arg(path).spawn();
    }
}

pub fn open_in_terminal(dir: &Path) {
    if std::process::Command::new("wt.exe")
        .arg("-d")
        .arg(dir)
        .spawn()
        .is_ok()
    {
        return;
    }
    let _ = std::process::Command::new("cmd.exe")
        .args(["/K", "cd", "/d"])
        .arg(dir)
        .spawn();
}

pub fn is_archive_path(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "xz" | "bz2"
    )
}

pub fn extract_archive(archive: &Path, into_subfolder: bool) -> bool {
    let Some(parent) = archive.parent() else {
        return false;
    };
    let dest = if into_subfolder {
        let stem = archive
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Extracted");
        let d = parent.join(stem);
        let _ = std::fs::create_dir_all(&d);
        d
    } else {
        parent.to_path_buf()
    };

    let ext = archive
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();

    // Prefer 7-Zip / WinRAR if installed (handles .rar, .7z, .zip with GUI progress),
    // otherwise use built-in Windows tar.exe (handles .zip, .tar, .gz, .xz).
    let seven_z = [
        r"C:\Program Files\7-Zip\7zG.exe",
        r"C:\Program Files (x86)\7-Zip\7zG.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file());

    let winrar = [
        r"C:\Program Files\WinRAR\WinRAR.exe",
        r"C:\Program Files (x86)\WinRAR\WinRAR.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file());

    if ext == "rar" {
        if let Some(exe) = winrar.or(seven_z) {
            let is_winrar = exe
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case("WinRAR.exe"))
                .unwrap_or(false);
            if is_winrar {
                return std::process::Command::new(exe)
                    .arg("x")
                    .arg("-ibck")
                    .arg(archive)
                    .arg(format!("{}\\", dest.display()))
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
            } else {
                return std::process::Command::new(exe)
                    .arg("x")
                    .arg(archive)
                    .arg(format!("-o{}", dest.display()))
                    .arg("-y")
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
            }
        }
        return false;
    }

    if ext == "7z" {
        if let Some(exe) = seven_z {
            return std::process::Command::new(exe)
                .arg("x")
                .arg(archive)
                .arg(format!("-o{}", dest.display()))
                .arg("-y")
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        } else if let Some(exe) = winrar {
            return std::process::Command::new(exe)
                .arg("x")
                .arg("-ibck")
                .arg(archive)
                .arg(format!("{}\\", dest.display()))
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        }
        return false;
    }

    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    std::process::Command::new("tar.exe")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(&dest)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn compress_to_zip(paths: &[PathBuf], dest_zip: &Path) -> bool {
    if paths.is_empty() {
        return false;
    }
    let Some(parent) = paths[0].parent() else {
        return false;
    };
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let mut cmd = std::process::Command::new("tar.exe");
    cmd.arg("-a")
        .arg("-cf")
        .arg(dest_zip)
        .arg("-C")
        .arg(parent);
    for p in paths {
        if let Some(name) = p.file_name() {
            cmd.arg(name);
        }
    }
    cmd.creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn is_image_path(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp")
}

pub fn set_desktop_background(path: &Path) -> bool {
    let wide = to_wide(path.as_os_str());
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(wide.as_ptr() as *mut _),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
        .is_ok()
    }
}

pub fn set_clipboard_files(paths: &[PathBuf], is_cut: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        wide.extend(p.as_os_str().encode_wide());
        wide.push(0);
    }
    wide.push(0);

    let header_sz = std::mem::size_of::<DROPFILES>();
    let total_bytes = header_sz + wide.len() * 2;

    unsafe {
        let hwnd = GetForegroundWindow();
        if OpenClipboard(hwnd).is_err() {
            return false;
        }
        let _ = EmptyClipboard();

        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, total_bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        let df = DROPFILES {
            pFiles: header_sz as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: false.into(),
            fWide: true.into(),
        };
        std::ptr::copy_nonoverlapping(&df as *const DROPFILES as *const u8, ptr, header_sz);
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr.add(header_sz), wide.len() * 2);
        let _ = GlobalUnlock(hmem);

        let ok = SetClipboardData(CF_HDROP.0 as u32, HANDLE(hmem.0)).is_ok();

        // Set Preferred DropEffect (1 = Copy, 2 = Move/Cut)
        let fmt_name = to_wide_str("Preferred DropEffect");
        let fmt = RegisterClipboardFormatW(PCWSTR(fmt_name.as_ptr()));
        if fmt != 0 {
            if let Ok(heff) = GlobalAlloc(GMEM_MOVEABLE, 4) {
                let eptr = GlobalLock(heff) as *mut u32;
                if !eptr.is_null() {
                    *eptr = if is_cut { 2 } else { 1 };
                    let _ = GlobalUnlock(heff);
                    let _ = SetClipboardData(fmt, HANDLE(heff.0));
                }
            }
        }

        let _ = CloseClipboard();
        ok
    }
}

pub fn get_clipboard_files() -> Option<(Vec<PathBuf>, bool)> {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let Ok(handle) = GetClipboardData(CF_HDROP.0 as u32) else {
            let _ = CloseClipboard();
            return None;
        };
        let hdrop = HDROP(handle.0);
        let count = DragQueryFileW(hdrop, u32::MAX, None);
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None);
            if len > 0 {
                let mut buf = vec![0u16; (len + 1) as usize];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                let s = String::from_utf16_lossy(&buf[..len as usize]);
                if !s.is_empty() {
                    paths.push(PathBuf::from(s));
                }
            }
        }

        let mut is_cut = false;
        let fmt_name = to_wide_str("Preferred DropEffect");
        let fmt = RegisterClipboardFormatW(PCWSTR(fmt_name.as_ptr()));
        if fmt != 0 {
            if let Ok(eff_h) = GetClipboardData(fmt) {
                let ptr = GlobalLock(windows::Win32::Foundation::HGLOBAL(eff_h.0)) as *const u32;
                if !ptr.is_null() {
                    is_cut = (*ptr & 2) != 0;
                    let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(eff_h.0));
                }
            }
        }

        let _ = CloseClipboard();
        if paths.is_empty() {
            None
        } else {
            Some((paths, is_cut))
        }
    }
}

pub fn is_vk_down(vk: i32) -> bool {
    extern "system" {
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

pub fn render_pdf_page(path: &Path, page_index: u32, target_width: u32) -> Option<(IconRgba, u32)> {
    let hpath = HSTRING::from(path.as_os_str());
    let file = StorageFile::GetFileFromPathAsync(&hpath).ok()?.get().ok()?;
    let doc = PdfDocument::LoadFromFileAsync(&file).ok()?.get().ok()?;
    let page_count = doc.PageCount().ok()?;
    if page_count == 0 {
        return None;
    }
    let idx = page_index.min(page_count - 1);
    let page = doc.GetPage(idx).ok()?;

    let stream = InMemoryRandomAccessStream::new().ok()?;
    let opts = PdfPageRenderOptions::new().ok()?;
    let _ = opts.SetDestinationWidth(target_width);
    page.RenderWithOptionsToStreamAsync(&stream, &opts)
        .ok()?
        .get()
        .ok()?;

    let size = stream.Size().ok()? as u32;
    if size == 0 {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(size).ok()?.get().ok()?;
    let mut buf = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut buf).ok()?;

    let img = image::load_from_memory_with_format(&buf, image::ImageFormat::Png).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some((
        IconRgba {
            width: w as usize,
            height: h as usize,
            pixels: rgba.into_raw(),
        },
        page_count,
    ))
}

pub fn apply_window_backdrop(light_mode: bool) {
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attr: u32, val: *const u32, sz: u32) -> i32;
    }
    extern "system" {
        fn GetActiveWindow() -> isize;
    }
    unsafe {
        let hwnd = GetActiveWindow();
        if hwnd == 0 {
            return;
        }
        let dark: u32 = if light_mode { 0 } else { 1 };
        let _ = DwmSetWindowAttribute(hwnd, 20, &dark, 4); // DWMWA_USE_IMMERSIVE_DARK_MODE
        let corner: u32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(hwnd, 33, &corner, 4);
        let backdrop: u32 = 0; // Solid opaque surface; Liquid Glass blur is rendered cleanly in-app from wallpaper
        let _ = DwmSetWindowAttribute(hwnd, 38, &backdrop, 4);
    }
}

pub fn get_primary_screen_size() -> (f32, f32) {
    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN).max(1) as f32;
        let h = GetSystemMetrics(SM_CYSCREEN).max(1) as f32;
        (w, h)
    }
}

fn box_blur_rgba(src: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    if w == 0 || h == 0 || radius == 0 {
        return src.to_vec();
    }
    let mut tmp = vec![0u8; src.len()];
    let mut dst = vec![0u8; src.len()];
    let r = radius as isize;
    let diam = (2 * radius + 1) as u32;

    // Horizontal pass
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
            for dx in -r..=r {
                let sx = (x as isize + dx).clamp(0, (w - 1) as isize) as usize;
                let idx = (row + sx) * 4;
                sr += src[idx] as u32;
                sg += src[idx + 1] as u32;
                sb += src[idx + 2] as u32;
            }
            let out = (row + x) * 4;
            tmp[out] = (sr / diam) as u8;
            tmp[out + 1] = (sg / diam) as u8;
            tmp[out + 2] = (sb / diam) as u8;
            tmp[out + 3] = 255;
        }
    }

    // Vertical pass
    for y in 0..h {
        for x in 0..w {
            let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
            for dy in -r..=r {
                let sy = (y as isize + dy).clamp(0, (h - 1) as isize) as usize;
                let idx = (sy * w + x) * 4;
                sr += tmp[idx] as u32;
                sg += tmp[idx + 1] as u32;
                sb += tmp[idx + 2] as u32;
            }
            let out = (y * w + x) * 4;
            dst[out] = (sr / diam) as u8;
            dst[out + 1] = (sg / diam) as u8;
            dst[out + 2] = (sb / diam) as u8;
            dst[out + 3] = 255;
        }
    }
    dst
}

pub fn load_blurred_wallpaper() -> Option<IconRgba> {
    let mut buf = vec![0u16; 520];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    let mut wp_path = if ok {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]);
        PathBuf::from(s)
    } else {
        PathBuf::new()
    };

    if !wp_path.is_file() {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let tc = PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Themes")
                .join("TranscodedWallpaper");
            if tc.is_file() {
                wp_path = tc;
            }
        }
    }

    if wp_path.is_file() {
        unsafe {
            let _ = OleInitialize(None);
        }
        if let Some(raw) = extract_shell_thumbnail(&wp_path, 160) {
            if raw.width > 4 && raw.height > 4 {
                // 3-pass separable box blur (~90px Gaussian equivalent at 1080p)
                let p1 = box_blur_rgba(&raw.pixels, raw.width, raw.height, 8);
                let p2 = box_blur_rgba(&p1, raw.width, raw.height, 8);
                let p3 = box_blur_rgba(&p2, raw.width, raw.height, 6);
                return Some(IconRgba {
                    width: raw.width,
                    height: raw.height,
                    pixels: p3,
                });
            }
        }
    }
    None
}

pub fn minimize_active_window() {
    #[link(name = "user32")]
    extern "system" {
        fn GetActiveWindow() -> isize;
    }
    unsafe {
        let hwnd = GetActiveWindow();
        if hwnd != 0 {
            let _ = ShowWindow(HWND(hwnd as *mut _), SW_MINIMIZE);
        }
    }
}

pub fn toggle_maximize_active_window() {
    #[link(name = "user32")]
    extern "system" {
        fn GetActiveWindow() -> isize;
    }
    unsafe {
        let hwnd = GetActiveWindow();
        if hwnd != 0 {
            let zoomed = IsZoomed(HWND(hwnd as *mut _)).as_bool();
            let _ = ShowWindow(
                HWND(hwnd as *mut _),
                if zoomed { SW_RESTORE } else { SW_MAXIMIZE },
            );
        }
    }
}

pub fn maximize_active_window() {
    #[link(name = "user32")]
    extern "system" {
        fn GetActiveWindow() -> isize;
    }
    unsafe {
        let hwnd = GetActiveWindow();
        if hwnd != 0 {
            let _ = ShowWindow(HWND(hwnd as *mut _), SW_MAXIMIZE);
        }
    }
}

pub fn is_active_window_maximized() -> Option<bool> {
    #[link(name = "user32")]
    extern "system" {
        fn GetActiveWindow() -> isize;
    }
    unsafe {
        let hwnd = GetActiveWindow();
        if hwnd != 0 {
            Some(IsZoomed(HWND(hwnd as *mut _)).as_bool())
        } else {
            None
        }
    }
}

pub fn preview_with_peek(path: &Path) -> bool {
    let candidates = [
        PathBuf::from(r"C:\Program Files\PowerToys\WinUI3Apps\PowerToys.Peek.UI.exe"),
        std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join(r"PowerToys\WinUI3Apps\PowerToys.Peek.UI.exe"))
            .unwrap_or_default(),
    ];

    for exe in candidates {
        if exe.is_file() {
            return std::process::Command::new(exe).arg(path).spawn().is_ok();
        }
    }
    false
}

pub fn spawn_dir_watcher(
    bg_refresh_tx: crossbeam_channel::Sender<()>,
    on_change: impl Fn() + Send + 'static,
) -> crossbeam_channel::Sender<PathBuf> {
    let (watch_tx, watch_rx) = crossbeam_channel::unbounded::<PathBuf>();
    std::thread::spawn(move || {
        let mut current_handle: Option<HANDLE> = None;
        let mut current_dir: Option<PathBuf> = None;
        let flags = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;

        loop {
            let mut disconnected = false;
            let mut latest_dir: Option<PathBuf> = None;
            loop {
                match watch_rx.try_recv() {
                    Ok(p) => latest_dir = Some(p),
                    Err(crossbeam_channel::TryRecvError::Empty) => break,
                    Err(crossbeam_channel::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                if let Some(h) = current_handle.take() {
                    unsafe {
                        let _ = FindCloseChangeNotification(h);
                    }
                }
                break;
            }

            if let Some(new_dir) = latest_dir {
                if current_dir.as_ref() != Some(&new_dir) {
                    if let Some(h) = current_handle.take() {
                        unsafe {
                            let _ = FindCloseChangeNotification(h);
                        }
                    }
                    current_dir = Some(new_dir.clone());
                    let is_unc = new_dir.to_string_lossy().starts_with("\\\\");
                    if !is_unc && new_dir.is_dir() {
                        let wide = to_wide(new_dir.as_os_str());
                        if let Ok(h) =
                            unsafe { FindFirstChangeNotificationW(PCWSTR(wide.as_ptr()), false, flags) }
                        {
                            if !h.is_invalid() {
                                current_handle = Some(h);
                            }
                        }
                    }
                }
            }

            if let Some(h) = current_handle {
                let wait = unsafe { WaitForSingleObject(h, 250) };
                if wait == WAIT_OBJECT_0 {
                    // Debounce burst writes (e.g., Word/Office temp save + rename)
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    unsafe {
                        let _ = FindNextChangeNotification(h);
                        while WaitForSingleObject(h, 0) == WAIT_OBJECT_0 {
                            let _ = FindNextChangeNotification(h);
                        }
                    }
                    let _ = bg_refresh_tx.send(());
                    on_change();
                }
            } else {
                match watch_rx.recv() {
                    Ok(new_dir) => {
                        current_dir = Some(new_dir.clone());
                        let is_unc = new_dir.to_string_lossy().starts_with("\\\\");
                        if !is_unc && new_dir.is_dir() {
                            let wide = to_wide(new_dir.as_os_str());
                            if let Ok(h) = unsafe {
                                FindFirstChangeNotificationW(PCWSTR(wide.as_ptr()), false, flags)
                            } {
                                if !h.is_invalid() {
                                    current_handle = Some(h);
                                }
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    });
    watch_tx
}

const WIN_E_CLSID_SUBKEY: &str =
    r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
const WIN_E_CMD_SUBKEY: &str =
    r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command";
const DIR_SHELL_SUBKEY: &str = r"Software\Classes\Directory\shell";
const DIR_OPEN_SUBKEY: &str = r"Software\Classes\Directory\shell\open";
const DIR_OPEN_CMD_SUBKEY: &str = r"Software\Classes\Directory\shell\open\command";
const FOLDER_SHELL_SUBKEY: &str = r"Software\Classes\Folder\shell";
const FOLDER_OPEN_SUBKEY: &str = r"Software\Classes\Folder\shell\open";
const FOLDER_OPEN_CMD_SUBKEY: &str = r"Software\Classes\Folder\shell\open\command";
const DRIVE_SHELL_SUBKEY: &str = r"Software\Classes\Drive\shell";
const DRIVE_OPEN_SUBKEY: &str = r"Software\Classes\Drive\shell\open";
const DRIVE_OPEN_CMD_SUBKEY: &str = r"Software\Classes\Drive\shell\open\command";
const UNINSTALL_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\FastExplorer";

fn reg_read_default_sz(subkey_str: &str) -> Option<String> {
    let subkey = to_wide_str(subkey_str);
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
    } {
        return None;
    }
    let mut ty = REG_VALUE_TYPE(0);
    let mut byte_len: u32 = 0;
    let ok = unsafe {
        RegQueryValueExW(hkey, PCWSTR::null(), None, Some(&mut ty), None, Some(&mut byte_len))
            .is_ok()
    };
    let mut result = None;
    if ok && byte_len >= 2 && byte_len <= 4096 {
        let mut buf = vec![0u8; byte_len as usize];
        if unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR::null(),
                None,
                Some(&mut ty),
                Some(buf.as_mut_ptr()),
                Some(&mut byte_len),
            )
            .is_ok()
        } {
            let u16s: Vec<u16> = buf
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&w| w != 0)
                .collect();
            result = Some(String::from_utf16_lossy(&u16s));
        }
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}

fn register_shell_open_verb(shell_key: &str, cmd_key: &str, cmd_val: &str) {
    let ws = to_wide_str(shell_key);
    let mut sh = HKEY::default();
    if unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(ws.as_ptr()), &mut sh).is_ok() } {
        let _ = reg_set_sz(sh, None, "open");
        unsafe {
            let _ = RegCloseKey(sh);
        }
    }
    let wc = to_wide_str(cmd_key);
    let mut ch = HKEY::default();
    if unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(wc.as_ptr()), &mut ch).is_ok() } {
        let _ = reg_set_sz(ch, None, cmd_val);
        let _ = reg_set_sz(ch, Some("DelegateExecute"), "");
        unsafe {
            let _ = RegCloseKey(ch);
        }
    }
}

fn unregister_shell_open_verb(shell_key: &str, open_key: &str, cmd_key: &str) {
    if let Some(cmd) = reg_read_default_sz(cmd_key) {
        if cmd.to_ascii_lowercase().contains("fast-explorer.exe") {
            let wo = to_wide_str(open_key);
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wo.as_ptr()));
            }
            if reg_read_default_sz(shell_key).as_deref() == Some("open") {
                let ws = to_wide_str(shell_key);
                let mut sh = HKEY::default();
                if unsafe {
                    RegOpenKeyExW(
                        HKEY_CURRENT_USER,
                        PCWSTR(ws.as_ptr()),
                        0,
                        windows::Win32::System::Registry::KEY_SET_VALUE,
                        &mut sh,
                    )
                    .is_ok()
                } {
                    let _ = reg_set_sz(sh, None, "");
                    unsafe {
                        let _ = RegCloseKey(sh);
                    }
                }
            }
        }
    }
}

/// Remove any legacy `HKCU\Software\Classes\Folder\shell\open` override created by older versions.
/// Overriding `Folder\shell\open` with an empty `DelegateExecute` breaks Windows Shell virtual
/// namespaces such as USB MTP/PTP phones, Control Panel, and Recycle Bin inside Windows Explorer.
pub fn cleanup_legacy_folder_override() {
    unregister_shell_open_verb(FOLDER_SHELL_SUBKEY, FOLDER_OPEN_SUBKEY, FOLDER_OPEN_CMD_SUBKEY);
}

pub fn passthrough_to_windows_explorer_arg(arg: &str) {
    let _ = std::process::Command::new("explorer.exe").arg(arg).spawn();
}

fn local_managed_exe_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("FastExplorer").join("fast-explorer.exe"))
}

fn reg_set_sz(hkey: HKEY, name: Option<&str>, value: &str) -> bool {
    let wname = name.map(to_wide_str);
    let wval = to_wide_str(value);
    let bytes = unsafe {
        std::slice::from_raw_parts(wval.as_ptr() as *const u8, wval.len() * 2)
    };
    unsafe {
        RegSetValueExW(
            hkey,
            wname.as_ref().map(|w| PCWSTR(w.as_ptr())).unwrap_or(PCWSTR::null()),
            0,
            REG_SZ,
            Some(bytes),
        )
        .is_ok()
    }
}

pub fn is_win_e_enabled() -> bool {
    let subkey = to_wide_str(WIN_E_CMD_SUBKEY);
    let mut hkey = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
    };
    if ok {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }
    ok
}

pub fn enable_win_e_handler() -> Result<(), String> {
    cleanup_legacy_folder_override();
    let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let target_exe = local_managed_exe_path().unwrap_or_else(|| cur_exe.clone());
    if cur_exe != target_exe {
        if let Some(parent) = target_exe.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // Keep a safe copy in LocalAppData so deleting the downloaded portable file won't break Win+E
        if let Err(e) = std::fs::copy(&cur_exe, &target_exe) {
            if !target_exe.is_file() {
                return Err(e.to_string());
            }
        }
    }

    let exe_str = target_exe.display().to_string();
    let cmd_val = format!("\"{exe_str}\"");
    let folder_cmd_val = format!("\"{exe_str}\" \"%1\"");
    let subkey = to_wide_str(WIN_E_CMD_SUBKEY);
    let mut hkey = HKEY::default();
    unsafe {
        RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), &mut hkey)
            .ok()
            .map_err(|e| e.to_string())?;
    }
    let ok1 = reg_set_sz(hkey, None, &cmd_val);
    let ok2 = reg_set_sz(hkey, Some("DelegateExecute"), "");
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if !ok1 || !ok2 {
        return Err("Gagal menulis pengaturan Win+E.".to_string());
    }

    // Route "Open folder" / "Show in folder" from browsers (Chrome/Edge/etc.),
    // Download managers, and drives straight to Fast Explorer.
    // Intentionally do NOT touch `Classes\Folder\shell\open` so Windows Explorer virtual
    // namespaces (USB MTP/PTP phones, Recycle Bin, Control Panel) keep their native DelegateExecute.
    register_shell_open_verb(DIR_SHELL_SUBKEY, DIR_OPEN_CMD_SUBKEY, &folder_cmd_val);
    register_shell_open_verb(DRIVE_SHELL_SUBKEY, DRIVE_OPEN_CMD_SUBKEY, &folder_cmd_val);

    // Register a clean per-user entry in Windows Installed Apps so everyday users can uninstall in 1 click
    let uninst_key = to_wide_str(UNINSTALL_SUBKEY);
    let mut uhkey = HKEY::default();
    if unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(uninst_key.as_ptr()), &mut uhkey).is_ok() } {
        let _ = reg_set_sz(uhkey, Some("DisplayName"), "Fast Explorer");
        let _ = reg_set_sz(uhkey, Some("Publisher"), "peraja");
        let _ = reg_set_sz(uhkey, Some("DisplayVersion"), env!("CARGO_PKG_VERSION"));
        let _ = reg_set_sz(uhkey, Some("DisplayIcon"), &exe_str);
        let _ = reg_set_sz(
            uhkey,
            Some("UninstallString"),
            &format!("\"{exe_str}\" --uninstall"),
        );
        unsafe {
            let _ = RegCloseKey(uhkey);
        }
    }
    Ok(())
}

pub fn sync_win_e_copy_if_enabled() {
    cleanup_legacy_folder_override();
    if !is_win_e_enabled() {
        return;
    }
    let Ok(cur_exe) = std::env::current_exe() else {
        return;
    };
    let Some(target_exe) = local_managed_exe_path() else {
        return;
    };
    // Self-heal registry if it still points to a non-managed path or is missing Directory/Folder open handlers
    let expected_cmd = format!("\"{}\"", target_exe.display());
    let expected_folder_cmd = format!("\"{}\" \"%1\"", target_exe.display());
    if reg_read_default_sz(WIN_E_CMD_SUBKEY).as_deref() != Some(expected_cmd.as_str())
        || reg_read_default_sz(DIR_OPEN_CMD_SUBKEY).as_deref() != Some(expected_folder_cmd.as_str())
        || reg_read_default_sz(DRIVE_OPEN_CMD_SUBKEY).as_deref()
            != Some(expected_folder_cmd.as_str())
    {
        let _ = enable_win_e_handler();
        return;
    }
    if cur_exe == target_exe {
        return;
    }
    let need_copy = match (std::fs::metadata(&cur_exe), std::fs::metadata(&target_exe)) {
        (Ok(a), Ok(b)) => {
            a.len() != b.len()
                || a.modified().ok() > b.modified().ok()
        }
        (Ok(_), Err(_)) => true,
        _ => false,
    };
    if need_copy {
        if let Some(parent) = target_exe.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::copy(&cur_exe, &target_exe);
    }
}

pub fn disable_win_e_handler() {
    unregister_shell_open_verb(DIR_SHELL_SUBKEY, DIR_OPEN_SUBKEY, DIR_OPEN_CMD_SUBKEY);
    unregister_shell_open_verb(FOLDER_SHELL_SUBKEY, FOLDER_OPEN_SUBKEY, FOLDER_OPEN_CMD_SUBKEY);
    unregister_shell_open_verb(DRIVE_SHELL_SUBKEY, DRIVE_OPEN_SUBKEY, DRIVE_OPEN_CMD_SUBKEY);
    let clsid_key = to_wide_str(WIN_E_CLSID_SUBKEY);
    let uninst_key = to_wide_str(UNINSTALL_SUBKEY);
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(clsid_key.as_ptr()));
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(uninst_key.as_ptr()));
    }
}

pub fn run_uninstall_cleanup() {
    disable_win_e_handler();
    if let Some(target_exe) = local_managed_exe_path() {
        if target_exe.is_file() {
            use std::os::windows::process::CommandExt;
            let exe_s = target_exe.display().to_string();
            let dir_s = target_exe
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let cmd = format!(
                "ping 127.0.0.1 -n 2 > nul & del /F /Q \"{exe_s}\" & rmdir \"{dir_s}\""
            );
            let _ = std::process::Command::new("cmd.exe")
                .args(["/C", &cmd])
                .creation_flags(0x08000000)
                .spawn();
        }
    }
    let title = to_wide_str("Fast Explorer");
    let msg = to_wide_str(
        "Fast Explorer telah dinonaktifkan.\nPintasan Win + E sudah kembali ke Windows Explorer bawaan.",
    );
    unsafe {
        let _ = MessageBoxW(
            HWND::default(),
            PCWSTR(msg.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub version: String,
    pub download_url: String,
    pub notes: String,
}

pub fn cleanup_old_exe_on_startup() {
    if let Ok(cur_exe) = std::env::current_exe() {
        let old_exe = cur_exe.with_extension("exe.old");
        if old_exe.is_file() {
            let _ = std::fs::remove_file(old_exe);
        }
    }
}

fn parse_semver_tuple(s: &str) -> (u32, u32, u32) {
    let trimmed = s.trim().trim_start_matches(['v', 'V']);
    let mut parts = trimmed
        .split('.')
        .map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>())
        .map(|p| p.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let mut rest = json;
    while let Some(pos) = rest.find(&needle) {
        let after_key = &rest[pos + needle.len()..];
        let trimmed = after_key.trim_start();
        if let Some(after_colon) = trimmed.strip_prefix(':') {
            let val_start = after_colon.trim_start();
            if let Some(s) = val_start.strip_prefix('"') {
                let mut out = String::new();
                let mut chars = s.chars();
                while let Some(ch) = chars.next() {
                    if ch == '\\' {
                        match chars.next() {
                            Some('n') => out.push('\n'),
                            Some('r') => {}
                            Some('t') => out.push('\t'),
                            Some('"') => out.push('"'),
                            Some('\\') => out.push('\\'),
                            Some('/') => out.push('/'),
                            Some(other) => out.push(other),
                            None => break,
                        }
                    } else if ch == '"' {
                        return Some(out);
                    } else {
                        out.push(ch);
                    }
                }
            }
        }
        rest = &rest[pos + needle.len()..];
    }
    None
}

fn extract_exe_download_url(json: &str) -> Option<String> {
    let needle = "\"browser_download_url\"";
    let mut rest = json;
    while let Some(pos) = rest.find(needle) {
        if let Some(url) = extract_json_string(&rest[pos..], "browser_download_url") {
            if url.to_ascii_lowercase().ends_with("fast-explorer.exe") {
                return Some(url);
            }
        }
        rest = &rest[pos + needle.len()..];
    }
    None
}

pub fn check_for_github_update(current_version: &str) -> Result<Option<UpdateInfo>, String> {
    use std::os::windows::process::CommandExt;
    let output = std::process::Command::new("curl.exe")
        .args([
            "-fsSL",
            "--max-time",
            "10",
            "-H",
            "User-Agent: FastExplorer",
            "-H",
            "Accept: application/vnd.github+json",
            "https://api.github.com/repos/peraja/fast-explorer/releases/latest",
        ])
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| format!("Tidak dapat menghubungi GitHub: {e}"))?;

    if !output.status.success() {
        return Err("Gagal mengecek pembaruan dari GitHub.".to_string());
    }
    let body = String::from_utf8_lossy(&output.stdout);
    let tag = extract_json_string(&body, "tag_name")
        .ok_or_else(|| "Data versi rilis tidak ditemukan.".to_string())?;
    let latest_ver = parse_semver_tuple(&tag);
    let cur_ver = parse_semver_tuple(current_version);
    if latest_ver <= cur_ver {
        return Ok(None);
    }
    let download_url = extract_exe_download_url(&body).unwrap_or_else(|| {
        "https://github.com/peraja/fast-explorer/releases/latest/download/fast-explorer.exe"
            .to_string()
    });
    let notes = extract_json_string(&body, "body").unwrap_or_default();
    Ok(Some(UpdateInfo {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        download_url,
        notes,
    }))
}

pub fn download_and_install_update(download_url: &str) -> Result<(), String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;

    let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let new_exe = cur_exe.with_extension("exe.new");
    let old_exe = cur_exe.with_extension("exe.old");
    let _ = std::fs::remove_file(&new_exe);

    let status = std::process::Command::new("curl.exe")
        .args([
            "-fsSL",
            "--max-time",
            "120",
            "-H",
            "User-Agent: FastExplorer",
            "-o",
            &new_exe.display().to_string(),
            download_url,
        ])
        .creation_flags(0x08000000)
        .status()
        .map_err(|e| format!("Gagal menjalankan unduhan: {e}"))?;

    if !status.success() {
        let _ = std::fs::remove_file(&new_exe);
        return Err("Unduhan update gagal atau terputus.".to_string());
    }

    // Verify valid Windows PE executable (>= 500 KB and starts with "MZ")
    let meta = std::fs::metadata(&new_exe).map_err(|e| e.to_string())?;
    if meta.len() < 500_000 {
        let _ = std::fs::remove_file(&new_exe);
        return Err("File update tidak valid (ukuran terlalu kecil).".to_string());
    }
    let mut header = [0u8; 2];
    {
        let mut f = std::fs::File::open(&new_exe).map_err(|e| e.to_string())?;
        f.read_exact(&mut header).map_err(|e| e.to_string())?;
    }
    if &header != b"MZ" {
        let _ = std::fs::remove_file(&new_exe);
        return Err("File update rusak (bukan file .exe yang valid).".to_string());
    }

    // Windows allows renaming a running executable; swap atomically with rollback on failure
    let _ = std::fs::remove_file(&old_exe);
    std::fs::rename(&cur_exe, &old_exe).map_err(|e| {
        let _ = std::fs::remove_file(&new_exe);
        format!("Gagal menyiapkan pembaruan (folder mungkin read-only): {e}")
    })?;
    if let Err(e) = std::fs::rename(&new_exe, &cur_exe) {
        let _ = std::fs::rename(&old_exe, &cur_exe);
        let _ = std::fs::remove_file(&new_exe);
        return Err(format!("Gagal memasang file baru: {e}"));
    }

    // Keep managed LocalAppData copy in sync if Win+E handler is enabled
    if is_win_e_enabled() {
        if let Some(local_exe) = local_managed_exe_path() {
            if local_exe != cur_exe {
                let _ = std::fs::copy(&cur_exe, &local_exe);
            }
        }
    }

    std::process::Command::new(&cur_exe)
        .spawn()
        .map_err(|e| format!("Update terpasang, gagal membuka ulang otomatis: {e}"))?;
    Ok(())
}
