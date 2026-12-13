<p align="center">
  <img src="assets/icon-256.png" alt="Lucida" width="128" height="128">
</p>

<h1 align="center">Lucida</h1>

<p align="center">
  <strong>Viewer, culling and metadata for JPEG and RAW photos. Very fast, entirely in Rust.</strong><br>
  macOS · Windows · Linux — one program, nothing else to install.
</p>

<p align="center">
  <a href="README.it.md">Italiano</a> ·
  <a href="#download"><strong>Download</strong></a> ·
  <a href="#features">Features</a> ·
  <a href="#build-and-run">Build</a> ·
  <a href="#main-keys">Keys</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="#licence">Licence</a>
</p>

---

Lucida is for people who need to **browse, cull, rate and caption** hundreds of photos quickly: fast at
culling, rich in metadata tools. Folders open instantly thanks to the
**previews cameras embed in RAW files**; ratings, labels and IPTC are written as **standard XMP** read by
Lightroom, Bridge, Capture One and Photo Mechanic; the interface is drawn on the **GPU** (Metal, Vulkan,
DirectX 12).

![Grid](docs/screenshots/en-grid.jpg)

## Download

**[⬇ Download the latest version](https://github.com/mcrescentini/lumina-lucida/releases/latest)**

| System | File to download |
|:--|:--|
| macOS (Apple Silicon and Intel) | `Lucida-…-macos.dmg` |
| Windows 10/11 (64-bit) | `Lucida-…-windows-x64.msi` (installer) or `.zip` (portable, no install) |
| Ubuntu, Debian, Mint | `lucida_…_amd64.deb` |
| Fedora, openSUSE | `lucida-…x86_64.rpm` |
| Other Linux | `lucida-…-linux-x86_64.tar.gz` |

The packages are not code-signed yet. The first time you open Lucida:
- **macOS**: if it is blocked, go to *System Settings → Privacy & Security* and click **Open Anyway**.
- **Windows**: on the SmartScreen warning click **More info → Run anyway**.

All versions: [Releases](https://github.com/mcrescentini/lumina-lucida/releases).

## Features

**A familiar, flexible interface**
- Standard menu bar (native on macOS), context menus on photos, folders, fields and keywords
- Tabbed panels movable between four groups (Favorites, Folders, Filter, Collections, Export, Preview,
  Info, Metadata, Keywords, Map), workspaces, path bar with back/forward
- Thumbnails, Details or List; faceted **Filter** panel with counts (kind, rating, label, keywords, dates,
  camera, lens, ISO, focal length, aperture, shutter speed)

**Viewing**
- Thumbnail grid, viewer with zoom up to 100% and filmstrip, full screen, slideshow
- Compare 2–4 photos with synchronised zoom, 100% loupe
- Focus peaking and clipping overlays to reject soft or badly exposed shots at a glance
- Histogram, shooting-data overlay, colours converted to the monitor's ICC profile

![Viewer](docs/screenshots/en-viewer.jpg)

**RAW and formats**
- Embedded previews from Sony, Fujifilm, Canon, Nikon, Olympus/OM, Panasonic, DNG and more
- Automatic RAW development when the preview is small (e.g. DJI drone DNGs, older Sony bodies)
- iPhone HEIC/HEIF with a Rust decoder: rotations, Display P3 → sRGB, embedded thumbnails, EXIF/GPS and XMP
- JPEG, JPEG XL, PNG, TIFF, WebP and animated GIF, PSD/PSB, PDF, SVG, EXR, FITS, DDS, MPO/JPS 3D
  photos, ZIP/CBZ archives, video poster frames

**Culling and metadata**
- Stars, reject, colour labels and a Photo Mechanic compatible tag, with undo/redo
- Full IPTC editor (title, caption, creator, copyright, location…), also across photos with differing values
- Templates with variables (`{date}`, `{camera}`, `{seq:4}`…), code replacements, hierarchical keywords and a
  keyword library importable from Lightroom
- **XMP templates**: import a `.xmp` file (e.g. a Photo Mechanic or Lightroom template) and apply it
  to all the selected photos, with a preview to pick fields and mode (replace, append, only if
  empty); save it as a template, or export any template as a `.xmp` file for other programs
- XMP in RAW sidecars (keeping Lightroom's adjustments) and in JPEGs, plus IPTC-IIM for older software;
  atomic writes that never touch image data

![Compare with focus peaking](docs/screenshots/en-compare.jpg)

![XMP template preview](docs/screenshots/en-xmp.jpg)

**Files, search, places**
- Card import with renaming, dated folders, backup and an IPTC template
- Copy/move RAW+JPEG+XMP groups, one-key Sort Manager, collections
- **Batch Rename**: text, date/time, sequence number or letter, metadata, folder name, string
  substitution; original name preserved in XMP, Windows/macOS/Unix compatibility, preview
- Search index, saved searches, duplicates, similar shots and bursts with the sharpest one suggested
- OpenStreetMap map, geotagging by click or GPX track, capture time correction, place names from GPS

![Map](docs/screenshots/en-map.jpg)

![Batch Rename](docs/screenshots/en-rename.jpg)

**Output and automation**
- **Export**: presets, original location or a folder, subfolder, name conflicts, JPEG (quality
  0–12)/PNG/TIFF, long/short side, fit, scale in px, cm or inches with PPI, resampling method, location
  removal, metadata template and extra keywords
- **Send to servers**: FTP, FTPS (TLS) and SFTP (password or SSH key) profiles; send the original
  (with RAW and XMP sidecar) or a copy made with an export preset, remote folder and name with
  variables, background queue with progress, retries and resume; passwords in the system keychain,
  photos already sent marked and filterable
- **HEIC → JPEG** preset and background quick export by dropping photos on a preset
- Sharpening and watermark, PDF contact sheets, printing, web gallery
- Command palette, custom shortcuts, workspaces, Rhai scripts, command-line remote control, hot folder
  for tethered shooting
- Italian and English interface, dark and light themes, portable mode

![Metadata](docs/screenshots/en-metadata.jpg)

![Export](docs/screenshots/en-export.jpg)

![Upload servers](docs/screenshots/en-upload.jpg)

## Build and run

Only [Rust](https://rustup.rs) (stable) is needed. No external libraries.

```sh
cargo run --release -- /path/to/folder        # or a file: it opens in the viewer
cargo test -p lucida                          # tests
./packaging/macos/bundle.sh                   # Lucida.app and .dmg in target/dist
```

Windows packages (`packaging/windows/build.ps1`, ZIP and MSI) and Linux (`packaging/linux/build.sh`:
tar.gz, deb, rpm, AppImage; Flatpak in `packaging/linux/flatpak`). The `release.yml` workflow builds them
all on every `v*` tag.

Command line:

```sh
lucida --remote rating.set 3       # control a running Lucida (any palette action)
lucida --remote list               # photos shown
lucida cache maintain <folder>     # build thumbnails ahead of time
lucida index <folder>              # add a folder tree to the search index
lucida convert --to jpg <file|folder…>   # HEIC → JPEG (--quality 0-12, --long-side, --out)
```

## Main keys

| Key | Action |
|:--|:--|
| Arrows, Home/End, PgUp/PgDn | Move (Shift extends the selection) |
| Enter / Space · Esc | Grid ↔ viewer · back |
| 0–5 · X / U · 6–9 (Shift+9 purple) · T | Stars · reject / unreject · labels · tag |
| C · L · J · P · D | Compare · loupe · clipping · focus peaking · develop RAW |
| Z / double click · wheel · F | Fit ↔ 100% · zoom · full screen |
| Cmd/Ctrl+K | Command palette |
| Cmd/Ctrl+I · Cmd/Ctrl+Shift+K | Metadata · keywords |
| Cmd/Ctrl+Shift+C / V | Copy / paste metadata |
| Cmd/Ctrl+F · Cmd/Ctrl+Shift+I | Search · import from card |
| Cmd/Ctrl+Shift+E · Cmd/Ctrl+P | Export · print |
| Alt+1…9 · Cmd+Alt+1…9 | Sort Manager · workspaces |

Every key can be changed in *Tools › Keyboard shortcuts*. The interface language is chosen in
*View › Language* (automatic by default).

## Project status

Version 0.1: every feature listed is implemented and covered by automated tests (including real Sony and
Fujifilm RAW files). Changes between versions are listed in [CHANGELOG.md](CHANGELOG.md).

## Acknowledgements

- [PhotoSplice](https://github.com/eolix/photosplice): RAW decoder, ICC colour management, codecs, PSD
  reader, fonts and theme (MIT OR Apache-2.0)
- [Geeqie](https://www.geeqie.org/): the reference feature list (no code copied)
- [egui](https://github.com/emilk/egui) and [wgpu](https://wgpu.rs) for the interface,
  [hayro](https://github.com/LaurenzV/hayro), [resvg](https://github.com/linebender/resvg),
  [jxl-oxide](https://github.com/tirr-c/jxl-oxide), [redb](https://github.com/cberner/redb),
  [Rhai](https://rhai.rs) and the other libraries in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)
- Maps © [OpenStreetMap](https://www.openstreetmap.org/copyright) contributors
- Screenshot photos: public-domain (CC0) RAW samples from [raw.pixls.us](https://raw.pixls.us)

## Licence

Made by [Rootlabs](https://rootlabs.it/). Copyright © 2026 Rootlabs.

Lucida is free software: you can redistribute it and/or modify it under the terms of the
[GNU General Public License](LICENSE), version 3 or (at your option) any later version. It comes with
no warranty.

The libraries in `crates/` (RAW decoder, colour management, codecs, PSD reader, HEIC decoder) keep their
original licence, MIT OR Apache-2.0, and can be reused on those terms.

The Rootlabs name and logo are trademarks of Rootlabs: as allowed by section 7(e) of the GPL, the licence
does not grant rights to use them (forks must not present themselves as made by Rootlabs).

Adobe, Bridge, Lightroom and Photoshop are trademarks of Adobe Inc.; Photo Mechanic is a trademark of Camera Bits, Inc.; Capture One is a trademark of Capture One A/S. They are named only to describe file compatibility: Lucida is not affiliated with or endorsed by them.
