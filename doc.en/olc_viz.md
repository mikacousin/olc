[Français](../doc.fr/olc_viz.md) | [← Table of Contents](index.md)

# 24. 3D Visualizer & 2D CAD Plot (`olc-viz`)

**`olc-viz`** is Open Lighting Console's decoupled real-time **3D lighting visualizer** and **Vectorworks-style 2D CAD lighting plot editor**, written in Rust (`eframe` + `wgpu`) and synchronized with `olc` over ZeroMQ.

## Architecture & Synchronization

- **Real-time 60 Hz DMX telemetry** over ZeroMQ `PUB/SUB` (patched universes and virtual `viz_universe:*` channels for unpatched plot fixtures).
- **Bidirectional undoable commands** over `REQ/REP`: every edit in `olc-viz` (fixture placement, Focus 3D, rigging, draperies, scenery, accessories, layers) is routed through OLC's `ActionRegistry` with atomic `VizCommand::Batch` grouping and shared **`Ctrl+Z` / `Ctrl+Shift+Z`** Undo/Redo.
- **Standalone `--demo` mode**: run `olc-viz --demo` without a running OLC instance to test 3D rendering and 2D CAD tools.

## 3D Stage Viewport

![olc-viz 3D Stage](../pictures/olc_viz_3d.png)

- **Linear HDR (`Rgba16Float`) + ACES Filmic tone mapping** with 4-level Kawase bloom and exposure controls.
- **Ray-marched volumetric beams** (`Off` / `Simple` / `Med` / `High`) with god rays, Henyey-Greenstein phase scattering, and depth-aware bilateral upsampling.
- **Up to 128 active lights & 64 cached shadow maps** for opaque scenery and draperies.
- **Realistic physical optics**:
  - Dual gobo wheels with rotation, frost/focus mipmap blur, and 11 procedural gobos (including 5-pointed `Star` and `Dots`).
  - Iris aperture and multi-facet **Prism** beam splitting.
  - Profile 4-blade **Shutters** (`Beam` WYSIWYG mode or physical `Handles` 180° mode) and **`Edge`** sharpness (`Sharp` / `Soft`) right below `Zoom`.
  - Conventional **Barndoors** (soft-edge cuts), halogen filament thermal inertia, LED transient HDR boost, and sub-frame high-frequency strobe integration with `StrobeDuration`.
- **Focus 3D**: click any stage surface or scenery object to aim selected fixtures live (with inverse Pan/Tilt kinematics on moving heads).
- **Navigation**: `ViewCube` orthographic/isometric snaps, 3D picking for fixtures, pipes, and draperies, and active layer selector in the top header.

## 2D CAD Plan View

![olc-viz 2D Plan](../pictures/olc_viz_2d.png)

- **Tool Sets & Shortcuts**:
  - **Basic**: `V` Select/Move, `M` Ruler, `T` Annotate/Dimensions (12 dimension/axis/callout types), Pan/Zoom.
  - **Light / Rig / Stage / AV**: `I` Insert Fixture (with Symbol Selector), `P` Insert Pipe (straight, curved/cerce, truss, ladder, boom), `D` Insert Drapery, `B` Scenery/3D Volumes, `InsertAV` (LED walls, video screens, line arrays, speakers, wedges), stage decks/stairs/ramps, `F` Focus, `N` Number. `U` / `O` cycle tool modes; `Alt` temporarily bypasses OSnap.
- **Object Info Palette (OIP)** & **Navigation Tabs** (`Fixtures`, `Rig`, `Drapery`, `Focus Points`, `Scene Objects`, `Unplaced` with auto-layout):
  - Compatible accessory filtering by fixture shape (`barndoors`, `iris`, `gobo_holder`, `top_hat`, `half_hat`, `color_frame`).
  - Persistent **User Origin `(0,0)`**, design **Layers**, and calibrated **DXF/DWG/PDF/Image underlays** with OSnap.
  - **Gel Picker & Cut List** overlay and live 2D real beam footprints.

## Vector Exports

- **SVG** and **multi-page PDF** lighting plots with architectural scales, title block, instrument legend, gel cut list, conventional accessories paperwork summary, **Focus Notes**, printable layers, dimensions, rigging, stage decks, A/V equipment, draperies, and 2D GDTF footprints.

---

*Previous: [23. Companion Tools & Headless Architecture](tools.md) — Back: [Table of Contents](index.md)*
