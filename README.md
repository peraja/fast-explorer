<div align="center">
  <img src="assets/app_icon.png" alt="Fast Explorer Icon" width="92" height="92" />
  <h1>Fast Explorer</h1>
  <p><strong>File Explorer Windows yang ringan dan super cepat berbasis Rust, dengan tampilan ala macOS Finder.</strong></p>
  <p><em>Lightweight, GPU-accelerated Windows file explorer written in Rust — macOS Finder feel, native thumbnails, built-in PDF/TXT Quick Look, and Everything-style instant search.</em></p>

  <p>
    <a href="https://github.com/peraja/fast-explorer/releases/latest/download/fast-explorer.exe">
      <img src="https://img.shields.io/badge/Download_Portable_(.exe)-v0.1.1_%E2%80%A2_~6_MB-007AFF?style=for-the-badge&logo=windows&logoColor=white" alt="Download fast-explorer.exe" />
    </a>
    &nbsp;
    <a href="https://github.com/peraja/fast-explorer/releases/latest">
      <img src="https://img.shields.io/badge/Halaman_Releases-Changelog-24292F?style=for-the-badge&logo=github&logoColor=white" alt="GitHub Releases" />
    </a>
  </p>

  <p>
    <img src="https://img.shields.io/badge/OS-Windows_10_%2F_11_(x64)-0078D6?style=flat-square" alt="Windows 10/11" />
    <img src="https://img.shields.io/badge/Built_with-Rust-CE422B?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/Install-Portable_(Tanpa_Rust)-2EA043?style=flat-square" alt="Portable" />
  </p>

  <p>
    <a href="#cara-download--pakai">Download</a> •
    <a href="#fitur-utama">Fitur Utama</a> •
    <a href="#shortcut-keyboard">Shortcut</a> •
    <a href="#jadikan-default-win--e">Jadikan Default (Win+E)</a> •
    <a href="#english-guide">English Guide</a>
  </p>
</div>

<br />

<p align="center">
  <img src="assets/screenshot.jpg" alt="Tampilan Fast Explorer" width="900" />
</p>

---

## Cara Download & Pakai

> [!TIP]
> **Langsung pakai tanpa install Rust atau aplikasi tambahan.**
>
> 1. **[Klik di sini untuk Download `fast-explorer.exe` (Latest)](https://github.com/peraja/fast-explorer/releases/latest/download/fast-explorer.exe)** — atau buka halaman **[Releases](https://github.com/peraja/fast-explorer/releases/latest)**.
> 2. Simpan file `fast-explorer.exe` di folder mana saja (misalnya `C:\Apps\FastExplorer\fast-explorer.exe`).
> 3. Klik ganda `fast-explorer.exe` untuk langsung menjalankan.
>
> *Catatan: Jika Windows SmartScreen muncul saat pertama kali dibuka, klik **More info → Run anyway** (aplikasi open-source portable ini belum ditandatangani sertifikat berbayar).*

---

## Fitur Utama

| Fitur | Keterangan |
| :--- | :--- |
| **Quick Look PDF & Edit TXT (`Space`)** | Tekan `Space` untuk preview cepat tanpa aplikasi tambahan. Mendukung **scroll PDF multi-halaman**, **edit file `.txt` / teks langsung** (tombol **Save** & `Ctrl+S` otomatis muncul saat ada perubahan), pindah file dengan panah, dan hapus cepat ke Recycle Bin. |
| **Ikon Biru ala macOS + Thumbnail Asli** | Ikon folder & drive biru ala macOS Finder sudah tertanam di dalam `.exe`, sambil tetap mempertahankan ikon & thumbnail asli Windows untuk gambar, PDF, Word, Excel, dll. |
| **4 Mode Tampilan + Cubit Touchpad** | Mode `Details` (kolom resizable + `Group`), `Tiles` (lengkap dengan thumbnail), `Icons`, dan `Thumbnails`. Gunakan **pinch in/out di touchpad** untuk berpindah mode tampilan & mengatur ukuran thumbnail. |
| **Menu `View` & Hidden Files** | File tersembunyi/sistem otomatis disembunyikan secara default agar folder lebih rapi, dan bisa ditampilkan kapan saja lewat menu `View`. |
| **Pencarian Instan Ala Everything (`Ctrl+F`)** | Indeks background multithread yang cepat. Mendukung pencarian multi-kata di folder aktif + subfolder (`Sub`) atau seluruh drive (`All`). |
| **Integrasi Windows Lengkap** | Drag & drop ke aplikasi lain (Chrome, LocalSend, dll.), `Ctrl+C`/`X`/`V`, pin **Quick Access**, menu klik kanan (ekstrak `.zip`, Edit with Notepad++, Set as Wallpaper, dll.), support **"Show in folder"** langsung menyorot file, serta **ingat urutan sort & tampilan per folder**. |

---

## Shortcut Keyboard

| Shortcut | Fungsi |
| :--- | :--- |
| `Space` | Buka / tutup Quick Look (preview PDF, gambar, edit `.txt`) |
| `Ctrl + F` | Fokus kolom pencarian instan (`Sub` / `All`) |
| `Ctrl + L` / `Alt + D` | Fokus address bar |
| `Ctrl + C` / `Ctrl + X` / `Ctrl + V` | Copy / Cut / Paste file & folder |
| `Ctrl + S` | Simpan perubahan saat mengedit file teks di Preview / Quick Look |
| `Backspace` / `Alt + ←` | Kembali ke folder sebelumnya |
| `Alt + →` / `Alt + ↑` | Maju / naik satu tingkat folder |
| `F2` / `Delete` | Rename / hapus ke Recycle Bin |
| `Ctrl + Shift + N` | Buat folder baru |
| `Alt + Enter` | Buka Windows Properties |
| `F5` | Refresh isi folder |
| **Pinch Touchpad** | Pindah mode `Details` ↔ `Tiles` ↔ `Icons` ↔ `Thumbnails` & zoom |

---

## Jadikan Default (`Win + E`)

<details>
<summary><strong>Klik untuk melihat cara menjadikan Fast Explorer sebagai default buka folder &amp; Win + E</strong></summary>

Jalankan perintah berikut di **PowerShell** (ganti lokasi `fast-explorer.exe` sesuai tempat Anda menyimpannya):

```powershell
$exe = "C:\Apps\FastExplorer\fast-explorer.exe"

New-Item -Path "HKCU:\Software\Classes\Folder\shell\open\command" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\Classes\Folder\shell\open\command" -Name "(Default)" -Value "`"$exe`" `"%1`""
Set-ItemProperty -Path "HKCU:\Software\Classes\Folder\shell\open\command" -Name "DelegateExecute" -Value ""

New-Item -Path "HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" -Name "(Default)" -Value "`"$exe`""
Set-ItemProperty -Path "HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" -Name "DelegateExecute" -Value ""
```

**Mengembalikan ke Windows File Explorer bawaan:**

```powershell
reg delete "HKCU\Software\Classes\Folder" /f
reg delete "HKCU\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}" /f
```

</details>

---

## Build dari Source Code (Untuk Developer)

<details>
<summary><strong>Klik untuk melihat langkah build dari source code (Rust + MSVC)</strong></summary>

**Prasyarat:**
- Windows 10 / 11 (x64)
- [Rust (MSVC toolchain)](https://www.rust-lang.org/tools/install)
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) dengan workload **Desktop development with C++** dan **Windows 10/11 SDK**

**Build & Jalankan:**

```powershell
git clone https://github.com/peraja/fast-explorer.git
cd fast-explorer
cargo build --release
.\target\release\fast-explorer.exe
```

Bisa juga langsung membuka folder tertentu lewat argumen:

```powershell
.\target\release\fast-explorer.exe "D:\"
```

</details>

---

## English Guide

<details open>
<summary><strong>Overview, Download &amp; Features (English)</strong></summary>

### Quick Download (Portable — No Rust Needed)

1. **[Download `fast-explorer.exe` (Latest Release)](https://github.com/peraja/fast-explorer/releases/latest/download/fast-explorer.exe)** or browse all versions on the **[Releases](https://github.com/peraja/fast-explorer/releases/latest)** page.
2. Place it anywhere (e.g., `C:\Apps\FastExplorer\fast-explorer.exe`) and double-click to run.

### Highlights

- **Built-in Quick Look (`Space`) & Preview Pane:** Multi-page scrollable **PDF preview**, **inline text/code editing** with conditional **Save (`Ctrl+S`)**, arrow-key navigation, and quick delete to Recycle Bin.
- **macOS-Inspired UI + Native Windows Thumbnails:** Embedded macOS-style blue folder/drive icons while preserving native Windows thumbnails for images, PDFs, and Office files.
- **4 View Modes & Touchpad Pinch Gesture:** `Details` (resizable columns & grouping), `Tiles` (with thumbnails), `Icons`, and `Thumbnails` — pinch in/out on your touchpad to switch modes and scale thumbnails.
- **Dedicated `View` Menu & Clean Defaults:** Hidden/system files are hidden by default and toggleable from the `View` menu.
- **Everything-Style Instant Search (`Ctrl+F`):** Multithreaded background drive indexer supporting instant multi-term filtering in the current subtree (`Sub`) or across all drives (`All`).
- **Windows Shell Integration:** Drag & drop to external apps, `Ctrl+C`/`X`/`V`, Quick Access pinning, contextual right-click actions, **"Show in folder"** file selection, and per-folder sort/view memory.

</details>

---

<div align="center">
  <sub>Punya masukan, ide fitur, atau menemukan bug? Silakan buka <a href="https://github.com/peraja/fast-explorer/issues">Issue</a> di repository ini.</sub>
</div>
