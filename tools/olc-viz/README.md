# olc-viz

3D lighting visualizer and 2D CAD lighting plot editor for Open Lighting Console (Rust, `eframe` + `wgpu`), decoupled from OLC and synchronized in real time over ZeroMQ.

## Workspace Crates

| Crate | Role | Status |
|---|---|---|
| `viz-core` | Pure Z-up data model (meters/degrees): stage, parametric rigging (trusses, curved pipes/cerces, ladders, booms), stage decks/stairs/ramps, 3D scenery (`SceneAsset`/`SceneObject`), A/V equipment (LED walls, screens, line arrays, speakers, wedges), fixtures & DMX channels, conventional accessories (`barndoors`, `iris`, `gobo_holder`, `top_hat`, `half_hat`, `color_frame`) & `beam_softness`, draperies, named focus points, 12 annotation/dimension types, design layers, persistent User Origin `(0,0)`, placed/unplaced state, calibrated underlay, gel & diffusion catalog, photometry | working + tests |
| `viz-source` | `DmxSource` trait, isolated Tokio `SUB` (60 Hz DMX levels & virtual `viz_universe:*`) and `REQ/REP` worker (patch, binary `OLCS` v1 scenery, gobos, GDTF geometry with backoff retries, bidirectional commands including `VizCommand::Batch` atomic undo, scenery/decks/AV/accessories/edge, `undo`/`redo`), `--demo` mode | working + unit, roundtrip & golden contract tests |
| `viz-gdtf` | GDTF 3D geometry parser (`description.xml`, GLB/base64 meshes, 2D SVG symbols, triangle decimation) | working + tests |
| `viz-render` | `wgpu` renderer: linear HDR (`Rgba16Float`) + ACES Filmic tone mapping + 4-level Kawase bloom, ray-marched volumetric beams (`Off`/`Simple`/`Med`/`High`) with god rays, Henyey-Greenstein phase & depth-aware bilateral upsample, 128 lights / 64 cached shadow maps, dual gobo wheels + 11 procedural gobos (`Star`, `Dots`, …), iris & prism splitting, 4-blade shutters (`Beam`/`Handles` modes) & profile `Edge` softness, soft barndoors, halogen filament inertia, LED HDR transient boost, sub-frame strobe + `StrobeDuration`, instanced GDTF 3D fixtures, GPU 2D plan lines (`plan_lines`) | working + tests |
| `viz-export` | Vector 2D lighting plot exporter: SVG and multi-page PDF (architectural scales, title block, instrument legend, gel cut list, conventional accessories paperwork summary, Focus Notes export, printable layers, dimensions/axes, parametric rigging, stage decks, A/V, draperies, focus points, 2D GDTF footprints) | working + tests |
| `viz-app` | `olc-viz` binary: 3D Stage viewport (ViewCube, Focus 3D, 3D pipe/drapery picking, HDR/exposure/bloom/shadow/beam controls), Vectorworks-style 2D CAD Plan view (Basic + Light/Rig/Stage/AV tool sets, live 2D beam footprints, OIP with compatible accessory filtering, Rig/Drapery/Scene Objects/Unplaced nav tabs + auto-layout, active layer header selector, Symbol Selector, Gel Picker & Cut List, native DXF/DWG & PDF/image underlay with OSnap), DMX grid view, `Ctrl+Z`/`Ctrl+Shift+Z` undo/redo | working + tests |

## Usage

The Cargo workspace lives at the repository root (`Cargo.toml`, `crates/`), so run all `cargo` commands from the repository root:

```sh
# Build the whole workspace (olc-viz + olc-dmx)
cargo build

# Fast dev build (default: opt-level = 0, dependencies at -O2)
cargo run -p viz-app -- --demo

# Optimized dev build (dev-opt profile: opt-level = 2, line-tables debuginfo)
cargo run --profile dev-opt -p viz-app -- --demo

# Full release build
cargo build --release -p viz-app

# Connected to OLC (default monitor_port 5555)
cargo run -p viz-app -- --endpoint tcp://127.0.0.1:5555

# Headless diagnostic: print received DMX levels and patch
cargo run -p viz-source --example dump -- tcp://127.0.0.1:5555 5

# Run formatting, Clippy, and the full Rust test suite (including golden protocol contract tests)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

### Controls & Shortcuts
- **3D Stage**: left-drag = orbit, `Shift`+left-drag or middle/right-drag = pan, scroll = zoom, ViewCube for orthographic/isometric snaps. *Focus 3D* aims selected fixtures live in OLC (`device.set_focus`, inverse Pan/Tilt kinematics on moving heads).
- **2D Plan**: `V` Select/Move, `I` Insert Fixture, `P` Insert Pipe, `D` Insert Drapery, `B` Scenery/3D Volumes, `InsertAV` (LED walls, screens, audio), `F` Focus, `N` Number, `M` Ruler, `T` Annotate/Dimensions; `U`/`O` cycle tool modes; `Alt` temporarily bypasses snap; `Ctrl+Z` / `Ctrl+Shift+Z` (`Ctrl+Y`) trigger OLC undo/redo.

## Building and Installing with Meson

The `-Dviz=auto` option (default, or `enabled` / `disabled`) builds `olc-viz` with `cargo` and installs it into `bindir`. Meson's `buildtype` selects the Cargo profile:

- `-Dbuildtype=debug` *(default)* → Cargo `dev` (fast incremental builds)
- `-Dbuildtype=debugoptimized` → Cargo `dev-opt` (optimized dev builds)
- `-Dbuildtype=release` → Cargo `release` (`--release`, thin LTO, stripped symbols)

```sh
# Fast dev build
meson setup build-dev -Dviz=auto -Dbuildtype=debug
ninja -C build-dev                 # or: meson compile -C build-dev olc-viz

# Balanced optimized dev build (dev-opt)
meson setup build-opt -Dviz=auto -Dbuildtype=debugoptimized
ninja -C build-opt

# Full optimized release build & install
meson setup build-release -Dviz=auto -Dbuildtype=release
ninja -C build-release             # build as a regular user (~/.cargo cache)
sudo meson install -C build-release --no-rebuild
```

> **Tip (Linux faster linking):** Install `mold` and configure `~/.cargo/config.toml` to speed up incremental Rust links by 3–5×:
> ```toml
> [target.x86_64-unknown-linux-gnu]
> linker = "clang"
> rustflags = ["-C", "link-arg=-fuse-ld=mold"]
> ```

## ZeroMQ Protocol

Canonical wire-format fixtures tested in both Python (`test/test_viz_protocol_contract.py`) and Rust (`crates/viz-source/tests/protocol_contract.rs`) live in `doc/protocol/golden/`:

- **Levels** (PUB on `monitor_port`, e.g. `5555`): multipart `[topic, JSON metadata, 512 bytes]` for `universe:<id>`, `viz_universe:<id>` (unpatched virtual channels), and `system` (`status: "shutdown"`).
- **Snapshots, Assets & Commands** (REQ/REP on `monitor_port + 1`, e.g. `5556`):
  - `patch` → full JSON snapshot (`version`, `stage`, `scenery_count`, `devices[]`, `plot_fixtures[]`, `catalog[]`, `lighting_pipes[]`, `draperies[]`, `focus_points[]`, `annotations[]`, `plan_layers[]`, `plan_underlay`).
  - `{"cmd": "get_scenery_bin"}` → compact little-endian `OLCS` v1 binary meshes (with JSON `get_scenery` fallback).
  - `{"cmd": "get_gobo", "id": "..."}` → raw PNG bytes of a custom gobo.
  - `{"cmd": "get_gdtf_geometry", "gdtf_id": "...", "quality": "standard"|"high"}` → GDTF XML, base64 GLB meshes, and 2D SVG symbols.
  - **Bidirectional undoable commands** (`ActionRegistry` in OLC): `set_focus`, `set_3d`, `set_stage`, `plot_add`/`add_batch`/`update`/`delete`/`assign_channel`/`assign_batch`, `pipe_add`/`update`/`delete`, `drapery_add`/`update`/`delete`, `focus_point_add`/`update`/`delete`, `annotation_add`/`update`/`delete`, `layer_upsert`/`delete`, `underlay_set`, `undo`, `redo`.
