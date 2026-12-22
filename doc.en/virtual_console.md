[Français](../doc.fr/virtual_console.md) | [← Table of Contents](index.md)

# 18. Virtual Console

The **Virtual Console** (`Shift+Ctrl+C`) provides a pro-ergonomic control surface synchronized live with console state, fader banks, OSC, and MIDI:

![Virtual Console](../pictures/virtual_console.png)

## Title Bar & CLI Mirror

- **`Live` / `Blind` & `BLACKOUT`**: switch edit context directly from the header or trigger a global blackout (`Shift+Ctrl+B`).
- **Command Line Mirror (`Live >` / `Blind >`)**: echoes the live syntax-highlighted command line inside the Virtual Console.
- **Keyboard icon (amber when active)**: pins keyboard shortcut labels directly on every Virtual Console key (also shown temporarily while holding **`F1`**).
- **`MIDI`**: toggles interactive **MIDI Learn** mode. Click any virtual fader, button, or rotary control, then move the corresponding hardware control on your MIDI surface to bind it.

## Sections (Color-Coded by Role)

1. **Multi-Page Fader Bank** (left):
   - **10 motorized-ready faders** with **colored scribble strips** (`Main Fader`, `Sequence`, `Preset`, `Effect`, `FX Master`), live level/BPM readout, magnetic center detent (`Shift` bypass), `Flash` / `GO` button, and a **3-button contextual strip** (`Back`, `Pause`, `Release` / effect shortcuts) plus **`Page+` / `Page-`**.
   - *(Note: the dedicated Grand Master fader was removed because `Main Fader` can be assigned to any fader slot with `Fix` pinning.)*
2. **Playback & Independents** (center-left):
   - **6 Independent controls** (3 amber-ring rotary encoders + 3 buttons).
   - **Dual manual `A` / `B` crossfaders** (blue fade-in, red fade-out) and main transport (`Prev Cue`, `Next Cue`, `Pause`, `Go Back`, **`Go`**).
3. **Cue & System, Keypad, Level/Nav & Attributes/Palettes** (right):
   - Grouped into color-coded pro sections (`CUE & SYSTEM`, `KEYPAD & INTENSITY`, `LEVEL & NAV` with directional cross & level wheel, `ATTRIBUTES & PALETTES`) including `Part`, `Seq`, `Inde`, `Label`, `Assert`, `Release`, `Stop`, `LiveView` toggles, and `IP`/`FP`/`CP`/`BP`/`Preset` keys.

---

*Previous: [17. Independents](independents.md) — Next: [19. Undo History →](history.md)*
