//! Spectral Power Distribution (SPD) decoder for ETC Eos personality blobs.

use olc_devices::{ChannelType, CieXyY, EmitterProfile, FixtureColorProfile};
use serde_json::Value;

use crate::eos_wire::EosValue;

fn decode_base64_standard(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut buf = [0u8; 4];
    let mut n = 0usize;
    let mut pad = 0usize;

    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            buf[n] = 0;
            n += 1;
            pad += 1;
        } else {
            let val = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            if pad > 0 {
                return None;
            }
            buf[n] = val;
            n += 1;
        }
        if n == 4 {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            if pad < 2 {
                out.push((buf[1] << 4) | (buf[2] >> 2));
            }
            if pad < 1 {
                out.push((buf[2] << 6) | buf[3]);
            }
            n = 0;
            pad = 0;
        }
    }
    if n != 0 {
        return None;
    }
    Some(out)
}

/// Decode optional Base64 SPD JSON from an Eos personality's `fields[20][4]` (Python `entry[22][6]`).
pub fn decode_eos_spd_blob(pers_fields: &[EosValue]) -> Option<Value> {
    let container = match pers_fields.get(20)? {
        EosValue::Obj { fields, .. } => fields,
        _ => return None,
    };
    let b64 = match container.get(4)? {
        EosValue::Str(s) if !s.is_empty() => s.as_str(),
        _ => return None,
    };
    let raw = decode_base64_standard(b64)?;
    let val: Value = serde_json::from_slice(&raw).ok()?;
    val.is_object().then_some(val)
}

fn channel_name_to_type(name: &str) -> Option<ChannelType> {
    match name.trim().to_ascii_lowercase().as_str() {
        "red" | "r" => Some(ChannelType::Red),
        "green" | "g" => Some(ChannelType::Green),
        "blue" | "b" => Some(ChannelType::Blue),
        "white" | "w" | "warm white" | "cool white" => Some(ChannelType::White),
        "amber" | "a" => Some(ChannelType::Amber),
        "lime" | "l" => Some(ChannelType::Lime),
        "cyan" | "c" => Some(ChannelType::Cyan),
        "indigo" | "i" => Some(ChannelType::Indigo),
        "magenta" | "m" => Some(ChannelType::Magenta),
        "yellow" | "y" => Some(ChannelType::Yellow),
        _ => None,
    }
}

fn pick_full_spectrum(ch: &Value) -> Option<&Value> {
    let spectra = ch.get("spectra")?.as_array()?;
    let mut best: Option<(&Value, f64)> = None;
    for s in spectra {
        if !s.is_object() {
            continue;
        }
        let dist = s
            .get("intensity")
            .and_then(Value::as_f64)
            .map_or(f64::MAX, |v| (v - 1.0).abs());
        if best.is_none_or(|(_, d)| dist < d) {
            best = Some((s, dist));
        }
    }
    best.map(|(s, _)| s)
}

fn extract_xyz(spec: &Value) -> Option<[f64; 3]> {
    let arr = spec.get("tristimulus_xyz")?.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    let x = arr[0].as_f64()?.max(0.0);
    let y = arr[1].as_f64()?.max(0.0);
    let z = arr[2].as_f64()?.max(0.0);
    (x + y + z > 0.0).then_some([x, y, z])
}

/// Build a [`FixtureColorProfile`] from decoded Eos SPD JSON.
pub fn build_color_profile_from_eos_spd(
    _fixture_name: &str,
    spd: &Value,
) -> Option<FixtureColorProfile> {
    let channels = spd.get("channels")?.as_array()?;
    let mut raw_emitters: Vec<(ChannelType, String, [f64; 3])> = Vec::new();
    let mut ref_y = 0.0_f64;

    for ch in channels {
        let name = ch.get("name").and_then(Value::as_str).unwrap_or("");
        let Some(ctype) = channel_name_to_type(name) else {
            continue;
        };
        let Some(spec) = pick_full_spectrum(ch) else {
            continue;
        };
        let Some(xyz) = extract_xyz(spec) else {
            continue;
        };
        ref_y = ref_y.max(xyz[1]);
        raw_emitters.push((ctype, name.to_string(), xyz));
    }

    if raw_emitters.is_empty() {
        return None;
    }

    let mut emitters = Vec::with_capacity(raw_emitters.len());
    for (channel_type, _name, [x, y, z]) in raw_emitters {
        let total = x + y + z;
        let (xy, relative_lumen) = if total <= 1e-12 {
            (
                CieXyY {
                    x: 0.3127,
                    y: 0.3290,
                    big_y: 0.0,
                },
                0.0,
            )
        } else {
            let y_rel = if ref_y > 1e-12 {
                (y / ref_y).clamp(0.0, 1.0)
            } else {
                1.0
            };
            (
                CieXyY {
                    x: (x / total) as f32,
                    y: (y / total) as f32,
                    big_y: (y_rel * 100.0) as f32,
                },
                y_rel as f32,
            )
        };
        emitters.push(EmitterProfile {
            channel_type,
            xy,
            relative_lumen,
        });
    }

    Some(FixtureColorProfile { emitters })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_eos_spd_base64_to_color_profile() {
        let spd_json = serde_json::json!({
            "channels": [
                {
                    "name": "Red",
                    "spectra": [{ "intensity": 1.0, "tristimulus_xyz": [40.0, 20.0, 1.0] }]
                },
                {
                    "name": "Green",
                    "spectra": [{ "intensity": 1.0, "tristimulus_xyz": [20.0, 60.0, 10.0] }]
                },
                {
                    "name": "Blue",
                    "spectra": [{ "intensity": 1.0, "tristimulus_xyz": [15.0, 5.0, 80.0] }]
                }
            ]
        })
        .to_string();
        // Standard base64 encode helper for test
        let b64 = {
            const TBL: &[u8; 64] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let bytes = spd_json.as_bytes();
            let mut s = String::new();
            for chunk in bytes.chunks(3) {
                let b0 = chunk[0];
                let b1 = *chunk.get(1).unwrap_or(&0);
                let b2 = *chunk.get(2).unwrap_or(&0);
                s.push(TBL[(b0 >> 2) as usize] as char);
                s.push(TBL[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
                s.push(if chunk.len() > 1 {
                    TBL[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char
                } else {
                    '='
                });
                s.push(if chunk.len() > 2 {
                    TBL[(b2 & 0x3f) as usize] as char
                } else {
                    '='
                });
            }
            s
        };
        let mut container = vec![EosValue::Null; 5];
        container[4] = EosValue::Str(b64);
        let mut pers_fields = vec![EosValue::Null; 21];
        pers_fields[20] = EosValue::Obj {
            version: 1,
            fields: container,
        };

        let decoded = decode_eos_spd_blob(&pers_fields).expect("decode spd");
        let profile = build_color_profile_from_eos_spd("Test LED", &decoded).expect("profile");
        assert_eq!(profile.emitters.len(), 3);
        assert_eq!(profile.emitters[0].channel_type, ChannelType::Red);
        assert_eq!(profile.emitters[1].channel_type, ChannelType::Green);
        assert_eq!(profile.emitters[2].channel_type, ChannelType::Blue);
    }
}
