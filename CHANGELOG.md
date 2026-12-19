# Changelog

All notable changes to Lucida are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/). The version number lives in `app/Cargo.toml`.

## Unreleased

## 0.2.2 – 2026-12-19

### Added
- **Update notice**: at startup Lucida asks GitHub for the latest release and, when there is a
  newer one, shows a window with its notes and *Download* (the DMG or MSI for this system),
  *Remind me later* and *Skip this version*. On by default (also for existing settings, once);
  it can be turned off in Settings, and the address is optional (empty: GitHub).

### Changed
- A RAW whose embedded preview is small (Sony 1616 px, DJI) is developed with the colour and
  contrast fitted to the camera's own JPEG: no colour jump when the preview is replaced.
- Faster RAW browsing: the photo is first developed at half resolution (2×2 binning, about four
  times faster) and in full when zooming past it, with the loupe or with D; the next and the
  previous photo are developed ahead; the conversion to 8-bit sRGB happens inside the
  development, and preparing the screen textures no longer copies the full image.

### Fixed
- A developed RAW dropped from memory is developed again when you come back to it, instead of
  staying on the small preview.

## 0.2.1 – 2026-12-14

### Changed
- The macOS DMG is signed with the Developer ID certificate and notarized by Apple: it opens
  without Gatekeeper warnings.
- Wider fields in the XMP import preview.

## 0.2.0 – 2026-12-12

### Added
- **Send to servers** (File → Send to, right-click → Send to): FTP, FTPS (TLS) and SFTP (password
  or SSH key) profiles in *Upload servers…*; send the original (optionally with RAW and XMP
  sidecar) or a copy made with an export preset; remote folder and new name with variables;
  overwrite / skip / add `_1` when the file is already there. Passwords go to the system keychain.
  Files are uploaded as `.name.part` and renamed when complete. Background queue (*Upload queue…*)
  with pause, retries and cancel, kept across restarts (it reopens paused). Photos sent are marked
  in the grid and can be filtered by server (Filter → Sent); sending them again asks first.
  SFTP servers are trusted only after the user confirms their key fingerprint.
- **Import metadata from XMP** (Edit → Import metadata from XMP…, or *From XMP file…* in Metadata
  templates): reads the IPTC fields of an `.xmp` file (a caption template or another photo's
  sidecar), shows a preview with the result on the current photo, applies it or saves it as a
  template. Codes Lucida doesn't know (another program's variables) are never written unasked.
- Metadata templates: new mode **Only if empty**; **Export XMP…** saves a template as an `.xmp`
  file other programs (Photo Mechanic, Lightroom…) can load.
- New IPTC fields: caption writer, organisations shown, copyright status, digital source type
  (caption writer also in IPTC-IIM).

### Fixed

- Fujifilm RAF: photos shot in portrait are shown upright (the orientation is read from the RAF).
- Fujifilm compressed RAF (e.g. X100F): instead of "not supported", the RAW is developed by
  macOS's own RAW engine when Lucida's decoder can't read it (D, small-preview view, export).
- Thumbnails cached with a wrong orientation are made again.
- DNG development (DJI drones and others): the camera profile's tone curve and hue/saturation map
  are applied, and so is the lens vignetting correction (OpcodeList3 GainMap). DJI DNGs were flat,
  dull and dark in the corners.

## 0.1.1 – 2026-12-12

### Fixed
- Older GPUs where wgpu does not start (e.g. the Intel Iris Pro of 2015 MacBook Pros) now get an
  OpenGL renderer instead of a crash at launch. The choice is remembered; `LUCIDA_RENDERER=gl` or
  `=wgpu` picks one for a single run.

## 0.1.0 – 2026-12-11

First public release.

### Viewing
- Thumbnail grid (thumbnails, details or list), viewer with zoom up to 100%, filmstrip, full screen,
  slideshow and shooting-data overlay.
- Compare 2–4 photos with synchronised zoom, 100% loupe, clipping and focus-peaking overlays,
  histogram.
- Colours converted to the monitor's ICC profile; pure-Rust colour management.

### Formats
- Embedded previews of Sony, Fujifilm, Canon, Nikon, Olympus/OM, Panasonic, DNG and more, with
  automatic RAW development when the preview is small.
- iPhone HEIC/HEIF with a pure-Rust decoder: HEIF rotations, Display P3 → sRGB, embedded
  thumbnails, EXIF/GPS and XMP.
- JPEG, JPEG XL, PNG, TIFF, WebP and animated GIF, PSD/PSB, PDF (first page), SVG, EXR, FITS, DDS,
  MPO/JPS 3D photos, ZIP/CBZ archives, video poster frames.

### Culling and metadata
- Stars, reject, colour labels and a Photo Mechanic compatible tag, with undo/redo.
- Full IPTC editor, also across photos with differing values; templates with variables, code
  replacements, hierarchical keywords and a keyword library importable from Lightroom.
- Standard XMP in RAW sidecars (Lightroom adjustments kept) and in JPEGs, IPTC-IIM kept in sync;
  atomic writes that never touch image data.

### Files, search and places
- Card import with renaming, dated folders and backup; copy/move of RAW+JPEG+XMP groups,
  one-key Sort Manager, collections.
- Batch Rename: text, date and time, sequence number or letter, metadata, folder name and string
  substitution parts, presets, original name preserved in `xmpMM:PreservedFileName`,
  Windows/macOS/Unix name compatibility, preview with conflicts, undo.
- Search index, saved searches, duplicates, similar shots and bursts.
- OpenStreetMap map, geotagging by click or GPX track, capture time correction, place names from GPS.

### Interface
- Standard menu bar (native on macOS) and context menus on photos, folders, fields and keywords;
  Control-click opens them on macOS.
- Tabbed panels movable between four groups, workspaces (Browse, Viewer, Captioning, Tagging,
  Culling, Places, Contact sheet), path bar with back/forward and place icons.
- Faceted Filter panel with counts: kind, rating, label, keywords, dates, camera, lens, ISO, focal
  length, aperture, shutter speed.
- Command palette, custom shortcuts, Rhai scripts, command-line remote control, hot folder.
- Italian and English throughout, including error messages and the command line; dark and light
  themes; portable mode.

### Output
- Export: presets (built-in "HEIC → JPEG"), original location or a folder, subfolder, name
  conflicts (unique, overwrite, skip), JPEG quality 0–12, PNG, TIFF, resizing by scale, fit, long or
  short side, width or height in px, cm or inches with PPI, resampling method, location removal,
  metadata template and extra keywords.
- Quick export in the background by dropping photos on a preset, with progress and stop.
- `lucida convert --to jpg|png|tif` from the command line.
- PDF contact sheets, printing, web galleries.

### Security and robustness
- Images larger than 500 megapixels are refused from their header, before any memory is allocated;
  ZIP archives are limited to 10,000 files and 8 GB once extracted.
- A crash in a decoder marks the photo as unreadable instead of closing the app.
- Light fuzzing test (`fuzz_smoke`): random corruptions of sample files through every parser.

### Packaging and licence
- Packages for macOS (app and DMG), Windows (ZIP and MSI) and Linux (tar.gz, deb, rpm, AppImage,
  Flatpak); release workflow on `v*` tags.
- Lucida is free software under the GNU GPL version 3 or later. The libraries in `crates/` keep
  MIT OR Apache-2.0. Made by [Rootlabs](https://rootlabs.it/).
