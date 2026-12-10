# Lucida

Fast photo viewer, culler and metadata tagger for JPEG and RAW, written entirely in Rust
(egui + wgpu: Metal on macOS, Vulkan/DX12 on Windows, Vulkan/GL on Linux).

Plan and design: [`docs/roadmaps/`](docs/roadmaps/README.md).

## Run

```sh
cargo run --release -- /path/to/folder        # or a file: opens it in the viewer
cargo test                                    # pipeline tests
```

## Keys (phase 1)

| Key | Action |
|:--|:--|
| Arrows, Home/End, PgUp/PgDn | Move (Shift extends the selection) |
| Enter / Space | Grid ↔ viewer |
| Esc | Back to grid / leave full screen |
| Z, double click | Fit ↔ 100% |
| Wheel / pinch, drag | Zoom around the pointer, pan |
| F | Full screen |
| I / Tab | Info panel / hide all panels |
| Cmd/Ctrl+O | Open folder (or drop a folder on the window) |

## Licence

MIT OR Apache-2.0. `crates/raw` comes from [PhotoSplice](https://github.com/eolix/photosplice)
(MIT OR Apache-2.0); see its README and licence files.
