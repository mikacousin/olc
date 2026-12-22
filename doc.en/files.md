[Français](../doc.fr/files.md) | [← Table of Contents](index.md)

# 4. Files, Formats & Import/Export

The **File** submenu (from the header application menu) manages show persistence and cross-console interchange:

- **New**: resets the current lightshow (prompting if unsaved changes exist).
- **Open (`Ctrl+O`)**: opens an existing show file.
- **Save (`Ctrl+S`)** / **Save As (`Shift+Ctrl+S`)**: writes the show in native `.olc` format.
- **Import (`Shift+Ctrl+O`)** / **Export ASCII**: imports native `.olc`, **USITT ASCII**, **ETC Eos `.esf3d` / `.esf2`**, or **MVR (DIN SPEC 15801)** files, and exports USITT ASCII shows.

## Native `.olc` Format

`.olc` files store the entire console state losslessly in structured **JSON**:

- **Patch & Universes**: dimmers, intelligent devices, **Multipatch (`PatchPart`)**, custom user fixture definitions, gels, 3D coordinates/rigging/draperies/scenery/AV, and dimmer curve assignments.
- **Libraries & Construction**: ordered groups, category palettes (`Intensity`, `Focus`, `Color`, `Beam` with `S`/`T`/`U` modes & `Lock`), `Presets`, `GoboLibrary`, dimmer curves (`Limit`, `Segments`, `Interpolate`), parametric and step-based effects.
- **Playback**: sequences, steps, cues, **Cue Parts**, palette & effect references in cues, IFCB family timings (`Pos`, `Color`, `Beam`), per-channel timings (`Channel Time`), `Tracking / Cue-Only` state, and `MIB` flag.
- **Control Surfaces & Workspace**: multi-page fader assignments (including `Fix` page pins & protection flags), independents, MIDI learn mappings, open tabs, pane splits, and divider positions.

## Native Binary ETC Eos Import (`.esf3d` / `.esf2`)

Direct import of binary ETC Eos showfiles:
- Extracts patch, 3D coordinates, beam angles, gels, GDTF auto-matching, and custom gobo resources (`GoboLibrary`).
- Imports palettes, cues, **Cue Parts**, `Block`/`Assert` flags, cue notes, curves, submasters/faders, effects (including step-based chasers), and Augment3d 3D scenery & draperies.

## MVR Import (DIN SPEC 15801)

Imports **My Virtual Rig (`.mvr`)** files for 2D/3D stage workflows:
- Unified **Patch** selector (`Replace`, `Merge`, `Ignore`): **Smart Merge** matches existing fixtures by UUID, channel, or DMX address (including multipatch parts) while preserving existing patch and cues.
- Automatically detects and imports 3D scenery, lighting pipes/trusses/ladders, draperies, stage decks, A/V objects (LED walls, screens, speakers), focus points, and tracks **placed / unplaced** fixture states.

## USITT ASCII Import & Export (with ETC Eos Extensions)

USITT ASCII import and export provide interoperability with theater consoles and support **ETC Eos extensions**:

- Channels, dimmer levels, and basic cue timings.
- Fixture personalities (`eos_devices`), palettes, and presets.
- Curves, submasters/faders, cue parts, per-family IFCB timings, and effect records (`eos_effects`).

---

*Previous: [3. Command Line (CLI)](commandline.md) — Next: [5. Patch & DMX Outputs →](patch.md)*
