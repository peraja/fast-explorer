# Fast Explorer

A lightweight, GPU-accelerated file explorer for Windows written in Rust (`eframe`/`egui` + Windows Shell API), featuring a macOS Finder-inspired dark interface, native Windows icons & thumbnails, built-in Quick Look, and Everything-style background search indexing.

![Fast Explorer](assets/screenshot.jpg)

## Features

- **Native Windows Icons & Thumbnails:** Preserves system icons and thumbnails (`.pdf`, `.docx`, `.xlsx`, images, custom folder/drive icons) via `SHGetFileInfoW` and `IShellItemImageFactory`.
- **4 View Modes + Preview Pane:** `Details` (resizable columns), `Icons`, `Thumbnails`, `Tiles`, and toggleable right-side `Preview` pane.
- **Instant Quick Look (`Space`):** Built-in preview overlay with `Left` / `Right` arrow navigation across files.
- **Everything-Style Search (`Ctrl+F`):** Multithreaded background drive indexer for instant recursive multi-term search across the current folder tree (`Sub`) or all drives (`All`).
- **Familiar Shortcuts:** `Backspace` / `Alt+Left` (Back), `Alt+Right` (Forward), `Alt+Up` (Up), `F5` (Refresh), `F2` (Rename), `Delete` (Recycle Bin), `Ctrl+Shift+N` (New Folder), `Ctrl+L` / `Alt+D` (Address Bar).

## Portable Usage (No Build Required)

`fast-explorer.exe` is a single standalone portable executable (~5 MB) with no external dependencies.

1. Download `fast-explorer.exe` from the [Releases](https://github.com/peraja/fast-explorer/releases) page (or copy it from `target\release\fast-explorer.exe`).
2. Place it anywhere (for example `C:\Apps\FastExplorer\fast-explorer.exe`) and double-click to run.

## Build from Source (Windows)

### Requirements

- Windows 10 or Windows 11 (x64)
- [Rust (MSVC toolchain)](https://www.rust-lang.org/tools/install)
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with **Desktop development with C++** (`Microsoft.VisualStudio.Workload.VCTools`) and **Windows 10/11 SDK**

### Build & Run

```powershell
git clone https://github.com/peraja/fast-explorer.git
cd fast-explorer
cargo build --release
```

Run the standalone binary:

```powershell
.\target\release\fast-explorer.exe
```

You can also pass a folder path directly:

```powershell
.\target\release\fast-explorer.exe "D:\"
```

## Optional: Set as Default for Folders & `Win + E`

Run in PowerShell (adjust the `.exe` path to where you placed `fast-explorer.exe`):

```powershell
$exe = "C:\Apps\FastExplorer\fast-explorer.exe"

New-Item -Path "HKCU:\Software\Classes\Folder\shell\open\command" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\Classes\Folder\shell\open\command" -Name "(Default)" -Value "`"$exe`" `"%1`""
Set-ItemProperty -Path "HKCU:\Software\Classes\Folder\shell\open\command" -Name "DelegateExecute" -Value ""

New-Item -Path "HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" -Name "(Default)" -Value "`"$exe`""
Set-ItemProperty -Path "HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" -Name "DelegateExecute" -Value ""
```

To restore default Windows File Explorer:

```powershell
reg delete "HKCU\Software\Classes\Folder" /f
reg delete "HKCU\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}" /f
```
