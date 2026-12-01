# ETC Eos File Format (`.esf3d` / `.esf2`)

This document exhaustively describes the internal structure of ETC Eos binary show files (`.esf3d` and `.esf2`, Eos 3.2.x and 3.3.x series), as reverse-engineered and implemented in Open Lighting Console (`src/files/eos/`).

---

## 1. Overview: the ZIP archive

An `.esf3d` (or `.esf2`) file is a **standard ZIP archive** containing the following entries:

| ZIP entry | Purpose |
| :--- | :--- |
| `version.json` | Console version JSON metadata (e.g. `{"version": "3.2.10.36"}` or `"3.3.6.60"`). |
| `showdat.dat` | Main binary show database (personalities, patch, cue lists, cues, palettes, groups, submasters, etc.). |
| `showlog.log` | Eos session text log (optional). |
| `Resources\*.png` | Custom images (e.g. Magic Sheet backgrounds). *Note: does not contain gobo PNG images.* |
| `working.a3d` | Nested ZIP archive containing the **Augment3d** 3D scene (`.glb` meshes and scene JSON files). |

---

## 2. Binary format of `showdat.dat` (wire layer)

The `showdat.dat` file is a self-describing **little-endian** binary stream with no external pointer table.

### 2.1 Header (4 bytes)

The first 4 bytes form a little-endian `uint32` identifying the format version:
- **`0x0000006b`** (`107`): observed on Eos **3.0.2.6** (legacy layout)
- **`0x00000076`** (`118`): observed on Eos **3.2.3.19** and **3.2.10.36**
- **`0x00000078`** (`120`): observed on Eos **3.3.6.60**

### 2.2 Tag stream

From byte `4` onwards, the stream is a sequence of typed elements prefixed by a **tag** byte:

| Tag | Payload size | Decoded type | Details |
| :--- | :--- | :--- | :--- |
| `0x00` | 0 bytes | `int` (`0`) / `bool` (`False`) | Compact null value. |
| `0x01` | 1 byte (`u8 ver`) | Container opening `OBJ(ver, ...)` | Pushes a new container with its version number `ver` (`0`, `1`, ...). |
| `0x02` | 0 bytes | Container closing | Pops the current container (always balanced with `0x01`). |
| `0x03` | `u16 char_count` + `char_count * 2` bytes | `str` | **UTF-16LE** encoded string (`char_count` = number of 16-bit code units). |
| `0x04` | 0 bytes | `None` / undefined | Missing value / `null`. |
| `0x05` | 4 bytes | `float` | IEEE-754 single-precision float (`<f`). |
| `0x06` | 8 bytes | `float` / `u64` | IEEE-754 double-precision float (`<d`) or 64-bit timestamp / identifier. |
| `0x08` .. `0x0f` | `size = tag - 0x07` (1 to 8 bytes) | positive `int` | Little-endian unsigned integer on `1..8` bytes. |
| `0xf1` .. `0xf8` | `size = 0xf9 - tag` (1 to 8 bytes) | negative `int` | Negative integer: `-int.from_bytes(payload, "little", signed=False)` on `1..8` bytes. |

---

## 3. Logical architecture of the root tree (`tree`)

Once decoded, the stream produces a tree of `["OBJ", ver, ...]` containers at the root (`tree`). Eos 3.0.x (header `107`) uses a compact root layout shifted earlier than Eos 3.2/3.3:

| Index (3.2 / 3.3) | Index (3.0.x, header `107`) | Content |
| :--- | :--- | :--- |
| `tree[0]`, `tree[1]` | `tree[0]` | Internal resources / images. |
| `tree[2]` | `tree[1]` | **Fixture personalities** (`Personalities`) and **Wheel** definitions (Gobo / Color / Effect Wheels). |
| `tree[3]` | `tree[2]` | **Parameter types** (`ParamTypes`: `param_id ↔ name` table). |
| `tree[4]` | *(merged)* | System, network and FPE calibration configuration. |
| `tree[5]` | `tree[3]` | **Patch** (channel → personality association, DMX address, label, 3D, gel). |
| `tree[6..]` | `tree[4..]` | Flat show objects: **Cue Lists**, **Cues**, **Palettes / Presets**, **Groups**, **Submasters**, **Macros**, **Snapshots**, **Magic Sheets**, **Curves**, **Effects**, **Show metadata**. |

Objects in `tree[6..]` are reliably discriminated by their **length**, their **`OBJ` version** and the structure of their first fields.

---

## 4. Detail of key sections

### 4.1 `tree[3]` — Parameter types (`ParamType`)

Each valid entry has the form:

```python
["OBJ", 0, name, label, category, param_id, ...]
```

The `category` field (`1 = Intensity`, `2 = Focus`, `3 = Color`, `4 = Beam`) is notably used to automatically classify palettes and presets.

Examples of standard Eos identifiers:

| `param_id` | `name` | Role |
| :--- | :--- | :--- |
| `1` | `Intens` | Intensity (dimmer) |
| `2`, `3` | `Pan`, `Tilt` | 16-bit position |
| `14`, `15`, `16` | `Cyan`, `Magenta`, `Yellow` | Subtractive CMY color mixing |
| `21` | `Shutter_Strobe` | Shutter / strobe |
| `79` | `Zoom` | Optical beam angle (in degrees) |
| `199` | `Color_Select` | Color wheel |
| `200` | `Gobo_Select` | Gobo wheel |
| `205` | `Color_Wheel_Mode` | Virtual color wheel mode parameter (`Snap`, `Cont`, `Spin`) |
| `206` | `Gobo_Index/Speed` | Gobo indexing or rotation speed |
| `279` | `Gobo_Mode` | Virtual gobo mode parameter (`Index` vs `Rot`) |

### 4.2 `tree[2]` — Fixture personalities & Wheels

#### A. Personalities

A personality in `tree[2]` is a container whose `entry[2]` (`ddef`) contains:

| Field | Content |
| :--- | :--- |
| `ddef[2]` | Unique personality **GUID** (e.g. `"22222222-..."`). |
| `ddef[5]` | Manufacturer (`str`, e.g. `"Ayrton"`, `"GLP"`). |
| `ddef[6]` | Model (`str`, e.g. `"Diablo_S_Extended_Pan_540"`). |
| `ddef[7]` | Category (`str`, e.g. `"Luminaire,LED,Yoke,Spot"`, `"Dimmer"`). |
| `ddef[10][3][3:]` | List of DMX and virtual **parameter definitions**. |
| `ddef[18]` | Human-readable display name (`str`). |
| `entry[3]` | DMX **footprint** (number of channels). |
| `entry[22][6]` | *(Optional)* **Base64**-encoded JSON containing the **spectral calibration (SPD)**: `wavelengths`, `channels` (`additive` / `subtractive`, `dmx_offset`, `spectral_power`) and `cmy_meshes`. |

#### B. Parameter definition & conditional ranges

For each parameter `item` in `ddef[10][3][3:]`:
- `inner = item[3][4]`:
  - `inner[3]`: `param_id` (`int`)
  - `inner[4]`: `home_dmx` (`int`, 0..255 or 0..65535)
  - `inner[6][2:]`: list of **conditional range blocks** (`range_blocks`)
- `item[4]` (`dmx_info`): `["OBJ", 0, count, ["OBJ", 0, coarse_offset], ["OBJ", 0, fine_offset]?]`
  - `count == 0` → **virtual parameter** (no physical DMX channel, e.g. `Gobo_Mode` `279`).
  - `count == 1` → **8-bit** channel.
  - `count >= 2` → **16-bit** channel (`coarse_offset`, `fine_offset`).

Each range block (`block`) associates:
1. A **condition** `block[2]`:
   - `["OBJ", 0, 0]`: unconditional.
   - `["OBJ", 0, 1, ["OBJ", 0, cond_param_id, ["OBJ", 0, 1, ["OBJ", 0, cond_min, cond_max]]]]`: active when `cond_param_id` is within `[cond_min, cond_max]`.
2. A list of **sub-ranges** `block[3][2:]`, each with:
   - `sr[2]`: label (`str`, e.g. `"Index"`, `"Rot"`, `"-270 to 270 D"`).
   - `sr[3]`, `sr[4]`: `dmx_min`, `dmx_max` (`int`). **Warning: `dmx_min` may be greater than `dmx_max`** (inverted range!).
   - `sr[5]`, `sr[6]`: `user_min`, `user_max` (`float`, Eos user values).
   - `sr[9]`: sub-range `home_dmx`.
   - **Discrete / point ranges**: when `user_min == user_max` or for discrete slots, evaluation must snap to `sr[9]` (or `home_dmx`) rather than take the DMX midpoint.
   - **`Shutter_Strobe` (`21`) specifics**: Eos personalities frequently use a non-zero *Home* value matching `Open` (`255`, `32`, `22`…) and labels such as `Closed`, `Open`, `Open 2..5`, `Strobe 1 to 25 Hz`, `Pulse Open +`, `Pulse Close +`, `Rnd +` or `Rnd 100%`.

**Real-world example (resolving the ASCII divergence on `Gobo_Index/Speed` `206`)**:
- If `Gobo_Mode (279)` ∈ `[0..126]` (`Index`) → `dmx = [0..32767]` for `user = [-180..+180]`.
- If `Gobo_Mode (279)` ∈ `[127..255]` (`Rot`) → `dmx = [65535..32768]` (**inverted**, `Home = 49152` = Stop) for `user = [-300..+300]`.
  - `user = -55` → `DMX 52155` (coarse `203`, CCW rotation).
  - `user = +55` → `DMX 46148` (coarse `180`, CW rotation).
  - The Eos ASCII exporter wrongly linearized `[-300..+300]` over `[0..65535]`, whereas `showdat.dat` retains the exact values and conditional rules.

#### C. Wheels and optional GDTF enrichment

`tree[2]` also contains wheels (`['OBJ', 0, wheel_guid, type_id, wheel_name, manufacturer, slot_count, slot_guid_1, ...]`).
- **What `.esf3d` provides without GDTF**: all 8/16-bit DMX offsets, *Home* values, exact conditional ranges, physical bounds and color spectral profiles.
- **What remains absent**: gobo PNG/SVG images (only internal GUIDs of Eos's local library are referenced), thumbnails and some detailed slot descriptions.
- **Optional GDTF enrichment** ([gdtf_enrich.py](file:///home/mika/Projects/OpenLightingConsole/olc/src/files/eos/gdtf_enrich.py)): when `use_gdtf_matches` is enabled (and not forced to `"eos"`), OLC non-destructively completes `gdtf_id`, `thumbnail`, the `gobo_id` / `description` / `snap_value` of matching ranges and a fallback `color_profile`, **without altering** the DMX offsets, *Home* values or conditional ranges coming from `tree[2]`.

---

### 4.3 `tree[5]` — Patch

Each patched channel entry is a list of length **73** (Eos 3.0.x), **75** (Eos 3.2) or **78** (Eos 3.3).
Template/header entries have a non-integer or `<= 0` `item[3]` and must be ignored.

| Index | Content |
| :--- | :--- |
| `item[3]` | Channel number (`int > 0`). |
| `item[4]` | Main label (`str`, or `0` if empty; possible fallback to `item[56]`). |
| `item[5]` | Personality GUID in `tree[2]`. |
| `item[6]`, `item[7]` | Linear DMX start and end address (1-based across all universes: `universe_idx = (addr - 1) // 512`, `dmx_addr = ((addr - 1) % 512) + 1`). |
| `item[13]` | Proportion in `%` (`100` by default, `0..200` converted to a `LimitCurve` / `SegmentsCurve`). |
| `item[15]` | Pan/Tilt options bitmask (`1` = Invert Pan, `2` = Invert Tilt, `4` = Swap Pan/Tilt). |
| `item[19..21]` | Optional gel string (e.g. `"L201"`). |
| `item[27]` | Curve assigned to the channel (`curve_id * 10000`, e.g. `9050000` → curve `905`). |
| `item[56]` | Secondary text (`Text 1`), used as `notes` if different from `item[4]` (or as label fallback). |
| `item[64]` | Optional `BeamAngle` in degrees (`float` within `1.0..180.0`). |
| `item[66]` | Embedded 3D transform: `["OBJ", 0, x, y, z, rx, ry, rz, ...]`. Orientation conversion to OLC: `(rz, ry, rx)`. |

---

### 4.4 Cue Lists (`len == 27`), Playback Start (`len == 8`) and Cues (`len == 31`)

#### A. Cue Lists (`len == 27`) and start records (`len == 8`)

| Index | Content |
| :--- | :--- |
| `item[2]` (`len == 27`) | Numeric Cue List identifier (`int >= 1`, e.g. `1`, `2`, `3`). |
| `item[4]` (`len == 27`) | Cue List label (`str`, or `0` / `None` if unnamed). |
| `item[2]` (`len == 8`) | Playback start cue record: `item[2][2] / 10000.0` = start cue number, `item[2][3]` = target `cl_id`. |

#### B. Cues (`len == 30` or `31`)

| Index | Content |
| :--- | :--- |
| `item[2]` | Header `["OBJ", 1, cue_num * 10000, label, ...]`. The cue number is `item[2][2] / 10000.0`. |
| `item[8]` | Cue notes / comments (`str`). |
| `item[11]`, `item[12]` | Cue flags: `Block`, `IntBlock` and `Assert`. |
| `item[19]` | Transition times: `["OBJ", 0, 5, up_obj, down_obj, focus_obj, color_obj, beam_obj]`. Each `*_obj` contains `["OBJ", 0, time_ms, delay_ms, delay_flag, time_flag]` (`flag is None` = explicit, `0` = inherited from `up`). |
| `item[20][3]` | **Parent Cue List identifier** (`None` → routed without collision to the appropriate cue list, otherwise integer `1`, `2`, `3`, ...). Essential to avoid merging or duplicating cues across Cue Lists. |
| `item[21]` | **Actions & Follow / Hang**: `["OBJ", 0, enabled, act_1, ...]` where each action `act` has `act[5]` (`1` = Follow/Hang with delay `act[3]` ms, `3` = Execute Macro/Snapshot with target in `act[11][2]` — ignored for Hang/Follow). |
| `item[22]` | Per-channel data with **channel cloning**: `["OBJ", 0, count, ch_1, 0, ch_params_1, clone_cnt_1, clone_1_a, ..., ch_2, 0, ch_params_2, ...]`. The **Part** number (`> 1`) is carried in `val_obj[2][4]`. |
| `item[23]` | **Per-channel effect starts and stops**: `eff_id > 0` starts the effect on the channel (order preserved); `eff_id == 0` indicates an **explicit stop** on that channel (effects still active on other channels keep tracking). |
| `item[24]` | **Per-channel discrete times**: same cloned-block structure as `item[22]` with individual times (`t_obj[2][2]` in ms) and delays (`t_obj[3][2]` in ms) per channel/parameter. |
| `item[25]` | **Part cues**: `["OBJ", 0, part_count, 1, part_1_obj, 2, part_2_obj, ...]`, where each `part_k_obj[8]` contains the time block `["OBJ", 0, 5, up, dn, foc, col, bm]` of Part `k`. |
| `item[26]` | **Active effect scale modifiers**: `["OBJ", 0, count, eff_id * 10000, ["OBJ", 0, size_pct, rate_pct, ...], ...]` allowing an effect's size and rate to vary during tracking without restarting it. |

#### C. Mixed channel parameter grammar (`ch_params_obj`)

In `item[22]` (Cues) as in `item[6]` (Palettes), a channel's parameters use an alternation of **complex** and **flat** entries, terminated by a channel footer `["OBJ", 1, ch, 0, 0]`:
1. **Complex entry**: `param_id, val_obj` where `val_obj` is a list and the Eos user value is found in `v_node` at `val_obj[2][10]` (cues) or `val_obj[2][2]` (palettes), with the scalar value at `v_node[2]`.
2. **Palette / preset references in `v_node`**:
   - `v_node[4]` (`ref_kind`): `3` = Palette, `4` = Preset.
   - `v_node[7]`: `["OBJ", 0, num * 10000, cat_id, None]` where `cat_id` is `1 = IP`, `2 = FP`, `3 = CP`, `4 = BP`.
3. **Next flat block**: `flat_count`, then `flat_count` pairs `(param_id, scalar_value)` (often used for virtual parameters such as `279: 191`).
4. **Sequential tracking**: per-Cue-List cue evaluation keeps the current state of virtual parameters (e.g. `Gobo_Mode = 279`) and active effects from one cue to the next.

---

### 4.5 Groups, Palettes / Presets, Curves, Submasters and Metadata

| Object | Signature | Main fields |
| :--- | :--- | :--- |
| **Group** | `len == 4`, `item[2]` list | `num = item[2][2] / 10000.0`, `label = item[2][3]`, channels in `item[3][6:]`. |
| **Curve** | `len == 5` | Numeric identifier, label and `(x, y)` point table of the response curve. |
| **Palette / Preset** | `len == 10` (3.2/3.3: `item[5]`, `item[6]`, `item[7]`) or `len == 9` (3.0.x: `item[4]`, `item[5]`, `item[6]`) | `num = hdr[2] / 10000.0`, `label = hdr[3]`, per-channel levels and cloning in `ch_block` (same format as `cue[22]`, `v_node` at `val_obj[2][2]`), and **By-Type** channels in `bt_block`. |
| **Submaster** | `len == 21` | Header `[2]` (`num`, `label`), static levels in `item[16]`, optional embedded effect in `item[17]` (channels) + `item[18]` (`eff_num * 10000`, `size`/`rate` in `%`) mapped to `FaderType.EFFECT`, and multi-width controls in `item[19][19]` (`ctrl_k[2]` = `1` Rate / `2` Size, `ctrl_k[6..7]` = `min_pct..max_pct`). |
| **FaderConfig** | `len in (37, 39)`, `item[2] == 30` | Summary of the first 30 pages (`item[3..32]`, 10 slots `['OBJ', 1, target_id, target_type]`) + full `$FaderDef` table in `item[-1]` (triplets `(idx, meta, target)` from index `10`, `fader_num = meta[2][2] + 1`, width in `meta[19][19][3]`, `target[2]` = `2` Submaster / `7` CueList / `30` GrandMaster → `FaderType.MAIN`, supporting pages `1..100`). |
| **Show metadata** | `len == 11`, `item[0] == "OBJ"`, `item[1] == 1` | `item[5]` = show title, `item[6]` = creation date, `item[7]` = modification date. |

---

### 4.6 Effects (`len == 27`)

Each effect is a record of length **27** whose `item[2]` is `["OBJ", 1, eff_num * 10000, label, ...]` and `item[24][11]` is a list (Macros of length 27 do not have `item[24][11]`):

| Field | Content |
| :--- | :--- |
| `item[3]` | `grouping` (number of groups / parts). |
| `item[4]` | `trail` (percentage `0..100`, converted to `duty_cycle`). |
| `item[6]`, `item[7]` | `entry_mode` and `exit_mode` (`0` = immediate, `1` = fade_by_size, `2` = fade_by_rate, `3` = fade_by_size_and_rate). |
| `item[24][2]` | Internal mode (`1` = Absolute, `2` = StepBased when no palette reference is present; otherwise `\|\|ch` in the label). |
| `item[24][11]` | Definition: `scale` at `[3]`, `pcount` at `[5]`, `param_ids` at `[6 : 6 + pcount]`, and `curve_obj` at `[6 + pcount]`. |
| `item[26]` | Effect commands (`1562` in `item[26][4:]` indicates `direction = "random"`). |
| `curve_obj[4]` | Curve dimension (`1` = 1D Linear, `2` = 2D Pan/Tilt, `3` = 3D Color). |
| `curve_obj[8]` | Cycle duration `cycle_ms` (in milliseconds) for `Linear`, `Focus` and `Color` effects. |
| `curve_obj[10]` | Step table `steps_tbl` (`step_count = steps_tbl[2]`, entries `st` from index `10`) or 1D/2D waveform points `["OBJ", 0, 3, vx, vy, vz, dt_ms, ...]` (**wire pitfall**: `None` on `vx`/`vy` encodes `-1.0`). |

In each step `st` of `steps_tbl` (`0 < step_count <= 16`):
- `st[3]`: numeric level (`float` or `%`).
- `st[6]`, `st[8]`: step time (`s_ms`) and dwell (`d_ms`) in milliseconds.
- `st[7]` (`ref_kind`) and `st[16]` (`["OBJ", 0, num * 10000, cat_id, None]`): reference to a palette (`ref_kind == 3`, `cat_id` `1=IP, 2=FP, 3=CP, 4=BP`) or a preset (`ref_kind == 4`, `PR`).
- **Parameter inference without `param_ids`**: some palette-based `Absolute` effects (e.g. alternating `BP 1` / `BP 2`) have `pcount == 0` (`param_ids == []`). The target parameter (e.g. `zoom`) is then deduced from the `device_values` of the referenced palettes (after palettes are fully populated).

---

## 5. Nested archive `working.a3d` (Augment3d)

`working.a3d` is a ZIP containing:
- `Scene/Scene.json`: root node of the scene tree (`name`, `tree.children`, `color`, `layer`).
- `Scene/Material Library.json`: material folder hierarchy (`type: 28`, e.g. `Stock`, `Colors`, `Miscellaneous`); the effective PBR material properties are stored in `resource_database.json` (`base_color`, `metallic`, `smoothness`, `emissive`, `opacity`, `transparent`, `specular`, `channels`).
- `Scene/Library.json`, `Scene/Scene Folder.json`, `Scene/Primitive.json`, `Scene/Procedural Primitive.json`, `Scene/FPE Calibration Point.json`.
- `Resources/*.glb`: 3D set geometries in **binary glTF 2.0** format (**Y-up** frame, converted to **Z-up** via `(x, y, z) -> (x, -z, y)` then transformed by `world` `{pos, quat, scale}`). The `model_uid` and `material_uids` references are resolved through `resource_database.json` (falling back to the `.glb`'s `pbrMetallicRoughness` and `TEXCOORD_0`), and procedural primitives without a `.glb` use `local_bounds` (`center`, `size`). A horizontal `Ground` object at `Z ≈ 0` is converted to a `StageConfig` (`width`, `depth`, `color`), while any rotated `Ground` panels remain in `scenery`.
- `Scene/Patch.json`: list of objects whose `obj.console_data` gives the channel number and `obj.local.pos` (`{x, y, z}`) / `obj.local.eulers` (`{x, y, z}`) give the 3D placement (used as a fallback if `tree[5][66]` is absent).

---

## 6. Implementation in Open Lighting Console

- `showdat.dat` binary codec: [wire.py](file:///home/mika/Projects/OpenLightingConsole/olc/src/files/eos/wire.py)
- Personality extraction and conditional evaluation: [personality.py](file:///home/mika/Projects/OpenLightingConsole/olc/src/files/eos/personality.py)
- Color profiles calibrated from Base64 SPD blobs: [spectral.py](file:///home/mika/Projects/OpenLightingConsole/olc/src/files/eos/spectral.py)
- Optional GDTF enrichment: [gdtf_enrich.py](file:///home/mika/Projects/OpenLightingConsole/olc/src/files/eos/gdtf_enrich.py)
- Shared Eos effect conversion (ASCII / `.esf3d`): [eos_effects.py](file:///home/mika/Projects/OpenLightingConsole/olc/src/files/ascii/eos_effects.py)
- 3D fallback and Augment3d set extraction (`working.a3d` / `.glb`): [a3d.py](file:///home/mika/Projects/OpenLightingConsole/olc/src/files/eos/a3d.py)
- Full `Esf3dParser` importer: [parser.py](file:///home/mika/Projects/OpenLightingConsole/olc/src/files/eos/parser.py)
- Unit and integration tests (anonymized data in `test/data/`): [test_eos_esf3d_wire.py](file:///home/mika/Projects/OpenLightingConsole/olc/test/test_eos_esf3d_wire.py), [test_eos_esf3d_import.py](file:///home/mika/Projects/OpenLightingConsole/olc/test/test_eos_esf3d_import.py)
