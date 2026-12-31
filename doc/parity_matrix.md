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
| 1. DMX Engine & Network | 9 | 0 | 0 | 1 |
| 2. Devices, Fixtures, Colorimetry & Gobos | 8 | 0 | 0 | 0 |
| 3. Show Data Model & File I/O | 8 | 0 | 0 | 0 |
| 4. Core Engine, Playback & CLI | 14 | 0 | 0 | 0 |
| 5. Controllers & Daemon | 10 | 0 | 0 | 0 |
| 6. Unified GUI (`olc-ui` / `viz-app`) | 31 | 0 | 0 | 0 |
| **Total** | **80** | **0** | **0** | **1** |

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
| Enttec DMX USB Pro / Mk2 protocol & serial | ✅ | `src/dmx_engine/enttec/` | `crates/olc-dmx/src/enttec/` | Frame codec, multi-OS USB-serial auto-discovery (`discover_enttec_ports`), wired in `olcd` & `olc-ui` |
| Live DMX TX output wiring & universe config | ✅ | `src/dmx.py`, `senders.py`, `universe_config.py`, `patch_snapshot.py` | `crates/olc-daemon/`, `crates/olc-ui/`, `crates/olc-dmx/src/config.rs` | sACN/Art-Net/Enttec TX wired + shared `universes.json` persistence (`save_universe_map`/`load_universe_map`) between `olc` and `olcd` (`--universes`) |
| DMX-In hardware receive → `CoreApp` | ✅ | `src/dmx.py` | `crates/olc-dmx/`, `crates/olc-core/src/dmx_in.rs` | Packet RX in `olc-dmx` + `DmxInRouter` / `CoreApp::apply_dmx_in_frame` routing channels, faders, Grand Master, and rising-edge sequence `GO` |
| OLA (Open Lighting Architecture) | ➖ | — | — | Intentionally removed from project |

---

## 2. Devices, Fixtures, Colorimetry & Gobos (`src/devices/` 9,873L vs `crates/olc-devices/`, `crates/olc-files/src/gdtf.rs`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| Multipatch (`PatchPart`) & proportional/curve scaling | ✅ | `src/devices/device.py` | `crates/olc-devices/src/device.rs` | Complete |
| Lee / Rosco / GAM / Apollo gel swatchbooks & Delta E | ✅ | `src/devices/color_pick/gels.py` | `crates/viz-core/src/gels.rs`, `crates/olc-ui/src/views/color_picker.rs` | Exposed in `olc-ui` Color Picker with manufacturer filter & search |
| `LightingDevice` & physical channel evaluation | ✅ | `src/devices/device.py` (2,412L), `channel.py` (539L) | `crates/olc-devices/src/device.rs` | `apply_device_parameter`, virtual dimmer RGB scaling, `beam_angle`/`beam_ratio`/`beam_rotation`, `static_gobo`, `focus_point`, 24-bit fine channels, `home_channel`/`highlight_channel`, `effective_color_profile` |
| Built-in generic fixture library | ✅ | `src/devices/builtin.py` (788L) | `crates/olc-devices/src/builtin.rs` | 14 built-in generic pro definitions (Dimmer, RGB/RGBW/RGBAW/RGBAW-UV PAR, CMY Wash, Tunable White, Moving Spot/Wash/Beam, Strobe, Blinder 4-Cell, Fog, Hazer) with optical profiles |
| Colorimetry & multi-emitter CIE gamut solver | ✅ | `src/devices/color.py` (1,553L), `color_pick/solver.py` (531L), `geometry.py` (343L) | `crates/olc-devices/src/color.rs` | sRGB/HSV/xyY/CCT, `FixtureColorProfile`, `cie_gamut_polygon`, `solve_multi_emitter_xy` NNLS solver |
| Internal GDTF XML parser | ✅ | `src/devices/gdtf.py` (944L) | `crates/olc-files/src/gdtf.rs` | Modes/channels, `<Wheels>` + CIE colors, `<Beam>` angle, `PhysicalFrom`/`To`, `<ChannelSet>`, virtual channels, `<GeometryReference>` multi-cell sub-fixtures, synthetic VW detection, `.png`/`.svg` media extraction |
| Gobo asset registry & PNG/SVG rendering | ✅ | `src/devices/gobo.py` (259L) | `crates/olc-devices/src/gobo.rs` | `GoboLibrary`, `GoboFormat` (`Png`/`Svg`/`Raw`) detection, `from_file`, and `thumbnail_rgba` rasterizer |
| GDTF Share online download & update client | ✅ | `src/devices/gdtf_share.py` (934L) | `crates/olc-devices/src/gdtf_share.rs`, `crates/olc-ui/src/views/fixture_library.rs` | `GdtfShareClient` (`login`, `fetch_list`, `search`, `download_gdtf`) + async UI integration in Fixture Library |

---

## 3. Show Data Model & File I/O (`src/show/`, `src/files/` 18,333L vs `crates/olc-show/` 1,532L, `crates/olc-files/` 4,600L)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| Core show primitives (`Sequence`, `Cue`, `Step`, `Group`, `Palette`, `Curve`, `Effect`, `FaderBank`, `Park`, `Independent`) | ✅ | `src/show/` | `crates/olc-show/src/` | Core pure-Rust data model & serde roundtrip |
| `Lightshow` root model & stage/plot extensions | ✅ | `src/show/lightshow.py` | `crates/olc-show/src/lightshow.rs`, `scene.rs` | Core show + `StageConfig`, `scenery`, `focus_points`, `trusses`, `draperies`, `plot_layers`, `plot_annotations`, `gobo_library`, `home_preset`, `universe_map`, `controller_bindings` |
| Native `.olc` (gzip + JSON) read & write | ✅ | `src/files/olc/parser.py`, `writer.py` (501L) | `crates/olc-files/src/olc.rs` | Full Rust `Lightshow` roundtrip + legacy Python `.olc` import (`stage`, `focus_points`, `trusses`, `draperies`, `home_preset`, `universe_map`, `midi`/`osc`/`virtual_console`/`workspace`) & unknown section preservation |
| USITT ASCII (`IDENT 3:0`) multi-console (`Eos`, `Congo`, `D::Light`, `VLC`, `OLC`) | ✅ | `src/files/ascii/` (5,599L / 6 files) | `crates/olc-files/src/ascii/` | Multi-dialect, `$Personality`+`$Patch` 3D, `$$PersSlot`/`$$PersSlText` wheel ranges, `gdtf_matcher`, `$ParamType`, `$Effect`, `chaser_detect`, IFCB, By-Type, tracking, `$$PartTimeChan`, `$Resource`, `write_ascii` |
| MVR (DIN SPEC 15801) + embedded GDTF & `.glb`/`.3ds` | ✅ | `src/files/mvr/` (3,874L / 4 files) | `crates/olc-files/src/mvr/` | Hierarchical 4×3 matrices + `<Alignments>`, `u.ch` + multi-break DMX, `<FocusPoint>`, `<Overwrites>`/`<Color>`, `<Protocols>`/`<Network>`, `<AUXData><Symdef>`, `.glb`/`.3ds`, `detect_stage_bounds`, rigging/AV/drapery classification |
| ETC Eos `.esf3d` / `.esf2` full show import | ✅ | `src/files/eos/` (5,077L / 6 files) | `crates/olc-files/src/esf3d.rs`, `eos_wire.rs`, `a3d.rs` | ZIP + `showdat.dat` full show import, Augment3d `working.a3d` stage/scenery/GLB extractor (`eos_euler_to_olc`), and built-in library `gdtf_matcher` enrichment |
| Import pipeline & Selective Import modal | ✅ | `src/files/import_file.py` (480L), `parsed_data.py` (1,097L), `import_dialog.py` (792L) | `crates/olc-ui/src/file_io.rs`, `app.rs` | Selective modal + Drag & Drop, `ImportCounts` preview, merge/replace, `channel_offset`, chaser-to-effect, `rematch_gdtf`, `auto_stage_bounds` & XY recenter |
| Recent files history list | ✅ | `src/show/lightshow.py` | `crates/olc-ui/src/storage.rs`, `app.rs` | Up to 10 recent files persisted in `preferences.json` and exposed in `File → Open Recent` |

---

## 4. Core Engine, Playback & Command Line (`src/core/` 19,425L + `src/actions/` 16,193L vs `crates/olc-core/`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| `SelectionManager` (`THRU`, `+`, `-`, `ODD`, `EVEN`, `NEXT`, `LAST`, `INVERT`) | ✅ | `src/core/selection.py` (379L) | `crates/olc-core/src/selection.rs` | Complete |
| `LiveParameterState` (manual intensity & attribute overrides) | ✅ | `src/core/live_state.py` (497L) | `crates/olc-core/src/live_state.rs` | Complete |
| `HistoryManager` + `BatchAction` (bounded Undo/Redo) | ✅ | `src/core/history.py` (182L) | `crates/olc-core/src/history.rs` | Thread-safe `Send` actions |
| `CoreApp` headless coordinator | ✅ | `src/core/app.py` (620L) | `crates/olc-core/src/app.rs` | Core coordinator ready |
| Eos-style CLI (`tokens`, `lexer`, `parser`, `executor`) | ✅ | `src/core/parser/` (6,547L), `commandline.py` (399L) | `crates/olc-core/src/commandline/` | `LIVE`/`BLIND`, `UPDATE`, `PART`, `TIME`/`DELAY`/`FOLLOW`/`WAIT`/`LINK`, `SNEAK TIME`, `CHECK`, `HIGHLIGHT`, `REMDIM`, `MIB`, `QONLY`, `NEXT`/`LAST`, `RECORD ONLY`, `COPY TO`/`MOVE TO`, `FULL FULL`/`OUT OUT`, `IP`/`FP`/`CP`/`BP`/`PRESET`, `SUB`, `CURVE`, `INDEPENDENT`, `highlighter`, `completer` |
| `SequenceRunner` & `PlaybackArbitrator` | ✅ | `src/core/playback_engine.py`, `crossfade.py`, `playback_arbitrator.py`, `device_mixer.py` | `crates/olc-core/src/playback.rs` | `Follow`/`Wait`/`Link` auto-triggers, `WrapAround`/`ReleaseOnEnd`, Cue Parts IFCB, per-channel `ChannelTime`, fade curves, `FaderFlags` (`inhibitive`/`solo_mode`/`swop_protect`/`exempt_grand_master`), `Independent` mixing |
| `TrackingEngine` (`Tracked`, `MovedUp`, `MovedDown`, `Blocked`, `Zero`, `MIB`, `Cue-Only`) | ✅ | `src/core/tracking.py` (1,002L) | `crates/olc-core/src/tracking.rs` | Tracking + `Block`/`Assert` + `MIB` look-ahead + `Cue-Only` counter-blocking |
| `EffectsEngine` (runtime evaluation & playback) | ✅ | `src/core/effects_engine.py` (1,878L) | `crates/olc-core/src/effects_engine.rs` | Parametric waveforms, groups/blocks/wings/direction, `BpmTapTracker`, FX Rate/Size masters, cue `effect_refs` auto-start/stop + envelopes, step-based chaser fades, `single_shot`, `background_level` |
| `viz_commands` ZMQ bridge | ✅ | `src/core/viz_commands.py` (1,598L) | `crates/olc-daemon/` | DMX/patch broadcast + bidirectional `SelectChannels`, `MoveDevice`, `SetFocusPoint`, `AddFocusPoint`, `AddTruss` REP commands |
| Live / Blind edit context (`LIVE` / `BLIND`) | ✅ | `src/core/edit_context.py` (77L) | `crates/olc-core/src/edit_context.rs` | `LIVE`, `BLIND CUE`, `BLIND PALETTE`, `Cue-Only` flag + UI badges |
| Channel diff snapshots & `UPDATE` preview | ✅ | `src/core/channel_snapshot.py` (1,487L), `update_preview.py` (900L) | `crates/olc-core/src/update_preview.rs`, `crates/olc-ui/src/command_bar.rs` | `compute_update_preview`, `apply_update`, `UPDATE` chip & interactive `UpdateSummary` popover |
| Timed Sneak (`SNEAK TIME N`) | ✅ | `src/core/sneak.py` (667L) | `crates/olc-core/src/sneak.rs` | `SneakManager` interpolates manual overrides over time and releases on completion |
| Channel / Address Check (`CHECK`) | ✅ | `src/core/parser/executor.py` | `crates/olc-core/src/check.rs` | `CheckState` + `NEXT`/`LAST` + `CoreApp::arbitrate` isolation |
| Async progress tracker | ✅ | `src/core/progress.py` (248L) | `crates/olc-core/src/progress.rs` | Thread-safe `ProgressTracker` wired to background show loading |

---

## 5. Controllers & Daemon (`src/controllers/` 9,063L vs `crates/olc-controllers/`, `crates/olc-daemon/`)

| Feature | Status | Legacy Reference | Rust Target | Notes / Remaining Gap |
| :--- | :---: | :--- | :--- | :--- |
| OSC 1.0 binary codec & non-blocking UDP endpoint | ✅ | `src/controllers/osc/transport.py` | `crates/olc-controllers/src/osc/` | Tested loopback |
| MIDI 1.0 codec & Mackie Control LCD SysEx | ✅ | `src/controllers/midi/lcd.py` | `crates/olc-controllers/src/midi/` | Exact Mackie SysEx wire format |
| `olcd` headless binary + ZeroMQ PUB/REP server | ✅ | `src/core/app.py` | `crates/olc-daemon/src/` | Compatible with `viz-source` |
| OSC `/olc/...` router & TouchOSC sync | ✅ | `src/controllers/osc/` (6,099L / 13 files) | `crates/olc-controllers/src/osc/{router,touchosc}.rs` | Full `/olc/{chan,keypad,device,fader,gm,blackout,page,clear}` routing & `TouchOscSync` delta feedback |
| `MidiRouter` (Notes, CC, Pitchwheel, Crossfade) | ✅ | `src/controllers/midi/` (1,949L / 7 files) | `crates/olc-controllers/src/midi/router.rs` | Note/CC, 14-bit PitchBend, `Crossfade`, LED feedback, JSON mapping persistence |
| `olcd` hardware DMX output (`DmxEngine`) | ✅ | `src/dmx.py` | `crates/olc-daemon/src/server.rs` | `--sacn`, `--artnet <IP:PORT>`, `--enttec <auto\|PATH>`, and shared `--universes <PATH>` `universes.json` routing wired |
| OSCQuery HTTP/JSON server | ✅ | `src/controllers/osc/oscquery.py` (997L) | `crates/olc-controllers/src/osc/oscquery.rs` | Loopback-tested HTTP/1.1 `/?HOST_INFO` and `/` node tree server |
| mDNS / Zeroconf service advertisement | ✅ | `src/controllers/osc/mdns.py` (407L) | `crates/olc-controllers/src/osc/mdns.rs` | Pure-Rust RFC 6762 DNS-SD announcer (`_osc._udp.local.`, `_oscjson._tcp.local.`) |
| OS hardware MIDI port I/O backend (`midir`) | ✅ | `src/controllers/midi/ports.py` (135L) | `crates/olc-controllers/src/midi/ports.rs` | `MidiPortBackend` + pure-Rust Linux ALSA rawmidi `OsMidiBackend` & `LoopbackMidiBackend` |
| Interactive MIDI Learn | ✅ | `src/gtk3/settings.py` | `crates/olc-controllers/src/midi/learn.rs`, `crates/olc-ui/src/views/settings.rs` | `MidiLearnState` armed capture & live UI in `Settings → MIDI` |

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
| Live Channels view | ✅ | `src/gtk3/widgets/channel.py`, `channels_view.py`, `channels_table_view.py` (3,710L) | `crates/olc-ui/src/views/live_channels/` | Full Flexi (`All`/`Patched`/`Active`/`Devices`/`Selected`/`Manual`), `Compact`/`Summary+` Tombstone/`Table` Fixture Sheet with `[F]`/`[C]`/`[B]` sub-columns, `Auto`/`Label`/`Ref`/`%`/`DMX` readouts, `Labels` + tile zoom, `Ctrl`/`Shift+Click` Thru, `Alt+Scroll`, `next_level` + MIB/FX/Indep/Park badges, direct vertical drag |
| Cue List / Sequential view | ✅ | `src/gtk3/sequence.py`, `sequential.py`, `seq_channels_view.py`, `window_playback.py` (3,730L) | `crates/olc-ui/src/views/cuelist.rs` | Sequence switcher, `MIB`/`Wrap`, inline Label/Time/Follow/Wait/`Link`/`Curve` editing, Cue Parts, live crossfade progress bar & collapsible Cue Channels preview |
| Patch view | ✅ | `src/gtk3/patch_channels.py`, `patch_device.py`, `patch_popovers.py` (3,654L) | `crates/olc-ui/src/views/patch.rs` | Shared `FixtureLibrary` + mode picker, Multipatch `+ Part`/remove, Gel & 3D pos, inline Curve selector, and `Table` / `DMX Matrix` 512-slot universe occupancy toggle |
| Faders view | ✅ | `src/gtk3/fader.py`, `widgets/fader.py` (1,318L) | `crates/olc-ui/src/views/faders.rs` | 10 vector faders, pages, `FIX`, `FLASH`, `FaderType` + target `#`, `GO`, `||` Pause, `INH`/`SOLO`/`LOCK`/`EXCL`/`GM`/`SWOP` flags |
| Anti-aliased vector Curves Editor | ✅ | `src/gtk3/curve.py`, `widgets/curve_*.py` (2,260L) | `crates/olc-ui/src/views/curves.rs` | Magnetic handles, grid DMX/%, live crosshair, built-in curve presets generator (`Linear`/`S-Curve`/`Sqrt`/`Pre-Heat`/`Non-Dim`/`Inverted`), `Apply to Selection`, `(X%, Y%)` points table & sampled monitor |
| Effects Editor view | ✅ | `src/gtk3/effects.py` (2,061L) | `crates/olc-ui/src/views/effects.rs` | Animated oscilloscope + phase meters, live `Run`/`Stop`, `+ Layer`/`- Layer`, BPM Tap + Rate/Size/Single Shot/BG masters, and Step-Based inline channel list editor |
| Color Picker view | ✅ | `src/gtk3/widgets/color_picker.py`, `widgets/color/*` (1,354L) | `crates/olc-ui/src/views/color_picker.rs` | HSV wheel, CCT strip, dynamic per-fixture CIE 1931 gamut + `solve_multi_emitter_xy`, RGB/CMY sliders, Lee/Rosco/GAM/Apollo gels |
| Palettes & Presets view (`IP`/`FP`/`CP`/`BP`/`PR`) | ✅ | `src/gtk3/palettes.py` (1,948L) | `crates/olc-ui/src/views/palettes.rs` | Direct Select, `S`/`T`/`U`, `Lock`, Record & Recall, inline label rename, and collapsible `Values` spreadsheet editor (`channels` & `device_values`) |
| Groups view (`#1..N`) | ✅ | `src/gtk3/group.py`, `widgets/group.py` (1,091L) | `crates/olc-ui/src/views/groups.rs` | Direct Select, Record, Select/Add, Reverse, Sort, Delete, inline label rename, range channel list editor & `↑`/`↓` reorder |
| Device Inspector | ✅ | `src/gtk3/device_inspector.py` (1,883L) | `crates/olc-ui/src/views/device_inspector.rs` | Vector 2D Pan/Tilt pad, `Home`/`Locate`, Beam & Gobo wheel, vector `rotary_encoder` knobs & dynamic IFCB parameter bank (`All`/`Focus`/`Color`/`Beam`/`Control`) |
| DMX Output Settings UI | ✅ | `src/gtk3/dmx_outputs.py`, `settings_universes.py` (896L) | `crates/olc-ui/src/views/dmx_outputs.rs` | Per-universe sACN, Art-Net & Enttec USB Pro config + `Scan USB Ports` + Start/Stop TX |
| 2D / 3D Visualizer integration | ✅ | `tools/olc-viz` | `crates/olc-ui/src/views/viz.rs`, `crates/viz-export/` | Integrated 3D `wgpu` (stage, real optics, scenery, trusses, draperies, shadows/exposure/bloom), 2D CAD (`Select/Move` + Snap, `Focus/Aim`, `Measure`, `+ Truss`, `+ Focus Pt`), OIP inspector, and `viz-export` PDF/SVG/Focus Notes; legacy `src/` preserved for comparison |
| Virtual Console (custom button/fader grid) | ✅ | `src/gtk3/virtual_console.py` (2,951L) | `crates/olc-ui/src/views/virtual_console.rs` | Docked workspace panel (`Playback & Master`, `Cue & System`, `Keypad`, `Level Wheel & Nav`, `Targets`); faders stay in `PaneKind::Faders` |
| Fixture Library & Definition Editor | ✅ | `src/gtk3/fixture_library.py` (1,785L), `gdtf_share_dialog.py`, `gdtf_updates_dialog.py` | `crates/olc-ui/src/views/fixture_library.rs` | Shared `FixtureLibrary`, search, `+ Import GDTF`, GDTF Share download, mode/channel/wheel inspector, and built-in `Custom Fixture Editor` (`+ New Fixture` / `Edit Copy`) |
| Preferences & Settings Dialog (OSC/MIDI/DMX/UI) | ✅ | `src/gtk3/settings.py` (1,033L) | `crates/olc-ui/src/views/settings.rs` | `General`, `DMX`, `OSC`, `MIDI` tabs persisted in `preferences.json` |
| Channel Time Editor | ✅ | `src/gtk3/channel_time.py` (658L) | `crates/olc-ui/src/views/channel_time.rs` | Per-channel `Delay In` / `Time In` / `Delay Out` / `Time Out` editor on cues |
| Track Channels / Cue-by-Cue Spreadsheet | ✅ | `src/gtk3/track_channels.py` (670L) | `crates/olc-ui/src/views/track_channels.rs` | `Cue × Channel` tracking matrix with semantic colors & inline editing |
| Independents view (Knobs & Buttons) | ✅ | `src/gtk3/independent.py` (434L) | `crates/olc-ui/src/views/independents.rs` | Rotary vector knobs & toggle buttons + HTP arbitration bypassing GM/blackout |
| Playbacks overview | ✅ | `src/gtk3/playbacks.py` (373L) | `crates/olc-ui/src/views/playbacks.rs` | Live overview of sequences, active faders, and running effects |
| `UPDATE` Summary Popover | ✅ | `src/gtk3/widgets/update_summary.py` (240L) | `crates/olc-ui/src/command_bar.rs` | Interactive popover from `UPDATE` chip with `Update` / `Update QOnly` |
| Undo History panel | ✅ | `src/gtk3/history.py` (187L) | `crates/olc-ui/src/views/history.rs` | Click-to-step undo/redo stack panel |
| Async Progress Bar Overlay | ✅ | `src/gtk3/progress_bar.py` (149L) | `crates/olc-ui/src/app.rs` | Non-blocking `olc_progress_overlay` driven by `ProgressTracker` |
| UI Localization (`olc-i18n` EN/FR wiring) | ✅ | `po/*.po` | `crates/olc-ui/`, `crates/olc-i18n/` | `--lang`, `Settings` switcher, menus, `PaneKind::label`, Virtual Console, Lot P4/P8/P9/P10 views and `fr.json` EN/FR catalog |

---

## 7. Prioritized Parity Roadmap

### Phase 1 (`P1`–`P6`) — Core & Feature Coverage ✅ Completed

1. **Lot P1 — Live/Blind, `UPDATE`, Tracking/MIB & Eos CLI Parity (`olc-core` + `olc-ui`)** ✅: `LIVE`/`BLIND` context, `channel_snapshot`/`UPDATE` preview, `Follow`/`Wait`/`Link` auto-follow, Cue Parts IFCB & `ChannelTime`, timed `SNEAK`, `CHECK`, `MIB`, syntax highlighting & autocomplete in `command_bar.rs`.
2. **Lot P2 — Full Device/Color/GDTF & `.esf3d` Import (`olc-devices` + `olc-files` + `olc-show`)** ✅: `apply_device_parameter`, CIE gamut multi-emitter solver, GDTF wheels/physical ranges/gobos, `.esf3d`/`.esf2` full parser, MVR `meshes`/`trusses`/`draperies`/`focus_points` wired into `Lightshow` & `olc-ui`.
3. **Lot P3 — Console Views Parity (`olc-ui`)** ✅: Centralized `FixtureLibrary` + GDTF import, Patch Multipatch, Live Channels views, Cue List inline edit + Parts, Faders flags/assignment, Effects step editor + live playback, Color Picker CIE gamut.
4. **Lot P4 — Missing UI Panels & Preferences (`olc-ui`)** ✅: Docked `VirtualConsole`, `Settings` (OSC/MIDI/DMX/UI), `TrackChannels`, `Independents`, `ChannelTime`, `Playbacks`, `History`, `UpdateSummary` popover, `ProgressTracker` overlay, Recent Files, `olc-i18n` base wiring.
5. **Lot P5 — Hardware Controllers & Connectivity (`olc-controllers` + `olc-dmx` + `olc-devices`)** ✅: Extended OSC routes, TouchOSC delta sync, OSCQuery HTTP/JSON server, mDNS advertiser, OS MIDI ports + `MidiLearnState` + `Crossfade`, Enttec USB auto-discovery & wiring, GDTF Share client.
6. **Lot P6 — Unify 2D/3D CAD Tools & `viz-export` into `olc-ui`** ✅: Full 3D scene/optics/scenery/trusses mapping, 2D CAD tools (`Select/Move` + Snap, `Focus/Aim`, `Measure`), OIP inspector, and `viz-export` PDF/SVG/Focus Notes (legacy `src/` preserved for side-by-side comparison).

### Phase 2 (`P7`–`P10`) — Resolving Remaining `🟡 Partial` Gaps ✅ Completed

7. **Lot P7 — Playback, Effects & Eos CLI Core Depth (`olc-core`)**:
   - `PlaybackArbitrator` & `SequenceRunner`: per-cue fade curves, full `Sub` arbitration (`inhibitive`, `solo`, `swop`, `exempt_grand_master`), `DeviceMixer` color-space blending.
   - `EffectsEngine`: BPM tap/sync, FX Rate/Size masters, automatic cue `effect_refs` start/stop with envelope fades, step-based chaser playback, `single-shot`, `background_level`.
   - Eos CLI: `RECORD ONLY`, `COPY TO` / `MOVE TO`, `FULL FULL` / `OUT OUT`, `PALETTE` / `PRESET` / `SUB` / `CURVE` / `INDEPENDENT` commands.
8. **Lot P8 — Console Views Fine Parity (`olc-ui`)**:
   - `Cue List`: `Link` inline edit, live crossfade progress bars, cue channel preview (`seq_channels_view`).
   - `Patch`: DMX universe/address matrix view & curve column.
   - `Faders`: `EXCL` / `GM` flags & `Pause` button.
   - `Device Inspector`: vector rotary encoders, dynamic IFCB parameter bank for arbitrary GDTF channels, gobo PNG/SVG thumbnails.
   - `Curves` / `Effects` / `Palettes` / `Groups` / `Color Picker`: curve points coordinate table & built-in presets, BPM tap button, palette spreadsheet editor, inline group rename/reorder, per-fixture color profile.
9. **Lot P9 — Extended `.olc` Persistence & Advanced Imports (`olc-show` + `olc-files`)**:
   - `.olc` native format: persist 3D `stage`, `scenery`, `trusses`, `draperies`, `focus_points`, `universe_map`, `home_preset`, and controller bindings.
   - `.esf3d` / MVR / ASCII: Augment3d scenery meshes (`a3d.py`), channel offset on import, auto stage/rigging/AV detection, `gdtf_matcher` & `$$PersSlot` wheel ranges.
10. **Lot P10 — DMX-In, Universe Persistence, Built-in Devices & Full i18n (`olc-dmx` + `olc-daemon` + `olc-devices` + `olc-i18n`)**:
    - DMX-In hardware receive routed into `CoreApp` playback/faders.
    - Shared per-universe config persistence (`universes.json`) between `olc` and `olcd`.
    - Full `olc-devices` built-in fixture library, 24-bit fine channels, per-channel Home/Highlight, and complete `olc-i18n` EN/FR wrapping across all remaining views.
