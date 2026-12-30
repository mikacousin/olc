# Feature Parity Matrix: Legacy Python/GTK3 vs. Rust Multi-OS (`olc` / `olcd`)

This living document tracks feature-by-feature parity between the legacy Python/GTK3 codebase (`src/`) and the Rust multi-OS workspace (`crates/`). Update this matrix as each parity lot is completed.

## Legend

| Symbol | Meaning |
| :---: | :--- |
| ✅ | **Complete** — implemented and verified with unit/integration tests |
| 🟡 | **Partial** — core foundation exists; specific sub-features remain to be ported |
| ❌ | **Missing** — not yet ported from legacy |
| ➖ | **Dropped** — intentionally retired (e.g., OLA) |

## Summary by Domain

| Domain | ✅ Complete | 🟡 Partial | ❌ Missing | ➖ Dropped |
| :--- | :---: | :---: | :---: | :---: |
| 1. DMX Engine & Network | 8 | 1 | 0 | 1 |
| 2. Devices, Fixtures, Colorimetry & Gobos | 6 | 0 | 1 | 0 |
| 3. Show Model & File I/O | 7 | 1 | 1 | 0 |
| 4. Core Engine, Playback & CLI | 8 | 1 | 4 | 0 |
| 5. Controllers & Daemon | 4 | 1 | 4 | 0 |
| 6. Unified GUI (`olc-ui` / `viz-app`) | 13 | 8 | 3 | 0 |

---

## 1. DMX Engine & Network (`src/dmx_engine/` vs `crates/olc-dmx/`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| 44 Hz multi-universe loop (`DmxLoop` / `DmxEngine`) | ✅ | `src/dmx_engine/engine.py` | `crates/olc-dmx/src/engine.rs` | Verified up to 512 universes @ 44.49 Hz (`olc_bench`) |
| sACN (E1.31) protocol & UDP transport | ✅ | `src/dmx_engine/sacn/` | `crates/olc-dmx/src/sacn/` | Unicast/multicast TX/RX + priority merge |
| Art-Net protocol & UDP transport | ✅ | `src/dmx_engine/artnet/` | `crates/olc-dmx/src/artnet/` | ArtDmx, ArtPoll, ArtSync + merge |
| Enttec DMX USB Pro / Mk2 protocol & serial | ✅ | `src/dmx_engine/enttec/` | `crates/olc-dmx/src/enttec/` | Multi-OS adapter |
| HTP / LTP DMX mergers | ✅ | `src/dmx_engine/mergers.py` | `crates/olc-dmx/src/mergers.rs` | Unit tested |
| Python ↔ Rust bit-for-bit wire contract | ✅ | `test/test_dmx_wire_contract.py` | `crates/olc-dmx/tests/wire_contract.rs` | Golden JSON `doc/protocol/golden/dmx_wire.json` |
| `olc_bench` 512-universe stress benchmark | ✅ | `tools/olc_bench` | `crates/olc-dmx/examples/olc_bench.rs` | 0 late frames at 512 universes |
| Live DMX TX output wiring inside `olcd` / `olc` | ✅ | `src/dmx.py` | `crates/olc-daemon/`, `crates/olc-ui/` | Direct `UdpSacnOutput` / `UdpArtNetOutput` wired into `olcd` (`--sacn`/`--artnet`) & `olc` |
| DMX-In hardware receive → `CoreApp` | 🟡 | `src/dmx.py` | `crates/olc-dmx/`, `crates/olc-core/` | Packet RX exists in `olc-dmx`; routing into `CoreApp` playback pending |
| OLA (Open Lighting Architecture) | ➖ | — | — | Removed from project |

---

## 2. Devices, Fixtures, Colorimetry & Gobos (`src/devices/` vs `crates/olc-devices/`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| 8 / 16 / 24-bit DMX channels & virtual dimmers | ✅ | `src/devices/channel.py` | `crates/olc-devices/src/channel.rs` | Complete |
| Built-in generic fixture library (Dimmer, RGB/W, MH, Fog, Hazer) | ✅ | `src/devices/fixture.py` | `crates/olc-devices/src/builtin.rs` | 6 built-in definitions |
| Multipatch (`PatchPart`) & proportional/curve scaling | ✅ | `src/devices/device.py` | `crates/olc-devices/src/device.rs` | Complete |
| Colorimetry (sRGB, HSV, CIE XYZ/xyY, CCT, emitter mixer) | ✅ | `src/devices/color_pick/` | `crates/olc-devices/src/color.rs` | Additive & subtractive helpers ready |
| Gobo asset registry | ✅ | `src/devices/gobo.py` | `crates/olc-devices/src/gobo.rs` | Built-in + custom gobos |
| Lee / Rosco gel swatchbooks & Delta E matching | ✅ | `src/devices/color_pick/` | `crates/viz-core/src/gels.rs`, `crates/olc-ui/src/views/color_picker.rs` | Exposed in `olc-ui` Color Picker with manufacturer filter & search |
| GDTF Share online download & update client | ❌ | `src/devices/gdtf_share.py` | `crates/olc-devices/` | Online GDTF Share API client not yet ported |

---

## 3. Show Data Model & File I/O (`src/show/`, `src/files/` vs `crates/olc-show/`, `crates/olc-files/`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| `Lightshow` root model, `PatchManager`, `ParkManager`, `IndependentManager` | ✅ | `src/show/` | `crates/olc-show/src/` | Full serde roundtrip |
| `Sequence`, `Cue`, `Step`, `CuePart`, `Group`, `Palette` (S/T/U), `Curve`, `Effect`, `FaderBank` | ✅ | `src/show/` | `crates/olc-show/src/` | Complete pure-Rust data model |
| Native `.olc` (gzip + JSON) read & write | ✅ | `src/files/olc/` | `crates/olc-files/src/olc.rs` | Compatible with legacy `OlcWriter` |
| USITT ASCII (`IDENT 3:0` + `$$UTEXT`) + Eos / Congo / D::Light / VLC / OLC | ✅ | `src/files/ascii/` | `crates/olc-files/src/ascii/` | Full multi-console parser & writer: `$Personality`+`$Patch` 3D, `$ParamType`, `$Effect`, `chaser_detect`, IFCB, By-Type palettes, tracking; verified on `eos_show.asc`, `eos_fader_wings.asc`, `sample.asc` |
| Internal GDTF XML parser (no external GDTF crate) | ✅ | `pygdtf` | `crates/olc-files/src/gdtf.rs` | `quick-xml` + `ZipArchive` |
| MVR + embedded GDTF & 3D scenery (`.glb`/`.3ds`) import | ✅ | `src/files/mvr/` | `crates/olc-files/src/mvr/` | Hierarchical 4×3 matrices + orientation, `u.ch` + multi-break DMX, `<FocusPoint>`, `<Overwrites>`/`<Color>`, `<AUXData><Symdef>`, `.glb`/`.3ds` mesh decoders, drapery detection |
| Selective Import dialog & Drag & Drop (`olc-ui`) | ✅ | `src/gtk3/dialogs/import_dialog.py` | `crates/olc-ui/src/file_io.rs` | Patch/Cues/Groups/Palettes/Curves/Effects |
| ETC Eos `.esf3d` / `.esf2` full show mapping | 🟡 | `src/files/eos/` | `crates/olc-files/src/esf3d.rs`, `eos_wire.rs` | ZIP + `showdat.dat` wire codec done; full personality/cue/palette/a3d mapping into `Lightshow` pending |
| Recent files history list | ❌ | `src/show/lightshow.py` | `crates/olc-ui/src/storage.rs` | Track recently opened `.olc` files in user config |

---

## 4. Core Engine, Playback & Command Line (`src/core/` vs `crates/olc-core/`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| `SelectionManager` (`THRU`, `+`, `-`, `ODD`, `EVEN`, `NEXT`, `LAST`, `INVERT`) | ✅ | `src/core/selection.py` | `crates/olc-core/src/selection.rs` | Complete |
| `LiveParameterState` (manual intensity & attribute overrides + timestamps) | ✅ | `src/core/live_state.py` | `crates/olc-core/src/live_state.rs` | Complete |
| `TrackingEngine` (`Tracked`, `MovedUp`, `MovedDown`, `Blocked`, `Zero`) | ✅ | `src/core/tracking.py` | `crates/olc-core/src/tracking.rs` | Supports `is_block`, `is_int_block`, `is_assert` |
| `HistoryManager` + `BatchAction` (bounded Undo/Redo) | ✅ | `src/core/history.py` | `crates/olc-core/src/history.rs` | Thread-safe `Send` actions |
| `SequenceRunner` (`go`, `back`, `pause`, `goto`, `time_in`/`out`, `delay_in`/`out`) | ✅ | `src/core/playback_engine.py`, `crossfade.py` | `crates/olc-core/src/playback.rs` | Complete |
| `PlaybackArbitrator` (HTP intensities, LTP attributes, Faders, GM, Park) | ✅ | `src/core/playback_arbitrator.py` | `crates/olc-core/src/playback.rs` | Complete |
| `CoreApp` headless coordinator | ✅ | `src/core/app.py` | `crates/olc-core/src/app.rs` | Complete |
| Eos-style CLI (`tokens`, `lexer`, `parser`, `executor`) | 🟡 | `src/core/parser/`, `commandline.py` | `crates/olc-core/src/commandline/` | Core commands done; missing `LIVE`/`BLIND`, `CUE PART`, `FOLLOW`/`WAIT` auto-follow, `CHECK`, `INDEPENDENT`, `EFFECT`/`PALETTE`/`PRESET` CLI, double-tap `FULL FULL`/`OUT OUT`, syntax highlighting & autocomplete |
| Live `EffectsEngine` (ticking active effects into DMX output) | ✅ | `src/core/effects_engine.py` | `crates/olc-core/src/effects_engine.rs` | Evaluates parametric/step effects, `groups`/`blocks`/`wings`/`direction`, `EFFECT` CLI |
| Move In Black (MIB) look-ahead | ❌ | `src/core/tracking.py` | `crates/olc-core/src/tracking.rs` | Pending |
| Timed Sneak (`SNEAK TIME N`) | ❌ | `src/core/sneak.py` | `crates/olc-core/` | Instant `SNEAK` done; timed fade-back pending |
| Channel / Address Check (`CHECK`) | ❌ | `src/core/parser/executor.py` | `crates/olc-core/` | Pending |
| Cue-Only edit mode | ❌ | `src/core/tracking.py` | `crates/olc-core/src/tracking.rs` | Tracking mode done; Cue-Only toggle pending |

---

## 5. Controllers & Daemon (`src/controllers/` vs `crates/olc-controllers/`, `crates/olc-daemon/`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| OSC 1.0 binary codec & non-blocking UDP endpoint | ✅ | `src/controllers/osc/transport.py` | `crates/olc-controllers/src/osc/` | Tested loopback |
| OSC `/olc/...` router & custom bindings | ✅ | `src/controllers/osc/routes_*.py` | `crates/olc-controllers/src/osc/router.rs` | Playback, GM, blackout, faders, `/olc/cmd` |
| MIDI 1.0 codec, `MidiRouter` & Mackie Control LCD SysEx | ✅ | `src/controllers/midi/lcd.py` | `crates/olc-controllers/src/midi/` | Exact Mackie SysEx wire format |
| `olcd` headless binary + ZeroMQ PUB/REP server | ✅ | `src/core/app.py`, `viz_commands.py` | `crates/olc-daemon/src/` | Compatible with `viz-source` |
| `olcd` hardware DMX output (`DmxEngine`) integration | ✅ | `src/dmx.py` | `crates/olc-daemon/src/server.rs` | Supports `--sacn` and `--artnet <IP:PORT>` alongside ZMQ PUB |
| TouchOSC bidirectional feedback sync | 🟡 | `src/controllers/osc/touchosc.py` | `crates/olc-controllers/src/osc/` | Feedback messages generated; periodic state broadcast loop pending |
| OSCQuery HTTP/JSON server & mDNS advertisement | ❌ | `src/controllers/osc/oscquery.py`, `mdns.py` | `crates/olc-controllers/` | Pending |
| OS hardware MIDI port I/O backend (`midir`) | ❌ | `src/controllers/midi/ports.py` | `crates/olc-controllers/` | Codec & router done; OS MIDI port driver pending |
| Interactive MIDI Learn UI | ❌ | `src/gtk3/midi.py` | `crates/olc-ui/` | Pending |

---

## 6. Unified GUI (`src/gtk3/` vs `crates/olc-ui/` & `crates/viz-app/`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| Dark-room Design System & tabular fonts | ✅ | `src/gtk3/theme` | `crates/olc-ui/src/theme.rs` | `Noto Sans` + `JetBrains Mono NL` + semantic lighting colors |
| Configurable Split/Tab Workspaces & ViewBar Snapshots | ✅ | `src/core/tabs.py` | `crates/olc-ui/src/workspace.rs` | `Programming`, `Live/Busking`, `Patch & Setup`, `Remote Visualizer` |
| `Lock Layout` & global CLI keyboard routing | ✅ | `src/core/commandline.py` | `crates/olc-ui/src/command_bar.rs` | Global typing routes to CLI outside text inputs |
| Native multi-monitor detachable viewports | ✅ | Multi-window GTK3 | `crates/olc-ui/src/app.rs` | `+ Screen` via `show_viewport_immediate` |
| Remote read-only Visualizer Mode (`--mode viz`) | ✅ | `olc-viz` standalone | `crates/olc-ui/src/views/viz.rs` | Streams remote `olcd` over ZeroMQ |
| Multi-OS user profile persistence (`olc_config_dir()`) | ✅ | `GSettings` | `crates/olc-ui/src/storage.rs` | Linux/macOS/Windows JSON profiles |
| File menu (`New`/`Open`/`Save`/`Import`/`Export`) + `rfd` + Drag & Drop | ✅ | `src/gtk3/application.py` | `crates/olc-ui/src/file_io.rs` | Parity filters (`.olc`, `.mvr`, `.esf3d`, `.esf2`, `.asc`) |
| Anti-aliased vector Curves Editor | ✅ | `src/gtk3/curve.py` | `crates/olc-ui/src/views/curves.rs` | Magnetic handles, grid DMX/%, live crosshair |
| Console shell binary `olc` | ✅ | `src/gtk3/application.py` | `crates/olc-ui/src/main.rs` | Single binary (`olc 0.13.0-beta`) |
| Live Channels view | 🟡 | `src/gtk3/live.py` | `crates/olc-ui/src/views/live_channels.rs` | Flexi & drag done; missing Compact/Table views, Blind badge, per-cue tracking colors, readout switcher |
| Cue List view | 🟡 | `src/gtk3/sequence.py` | `crates/olc-ui/src/views/cuelist.rs` | Playback, record, block, delete done; missing inline time/label editing, Cue Parts, Follow/Wait/Link |
| Patch view | 🟡 | `src/gtk3/patch.py` | `crates/olc-ui/src/views/patch.rs` | Quick patch & collision check done; missing Multipatch UI, GDTF import button, output universe config |
| Faders view | 🟡 | `src/gtk3/fader.py` | `crates/olc-ui/src/views/faders.rs` | 10 vector faders, pages, `FIX`, `FLASH` done; missing Solo/Swop/Inhibitive/Lock flags, Preset/FX assignment |
| Color Picker view | 🟡 | `src/devices/color_pick/` | `crates/olc-ui/src/views/color_picker.rs` | HSV wheel, CCT strip, CIE xy done; missing CIE 1931 gamut hull, CMY/CTO, Lee/Rosco gel swatches |
| Effects Editor view | 🟡 | `src/gtk3/effects.py` | `crates/olc-ui/src/views/effects.rs` | Animated oscilloscope + phase meters done; missing step-based chaser editor & live `CoreApp` playback |
| 2D / 3D Visualizer integration | 🟡 | `tools/olc-viz` | `crates/olc-ui/src/views/viz.rs`, `crates/viz-app/` | Basic 3D `wgpu` + 2D plot integrated; full CAD tools, DXF/DWG/PDF export still live in `viz-app` |
| TouchOSC / MIDI / OSC setup UI | 🟡 | `src/gtk3/osc.py`, `midi.py` | `crates/olc-ui/` | Controllers exist in `olc-controllers`; UI configuration tab pending |
| Palettes & Presets view (`IP`/`FP`/`CP`/`BP`/`PR`) | ✅ | `src/gtk3/palette.py` | `crates/olc-ui/src/views/palettes.rs` | Direct Select, `S`/`T`/`U` modes, `Lock`, Record & Recall |
| Groups view (`#1..N`, Direct Select, Reverse, Sort) | ✅ | `src/gtk3/group.py` | `crates/olc-ui/src/views/groups.rs` | Direct Select, Record, Select/Add, Reverse, Sort, Delete |
| Device Inspector (IFCB encoders, 2D Pan/Tilt pad, Gobos) | ✅ | `src/gtk3/device_inspector.py` | `crates/olc-ui/src/views/device_inspector.rs` | Vector 2D Pan/Tilt pad, `Home`/`Locate`, Beam & Gobo wheel |
| Virtual Console (custom button/fader grid) | ❌ | `src/gtk3/virtual_console/` | `crates/olc-ui/src/views/` | Pending |
| DMX Output Settings UI (sACN/Art-Net per universe) | ✅ | `src/gtk3/dmx_outputs.py` | `crates/olc-ui/src/views/dmx_outputs.rs` | Per-universe sACN/Art-Net config + Start/Stop live TX |
| Undo History panel | ❌ | `src/gtk3/history.py` | `crates/olc-ui/src/views/` | `HistoryManager` exists; dedicated UI list pending |
| UI Localization (`olc-i18n` EN/FR wiring) | ❌ | `po/*.po` | `crates/olc-ui/` | `olc-i18n` crate exists; strings in `olc-ui` not yet wrapped with `tr(...)` |

---

## 7. Recommended Parity Backlog (Next Incremental Lots)

1. **Parity Lot A — Hardware DMX & Effects Runtime (`olc-dmx` + `olc-core` + `olc-ui`)**: wire `DmxEngine` (sACN/Art-Net/Enttec TX) into `CoreApp`/`olcd` + add DMX Output Settings UI + implement live `EffectsEngine` runtime.
2. **Parity Lot B — Console Views (`Palettes`, `Groups`, `Device Inspector` + `Color Picker` CIE/Gels)**: add dedicated `Palettes/Presets`, `Groups`, and `Device Inspector` (2D Pan/Tilt pad + Gobos) views, plus Lee/Rosco gel swatches in Color Picker.
3. **Parity Lot C — Live/Blind, Cue Parts & Eos CLI Parity**: add `LIVE`/`BLIND` context, Cue Parts, `FOLLOW`/`WAIT` auto-follow, `CHECK`, timed `SNEAK`, `MIB`, and syntax highlighting/autocomplete in `command_bar.rs`.
4. **Parity Lot D — Full `.esf3d`/`.esf2` Import & Golden Cross-Tests**: port personality/cue/palette mapping from `src/files/eos/` into `crates/olc-files/src/esf3d.rs` and add Python ↔ Rust cross-validation tests.
5. **Parity Lot E — Hardware Controllers (`midir`, MIDI Learn, OSCQuery, mDNS)** + **Virtual Console**.
6. **Parity Lot F — Unify `viz-app` CAD Tools into `olc-ui` & Retire GTK3/Python**.
