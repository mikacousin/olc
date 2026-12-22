[Français](../doc.fr/index.md) | [← Home](../index.md)

# User Manual — Open Lighting Console

Welcome to the reference manual for **Open Lighting Console (`olc`)**.

---

## Table of Contents

### 1. Getting Started & Interface
1. [Introduction](intro.md) — Overview, core concepts (channels, addresses, HTP/LTP, tracking), and console color scheme.
2. [Main Window & Live Views (`LiveView`)](general.md) — Header bar, `Live`/`Blind` edit context, movable tabs, display formats (`Compact`, `Summary+`, `Table`), readout modes, Flexi filters, and keyboard shortcuts.
3. [Command Line (`CLI`)](commandline.md) — ETC Eos-inspired LL(1) syntax, auto-completion, selections, levels, patch, palettes, effects, sequences, Check/Park/Sneak, `LABEL`/`ASSERT`/`RELEASE`/`STOP`, and direct keybindings.
4. [Files, Formats & Import/Export](files.md) — Native `.olc` show format, ETC Eos `.esf3d`/`.esf2`, MVR (DIN SPEC 15801) with smart merge, USITT ASCII import/export, and workspace persistence.

### 2. Patch & Intelligent Fixtures
5. [Patch & DMX Outputs](patch.md) — `Patch` tab (`Add Device`, `Fixture Exchange`, `Patch 1:1`, Multipatch `PatchPart`, atomic multi-editing, dimmer gels, 3D & Focus) and `DMX Outputs` tab.
6. [Fixture Library & GDTF](fixtures.md) — `Fixtures` tab: modes, 8/16-bit channels, Channel Ranges, emitter Color Profiles, and `.gdtf` import.
7. [Device Inspector](device_inspector.md) — Full IFCB control for moving lights & LEDs: 16-bit Pan/Tilt encoders, XY pad, N-LED & CMY+CTO Color Picker (`CIE 1931 xy`, CCT/Duv, gels), `GoboLibrary`, and `Beam`.

### 3. Show Building & Effects
8. [Palettes & Presets](palettes.md) — `IP`, `FP`, `CP`, `BP` and `Presets (PR)` categories, `Selective`/`By-Type`/`Universal` (`S`/`T`/`U`) modes, `Lock`, cascading references, `Direct Select`, `Select Live`, and `Inspector`.
9. [Groups](groups.md) — Ordered channel selections without levels (`Direct Select`, `Select Live`, `Reverse`, `Sort`, selection order badges `#1`, `#2`, …).
10. [Parametric & Step-Based Effects](effects.md) — Real-time parametric & step-based generator, 10 built-in templates, Eos chaser conversion, `Groups / Blocks / Wings / Axis° / Spread°`, 1D/2D Visualizer, cue overrides, and FX Masters.
11. [Cues](cues.md) — `Cues` tab: channel preview, Cue Parts, recording, updating, direct editing, timing, and sequence integration.

### 4. Playback & Real-Time Control
12. [Sequences, Tracking & MIB](sequences.md) — `Sequences` tab, Cue Parts (`P`-badges, collapsible rows), `Tracking` / `Cue-Only`, `MIB`, IFCB timings & delays, `Block`/`Assert` flags, `Channel Time`, and `FX` tracking.
13. [Multi-Sequence Playback (`Playbacks`)](playbacks.md) — `Playbacks` tab, `PlaybackArbitrator` (HTP/LTP + priority stack), `Set as Main`, `Release All`, per-sequence options, and Live owner tracking.
14. [Multi-Page Faders](faders.md) — `Faders` tab: multi-page banks (`Main Fader`, `Sequence`, `Preset`, `Effect`, `FX Master`), `Fix` pinning, `Solo`/`Swop`/`Inhibitive`/`Lock` flags, magnetic center detent, and 3-button strips.
15. [Dimmer Curves (`Curves`)](curves.md) — `Curves` tab: collapsible library, `Limit`, `Segments`, `Interpolate` curves, units (`%` / `DMX`), and 11-step sampled readout.
16. [Track Channels](track_channels.md) — `Track Channels` tab: step-by-step cue history of selected channels with console tracking colors.
17. [Independents](independents.md) — `Independents` tab: 6 auxiliary channels (`knob` / `button`) independent from cues and the main fader.
18. [Virtual Console](virtual_console.md) — Pro ergonomic layout with role colors, CLI mirror, `Live`/`Blind` & action keys, keyboard shortcut overlay (`F1`), 10 faders with colored scribble strips, and MIDI Learn.

### 5. Preferences, External Control & Tools
19. [Undo History](history.md) — Human-readable Undo/Redo history stack with action names and details.
20. [Preferences](settings.md) — `General`, `OSC`, `MIDI`, `Art-Net`, and `Universes` tabs (Enttec DMX USB Pro / Mk2, sACN, Art-Net).
21. [MIDI & Mackie Control Surfaces](midi.md) — MIDI Learn, rotary encoder modes (`Relative 1`, `Relative 2`, `Mackie`, `Absolute`), motorized feedback, and `MackieLCD` displays.
22. [OSC, OSCQuery & TouchOSC](osc.md) — `asyncio` OSC server on port `7000`, `mDNS` discovery, dynamic Pub/Sub subscriptions, TouchOSC templates, and full `/olc/*` route reference.
23. [Companion Tools & Headless Architecture](tools.md) — `olc-headless`, `olcd`, `olc-monitor` (ZeroMQ TUI), `sacn-monitor` (GTK4), `olc-bench`, and `olc-viz` overview.
24. [3D Visualizer & 2D CAD Plot (`olc-viz`)](olc_viz.md) — Decoupled Rust/`wgpu` 3D HDR visualizer (volumetric beams, Focus 3D, realistic optics) and Vectorworks-style 2D CAD plot editor (rigging, decks, scenery, A/V, PDF/SVG/Focus Notes export).

---

*Next chapter: [1. Introduction →](intro.md)*
