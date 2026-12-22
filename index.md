[Français](index.fr.md)

# Open Lighting Console

[![Release](https://img.shields.io/github/v/release/mikacousin/olc?include_prereleases)](https://github.com/mikacousin/olc/releases/latest) [![License](https://img.shields.io/github/license/mikacousin/olc?color=green)](https://github.com/mikacousin/olc/blob/master/COPYING)

**Open Lighting Console (`olc`)** is an Open Source Linux lighting console built for theater, live performance, and architectural experimentation. It combines a 44 Hz headless `CoreEngine`, an ETC Eos-inspired command line, multi-parameter intelligent fixture control, parametric and step-based effects, a GTK3 graphical interface, and the decoupled `olc-viz` 3D visualizer / 2D CAD plot editor.

> - **[Read the English User Manual](doc.en/index.md)**
> - **[Lire le manuel utilisateur en français](doc.fr/index.md)**

## Overview

### Main Window

![Main window](pictures/main_window.png)

### Virtual Console

![Virtual console](pictures/virtual_console.png)

### 3D Visualizer & 2D CAD Plot (`olc-viz`)

![olc-viz 3D Stage](pictures/olc_viz_3d.png)
![olc-viz 2D Plan](pictures/olc_viz_2d.png)

## Key Features

- **Multi-Protocol 44 Hz DMX Engine (`CoreEngine`)**:
  - Hot-configurable multi-universe DMX output over **Art-Net**, **sACN (E1.31)**, and **Enttec DMX USB Pro / Mk2**, with **HTP DMX-In** merging and custom dimmer curves.
  - Continuous `[0.0..1.0]` floating-point internal representation with **8 / 16 / 24-bit** resolution and virtual dimmers.
- **Intelligent Fixtures, GDTF, Gobos & Scientific Colorimetry**:
  - Built-in **Fixture Library** editor with **DIN SPEC 15800 (`.gdtf`)** import, **Multipatch (`PatchPart`)**, atomic multi-fixture editing, and live patch synchronization (`Add Device`, `Fixture Exchange`, `Patch 1:1`).
  - **IFCB Device Inspector** featuring 16-bit `Pan` / `Tilt` encoders, 2D Pan/Tilt pad, `Align to Lead`, `Locate` / `Home`, **GoboLibrary** (Eos/GDTF extraction, multi-wheel selector, static gobos), and an **N-LED & CMY+CTO color picker** (additive NNLS and subtractive Neugebauer/Bradford-LMS solvers, **CIE 1931 xy** diagram, Duv tint, CCT, and **Lee / Rosco** gel swatchbooks with Delta E matching).
- **Live Views, Edit Contexts & Multi-Sequence Playback**:
  - Three `LiveView` layouts (**Compact**, **Summary+**, expandable **Table** with live color swatches), five readout modes (`Auto`, `Label`, `Ref`, `Percent`, `DMX`), Flexi channel filters (`All`, `Patched`, `Active`, `Devices`, `Selected`, `Manual`), and **`Live` / `Blind`** edit contexts with dynamic badges.
  - **`PlaybackArbitrator`** (HTP/LTP + priority stack) with dedicated **`Playbacks`** tab, configurable main sequence, native Eos-style **Cue Parts**, **Tracking / Cue-Only**, **Move In Black (MIB)** look-ahead, per-family **IFCB** delays & fade times with real-time countdowns, `Block`/`Assert` flags, timed **Sneak**, **Park / Unpark** (channels and DMX addresses), and **Channel / Address Check**.
- **Palettes, Presets, Groups, Effects & Faders**:
  - Category **Palettes** (`IP`, `FP`, `CP`, `BP`) and **Presets (`PR`)** with **Selective / By-Type / Universal** (`S`/`T`/`U`) modes, `Lock` protection, cascade references, absolute recall, `Direct Select`, `Select Live`, and a collapsible content Inspector.
  - Ordered **Groups** with rank badges (`#1`, `#2`, …), `Direct Select`, `Reverse`, `Sort`, and CLI CRUD.
  - **Effects Engine** combining **parametric effects** (10 built-in templates, 1D/2D Cairo Visualizer, 100 Hz fast mode) and **step-based effects** (GTK3 step editor, Eos chaser conversion), cue-level overrides, multi-instance playback, and decoupled **FX Master** buses (`Speed` / `Rate` / `Size`).
- **Control Surfaces, Interoperability & `olc-viz` 3D/2D**:
  - **ETC Eos-inspired LL(1) command line**, customizable keyboard shortcuts, pro **Virtual Console** (role colors, CLI mirror, colored scribble strips, `F1` overlay), and multi-page **Faders** (`Main Fader`, `Sequence`, `Preset`, `Effect`, `FX Master`) with `Fix` pinning, `Solo`/`Swop`/`Lock` flags, and magnetic center detent.
  - Native `.olc` JSON show files, binary **ETC Eos (`.esf3d` / `.esf2`)** import, **MVR (DIN SPEC 15801)** import with smart merge, **USITT ASCII** import/export, persistent **Undo History**, and workspace layout persistence.
  - Easy **MIDI** learn with motorized feedback & Mackie LCD, bidirectional **OSC** (`0.0–1.0`) with **OSCQuery**, **mDNS** discovery, and **TouchOSC** templates.
  - Companion suite: **`olc-viz`** (Rust/`wgpu` 3D HDR visualizer & Vectorworks-style 2D CAD plot editor over 60 Hz ZeroMQ, Meson `-Dviz=auto`), `olc-headless`, `olcd`, `olc-monitor`, `sacn-monitor`, and `olc-bench`.

---

## Installation

### Packages (Recommended for End Users)

| Distribution | Package |
| ------------ | ------- |
| Flatpak | [![Flathub](https://img.shields.io/flathub/v/com.github.mikacousin.olc)](https://flathub.org/apps/details/com.github.mikacousin.olc) |
| Arch Linux | [![AUR](https://img.shields.io/aur/version/olc-git)](https://aur.archlinux.org/packages/olc-git) |

### Building from Source

#### Core Dependencies

- Python >= 3.10, GTK3 >= 3.22, GObject Introspection >= 1.35.0, PyGObject >= 3.29.1, py3cairo
- `numpy`, `scipy`, `platformdirs`, `charset-normalizer`, `ifaddr`, `mido`, `python-rtmidi`, `pyserial`, `pyzmq`
- `textual` and `rich` (for `olc-monitor`)
- **Optional**: `pygdtf` (GDTF import), `zeroconf` (enhanced mDNS OSCQuery), `gtk4` + `libadwaita` (for `sacn-monitor`)

#### Ubuntu / Debian

```bash
sudo apt install meson ninja-build gobject-introspection libgirepository1.0-dev libgtk-3-dev python3-gi python3-gi-dev python3-cairo-dev python3-gi-cairo gettext python3-numpy python3-scipy python3-platformdirs python3-charset-normalizer python3-ifaddr python3-mido python3-rtmidi python3-serial python3-zmq python3-textual python3-rich
```

Optional packages:

```bash
sudo apt install gir1.2-gtk-4.0 gir1.2-adw-1 python3-zeroconf
pip install pygdtf
```

#### Build & Install

```bash
git clone https://github.com/mikacousin/olc.git
cd olc
meson setup builddir --prefix=/usr/local
sudo ninja -C builddir install
olc
```

---

## Documentation Index

- **[Table of Contents (English)](doc.en/index.md)**
- **[Sommaire (Français)](doc.fr/index.md)**

## License

Open Lighting Console is distributed under the **GNU General Public License v3.0 (GPLv3)**. See [COPYING](https://github.com/mikacousin/olc/blob/master/COPYING) for details.
