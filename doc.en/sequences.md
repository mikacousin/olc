[Français](../doc.fr/sequences.md) | [← Table of Contents](index.md)

# 12. Sequences, Tracking & MIB (`Sequences`)

The **Sequences** tab (`Ctrl+T`) edits `1 Main Playback` as well as auxiliary sequences assignable to faders:

![Sequences tab](../pictures/sequences.png)

## Playback Modes (`Tracking` & `MIB`)

Two toggle buttons at the top configure the active sequence:

- **`Mode: Tracking` / `Mode: Cue-Only`**:
  - **Tracking** preserves channel values and running effects downstream across subsequent cues until explicitly changed, blocked (`Block`), or brought to zero.
  - **Cue-Only** isolates edits strictly to the edited cue without propagating downstream.
- **`MIB: ON` / `MIB: OFF` (*Move In Black*)**:
  - Look-ahead automation pre-positions intelligent fixture parameters (Pan/Tilt, Color, Beam) **while intensity is at 0 %** ahead of their next active cue, preventing visible transitions during fade-in.

## Layout

1. **Sequence list** (top): sorted by ascending number (`Seq` and `Name`, e.g. `1 Main Playback`, `2`, `11`, …) with inline renaming.
2. **`ChannelsView` grid** (middle): previews and allows direct editing of channels in the selected step (with `P`-badges for Cue Parts).
3. **Steps / Cues table** (bottom): lists every step and collapsible **Cue Part** row in the sequence, with **real-time IFCB crossfade countdowns**.

### Step Table Columns

| Column | Meaning |
| ------ | ------- |
| `Step` / `Cue` / `Text` | Step index, cue number (supports decimals), cue parts, and description / cue notes |
| `Wait` | Automatic follow/wait delay (if configured) |
| `Delay Out` / `Out` | Fade-out delay and duration |
| `Delay In` / `In` | Fade-in delay and duration |
| `Pos` / `Color` / `Beam` | Per-family IFCB delays and transition times (inherits general time when empty) |
| `Flags` | `B` (**Block**) and `A` (**Assert**) cue flags |
| `Channel Time` | Count of per-channel timing overrides; **double-click** to open the visual Cue Parts & per-channel timing editor |
| `FX` | Effect state: **amber** (`FX <n>` started here), **cyan** (`FX <n> (T)` tracked downstream), **red** (`Stop FX`), `*` for cue overrides |

---

*Previous: [11. Cues](cues.md) — Next: [13. Multi-Sequence Playback (`Playbacks`) →](playbacks.md)*
