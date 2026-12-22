[Français](../doc.fr/playbacks.md) | [← Table of Contents](index.md)

# 13. Multi-Sequence Playback (`Playbacks`)

Open Lighting Console supports running multiple cue lists simultaneously through the **`PlaybackArbitrator`** and the dedicated **`Playbacks`** tab:

![Playbacks tab](../pictures/playbacks.png)

## `PlaybackArbitrator` (HTP / LTP & Priority Stack)

Every sequence in the show is arbitrated cleanly in real time by `PlaybackArbitrator`:

- **Intensity (HTP)** : Highest Takes Precedence across all active sequences, submasters, and faders.
- **Non-intensity parameters (LTP)** : Latest Takes Precedence combined with a configurable **priority stack** per sequence.
- **Live owner tracking** : `LiveView` tracks which sequence or fader currently owns each channel's active value.
- **Progressive release fades** : Releasing an auxiliary sequence smoothly fades its owned channels back to the underlying state over a configurable release time.

## The `Playbacks` Tab

The **`Playbacks`** tab gives an overview of all sequences and their live execution state:

- **`+ New Sequence`** : Creates a new auxiliary sequence (also available via CLI `RECORD SEQ <n>`).
- **`Active Only`** : Filters the list to currently running sequences.
- **`Set as Main`** : Designates any sequence as the **Main Playback** controlled by the main `Go` / `Go Back` / `Pause` transport and the CLI.
- **Table columns** : `Seq`, `Role` (`MAIN`, `P1-F2` fader assignment), `Name`, `Cue -> Next`, `State` (`ACTIVE`, `IDLE`), `Progress`, `Fader`, `Priority`, and `Channels`.
- **Transport bar** : `Go`, `Go Back`, `Pause`, `Assert`, and `Release` buttons operate directly on the selected sequence.

## Per-Sequence Options & Faders

- Each sequence can be assigned to one or more **Faders** (`Sequence` fader type) with contextual `Back`, `Pause`, and `GO` / `Release` strip buttons in the Virtual Console.
- CLI commands allow creating, renaming, asserting, and releasing sequences directly: `LABEL SEQ 2 "Mains"`, `SEQ 2 ASSERT`, `SEQ 2 RELEASE`, `SEQ 2 STOP`.

---

*Previous: [12. Sequences, Tracking & MIB](sequences.md) — Next: [14. Multi-Page Faders →](faders.md)*
