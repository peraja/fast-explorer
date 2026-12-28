<div align="center">
  <img src="assets/app_icon.png" alt="Fast Explorer Icon" width="92" height="92" />
  <h1>Fast Explorer</h1>
  <p><strong>File Explorer Windows yang super ringan (~6 MB) dan cepat berbasis Rust — hadir dengan Liquid Glass, Split View, Tabs, pencarian instan, dan Quick Look bawaan.</strong></p>
  <p><em>Lightweight (~6 MB), GPU-accelerated Windows file explorer written in Rust — Liquid Glass Light &amp; Dark themes, side-by-side Split View, Tabs, built-in PDF/TXT Quick Look, and instant search.</em></p>

  <p>
    <a href="https://github.com/peraja/fast-explorer/releases/latest/download/fast-explorer.exe">
      <img src="https://img.shields.io/badge/Download_Portable_(.exe)-v0.1.5_%E2%80%A2_~6_MB-007AFF?style=for-the-badge&logo=windows&logoColor=white" alt="Download fast-explorer.exe" />
    </a>
    &nbsp;
    <a href="https://github.com/peraja/fast-explorer/releases/latest">
      <img src="https://img.shields.io/badge/Halaman_Releases-Changelog-24292F?style=for-the-badge&logo=github&logoColor=white" alt="GitHub Releases" />
    </a>
  </p>

  <p>
    <img src="https://img.shields.io/badge/OS-Windows_10_%2F_11_(x64)-0078D6?style=flat-square" alt="Windows 10/11" />
    <img src="https://img.shields.io/badge/Built_with-Rust-CE422B?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/License-MIT-2EA043?style=flat-square" alt="MIT License" />
    <img src="https://img.shields.io/badge/Install-Portable_(Tanpa_Rust)-5865F2?style=flat-square" alt="Portable" />
  </p>

  <p>
    <a href="#cara-download--pakai">Download</a> •
    <a href="#fitur-utama">Fitur Utama</a> •
    <a href="#shortcut-keyboard">Shortcut</a> •
    <a href="#jadikan-default-win--e">Ganti Win+E (1 Klik)</a> •
    <a href="#english-guide">English Guide</a>
  </p>
</div>

<br />

<p align="center">
  <img src="assets/flyer_features_4x3.jpg" alt="Fast Explorer — Fitur Unggulan v0.1.1" width="900" />
</p>

---

## Cara Download & Pakai

> [!TIP]
> **Langsung pakai tanpa install Rust atau aplikasi tambahan (~6 MB portable).**
>
> 1. **[Klik di sini untuk Download `fast-explorer.exe` (Latest)](https://github.com/peraja/fast-explorer/releases/latest/download/fast-explorer.exe)** — atau buka halaman **[Releases](https://github.com/peraja/fast-explorer/releases/latest)**.
> 2. Simpan file `fast-explorer.exe` di folder mana saja (misalnya `C:\Apps\FastExplorer\fast-explorer.exe`).
> 3. Klik ganda `fast-explorer.exe` untuk langsung menjalankan.
> 4. Saat pertama kali dibuka, tersedia popup ramah untuk memilih apakah ingin menjadikan Fast Explorer sebagai default tombol **`Win + E`** (opsional, bisa dilewati atau diubah kapan saja).
>
> *Catatan: Jika Windows SmartScreen muncul saat pertama kali dibuka, klik **More info → Run anyway** (aplikasi open-source portable ini belum ditandatangani sertifikat berbayar).*

---

## Fitur Utama

| Fitur | Keterangan |
| :--- | :--- |
| **Home Dashboard Modern** | Ucapan otomatis sesuai waktu lokal Windows (`WIB/WITA/WIT/UTC`), pencarian cepat, filter *Added this week* / *Large files* / *PDFs*, widget tanggal, *Downloads Inbox*, *Disk Space*, *Quick Access*, dan *Recent files*. |
| **Mode `By Kind` Glassmorphism & `Tidy Downloads`** | Kelompokkan file secara virtual ke dalam kartu folder **Glassmorphism** multi-warna dengan blur Gaussian asli tanpa memindahkan file di disk. Di folder **Downloads**, tersedia **`✨ Tidy Downloads...`** (dengan pratinjau & **`↺ Undo Tidy`**). |
| **Liquid Glass & Sidebar Rounded Card** | Mode Terang & Gelap frosted berbasis wallpaper desktop, sidebar berbentuk *floating rounded card*, dan otomatis mengingat tema serta posisi Maximize. |
| **Tabs & Split View (`Ctrl+\`)** | Buka banyak tab (`Ctrl+T` / `Ctrl+W`) dan aktifkan **Split View** untuk 2 folder berdampingan + **⚖ Compare** (tandai file `+ Baru`, `↑ Baru`, `≠ Beda`). |
| **Panel Preview & Rincian Drive Menyeluruh** | Memindai keseluruhan isi folder/drive secara rekursif di latar belakang untuk rincian kapasitas per kategori, dan otomatis beralih ke pratinjau **File** saat file diklik. |
| **Quick Look (`Space`) & Rasio Gambar Alami** | Tekan `Space` untuk preview gambar, **scroll PDF multi-halaman**, dan **edit file `.txt` / kode langsung** (`Ctrl+S`). Thumbnail gambar tampil sesuai rasio asli (portrait/landscape) seperti Windows Explorer. |
| **Pencarian Instan (`Ctrl+F`)** | Indeks background multithread di RAM yang super cepat untuk ratusan ribu file, mendukung cakupan folder aktif (`Sub`) atau seluruh drive (`All`). |
| **Integrasi Windows Lengkap (`Win + E` & Browser)** | Satu file portable (~6 MB) tanpa hak Admin, mendukung *"Show in folder"* dari Chrome/Edge, auto-refresh file, *drag & drop* native lintas aplikasi (`Alt+Tab`), `Shift+Delete`, dan uninstall 1 klik via **Windows Settings → Apps**. |

---

## Shortcut Keyboard

| Shortcut | Fungsi |
| :--- | :--- |
| `Space` | Buka / tutup Quick Look (preview gambar, PDF multi-halaman, edit `.txt`) |
| `Ctrl + F` | Fokus kolom pencarian instan (`Sub` / `All`) |
| `Ctrl + T` / `Ctrl + W` | Buka tab baru / tutup tab aktif (atau klik tengah mouse pada tab) |
| `Ctrl + \` | Aktifkan / nonaktifkan **Split View** (2 folder berdampingan) |
| `Ctrl + L` / `Alt + D` | Fokus address bar |
| `Ctrl + C` / `Ctrl + X` / `Ctrl + V` | Copy / Cut / Paste file & folder |
| `Ctrl + S` | Simpan perubahan saat mengedit file teks di Preview / Quick Look |
| `Backspace` / `Alt + ←` | Kembali ke folder sebelumnya |
| `Alt + →` / `Alt + ↑` | Maju / naik satu tingkat folder |
| `F2` | Rename file / folder |
| `Delete` / `Shift + Delete` | Hapus ke Recycle Bin / hapus permanen |
| `Ctrl + Shift + N` | Buat folder baru |
| `Alt + Enter` | Buka Windows Properties |
| `F5` | Refresh isi folder manual |
| **Pinch Touchpad** | Pindah mode `Details` ↔ `Tiles` ↔ `Icons` ↔ `Thumbnails` & zoom |

---

## Jadikan Default (`Win + E`)

### Cara Mudah (Direkomendasikan — 1 Klik, Tanpa Admin)
1. Saat pertama kali membuka `fast-explorer.exe`, klik **`Ya, Aktifkan Win + E`** pada jendela selamat datang — atau aktifkan kapan saja lewat menu **`View → Buka dengan Win + E`**.
2. Fast Explorer otomatis menyimpan salinan aman di `%LOCALAPPDATA%\FastExplorer\` sehingga tombol `Win + E` tetap bekerja normal meski file portable di `Downloads` Anda hapus atau pindahkan.
3. **Cara mengembalikan ke Windows Explorer bawaan:** hilangkan centang **`View → Buka dengan Win + E`**, atau klik **Uninstall** pada **Fast Explorer** di **Windows Settings → Apps → Installed Apps**.

<details>
<summary><strong>Cara Manual via PowerShell (Opsional — untuk pengguna lanjutan)</strong></summary>

```powershell
$exe = "C:\Apps\FastExplorer\fast-explorer.exe"

New-Item -Path "HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" -Name "(Default)" -Value "`"$exe`""
Set-ItemProperty -Path "HKCU:\Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command" -Name "DelegateExecute" -Value ""
```

**Mengembalikan ke Windows File Explorer bawaan:**

```powershell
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

- **Liquid Glass Light & Dark Themes:** Frosted desktop-wallpaper blur with zero background window text bleed-through, frameless rounded window with right-side window controls, and persistent Dark/Light & Maximized state.
- **Tabs & Side-by-Side Split View (`Ctrl+\`):** Manage multiple folder tabs (`Ctrl+T` / `Ctrl+W`) and view two folders side by side with independent view modes, zoom levels, history, and cross-pane drag & drop.
- **Instant Search (`Ctrl+F`):** Multithreaded background drive indexer supporting instant multi-term filtering in the current subtree (`Sub`) or across all drives (`All`).
- **Built-in Quick Look (`Space`) & Preview Pane:** Multi-page scrollable **PDF preview**, **inline text/code editing** with conditional **Save (`Ctrl+S`)**, arrow-key navigation, and quick delete.
- **Live Auto-Refresh & 1-Click `Win + E` Setup:** Automatically refreshes folders when files change externally, plus a beginner-friendly first-run prompt & `View` toggle to replace `Win + E` without Admin rights (and clean 1-click uninstall from **Windows Settings → Apps**).
- **Full Windows Shell Integration:** Native OLE drag & drop across apps (`Alt+Tab` supported), `Ctrl+C`/`X`/`V`, `Shift+Delete`, Quick Access pinning, outline sidebar icons with drive usage bars, and per-folder sort/view memory.

</details>

---

<div align="center">
  <sub>Punya masukan, ide fitur, atau menemukan bug? Silakan buka <a href="https://github.com/peraja/fast-explorer/issues">Issue</a> di repository ini.</sub>
</div>
