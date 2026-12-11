# Lucida

Fast photo viewer, culler and metadata tagger for JPEG and RAW, written entirely in Rust
(egui + wgpu: Metal on macOS, Vulkan/DX12 on Windows, Vulkan/GL on Linux). One executable,
nothing else to install.

- Plan and design: [`docs/roadmaps/`](docs/roadmaps/README.md)
- What is done and what is left: [`docs/roadmaps/STATO.md`](docs/roadmaps/STATO.md)

## Run

```sh
cargo run --release -- /path/to/folder        # or a file: opens it in the viewer
cargo test -p lucida                          # tests (RAW corpus tests need target/corpus)
./packaging/macos/bundle.sh                   # Lucida.app + .dmg in target/dist
```

Command line:

```sh
lucida --remote rating.set 3       # control a running Lucida (any action of the palette)
lucida --remote list               # photos currently shown
lucida cache maintain <folder>     # build thumbnails ahead of time
lucida index <folder>              # add a folder tree to the search index
lucida completions bash|zsh
```

## Main keys

| Key | Action |
|:--|:--|
| Arrows, Home/End, PgUp/PgDn | Move (Shift extends the selection) |
| Enter / Space · Esc | Grid ↔ viewer · back |
| 0–5 · X / U · 6–9 (Shift+9 purple) · T | Stars · reject / unreject · colour labels · tag |
| C · L · J · P · D | Compare · loupe · clipping · focus peaking · develop RAW for a true 100 % |
| Z / double click · wheel · F | Fit ↔ 100 % · zoom · full screen |
| S · R · O | Slideshow · random photo · overlay |
| Cmd/Ctrl+Z · Shift+Cmd/Ctrl+Z | Undo · redo |
| Cmd/Ctrl+K | Command palette |
| Cmd/Ctrl+I · Cmd/Ctrl+Shift+K | IPTC editor · keywords |
| Cmd/Ctrl+Shift+C / V | Copy / paste metadata |
| Cmd/Ctrl+F · Cmd/Ctrl+Shift+I | Search · import from card |
| Cmd/Ctrl+Shift+E · Cmd/Ctrl+P | Export · print |
| F2 · Cmd/Ctrl+Backspace · Cmd/Ctrl+[ ] | Rename · trash · rotate |
| Alt+1…9 | Sort Manager destinations |

## Licence

MIT OR Apache-2.0. `crates/raw`, `crates/cms` and `crates/codecs` come from
[PhotoSplice](https://github.com/eolix/photosplice) (MIT OR Apache-2.0); see their README and
licence files and [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md).
