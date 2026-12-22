[Français](../doc.fr/faders.md) | [← Table of Contents](index.md)

# 14. Multi-Page Faders (`Faders`)

The **Faders** tab (`Shift+Ctrl+F`) configures banks of **10 faders per page**, mirrored across Virtual Console, MIDI, and OSC:

![Faders tab](../pictures/faders.png)

## Multi-Page Navigation

The top bar navigates between pages (page count and *Skip empty fader pages* behavior are configurable in **Preferences → General**):

- **`Page -` / `Page +`**: step backward or forward one page.
- **`Page <n> / <total>` spinbox**: jump directly to any page number.

## Fader Slot Configuration

Each slot presents:

- **`Fader <N>` header + `Fix` toggle button**: enabling **`Fix`** pins that fader slot identically across **all fader pages** (ideal for keeping `Main Fader`, key washes, or global effects permanently on hand).
- **Type Selector**:
  - *(empty)*: unassigned slot.
  - **`Preset`**: plays back a stored `Preset` (HTP intensity + attributes).
  - **`Sequence`**: assigns an auxiliary cue sequence (e.g. `2 : Mains`, `11 : Lat`).
  - **`Effect`**: drives an effect live with **`Mode: Size`**, **`Mode: Rate`**, or **`Mode: Size+Rate`** and channel scope controls.
  - **`FX Master`**: decoupled global **`Speed`**, **`Rate`**, or **`Size`** master bus for effects.
  - **`Main Fader`**: acts as grand master output dimmer (assignable on any fader slot).
- **Content Selector**: picks the target `Preset`, `Sequence`, `Effect`, or `FX Master`.
- **Protection & Behavior Flags** (popover & badges): **`Solo`**, **`Swop Protect`**, **`Inhibitive`**, **`Exclude Record`**, **`Exempt Grand Master`**, and **`Lock`**.
- **Magnetic Center Detent & Contextual Strip**: centered faders (e.g. `Rate` / `FX Master`) snap gently to their 50% detent with visual highlight (hold **`Shift`** to bypass). In the Virtual Console, each fader includes a colored scribble strip and 3 contextual strip buttons (`Back`, `Pause`, `GO` / `Release` for sequences, or reset/multiplier shortcuts for effects).

---

*Previous: [13. Multi-Sequence Playback (`Playbacks`)](playbacks.md) — Next: [15. Dimmer Curves (Curves) →](curves.md)*
