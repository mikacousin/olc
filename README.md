# Open Lighting Console

[![Release](https://img.shields.io/github/v/release/mikacousin/olc?include_prereleases)](https://github.com/mikacousin/olc/releases/latest) [![License](https://img.shields.io/github/license/mikacousin/olc?color=green)](https://github.com/mikacousin/olc/blob/master/COPYING)

[Français](README.fr.md)

Open Lighting Console (`olc`) is a Linux lighting control console for theater and live shows, combining a headless `CoreEngine`, multi-parameter fixture support, an ETC Eos-style command line, and a GTK3 graphical interface.

**Beta version**

Main Window:
![Screenshot](../assets/olc.png?raw=true)

Virtual Console:
![VirtualConsole](../assets/virtualconsole.png?raw=true)

3D Visualizer & 2D CAD Plot (`olc-viz`):
![olc-viz 3D Stage](../assets/olc_viz_3d.png?raw=true)
![olc-viz 2D Plan](../assets/olc_viz_2d.png?raw=true)

## Features

- **Multi-Protocol DMX Engine**
  - Hot-configurable multi-universe output over **Art-Net**, **sACN (E1.31)**, and **Enttec DMX USB Pro / Mk2**, with **HTP DMX-In** merging.
  - Continuous `[0.0..1.0]` floating-point internal levels with **8 / 16 / 24-bit** channel resolution and virtual dimmers.
- **Intelligent Fixtures, GDTF, Gobos & Colorimetry**
  - Built-in **Fixture Library** tab with definition editor, **DIN SPEC 15800 (`.gdtf`)** import, **Multipatch (`PatchPart`)** (two-fer / multi-dimmer), atomic multi-fixture editing, and live patch synchronization.
  - **IFCB Device Inspector** featuring 16-bit Pan/Tilt rotary encoders, a 2D Pan/Tilt pad, `Home` / `Locate` controls, a **GoboLibrary** (Eos/GDTF extraction, multi-wheel selector, static gobos), and a scientific color picker (additive NNLS and subtractive **CMY + CTO** Neugebauer/Bradford-LMS solvers, **CIE 1931 xy** diagram, gamut hull, Duv tint, and **Lee / Rosco** gel swatchbooks with Delta E matching).
- **Live Views, Edit Contexts & Multi-Sequence Playback**
  - Three `LiveView` layouts (**Compact**, **Summary+**, and expandable **Table** view with live color swatches), five readout modes (`Auto`, `Label`, `Ref`, `Percent`, `DMX`), Flexi filters (`Patched`, `Active`, `Devices`, `Selected`, `Manual`), and **`Live` / `Blind`** edit contexts with dynamic badges.
  - **PlaybackArbitrator** (HTP/LTP + priority stack) with dedicated **`Playbacks`** tab, configurable main sequence, **Cue Parts** (native Eos-style per-parameter times and collapsible rows), **Tracking / Cue-Only**, **Move In Black (MIB)** look-ahead, per-family IFCB delays & fade times with real-time countdowns, `Block`/`Assert` flags, timed **Sneak**, **Park / Unpark** (channels and DMX addresses), and **Channel / Address Check**.
- **Palettes, Presets, Groups, Effects & Faders**
  - **IFCB Palettes** (`IP`, `FP`, `CP`, `BP`) and **Presets (`PR`)** with **Selective / By-Type / Universal** (`S`/`T`/`U`) modes, `Lock` protection, cascade propagation, absolute recall, `Direct Select`, and a collapsible content Inspector.
  - Ordered **Groups** with sequence rank badges (`#1`, `#2`, …), `Direct Select`, `Reverse`, `Sort`, and CLI CRUD.
  - **Effects Engine** supporting both **parametric effects** (10 built-in templates, 1D/2D Cairo preview, 100 Hz fast mode) and **step-based effects** (GTK3 step editor, Eos chaser conversion), cue-level overrides, multi-instance playback, and decoupled **FX Master** buses (`Speed` / `Rate` / `Size`).
  - Hot-resizable multi-page **Faders** (`Main Fader`, `Sequence`, `Preset`, `Effect`, `FX Master`) with `Fix` pinning, `Solo`/`Swop`/`Inhibitive`/`Exclude Record`/`Lock` flags, magnetic center detent (`Shift` bypass), and 3 contextual strip buttons (`Back`, `Pause`, `GO`/`Release`), plus modernized **Curves** editor, **Undo History**, and workspace persistence inside `.olc`.
- **Command Line, Virtual Console & Interoperability**
  - **ETC Eos-style LL(1) command line** (`LIVE`/`BLIND`, `LABEL`, `ASSERT`/`RELEASE`/`STOP`, `SEQ`, `PART`, `CUE`, `INDEPENDENT`) and redesigned pro **Virtual Console** with role colors, CLI mirror, colored scribble strips, and optional keyboard shortcut overlays (`F1`).
  - Native binary **ETC Eos (`.esf3d` / `.esf2`)** import, **MVR (DIN SPEC 15801)** import with smart patch merge, and **USITT ASCII / ETC Eos** import/export.
  - Easy **MIDI learning** (with motorized feedback & Mackie LCD) and bidirectional pure-Python `asyncio` **OSC** with **OSCQuery**, **mDNS** discovery, and **TouchOSC** templates (`data/templates/touchosc/`).
- **3D Visualizer & 2D CAD Plot (`olc-viz`)**
  - Decoupled Rust (`eframe` + `wgpu`) **3D Stage Visualizer** (linear HDR + ACES Filmic bloom, ray-marched volumetric beams, 64 shadow maps, Focus 3D, realistic optics/gobos/iris/prism/shutters/halogens/strobes) and Vectorworks-style **2D CAD Plot Editor** (parametric rigging, stage decks, scenery, A/V, conventional accessories, DXF/DWG/PDF underlays, and PDF/SVG/Focus Notes export) synchronized at 60 Hz over ZeroMQ with shared Undo/Redo.

## Usage

- [Documentation & Overview](https://mikacousin.github.io/olc/)
- [User Manual (English)](https://mikacousin.github.io/olc/doc.en/)
- [Manuel utilisateur (Français)](https://mikacousin.github.io/olc/doc.fr/)
- [GitHub Discussions](https://github.com/mikacousin/olc/discussions)

## Installation

### Packages & Native Installers

> Recommended for end users (no compilation or developer tools required).

Platform | Package / Installer
-------- | -------------------
Linux (Flatpak) | [![Flathub](https://img.shields.io/flathub/v/com.github.mikacousin.olc)](https://flathub.org/apps/details/com.github.mikacousin.olc)
Linux (Archlinux) | [![AUR](https://img.shields.io/aur/version/olc-git)](https://aur.archlinux.org/packages/olc-git)
Linux (`.AppImage`, `.deb`) | [GitHub Releases](https://github.com/mikacousin/olc/releases/latest)
Windows (`.exe` installer) | [GitHub Releases](https://github.com/mikacousin/olc/releases/latest)
macOS (`.dmg` bundle) | [GitHub Releases](https://github.com/mikacousin/olc/releases/latest)

Any help creating packages for other distributions is welcome.

### Manually

> If you want to contribute or run from git, install from source.

#### Core Dependencies

- Python >= 3.10
- GTK3 >= 3.22
- GObject Introspection >= 1.35.0
- PyGObject (`python-gobject`) >= 3.29.1
- py3cairo (`python-cairo`)
- NumPy (`python-numpy`)
- SciPy (`python-scipy`)
- platformdirs (`python-platformdirs`)
- Charset Normalizer (`python-charset-normalizer`)
- ifaddr (`python-ifaddr`)
- mido & python-rtmidi (`python-mido`, `python-rtmidi`)
- pySerial (`python-pyserial`)
- pyzmq (`python-pyzmq`)
- Textual & Rich (`python-textual`, `python-rich` — required by `olc-monitor`)

#### Optional Dependencies

- **GDTF fixture import**: `pygdtf` (`pip install pygdtf`)
- **Enhanced OSC / OSCQuery mDNS discovery**: `zeroconf` (pure-Python mDNS responder fallback is built in)
- **`sacn-monitor` GUI utility**: GTK4 + libadwaita (`gtk4`, `libadwaita`)
- **`olc-viz` 3D visualizer & 2D CAD**: Rust toolchain (`cargo`, `rustc >= 1.85`) — controlled by Meson `-Dviz=auto` (`enabled` / `disabled`)

#### Ubuntu / Debian

Install build and runtime dependencies:
```bash
sudo apt install meson ninja-build gobject-introspection libgirepository1.0-dev libgtk-3-dev python3-gi python3-gi-dev python3-cairo-dev python3-gi-cairo gettext python3-numpy python3-scipy python3-platformdirs python3-charset-normalizer python3-ifaddr python3-mido python3-rtmidi python3-serial python3-zmq python3-textual python3-rich
```

Optional packages (for `sacn-monitor`, `zeroconf`, and `.gdtf` import):
```bash
sudo apt install gir1.2-gtk-4.0 gir1.2-adw-1 python3-zeroconf
pip install pygdtf
```

#### Building from git

```bash
git clone https://github.com/mikacousin/olc.git
cd olc
meson setup builddir --prefix=/usr/local
ninja -C builddir
sudo meson install -C builddir --no-rebuild
```

Build types controlling `olc-viz` Rust optimization:
- `-Dbuildtype=debug` *(default)*: fast incremental dev builds (`opt-level = 0`, dependencies at `-O2`)
- `-Dbuildtype=debugoptimized`: balanced optimized dev builds (Cargo `dev-opt` profile)
- `-Dbuildtype=release`: full optimized release build (`--release`, thin LTO, stripped symbols)

```bash
# Example: optimized release build
meson setup builddir-release --prefix=/usr/local -Dbuildtype=release
ninja -C builddir-release
```

Run the software:
```bash
olc
```

#### Building & Installing Rust Binaries (Cargo)

The Rust workspace (`Cargo.toml` and `crates/` at the repository root) includes the unified console/visualizer (`olc`), headless daemon (`olcd`), standalone visualizer (`olc-viz`), and DMX benchmark (`olc_bench`):

```bash
# Run directly from source
cargo run -p olc-ui --bin olc
cargo run -p olc-ui --bin olc -- --mode viz --connect tcp://127.0.0.1:5555
cargo run -p olc-daemon --bin olcd
cargo run -p viz-app -- --demo

# Run the Rust DMX engine benchmark
cargo run --release -p olc-dmx --example olc_bench -- --max-universes 512

# Install into ~/.cargo/bin (per-user, Windows / macOS / Linux)
cargo install --path crates/olc-ui --locked
cargo install --path crates/olc-daemon --locked
cargo install --path crates/viz-app --locked

# Install system-wide on Linux (/usr/local/bin)
cargo build --release --locked -p olc-ui -p olc-daemon -p viz-app
sudo install -Dm755 target/release/olc /usr/local/bin/olc
sudo install -Dm755 target/release/olcd /usr/local/bin/olcd
sudo install -Dm755 target/release/olc-viz /usr/local/bin/olc-viz

# Optional: build native OS installers locally (requires cargo-packager)
cargo packager --release
```

## Companion Tools

Open Lighting Console installs helper utilities and remote-control templates alongside the main application:

- **`olc-viz`** (3D Visualizer & 2D CAD Plot): Decoupled Rust (`eframe` + `wgpu`) 3D lighting visualizer and Vectorworks-style 2D CAD plot editor synchronized with OLC over ZeroMQ (see [tools/olc-viz/README.md](tools/olc-viz/README.md)).
- **`olc-headless`** (Headless Service): Launches `CoreApplication`, `CoreEngine`, and the OSC server as a background service without any GUI dependencies.
- **`olcd`** (OLC Daemon): Minimal headless `CoreEngine` test runner generating continuous DMX test ramps while exposing OSC control (**currently for testing purposes**).
- **`olc-monitor`** (OLC Monitor): Interactive Terminal User Interface (TUI) built on `textual` and `zmq` streaming live DMX channel values and engine frequency statistics from an active `olc` or `olcd` process.
- **`sacn-monitor`** (sACN Monitor): GTK4 / Adwaita graphical utility for passive sACN network inspection, displaying active sources, priorities, and an intensity grid of all 512 DMX channels.
- **`olc-bench`** (OLC Benchmarking): Stress-testing utility that simulates increasing numbers of active DMX universes to measure the maximum stable universe count at 44 Hz (a native Rust counterpart for `olc-dmx` is also available via `cargo run --release -p olc-dmx --example olc_bench`).
- **TouchOSC Templates**: Pre-built phone and tablet layouts (`OpenLightingConsole_Phone.tosc`, `OpenLightingConsole_Tablet.tosc`) are stored in `data/templates/touchosc/` and can be regenerated via `tools/generate_touchosc_templates.py`.

## Development & Testing

```bash
# Lint, formatting, and static type checking
ruff format --check src/ test/
ruff check src/ test/
ty check

# Run core / headless test suite
pytest -m "not gui"

# Run full GTK3 GUI behavioral test suite (under Xvfb)
xvfb-run -a pytest --run-gui -m gui

# Rust workspace formatting, Clippy, and tests
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test
```
