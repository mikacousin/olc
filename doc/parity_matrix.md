# Feature Parity Matrix: Legacy Python/GTK3 vs. Rust Multi-OS (`olc` / `olcd`)

This living document tracks **strict, feature-complete parity** between the legacy Python/GTK3 codebase (`src/`, ~128k LOC) and the Rust multi-OS workspace (`crates/`).

> **Audit Standard**: A row is marked `✅` only when the Rust implementation matches the full functional depth of its legacy Python/GTK3 counterpart (not merely an MVP or core skeleton). Rows where core structures exist but significant legacy capabilities remain unported are marked `🟡` with an explicit gap list.

## Legend

| Symbol | Meaning |
| :---: | :--- |
| ✅ | **Complete** — full functional parity with legacy, verified with unit/integration tests |
| 🟡 | **Partial** — foundation/MVP exists; listed sub-features remain to be ported |
| ❌ | **Missing** — not yet ported from legacy |
| ➖ | **Dropped** — intentionally retired (e.g., OLA) |

## Summary by Domain

| Domain | ✅ Complete | 🟡 Partial | ❌ Missing | ➖ Dropped |
| :--- | :---: | :---: | :---: | :---: |
| 1. DMX Engine & Network | 6 | 3 | 0 | 1 |
| 2. Devices, Fixtures, Colorimetry & Gobos | 2 | 5 | 1 | 0 |
| 3. Show Data Model & File I/O | 1 | 6 | 1 | 0 |
| 4. Core Engine, Playback & CLI | 8 | 5 | 1 | 0 |
| 5. Controllers & Daemon | 3 | 3 | 4 | 0 |
| 6. Unified GUI (`olc-ui` / `viz-app`) | 8 | 12 | 11 | 0 |
| **Total** | **28** | **34** | **18** | **1** |

---

## 1. DMX Engine & Network (`src/dmx_engine/` 5,670L + `src/dmx.py` 787L vs `crates/olc-dmx/`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| 44 Hz multi-universe loop (`DmxLoop` / `DmxEngine`) | ✅ | `src/dmx_engine/engine.py`, `dmxloop.py` | `crates/olc-dmx/src/engine.rs` | Verified up to 512 universes @ 44.49 Hz (`olc_bench`) |
| sACN (E1.31) protocol & UDP transport | ✅ | `src/dmx_engine/sacn/` | `crates/olc-dmx/src/sacn/` | Unicast/multicast TX/RX + priority merge |
| Art-Net protocol & UDP transport | ✅ | `src/dmx_engine/artnet/` | `crates/olc-dmx/src/artnet/` | ArtDmx, ArtPoll, ArtSync + merge |
| HTP / LTP DMX mergers | ✅ | `src/dmx_engine/mergers.py` | `crates/olc-dmx/src/mergers.rs` | Unit tested |
| Python ↔ Rust bit-for-bit wire contract | ✅ | `test/test_dmx_wire_contract.py` | `crates/olc-dmx/tests/wire_contract.rs` | Golden JSON `doc/protocol/golden/dmx_wire.json` |
| `olc_bench` 512-universe stress benchmark | ✅ | `tools/olc_bench` | `crates/olc-dmx/examples/olc_bench.rs` | 0 late frames at 512 universes |
| Enttec DMX USB Pro / Mk2 protocol & serial | 🟡 | `src/dmx_engine/enttec/` | `crates/olc-dmx/src/enttec/` | Frame codec done; live serial port auto-discovery & wiring in `olcd`/`olc` pending |
| Live DMX TX output wiring & universe config | 🟡 | `src/dmx.py`, `senders.py`, `universe_config.py`, `patch_snapshot.py` | `crates/olc-daemon/`, `crates/olc-ui/` | sACN/Art-Net TX wired; missing per-universe config persistence, multi-protocol sender routing, Enttec TX |
| DMX-In hardware receive → `CoreApp` | 🟡 | `src/dmx.py` | `crates/olc-dmx/`, `crates/olc-core/` | Packet RX exists in `olc-dmx`; routing into `CoreApp` playback/faders pending |
| OLA (Open Lighting Architecture) | ➖ | — | — | Intentionally removed from project |

---

## 2. Devices, Fixtures, Colorimetry & Gobos (`src/devices/` 9,873L vs `crates/olc-devices/`, `crates/olc-files/src/gdtf.rs`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| Multipatch (`PatchPart`) & proportional/curve scaling | ✅ | `src/devices/device.py` | `crates/olc-devices/src/device.rs` | Complete |
| Lee / Rosco / GAM / Apollo gel swatchbooks & Delta E | ✅ | `src/devices/color_pick/gels.py` | `crates/viz-core/src/gels.rs`, `crates/olc-ui/src/views/color_picker.rs` | Exposed in `olc-ui` Color Picker with manufacturer filter & search |
| `LightingDevice` & physical channel evaluation | 🟡 | `src/devices/device.py` (2,412L), `channel.py` (539L) | `crates/olc-devices/src/device.rs` (273L), `channel.rs` (321L) | Missing `apply_device_parameter` (pan/tilt deg, zoom deg, strobe Hz, wheel indexing), virtual dimmer scaling on RGB-no-dimmer, 24-bit fine channels, per-channel highlight/home, `beam_angle`/`beam_ratio`/`beam_rotation`, `static_gobo`, `focus_point`, `color_profile` |
| Built-in generic fixture library | 🟡 | `src/devices/builtin.py` (788L) | `crates/olc-devices/src/builtin.rs` | 6 basic definitions; missing full legacy built-in library & optical/emitter profiles |
| Colorimetry & multi-emitter CIE gamut solver | 🟡 | `src/devices/color.py` (1,553L), `color_pick/solver.py` (531L), `geometry.py` (343L) | `crates/olc-devices/src/color.rs` | Basic sRGB/HSV/xyY/CCT done; missing `FixtureColorProfile` & multi-emitter CIE gamut solver for RGBW/RGBWA/RGBWAL/CMY fixtures |
| Internal GDTF XML parser | 🟡 | `src/devices/gdtf.py` (944L) | `crates/olc-files/src/gdtf.rs` (338L) | Modes/channels done; missing wheels (color CIE xyY slots, gobo PNG/SVG), physical channel ranges (pan/tilt deg, beam angle, luminous flux, CCT), virtual channels, synthetic Vectorworks GDTF normalization, multi-geometry sub-fixtures |
| Gobo asset registry & PNG/SVG rendering | 🟡 | `src/devices/gobo.py` (259L) | `crates/olc-devices/src/gobo.rs` | Registry IDs done; missing PNG/SVG image loading & thumbnail rendering |
| GDTF Share online download & update client | ❌ | `src/devices/gdtf_share.py` (934L) | `crates/olc-devices/` | Online GDTF Share API client & updater not yet ported |

---

## 3. Show Data Model & File I/O (`src/show/`, `src/files/` 18,333L vs `crates/olc-show/` 1,532L, `crates/olc-files/` 4,600L)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| Core show primitives (`Sequence`, `Cue`, `Step`, `Group`, `Palette`, `Curve`, `Effect`, `FaderBank`, `Park`, `Independent`) | ✅ | `src/show/` | `crates/olc-show/src/` | Core pure-Rust data model & serde roundtrip |
| `Lightshow` root model & stage/plot extensions | 🟡 | `src/show/lightshow.py` | `crates/olc-show/src/lightshow.rs` (72L) | Core show done; missing 2D/3D stage & plot fields (`stage`, `scenery`, `scene_objects`, `scene_assets`, `draperies`, `lighting_pipes`, `focus_points`, `plot_fixtures`, `plan_layers`, `plan_underlays`, `annotations`, `gobo_library`, `home_preset`, `universe_map`, `workspace`), `Sequence` flags (`tracking_mode`, `mib_enabled`, `wrap_around`, `release_on_end`), and per-channel `Cue` `ChannelTime` map |
| Native `.olc` (gzip + JSON) read & write | 🟡 | `src/files/olc/parser.py`, `writer.py` (501L) | `crates/olc-files/src/olc.rs` (392L) | Compatible for core show; does not yet preserve legacy 3D/plot/MIDI/OSC/VirtualConsole/workspace sections |
| USITT ASCII (`IDENT 3:0`) multi-console (`Eos`, `Congo`, `D::Light`, `VLC`, `OLC`) | 🟡 | `src/files/ascii/` (5,599L / 6 files) | `crates/olc-files/src/ascii/` (2,622L / 5 files) | Multi-dialect, `$Personality`+`$Patch` 3D, `$ParamType`, `$Effect`, `chaser_detect`, IFCB, By-Type, tracking, `write_ascii` verified on real fixtures; remaining: `gdtf_matcher.py` (720L), `$$PersSlot`/`$$PersSlText` wheel ranges, `$Resource` blobs, Eos 1-cue `Wait` shift, `$$PartTimeChan` per-channel wiring |
| MVR (DIN SPEC 15801) + embedded GDTF & `.glb`/`.3ds` | 🟡 | `src/files/mvr/` (3,874L / 4 files) | `crates/olc-files/src/mvr/` (1,702L / 4 files) | Hierarchical 4×3 matrices + orientation, `u.ch` + multi-break DMX, `<FocusPoint>`, `<Overwrites>`/`<Color>`, `<AUXData><Symdef>`, `.glb`/`.3ds` decoders, drapery detection verified; remaining: wiring `meshes`/`trusses`/`draperies`/`focus_points` into `Lightshow` & `olc-ui` 3D viz, `<Alignments>`, `<Network>`/`<Protocol>` universes, `rigging_detect`/`stage_detect`/`av_detect` |
| ETC Eos `.esf3d` / `.esf2` full show import | 🟡 | `src/files/eos/` (5,077L / 6 files) | `crates/olc-files/src/esf3d.rs` (91L), `eos_wire.rs` (226L) | ZIP + `showdat.dat` wire codec done; missing `parser.py` (2,508L), `a3d.py` (1,145L), `personality.py` (623L), `spectral.py` (313L), `gdtf_enrich.py` (307L) |
| Import pipeline & Selective Import modal | 🟡 | `src/files/import_file.py` (480L), `parsed_data.py` (1,097L), `import_dialog.py` (792L) | `crates/olc-ui/src/file_io.rs` (259L) | Selective modal + Drag & Drop done; missing merge vs replace, channel offset, chaser-to-effect UI toggles, GDTF rematch, preview counts, auto stage/rigging/AV detection |
| Recent files history list | ❌ | `src/show/lightshow.py` | `crates/olc-ui/src/storage.rs` | Track recently opened `.olc` files in user config |

---

## 4. Core Engine, Playback & Command Line (`src/core/` 19,425L + `src/actions/` 16,193L vs `crates/olc-core/`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| `SelectionManager` (`THRU`, `+`, `-`, `ODD`, `EVEN`, `NEXT`, `LAST`, `INVERT`) | ✅ | `src/core/selection.py` (379L) | `crates/olc-core/src/selection.rs` | Complete |
| `LiveParameterState` (manual intensity & attribute overrides) | ✅ | `src/core/live_state.py` (497L) | `crates/olc-core/src/live_state.rs` | Complete |
| `HistoryManager` + `BatchAction` (bounded Undo/Redo) | ✅ | `src/core/history.py` (182L) | `crates/olc-core/src/history.rs` | Thread-safe `Send` actions |
| `CoreApp` headless coordinator | ✅ | `src/core/app.py` (620L) | `crates/olc-core/src/app.rs` | Core coordinator ready |
| Eos-style CLI (`tokens`, `lexer`, `parser`, `executor`) | 🟡 | `src/core/parser/` (6,547L), `commandline.py` (399L) | `crates/olc-core/src/commandline/` | `LIVE`/`BLIND`, `UPDATE`, `PART`, `TIME`/`DELAY`/`FOLLOW`/`WAIT`/`LINK`, `SNEAK TIME`, `CHECK`, `HIGHLIGHT`, `REMDIM`, `MIB`, `QONLY`, `NEXT`/`LAST`, `highlighter`, `completer` done; remaining: `RECORD ONLY`, `COPY TO`/`MOVE TO`, `FULL FULL`/`OUT OUT`, `PALETTE`/`PRESET`/`SUB`/`CURVE`/`INDEPENDENT` CLI |
| `SequenceRunner` & `PlaybackArbitrator` | 🟡 | `src/core/playback_engine.py`, `crossfade.py`, `playback_arbitrator.py`, `device_mixer.py` | `crates/olc-core/src/playback.rs` | Basic go/back/pause/goto/HTP/LTP done; missing `Follow`/`Wait` auto-trigger, `Link`/`Loop`/`WrapAround`/`ReleaseOnEnd`, Cue Parts IFCB & per-channel `ChannelTime` fades, fade curves, `Sub` inhibitive/solo/swop/GM-exempt arbitration, `Independent` mixing, `DeviceMixer` color-space blending |
| `TrackingEngine` (`Tracked`, `MovedUp`, `MovedDown`, `Blocked`, `Zero`, `MIB`, `Cue-Only`) | ✅ | `src/core/tracking.py` (1,002L) | `crates/olc-core/src/tracking.rs` | Tracking + `Block`/`Assert` + `MIB` look-ahead + `Cue-Only` counter-blocking |
| `EffectsEngine` (runtime evaluation & playback) | 🟡 | `src/core/effects_engine.py` (1,878L) | `crates/olc-core/src/effects_engine.rs` | Parametric waveforms & groups/blocks/wings/direction done; missing BPM tap/sync, FX Rate/Size masters, cue `effect_refs` auto-start/stop with envelope fades, step-based chaser playback, single-shot, background level |
| `viz_commands` ZMQ bridge | 🟡 | `src/core/viz_commands.py` (1,598L) | `crates/olc-daemon/` | DMX/patch broadcast done; missing bidirectional 3D/2D edit commands & selection sync from `olc-viz` |
| Live / Blind edit context (`LIVE` / `BLIND`) | ✅ | `src/core/edit_context.py` (77L) | `crates/olc-core/src/edit_context.rs` | `LIVE`, `BLIND CUE`, `BLIND PALETTE`, `Cue-Only` flag + UI badges |
| Channel diff snapshots & `UPDATE` preview | 🟡 | `src/core/channel_snapshot.py` (1,487L), `update_preview.py` (900L) | `crates/olc-core/src/update_preview.rs` | `compute_update_preview`, `apply_update`, `UPDATE` chip in command bar done; dedicated `UpdateSummary` popover pending |
| Timed Sneak (`SNEAK TIME N`) | ✅ | `src/core/sneak.py` (667L) | `crates/olc-core/src/sneak.rs` | `SneakManager` interpolates manual overrides over time and releases on completion |
| Channel / Address Check (`CHECK`) | ✅ | `src/core/parser/executor.py` | `crates/olc-core/src/check.rs` | `CheckState` + `NEXT`/`LAST` + `CoreApp::arbitrate` isolation |
| Async progress tracker | ❌ | `src/core/progress.py` (248L) | `crates/olc-core/` | Pending |

---

## 5. Controllers & Daemon (`src/controllers/` 9,063L vs `crates/olc-controllers/`, `crates/olc-daemon/`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| OSC 1.0 binary codec & non-blocking UDP endpoint | ✅ | `src/controllers/osc/transport.py` | `crates/olc-controllers/src/osc/` | Tested loopback |
| MIDI 1.0 codec & Mackie Control LCD SysEx | ✅ | `src/controllers/midi/lcd.py` | `crates/olc-controllers/src/midi/` | Exact Mackie SysEx wire format |
| `olcd` headless binary + ZeroMQ PUB/REP server | ✅ | `src/core/app.py` | `crates/olc-daemon/src/` | Compatible with `viz-source` |
| OSC `/olc/...` router & TouchOSC sync | 🟡 | `src/controllers/osc/` (6,099L / 13 files) | `crates/olc-controllers/src/osc/router.rs` | Playback, GM, blackout, faders, `/olc/cmd` done; missing `routes_devices` (550L), `routes_channels` (373L), `routes_keypad` (361L), `routes_patch` (319L), `channels_grid` (172L), TouchOSC bidirectional sync loop (`touchosc.py` 1,749L) |
| `MidiRouter` (Notes, CC, Pitchwheel, Crossfade) | 🟡 | `src/controllers/midi/` (1,949L / 7 files) | `crates/olc-controllers/src/midi/router.rs` | Basic Note/CC routing done; missing 14-bit pitchwheel faders (`pitchwheel.py`), crossfade (`xfade.py`), mapping persistence |
| `olcd` hardware DMX output (`DmxEngine`) | 🟡 | `src/dmx.py` | `crates/olc-daemon/src/server.rs` | `--sacn` and `--artnet <IP:PORT>` wired; Enttec USB & per-universe config pending |
| OSCQuery HTTP/JSON server | ❌ | `src/controllers/osc/oscquery.py` (997L) | `crates/olc-controllers/` | Pending |
| mDNS / Zeroconf service advertisement | ❌ | `src/controllers/osc/mdns.py` (407L) | `crates/olc-controllers/` | Pending |
| OS hardware MIDI port I/O backend (`midir`) | ❌ | `src/controllers/midi/ports.py` (135L) | `crates/olc-controllers/` | Codec & router done; OS MIDI port driver pending |
| Interactive MIDI Learn | ❌ | `src/gtk3/settings.py` | `crates/olc-ui/` | Pending |

---

## 6. Unified GUI (`src/gtk3/` 42,839L / 81 files vs `crates/olc-ui/` 6,399L / 23 files + `crates/viz-app/` 39,568L)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| Dark-room Design System & tabular fonts | ✅ | `src/gtk3/theme` | `crates/olc-ui/src/theme.rs` | `Noto Sans` + `JetBrains Mono NL` + semantic lighting colors |
| Configurable Split/Tab Workspaces & ViewBar Snapshots | ✅ | `src/core/tabs.py`, `tabs_manager.py` | `crates/olc-ui/src/workspace.rs` | `Programming`, `Live/Busking`, `Patch & Setup`, `Remote Visualizer` |
| `Lock Layout` & global CLI keyboard routing | ✅ | `src/core/commandline.py`, `src/gtk3/window.py` | `crates/olc-ui/src/command_bar.rs` | Global typing routes to CLI with single-key & `Shift+` token shortcuts + `[ABC]` label mode |
| Native multi-monitor detachable viewports | ✅ | Multi-window GTK3 | `crates/olc-ui/src/app.rs` | `+ Screen` via `show_viewport_immediate` |
| Remote read-only Visualizer Mode (`--mode viz`) | ✅ | `olc-viz` standalone | `crates/olc-ui/src/views/viz.rs` | Streams remote `olcd` over ZeroMQ |
| Multi-OS user profile persistence (`olc_config_dir()`) | ✅ | `GSettings` | `crates/olc-ui/src/storage.rs` | Linux/macOS/Windows JSON profiles |
| File menu (`New`/`Open`/`Save`/`Import`/`Export`) + `rfd` + Drag & Drop | ✅ | `src/gtk3/application.py` | `crates/olc-ui/src/file_io.rs` | Parity filters (`.olc`, `.mvr`, `.esf3d`, `.esf2`, `.asc`) |
| Console shell binary `olc` & Multi-OS packaging | ✅ | `src/gtk3/application.py` | `crates/olc-ui/src/main.rs`, `Packager.toml` | `0.13.0-beta`, `.deb`/`.AppImage`/NSIS `.exe`/`.dmg` |
| Live Channels view | 🟡 | `src/gtk3/widgets/channel.py`, `channels_view.py`, `channels_table_view.py` (3,710L) | `crates/olc-ui/src/views/live_channels.rs` (251L) | Flexi & drag done; missing Compact/Table views, Blind badge, per-cue tracking colors, readout switcher (`%`/`DMX`/`dB`), attribute badges |
| Cue List / Sequential view | 🟡 | `src/gtk3/sequence.py`, `sequential.py`, `seq_channels_view.py`, `window_playback.py` (3,730L) | `crates/olc-ui/src/views/cuelist.rs` (179L) | Playback, record, block, delete done; missing inline time/label/notes editing, Cue Parts rows, Follow/Wait/Link columns, crossfade progress bars, `seq_channels_view` |
| Patch view | 🟡 | `src/gtk3/patch_channels.py`, `patch_device.py`, `patch_popovers.py` (3,654L) | `crates/olc-ui/src/views/patch.rs` (219L) | Quick patch & collision check done; missing Multipatch UI, Fixture Library picker, GDTF import button, DMX universe/address matrix view, 3D position/gel/curve columns |
| Faders view | 🟡 | `src/gtk3/fader.py`, `widgets/fader.py` (1,318L) | `crates/olc-ui/src/views/faders.rs` (314L) | 10 vector faders, pages, `FIX`, `FLASH` done; missing Solo/Swop/Inhibitive/Lock/GM-exempt flags, Preset/FX/Sequence assignment popover, `Go`/`Pause` buttons per fader |
| Anti-aliased vector Curves Editor | 🟡 | `src/gtk3/curve.py`, `widgets/curve_*.py` (2,260L) | `crates/olc-ui/src/views/curves.rs` (526L) | Magnetic handles, grid DMX/%, live crosshair done; missing points coordinate table, sampled monitor, built-in curve presets generator, curve assignment popover |
| Effects Editor view | 🟡 | `src/gtk3/effects.py` (2,061L) | `crates/olc-ui/src/views/effects.rs` (402L) | Animated oscilloscope + phase meters done; missing step-based chaser editor, layer add/remove, BPM tap, distribution (`groups`/`blocks`/`wings`), live `CoreApp` playback trigger |
| Color Picker view | 🟡 | `src/gtk3/widgets/color_picker.py`, `widgets/color/*` (1,354L) | `crates/olc-ui/src/views/color_picker.rs` (357L) | HSV wheel, CCT strip, CIE xy, Lee/Rosco/GAM/Apollo gels done; missing live CIE 1931 gamut triangle for selected fixture, CMY/CTO sliders, emitter preview |
| Palettes & Presets view (`IP`/`FP`/`CP`/`BP`/`PR`) | 🟡 | `src/gtk3/palettes.py` (1,948L) | `crates/olc-ui/src/views/palettes.rs` (323L) | Direct Select, `S`/`T`/`U`, `Lock`, Record & Recall done; missing spreadsheet/matrix editor of stored channel/attribute values & rename/merge |
| Groups view (`#1..N`) | 🟡 | `src/gtk3/group.py`, `widgets/group.py` (1,091L) | `crates/olc-ui/src/views/groups.rs` (147L) | Direct Select, Record, Select/Add, Reverse, Sort, Delete done; missing inline rename, channel list editor, drag-reorder |
| Device Inspector | 🟡 | `src/gtk3/device_inspector.py` (1,883L) | `crates/olc-ui/src/views/device_inspector.rs` (250L) | Vector 2D Pan/Tilt pad, `Home`/`Locate`, Beam & Gobo wheel done; missing rotary encoders (`rotary_encoder.py`), gobo PNG/SVG thumbnails, full IFCB parameter bank for arbitrary GDTF channels |
| DMX Output Settings UI | 🟡 | `src/gtk3/dmx_outputs.py`, `settings_universes.py` (896L) | `crates/olc-ui/src/views/dmx_outputs.rs` (257L) | Per-universe sACN/Art-Net config + Start/Stop TX done; missing Enttec USB device selector, network interface binding, DMX-In universe config |
| 2D / 3D Visualizer integration | 🟡 | `tools/olc-viz` | `crates/olc-ui/src/views/viz.rs` (518L), `crates/viz-app/` (39,568L) | `viz-app` standalone Rust 2D/3D CAD & `wgpu` renderer is mature; full 2D plan tools, OIP, DXF/DWG/PDF export not yet embedded inside `olc-ui` |
| Virtual Console (custom button/fader grid) | ❌ | `src/gtk3/virtual_console.py` (2,951L) | `crates/olc-ui/src/views/` | Pending |
| Fixture Library & Definition Editor | ❌ | `src/gtk3/fixture_library.py` (1,785L), `gdtf_share_dialog.py`, `gdtf_updates_dialog.py` | `crates/olc-ui/src/views/` | Pending |
| Preferences & Settings Dialog (OSC/MIDI/DMX/UI) | ❌ | `src/gtk3/settings.py` (1,033L) | `crates/olc-ui/src/views/` | Pending |
| Channel Time Editor | ❌ | `src/gtk3/channel_time.py` (658L) | `crates/olc-ui/src/views/` | Pending |
| Track Channels / Cue-by-Cue Spreadsheet | ❌ | `src/gtk3/track_channels.py` (670L) | `crates/olc-ui/src/views/` | Pending |
| Independents view (Knobs & Buttons) | ❌ | `src/gtk3/independent.py` (434L) | `crates/olc-ui/src/views/` | `IndependentManager` exists in `olc-show`; UI view pending |
| Playbacks overview | ❌ | `src/gtk3/playbacks.py` (373L) | `crates/olc-ui/src/views/` | Pending |
| `UPDATE` Summary Popover | ❌ | `src/gtk3/widgets/update_summary.py` (240L) | `crates/olc-ui/src/views/` | Pending |
| Undo History panel | ❌ | `src/gtk3/history.py` (187L) | `crates/olc-ui/src/views/` | `HistoryManager` exists; dedicated UI list pending |
| Async Progress Bar Overlay | ❌ | `src/gtk3/progress_bar.py` (149L) | `crates/olc-ui/` | Pending |
| UI Localization (`olc-i18n` EN/FR wiring) | ❌ | `po/*.po` | `crates/olc-ui/` | `olc-i18n` crate exists; strings in `olc-ui` not yet wrapped with `tr(...)` |

---

## 7. Prioritized Parity Roadmap (Next Lots)

1. **Lot P1 — Live/Blind, `UPDATE`, Tracking/MIB & Eos CLI Parity (`olc-core` + `olc-ui`)**: `LIVE`/`BLIND` context, `channel_snapshot`/`UPDATE` preview, `Follow`/`Wait`/`Link` auto-follow, Cue Parts IFCB & `ChannelTime`, timed `SNEAK`, `CHECK`, `MIB`, syntax highlighting & autocomplete in `command_bar.rs`.
2. **Lot P2 — Full Device/Color/GDTF & `.esf3d` Import (`olc-devices` + `olc-files` + `olc-show`)**: `apply_device_parameter`, CIE gamut multi-emitter solver, GDTF wheels/physical ranges/gobos, `.esf3d`/`.esf2` full parser + `a3d.py` scenery mapping, MVR `meshes`/`trusses`/`draperies`/`focus_points` wired into `Lightshow` & `olc-ui`.
3. **Lot P3 — Console Views Parity (`olc-ui`)**: Live Channels Table/Compact + readout/tracking badges, Cue List inline edit + Parts, Patch Multipatch + Fixture Library dialog, Faders flags/assignment, Effects step editor + live playback, Color Picker CIE gamut.
4. **Lot P4 — Missing UI Panels & Preferences (`olc-ui`)**: Virtual Console, Settings (OSC/MIDI/DMX), Track Channels, Independents, Channel Time, Undo History, Progress Overlay, Recent Files, `olc-i18n` wiring.
5. **Lot P5 — Hardware Controllers & Connectivity (`olc-controllers` + `olc-dmx` + `olc-devices`)**: `midir` OS MIDI ports, MIDI Learn, TouchOSC bidirectional loop, OSCQuery + mDNS, Enttec serial auto-discovery, GDTF Share client.
6. **Lot P6 — Unify `viz-app` 2D/3D CAD Tools into `olc-ui` & Retire Python/GTK3**.
