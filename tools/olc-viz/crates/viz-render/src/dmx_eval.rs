//! Real-time evaluation of fixture optical parameters from DMX frames.

use viz_core::{
    DmxChannel, DmxFrame, Fixture, FixtureShape, FixtureType, Orientation, Patch, Shutters,
    gels::resolve_gel_stack, photometric_gain,
};

use crate::math::{forward_pan_tilt, normalize3, sub3};

/// State of an engaged gobo wheel on a fixture.
#[derive(Debug, Clone, Default)]
pub struct GoboWheelState {
    pub gobo_id: String,
    pub slot_index: usize,
    pub rot_rad: f32,
}

/// An engaged beam-splitting prism: the beam is replicated `facets` times on a ring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrismState {
    /// Number of replicated beams (2..=8).
    pub facets: u8,
    /// Angular distance (degrees) between the optical axis and each replicated beam.
    pub radius_deg: f32,
    /// Rotation of the ring around the optical axis, in radians.
    pub rot_rad: f32,
}

/// Resolved optical state of a fixture for a render frame.
#[derive(Debug, Clone)]
pub struct ResolvedFixture {
    pub id: String,
    pub channel_id: Option<u32>,
    pub name: String,
    pub shape: FixtureShape,
    pub physical_scale: (f32, f32),
    pub fog_output: f32,
    pub luminous_flux: f32,
    pub photometric_gain: f32,
    pub fixture_type: FixtureType,
    pub gdtf: Option<String>,
    pub position: [f32; 3],
    pub focus_point: [f32; 3],
    pub orientation: Orientation,
    pub direction: [f32; 3],
    pub pan_deg: f32,
    pub tilt_deg: f32,
    pub intensity: f32,
    /// HDR flash multiplier (`1.0` normal, up to `1.85` during sharp strobe pulses).
    pub strobe_boost: f32,
    pub color: [f32; 3],
    pub beam_angle_deg: f32,
    /// Pre-iris zoom gate angle in degrees (gobo and framing shutters live at this focal plane).
    pub gate_angle_deg: f32,
    /// Inner-to-outer cone half-angle ratio (`0.32` sharp default, down to `0.03` for heavy frost).
    pub beam_inner_ratio: f32,
    /// Parabolic beamlight central dark spot `(hole_radius, hole_depth)` in `[0.0, 1.0]`.
    pub center_hole: [f32; 2],
    pub beam_ratio: f32,
    pub beam_rotation_deg: f32,
    pub shutters: Shutters,
    pub soft_shutters: bool,
    pub shutter_softness: f32,
    pub gobos: [GoboWheelState; 2],
    pub gobo_blur_lod: f32,
    /// Engaged prism (`None` when out of the beam or absent).
    pub prism: Option<PrismState>,
}

fn read_channel_norm<'a>(
    channels: impl Iterator<Item = &'a DmxChannel>,
    get_universe: &impl Fn(u16) -> Option<DmxFrame>,
) -> Option<(f32, Option<(f32, f32)>)> {
    let mut coarse: Option<(u8, Option<(f32, f32)>)> = None;
    let mut fine: Option<u8> = None;
    for ch in channels {
        let Some(frame) = get_universe(ch.universe) else {
            continue;
        };
        let idx = ch.address.saturating_sub(1) as usize;
        if idx >= frame.len() {
            continue;
        }
        let val = frame[idx];
        if ch.fine && !ch.ultra_fine {
            fine = Some(val);
        } else if !ch.fine && !ch.ultra_fine {
            let bounds = match (ch.physical_min, ch.physical_max) {
                (Some(mn), Some(mx)) => Some((mn, mx)),
                _ => None,
            };
            coarse = Some((val, bounds));
        }
    }
    let (c, bounds) = coarse?;
    let norm = match fine {
        Some(f) => (((c as u16) << 8) | (f as u16)) as f32 / 65535.0,
        None => c as f32 / 255.0,
    };
    Some((norm, bounds))
}

fn by_type<'a>(fixture: &'a Fixture, kind: &'a str) -> impl Iterator<Item = &'a DmxChannel> {
    fixture
        .channels
        .iter()
        .filter(move |c| c.channel_type == kind)
}

/// Raw 8-bit DMX value of the coarse part of a channel.
fn read_channel_dmx<'a>(
    channels: impl Iterator<Item = &'a DmxChannel>,
    get_universe: &impl Fn(u16) -> Option<DmxFrame>,
) -> Option<(u8, &'a DmxChannel)> {
    let mut out = None;
    for ch in channels {
        if ch.fine || ch.ultra_fine {
            continue;
        }
        let Some(frame) = get_universe(ch.universe) else {
            continue;
        };
        if let Some(&v) = frame.get(ch.address.saturating_sub(1) as usize) {
            out = Some((v, ch));
        }
    }
    out
}

fn range_at(ch: &DmxChannel, dmx: u8) -> Option<&viz_core::ChannelRange> {
    ch.ranges.iter().find(|r| dmx >= r.min && dmx <= r.max)
}

/// Smallest iris aperture (fraction of the open diameter) the renderer will draw.
const IRIS_MIN_OPEN: f32 = 0.05;

/// Iris aperture as a fraction of the fully-open diameter, in `[IRIS_MIN_OPEN, 1.0]`.
///
/// Direction: when the channel exposes named ranges and the range starting at DMX 0 is
/// labelled "open", 0 means open (inverted scale). Otherwise the highest DMX value is
/// the widest aperture (GDTF `Iris` physical value: larger diameter = more open).
fn iris_open_fraction<'a>(
    channels: impl Iterator<Item = &'a DmxChannel>,
    get_universe: &impl Fn(u16) -> Option<DmxFrame>,
) -> Option<f32> {
    let (dmx, ch) = read_channel_dmx(channels, get_universe)?;
    let (norm, _) = read_channel_norm(std::iter::once(ch), get_universe)?;
    let zero_is_open = ch
        .ranges
        .iter()
        .any(|r| r.min == 0 && r.label.to_ascii_lowercase().contains("open"));
    let mut frac = if zero_is_open { 1.0 - norm } else { norm };
    // A named "Open" range always means fully open, whatever the scale.
    if range_at(ch, dmx).is_some_and(|r| r.label.to_ascii_lowercase().contains("open")) {
        frac = 1.0;
    }
    Some(frac.clamp(IRIS_MIN_OPEN, 1.0))
}

/// Narrow a beam angle by an iris aperture (`frac` of the open diameter).
fn apply_iris(beam_angle_deg: f32, frac: f32) -> f32 {
    let half = (beam_angle_deg * 0.5).to_radians();
    (2.0 * (half.tan() * frac.clamp(IRIS_MIN_OPEN, 1.0)).atan())
        .to_degrees()
        .clamp(2.0, 120.0)
}

/// Resolve the prism state: engaged when the active range is not "open"/"out"
/// (or, without named ranges, when the DMX value is above ~2 %).
fn resolve_prism<'a>(
    channels: impl Iterator<Item = &'a DmxChannel>,
    get_universe: &impl Fn(u16) -> Option<DmxFrame>,
    beam_angle_deg: f32,
) -> Option<PrismState> {
    for ch in channels {
        if ch.fine || ch.ultra_fine {
            continue;
        }
        let Some((dmx, _)) = read_channel_dmx(std::iter::once(ch), get_universe) else {
            continue;
        };
        let mut facets = 3u8;
        let engaged = match range_at(ch, dmx) {
            Some(r) => {
                let l = r.label.to_ascii_lowercase();
                let out = l.trim().is_empty()
                    || ["open", "out", "off", "no prism", "none"]
                        .iter()
                        .any(|k| l.contains(k));
                if let Some(n) = l
                    .split(|c: char| !c.is_ascii_digit())
                    .find_map(|t| t.parse::<u8>().ok())
                {
                    if (2..=8).contains(&n) {
                        facets = n;
                    }
                }
                !out
            }
            None => dmx > 5,
        };
        if engaged {
            return Some(PrismState {
                facets,
                radius_deg: (beam_angle_deg * 0.5).max(3.0),
                rot_rad: 0.0,
            });
        }
    }
    None
}

fn is_gobo_rot_channel(ch: &DmxChannel) -> bool {
    if ch.channel_type == "gobo_rotation" {
        return true;
    }
    let low = ch.label.to_ascii_lowercase();
    let has_rot_kw =
        low.contains("index") || low.contains("spin") || low.contains("rot") || low.contains("pos");
    if ch.channel_type == "gobo_wheel" {
        return has_rot_kw;
    }
    if ch.channel_type == "generic" {
        return low.contains("gobo") && has_rot_kw;
    }
    false
}

fn is_gobo_select_channel(ch: &DmxChannel) -> bool {
    if ch.fine || ch.ultra_fine || is_gobo_rot_channel(ch) {
        return false;
    }
    if ch.channel_type == "gobo_wheel" {
        return true;
    }
    if ch.channel_type == "generic" {
        let low = ch.label.to_ascii_lowercase();
        return low == "gobo_select_2"
            || low == "gobo_select_3"
            || low == "gobo2"
            || low == "gobo3"
            || low.starts_with("gobo_select");
    }
    false
}

fn extract_wheel_number(label: &str) -> Option<u8> {
    let low = label.to_ascii_lowercase();
    for (num, pats) in [
        (1u8, &["gobo1", "gobo_1", "gobo 1", "_1", " 1"][..]),
        (2u8, &["gobo2", "gobo_2", "gobo 2", "_2", " 2"][..]),
        (3u8, &["gobo3", "gobo_3", "gobo 3", "_3", " 3"][..]),
    ] {
        if pats.iter().any(|p| low.contains(p)) {
            return Some(num);
        }
    }
    None
}

const MAX_GOBO_ROT_RAD_PER_SEC: f32 = 8.0;
const STOP_DEADZONE: f32 = 0.03;
const DEFAULT_STROBE_MIN_HZ: f32 = 1.0;
const DEFAULT_STROBE_MAX_HZ: f32 = 18.0;
const STROBE_DUTY_CYCLE: f32 = 0.25;

/// Widen the visual duty cycle smoothly above 12 Hz so fast strobes (15–25 Hz)
/// remain at least ~1 frame wide at 60 Hz instead of aliasing / dropping flashes.
fn visual_strobe_duty(freq_hz: f32) -> f32 {
    let hi = ((freq_hz - 12.0) / 14.0).clamp(0.0, 1.0);
    STROBE_DUTY_CYCLE + hi * 0.25
}

fn resolve_freq_hz(
    t: f32,
    r_min: Option<f32>,
    r_max: Option<f32>,
    ch_min: Option<f32>,
    ch_max: Option<f32>,
) -> f32 {
    let valid_pair = |mn: Option<f32>, mx: Option<f32>| -> Option<(f32, f32)> {
        let (lo, hi) = (mn?, mx?);
        if (lo - 0.0).abs() < 1e-4 && (hi - 1.0).abs() < 1e-4 {
            return None;
        }
        if (lo - hi).abs() <= 1e-4 {
            return None;
        }
        Some((lo, hi))
    };
    let (lo, hi) = valid_pair(r_min, r_max)
        .or_else(|| valid_pair(ch_min, ch_max))
        .unwrap_or((DEFAULT_STROBE_MIN_HZ, DEFAULT_STROBE_MAX_HZ));
    let u = t.clamp(0.0, 1.0);
    let freq = if lo > 0.0 && hi > lo {
        // Real fixture strobe timers decrement the flash period linearly (T_max -> T_min),
        // giving fine slow/mid control and a steep ramp near the top of the DMX range.
        let t_max = 1.0 / lo;
        let t_min = 1.0 / hi;
        let period = t_max - u * (t_max - t_min);
        1.0 / period.max(1e-3)
    } else {
        lo + u * (hi - lo)
    };
    freq.clamp(0.25, 30.0)
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

type StrobeDuration = (f32, Option<(f32, f32)>, bool);

fn read_strobe_duration(
    f: &Fixture,
    get_universe: &impl Fn(u16) -> Option<DmxFrame>,
) -> Option<StrobeDuration> {
    let ch = f.channels.iter().find(|c| {
        if c.fine || c.ultra_fine {
            return false;
        }
        if c.channel_type.eq_ignore_ascii_case("strobe_duration") {
            return true;
        }
        let low = c.label.to_ascii_lowercase();
        low.contains("duration") && (low.contains("strobe") || low.contains("flash"))
    })?;
    let frame = get_universe(ch.universe)?;
    let idx = ch.address.saturating_sub(1) as usize;
    if idx >= frame.len() {
        return None;
    }
    let val = frame[idx];
    let u = val as f32 / 255.0;
    let is_blinder = val >= 248;
    let bounds = match (ch.physical_min, ch.physical_max) {
        (Some(mn), Some(mx)) if mx > mn => Some((mn, mx)),
        _ => None,
    };
    Some((u, bounds, is_blinder))
}

fn effective_strobe_duty(
    f: &Fixture,
    freq_hz: f32,
    get_universe: &impl Fn(u16) -> Option<DmxFrame>,
) -> (f32, bool) {
    if let Some((u, bounds, is_blinder)) = read_strobe_duration(f, get_universe) {
        if is_blinder {
            return (1.0, true);
        }
        let duty = if let Some((mn, mx)) = bounds {
            if mx <= 2.5 {
                let dur_s = (mn + u * (mx - mn)).max(0.004);
                (dur_s * freq_hz.max(0.1)).clamp(0.05, 0.96)
            } else {
                (0.06 + u * 0.88).clamp(0.05, 0.96)
            }
        } else {
            (0.06 + u * 0.88).clamp(0.05, 0.96)
        };
        return (duty, false);
    }
    (visual_strobe_duty(freq_hz), false)
}

fn eval_strobe_sample(
    t: f32,
    freq_hz: f32,
    duty: f32,
    phase_offset: f32,
    with_afterglow: bool,
) -> f32 {
    let phase = (t.max(0.0) * freq_hz + phase_offset).fract();
    if phase < duty {
        1.0
    } else if with_afterglow {
        let age_sec = (phase - duty) / freq_hz.max(0.1);
        let decay = (-age_sec / 0.012).exp();
        if decay < 0.04 { 0.0 } else { decay }
    } else {
        0.0
    }
}

fn integrate_strobe_envelope(
    time_sec: f32,
    dt_sec: f32,
    freq_hz: f32,
    duty: f32,
    phase_offset: f32,
) -> (f32, f32) {
    if duty >= 0.98 {
        return (1.0, 1.0);
    }
    let boost_peak = 1.0 + (1.0 - (duty / 0.45).clamp(0.0, 1.0)) * 0.75;
    if dt_sec <= 1e-5 {
        let v = eval_strobe_sample(time_sec, freq_hz, duty, phase_offset, false);
        return (v, if v > 0.05 { boost_peak } else { 1.0 });
    }
    let t0 = (time_sec - dt_sec).max(0.0);
    let mut sum = 0.0f32;
    let mut peak = 0.0f32;
    for i in 0..4 {
        let ts = t0 + ((i as f32 + 0.5) / 4.0) * dt_sec;
        let s = eval_strobe_sample(ts, freq_hz, duty, phase_offset, true);
        sum += s;
        peak = peak.max(s);
    }
    let val = (0.65 * (sum * 0.25) + 0.35 * peak).clamp(0.0, 1.0);
    let boost = if val > 0.02 { boost_peak } else { 1.0 };
    (val, boost)
}

fn eval_random_scintillation(
    time_sec: f32,
    dt_sec: f32,
    freq_hz: f32,
    fixture_seed: u64,
) -> (f32, f32) {
    let f = freq_hz.max(0.2);
    let pulse_dur = (0.22 / f).clamp(0.008, 0.045);
    let eval_at = |t: f32| -> f32 {
        let tc = t.max(0.0);
        let k_cur = (tc * f).floor() as i64;
        let mut best = 0.0f32;
        for k in (k_cur - 1)..=k_cur {
            if k < 0 {
                continue;
            }
            let h = splitmix64((k as u64) ^ fixture_seed.wrapping_mul(0x9E37_79B9));
            if (h & 0xFF) >= 92 {
                continue;
            }
            let jitter = 0.08 + (((h >> 8) & 0xFF) as f32 / 255.0) * 0.80;
            let t_fire = (k as f32 + jitter) / f;
            if tc >= t_fire {
                let age = tc - t_fire;
                if age <= pulse_dur {
                    best = 1.0;
                } else {
                    let decay = (-(age - pulse_dur) / 0.012).exp();
                    if decay >= 0.04 {
                        best = best.max(decay);
                    }
                }
            }
        }
        best
    };

    if dt_sec <= 1e-5 {
        let v = eval_at(time_sec);
        return (v, if v > 0.05 { 1.80 } else { 1.0 });
    }
    let t0 = (time_sec - dt_sec).max(0.0);
    let mut sum = 0.0f32;
    let mut peak = 0.0f32;
    for i in 0..4 {
        let ts = t0 + ((i as f32 + 0.5) / 4.0) * dt_sec;
        let s = eval_at(ts);
        sum += s;
        peak = peak.max(s);
    }
    let val = (0.60 * (sum * 0.25) + 0.40 * peak).clamp(0.0, 1.0);
    (val, if val > 0.02 { 1.80 } else { 1.0 })
}

fn eval_shutter_strobe(
    f: &Fixture,
    time_sec: f32,
    dt_sec: f32,
    get_universe: &impl Fn(u16) -> Option<DmxFrame>,
) -> (f32, f32) {
    let Some(ch) = by_type(f, "strobe").find(|c| !c.fine && !c.ultra_fine) else {
        return (1.0, 1.0);
    };
    let Some(frame) = get_universe(ch.universe) else {
        return (1.0, 1.0);
    };
    let idx = ch.address.saturating_sub(1) as usize;
    if idx >= frame.len() {
        return (1.0, 1.0);
    }
    let dmx_val = frame[idx];
    let fixture_seed = ((f.channel.unwrap_or(0) as u64) << 16) ^ (ch.address as u64);

    if !ch.ranges.is_empty() {
        if let Some(r) = ch
            .ranges
            .iter()
            .find(|r| dmx_val >= r.min && dmx_val <= r.max)
        {
            let low = r.label.to_ascii_lowercase();
            let t = if r.max > r.min {
                (dmx_val - r.min) as f32 / (r.max - r.min) as f32
            } else {
                0.5
            };

            if low.contains("rand") || low.contains("rnd") || low.contains("spark") {
                let freq = resolve_freq_hz(t, r.physical_min, r.physical_max, None, None);
                return eval_random_scintillation(time_sec, dt_sec, freq, fixture_seed);
            }

            if low.contains("pulse") || low.contains("ramp") {
                let freq = resolve_freq_hz(t, r.physical_min, r.physical_max, None, None);
                let phase = (time_sec.max(0.0) * freq).fract();
                if low.contains("close") {
                    return (1.0 - phase, 1.0);
                }
                if low.contains("open") {
                    return (phase, 1.0);
                }
                return (1.0 - (phase * 2.0 - 1.0).abs(), 1.0);
            }

            if (low.contains("close") || low.contains("blackout") || low == "off")
                && !low.contains("open")
            {
                return (0.0, 1.0);
            }

            if low.contains("strobe")
                || low.contains("flash")
                || low.contains("hz")
                || low.contains("burst")
            {
                let freq = resolve_freq_hz(t, r.physical_min, r.physical_max, None, None);
                let (duty, is_blinder) = effective_strobe_duty(f, freq, get_universe);
                if is_blinder {
                    return (1.0, 1.0);
                }
                let phase_off = if low.contains("sync") || freq <= 10.5 {
                    0.0
                } else {
                    ((splitmix64(fixture_seed) & 0xFF) as f32 / 255.0) * 0.18
                };
                return integrate_strobe_envelope(time_sec, dt_sec, freq, duty, phase_off);
            }

            return (1.0, 1.0);
        }
    }

    if dmx_val == 0 || ch.default_value == Some(dmx_val) || ch.default_value.unwrap_or(0) > 0 {
        return (1.0, 1.0);
    }
    let t = dmx_val as f32 / 255.0;
    let freq = resolve_freq_hz(t, None, None, ch.physical_min, ch.physical_max);
    let (duty, is_blinder) = effective_strobe_duty(f, freq, get_universe);
    if is_blinder {
        return (1.0, 1.0);
    }
    integrate_strobe_envelope(time_sec, dt_sec, freq, duty, 0.0)
}

#[derive(Debug, Clone, Copy)]
enum WheelRotation {
    /// Fixed angular index in radians.
    Index(f32),
    /// Continuous angular velocity in rad/s (0.0 = stopped, holds current angle).
    SpinRadPerSec(f32),
}

/// Tracks integrated gobo wheel angles across frames so changing rotation speed
/// during a cue fade accelerates/decelerates smoothly instead of jumping by `t * dω/dt`.
#[derive(Debug, Clone, Copy, Default)]
struct FixtureIntensityState {
    prev_raw: f32,
    filtered: f32,
    transient_boost: f32,
}

#[derive(Debug, Default)]
pub struct GoboPhaseTracker {
    last_time_sec: Option<f32>,
    angles: std::collections::HashMap<(String, u8), f32>,
    intensity_state: std::collections::HashMap<String, FixtureIntensityState>,
}

impl GoboPhaseTracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn begin_frame(&mut self, time_sec: f32) -> f32 {
        let dt = match self.last_time_sec {
            Some(prev) if time_sec >= prev => (time_sec - prev).clamp(0.0, 0.25),
            _ => 0.0,
        };
        self.last_time_sec = Some(time_sec);
        dt
    }

    fn step(&mut self, fixture_id: &str, wheel_num: u8, rot: WheelRotation, dt: f32) -> f32 {
        let key = (fixture_id.to_string(), wheel_num);
        match rot {
            WheelRotation::Index(rad) => {
                self.angles.insert(key, rad);
                rad
            }
            WheelRotation::SpinRadPerSec(omega) => {
                let entry = self.angles.entry(key).or_insert(0.0);
                if omega.abs() > 1e-6 {
                    *entry = (*entry + dt * omega).rem_euclid(std::f32::consts::TAU);
                }
                *entry
            }
        }
    }

    fn update_intensity(
        &mut self,
        fixture_id: &str,
        raw_intensity: f32,
        dt: f32,
        is_halogen: bool,
    ) -> (f32, f32) {
        let raw = raw_intensity.clamp(0.0, 1.0);
        if dt <= 1e-5 {
            let st = FixtureIntensityState {
                prev_raw: raw,
                filtered: raw,
                transient_boost: 1.0,
            };
            self.intensity_state.insert(fixture_id.to_string(), st);
            return (raw, 1.0);
        }
        let st = self
            .intensity_state
            .entry(fixture_id.to_string())
            .or_insert(FixtureIntensityState {
                prev_raw: raw,
                filtered: raw,
                transient_boost: 1.0,
            });
        if is_halogen {
            let tau = if raw >= st.filtered { 0.025 } else { 0.060 };
            let alpha = 1.0 - (-dt / tau).exp();
            st.filtered += (raw - st.filtered) * alpha;
            if raw < 0.002 && st.filtered < 0.01 {
                st.filtered = 0.0;
            }
            st.transient_boost = 1.0;
        } else {
            if raw >= st.filtered {
                st.filtered = raw;
            } else {
                let alpha = 1.0 - (-dt / 0.012).exp();
                st.filtered += (raw - st.filtered) * alpha;
                if raw < 0.002 && st.filtered < 0.02 {
                    st.filtered = 0.0;
                }
            }
            if dt <= 0.08 && raw - st.prev_raw > 0.50 {
                st.transient_boost = 1.55;
            } else {
                let b_alpha = 1.0 - (-dt / 0.025).exp();
                st.transient_boost += (1.0 - st.transient_boost) * b_alpha;
                if st.transient_boost < 1.001 {
                    st.transient_boost = 1.0;
                }
            }
        }
        st.prev_raw = raw;
        (st.filtered.clamp(0.0, 1.0), st.transient_boost.max(1.0))
    }
}

fn eval_bipolar_spin_omega(norm: f32, lo: f32, hi: f32) -> f32 {
    let mid = (lo + hi) * 0.5;
    let half = ((hi - lo) * 0.5).max(1e-4);
    let rel = ((norm - mid) / half).clamp(-1.0, 1.0);
    let mag = rel.abs();
    if mag < STOP_DEADZONE {
        0.0
    } else {
        let smooth = (mag - STOP_DEADZONE) / (1.0 - STOP_DEADZONE);
        rel.signum() * smooth * MAX_GOBO_ROT_RAD_PER_SEC
    }
}

fn eval_wheel_rotation_cmd(
    f: &Fixture,
    wheel_num: u8,
    get_universe: &impl Fn(u16) -> Option<DmxFrame>,
) -> WheelRotation {
    let mut matched_coarse: Option<&DmxChannel> = None;
    let mut matched_fine: Option<&DmxChannel> = None;
    for c in &f.channels {
        if !is_gobo_rot_channel(c) {
            continue;
        }
        let ch_wheel = extract_wheel_number(&c.label);
        let matches = ch_wheel == Some(wheel_num) || (wheel_num == 1 && ch_wheel.is_none());
        if !matches {
            continue;
        }
        if !c.fine && !c.ultra_fine && matched_coarse.is_none() {
            matched_coarse = Some(c);
        } else if c.fine && !c.ultra_fine && matched_fine.is_none() {
            matched_fine = Some(c);
        }
    }
    let iter = matched_coarse.into_iter().chain(matched_fine);
    let Some((norm, _)) = read_channel_norm(iter, get_universe) else {
        return WheelRotation::Index(0.0);
    };

    if let Some(coarse) = matched_coarse {
        if !coarse.ranges.is_empty() {
            let dmx = (norm * 255.0).round().clamp(0.0, 255.0) as u8;
            if let Some(r) = coarse.ranges.iter().find(|r| dmx >= r.min && dmx <= r.max) {
                let low = r.label.to_ascii_lowercase();
                let lo = r.min as f32 / 255.0;
                let hi = r.max as f32 / 255.0;
                let span = (hi - lo).max(1e-4);
                if low.contains("stop") || low.contains("no rot") {
                    return WheelRotation::SpinRadPerSec(0.0);
                }
                if (low.contains("index") || low.contains("pos"))
                    && !low.contains("rot")
                    && !low.contains("spin")
                    && !low.contains("cw")
                {
                    return WheelRotation::Index(
                        ((norm - lo) / span).clamp(0.0, 1.0) * std::f32::consts::TAU,
                    );
                }
                if low.contains("ccw") || low.contains("counter") {
                    return WheelRotation::SpinRadPerSec(
                        ((norm - lo) / span).clamp(0.0, 1.0) * MAX_GOBO_ROT_RAD_PER_SEC,
                    );
                }
                if low.contains("cw") {
                    return WheelRotation::SpinRadPerSec(
                        -((hi - norm) / span).clamp(0.0, 1.0) * MAX_GOBO_ROT_RAD_PER_SEC,
                    );
                }
                if low.contains("rot") || low.contains("spin") {
                    return WheelRotation::SpinRadPerSec(eval_bipolar_spin_omega(norm, lo, hi));
                }
            }
        }
    }

    if norm >= 0.5 {
        WheelRotation::SpinRadPerSec(eval_bipolar_spin_omega(norm, 0.5, 1.0))
    } else {
        WheelRotation::Index((norm / 0.5) * std::f32::consts::TAU)
    }
}

fn resolve_wheel_angle(
    f: &Fixture,
    wheel_num: u8,
    time_sec: f32,
    dt: f32,
    tracker: Option<&mut GoboPhaseTracker>,
    get_universe: &impl Fn(u16) -> Option<DmxFrame>,
) -> f32 {
    let cmd = eval_wheel_rotation_cmd(f, wheel_num, get_universe);
    if let Some(tr) = tracker {
        tr.step(&f.id, wheel_num, cmd, dt)
    } else {
        match cmd {
            WheelRotation::Index(rad) => rad,
            WheelRotation::SpinRadPerSec(omega) => time_sec * omega,
        }
    }
}

fn is_slot_open(gobo_id: &str, slot_index: usize) -> bool {
    if gobo_id.is_empty() || gobo_id.eq_ignore_ascii_case("builtin:open") {
        return true;
    }
    !gobo_id.contains(':') && crate::gobo::resolve_builtin_index(gobo_id, slot_index) == 0
}

/// Evaluate all patched fixtures using the latest received DMX frames (stateless).
pub fn evaluate_fixtures(
    patch: &Patch,
    time_sec: f32,
    get_universe: impl Fn(u16) -> Option<DmxFrame>,
) -> Vec<ResolvedFixture> {
    evaluate_fixtures_with_state(patch, time_sec, None, get_universe)
}

/// Evaluate all patched fixtures with stateful incremental gobo phase integration.
pub fn evaluate_fixtures_with_state(
    patch: &Patch,
    time_sec: f32,
    mut tracker: Option<&mut GoboPhaseTracker>,
    get_universe: impl Fn(u16) -> Option<DmxFrame>,
) -> Vec<ResolvedFixture> {
    let dt = tracker
        .as_deref_mut()
        .map_or(0.0, |tr| tr.begin_frame(time_sec));
    patch
        .fixtures
        .iter()
        .filter(|f| f.placed)
        .map(|f| evaluate_one(f, time_sec, dt, tracker.as_deref_mut(), &get_universe))
        .collect()
}

fn evaluate_one(
    f: &Fixture,
    time_sec: f32,
    dt: f32,
    mut tracker: Option<&mut GoboPhaseTracker>,
    get_universe: &impl Fn(u16) -> Option<DmxFrame>,
) -> ResolvedFixture {
    // 1. Intensity (supports multi-output dimmers: max of intensity channels)
    let mut intensity = 0.0f32;
    let mut has_intensity = false;
    let mut max_intensity = 0.0f32;
    for ch in by_type(f, "intensity") {
        if !ch.fine && !ch.ultra_fine {
            if let Some(frame) = get_universe(ch.universe) {
                let idx = ch.address.saturating_sub(1) as usize;
                if idx < frame.len() {
                    has_intensity = true;
                    max_intensity = max_intensity.max(frame[idx] as f32 / 255.0);
                }
            }
        }
    }
    if let Some((norm, _)) = read_channel_norm(by_type(f, "intensity"), get_universe) {
        has_intensity = true;
        intensity = norm.max(max_intensity);
    } else if has_intensity {
        intensity = max_intensity;
    } else if f.channels.is_empty() {
        if let Some(addr) = f.address {
            if let Some(frame) = get_universe(addr.universe) {
                let idx = addr.channel.saturating_sub(1) as usize;
                if idx < frame.len() {
                    intensity = frame[idx] as f32 / 255.0;
                    has_intensity = true;
                }
            }
        }
    }

    // 2. Couleur (RGB / White / Amber / CMY)
    let r = read_channel_norm(by_type(f, "red"), get_universe).map(|(v, _)| v);
    let g = read_channel_norm(by_type(f, "green"), get_universe).map(|(v, _)| v);
    let b = read_channel_norm(by_type(f, "blue"), get_universe).map(|(v, _)| v);
    let w = read_channel_norm(by_type(f, "white"), get_universe).map(|(v, _)| v);
    let a = read_channel_norm(by_type(f, "amber"), get_universe).map(|(v, _)| v);
    let c = read_channel_norm(by_type(f, "cyan"), get_universe).map(|(v, _)| v);
    let m = read_channel_norm(by_type(f, "magenta"), get_universe).map(|(v, _)| v);
    let y = read_channel_norm(by_type(f, "yellow"), get_universe).map(|(v, _)| v);

    let has_rgb = r.is_some() || g.is_some() || b.is_some() || w.is_some() || a.is_some();
    let has_cmy = c.is_some() || m.is_some() || y.is_some();
    let gel_stack = resolve_gel_stack(&f.gel);

    let mut color = if has_rgb {
        let wv = w.unwrap_or(0.0);
        let av = a.unwrap_or(0.0);
        [
            (r.unwrap_or(0.0) + wv + av).min(1.0),
            (g.unwrap_or(0.0) + wv + av * 0.6).min(1.0),
            (b.unwrap_or(0.0) + wv).min(1.0),
        ]
    } else if has_cmy {
        [
            1.0 - c.unwrap_or(0.0),
            1.0 - m.unwrap_or(0.0),
            1.0 - y.unwrap_or(0.0),
        ]
    } else if !f.gel_color.is_empty() {
        crate::math::parse_hex_color(&f.gel_color)
    } else if let Some(rgb) = gel_stack.color_rgb {
        [
            rgb[0] as f32 / 255.0,
            rgb[1] as f32 / 255.0,
            rgb[2] as f32 / 255.0,
        ]
    } else {
        // Warm tungsten halogen white for dimmer without gel/color
        [1.0, 0.95, 0.85]
    };

    if !has_intensity && (has_rgb || has_cmy) {
        intensity = 1.0;
    }
    let (strobe_mul, mut strobe_boost) = eval_shutter_strobe(f, time_sec, dt, get_universe);
    intensity *= strobe_mul;
    let is_halogen = f.fixture_type == FixtureType::Dimmer && !has_rgb && !has_cmy;
    if let Some(tr) = tracker.as_deref_mut() {
        let (vis_int, trans_boost) = tr.update_intensity(&f.id, intensity, dt, is_halogen);
        intensity = vis_int;
        strobe_boost = strobe_boost.max(trans_boost);
        if is_halogen && intensity > 0.01 && intensity < 0.85 {
            color[1] *= 0.78 + 0.22 * intensity;
            color[2] *= 0.55 + 0.45 * intensity;
        }
    }

    // 3. Pan / Tilt et direction
    let pos = [f.position.x, f.position.y, f.position.z];
    let focus = [f.focus_point.x, f.focus_point.y, f.focus_point.z];

    let pan_res = read_channel_norm(by_type(f, "pan"), get_universe);
    let tilt_res = read_channel_norm(by_type(f, "tilt"), get_universe);

    let (pan_deg, tilt_deg, direction) = if pan_res.is_some() || tilt_res.is_some() {
        let pan = match pan_res {
            Some((norm, bounds)) => {
                let (mn, mx) = bounds.unwrap_or((-270.0, 270.0));
                mn + norm * (mx - mn)
            }
            None => 0.0,
        };
        let tilt = match tilt_res {
            Some((norm, bounds)) => {
                let (mn, mx) = bounds.unwrap_or((-135.0, 135.0));
                mn + norm * (mx - mn)
            }
            None => 0.0,
        };
        (pan, tilt, forward_pan_tilt(f.orientation, pan, tilt))
    } else {
        let mut dir = normalize3(sub3(focus, pos));
        if dir == [0.0, 0.0, 0.0] {
            dir = [0.0, 0.0, -1.0];
        }
        (0.0, 0.0, dir)
    };

    // 4. Zoom
    let beam_angle_deg = match read_channel_norm(by_type(f, "zoom"), get_universe) {
        Some((norm, Some((mn, mx)))) => (mn + norm * (mx - mn)).clamp(2.0, 120.0),
        _ => f.beam_angle.clamp(2.0, 120.0),
    };

    // 4b. Iris: narrows the cone (sharp edge kept); the photometric gain keeps the pre-iris angle
    // so the peak intensity stays constant while the delivered flux drops with the aperture.
    let zoomed_angle_deg = beam_angle_deg;
    let mut beam_angle_deg = match iris_open_fraction(by_type(f, "iris"), get_universe) {
        Some(frac) => apply_iris(beam_angle_deg, frac),
        None => {
            if f.static_iris < 99.9 {
                apply_iris(beam_angle_deg, (f.static_iris / 100.0).clamp(0.05, 1.0))
            } else {
                beam_angle_deg
            }
        }
    };
    if f.has_accessory("top_hat") || f.has_accessory("eggcrate") {
        beam_angle_deg = (beam_angle_deg * 0.94).max(2.0);
    }
    let iris_delta_deg = (zoomed_angle_deg - beam_angle_deg).max(0.0);

    // 5. Active gobos (up to 2 simultaneous DMX wheels or static_gobo on fixed fixture)
    let mut gobos: [GoboWheelState; 2] = Default::default();
    let mut engaged_count = 0usize;
    let mut seq_idx = 0u8;
    for gobo_ch in f.channels.iter().filter(|c| is_gobo_select_channel(c)) {
        seq_idx = seq_idx.saturating_add(1);
        let wheel_num = extract_wheel_number(&gobo_ch.label).unwrap_or(seq_idx);
        if let Some(frame) = get_universe(gobo_ch.universe) {
            let idx = gobo_ch.address.saturating_sub(1) as usize;
            if idx < frame.len() {
                let dmx_val = frame[idx];
                if let Some((slot_idx, range)) = gobo_ch
                    .ranges
                    .iter()
                    .enumerate()
                    .find(|(_, r)| dmx_val >= r.min && dmx_val <= r.max)
                {
                    let gid = if range.gobo_id.is_empty() {
                        range.label.clone()
                    } else {
                        range.gobo_id.clone()
                    };
                    if !is_slot_open(&gid, slot_idx) && engaged_count < 2 {
                        let rot_rad = resolve_wheel_angle(
                            f,
                            wheel_num,
                            time_sec,
                            dt,
                            tracker.as_deref_mut(),
                            get_universe,
                        );
                        gobos[engaged_count] = GoboWheelState {
                            gobo_id: gid,
                            slot_index: slot_idx,
                            rot_rad,
                        };
                        engaged_count += 1;
                    }
                }
            }
        }
    }
    if engaged_count == 0 {
        let mut rot0 = resolve_wheel_angle(f, 1, time_sec, dt, tracker, get_universe);
        if !f.static_gobo.is_empty() {
            rot0 += f.static_gobo_rotation.to_radians();
        }
        gobos[0] = GoboWheelState {
            gobo_id: f.static_gobo.clone(),
            slot_index: 0,
            rot_rad: rot0,
        };
    }

    // 6. Flou optique (Frost + Focus defocus) -> niveau mipmap [0.0..4.0]
    let frost_blur =
        read_channel_norm(by_type(f, "frost"), get_universe).map_or(0.0, |(n, _)| n * 3.5);
    let focus_blur = read_channel_norm(by_type(f, "focus"), get_universe)
        .map_or(0.0, |(n, _)| (n - 0.5).abs() * 2.0 * 1.8);
    let shape = f.shape();
    let profile_soft = if shape == FixtureShape::Profile {
        f.beam_softness.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let gobo_blur_lod = (frost_blur + focus_blur + profile_soft * 2.8).clamp(0.0, 4.0);

    // 7. Atmospheric machines (Fogger / Hazer): DMX channel 1 drives 3D stage fog, never emits light
    let is_atmo = f.is_atmospheric();
    let fog_output = if is_atmo {
        f.channels
            .first()
            .and_then(|ch| {
                let frame = get_universe(ch.universe)?;
                let idx = ch.address.saturating_sub(1) as usize;
                frame.get(idx).map(|&v| v as f32 / 255.0)
            })
            .unwrap_or(0.0)
    } else {
        0.0
    };
    let intensity = if is_atmo { 0.0 } else { intensity };
    let luminous_flux = f.effective_luminous_flux();
    let [hole_r, mut hole_d] = f.parabolic_center_hole(beam_angle_deg);
    let base_inner_ratio = if shape == FixtureShape::Profile {
        0.32 * (1.0 - 0.78 * profile_soft)
    } else {
        0.32
    };
    let (beam_angle_deg, beam_inner_ratio, gobo_blur_lod, beam_ratio) =
        if let Some(diff) = gel_stack.diffusion {
            hole_d *= (1.0 - 0.75 * diff.softness).clamp(0.15, 1.0);
            (
                (beam_angle_deg + diff.spread_deg).clamp(2.0, 120.0),
                (base_inner_ratio * (1.0 - 0.88 * diff.softness)).clamp(0.03, 0.48),
                (gobo_blur_lod + diff.gobo_blur).min(4.0),
                f.beam_ratio.max(diff.anisotropic).clamp(1.0, 4.0),
            )
        } else {
            (
                beam_angle_deg,
                base_inner_ratio,
                gobo_blur_lod,
                f.beam_ratio.clamp(1.0, 4.0),
            )
        };
    let gel_trans = gel_stack.combined_transmission_y();
    let iris_gain_angle = (beam_angle_deg + iris_delta_deg).clamp(2.0, 120.0);
    let gain = photometric_gain(luminous_flux, iris_gain_angle, gel_trans);
    let prism = resolve_prism(by_type(f, "prism"), get_universe, beam_angle_deg);

    let soft_shutters = shape != FixtureShape::Profile && f.has_accessory("barndoor");
    let shutter_softness = if soft_shutters {
        1.0
    } else if shape == FixtureShape::Profile {
        profile_soft
    } else {
        0.0
    };
    let effective_shutters = if shape == FixtureShape::Profile || soft_shutters {
        f.shutters
    } else {
        Shutters::default()
    };

    ResolvedFixture {
        id: f.id.clone(),
        channel_id: f.channel,
        name: f.name.clone(),
        shape: f.shape(),
        physical_scale: f.physical_scale(),
        fog_output,
        luminous_flux,
        photometric_gain: gain,
        fixture_type: f.fixture_type,
        gdtf: f.gdtf.clone(),
        position: pos,
        focus_point: focus,
        orientation: f.orientation,
        direction,
        pan_deg,
        tilt_deg,
        intensity: intensity.clamp(0.0, 1.0),
        strobe_boost,
        color,
        beam_angle_deg,
        gate_angle_deg: zoomed_angle_deg,
        beam_inner_ratio,
        center_hole: [hole_r, hole_d],
        beam_ratio,
        beam_rotation_deg: f.beam_rotation,
        shutters: effective_shutters,
        soft_shutters,
        shutter_softness,
        gobos,
        gobo_blur_lod,
        prism,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use viz_core::{DMX_CHANNELS, DmxAddress, Stage, Vec3};

    #[test]
    fn evaluates_moving_head_rgb_and_zoom() {
        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
            fixtures: vec![Fixture {
                id: "olc:1".into(),
                channel: Some(1),
                unit: None,
                name: "Spot 1".into(),
                model: String::new(),
                fixture_type: FixtureType::MovingHead,
                gdtf: None,
                mode: None,
                address: Some(DmxAddress {
                    universe: 1,
                    channel: 1,
                }),
                footprint: Some(7),
                position: Vec3::new(0.0, 0.0, 4.0),
                focus_point: Vec3::ZERO,
                focus_point_uid: String::new(),
                orientation: Orientation::default(),
                beam_angle: 25.0,
                beam_angle_min: None,
                beam_angle_max: None,
                luminous_flux: None,
                beam_ratio: 1.0,
                beam_rotation: 0.0,
                shutters: Default::default(),
                static_gobo: String::new(),
                static_gobo_rotation: 0.0,
                static_iris: 100.0,
                beam_softness: 0.0,
                accessories: Vec::new(),
                gel: String::new(),
                gel_color: String::new(),
                channels: vec![
                    DmxChannel {
                        channel_type: "intensity".into(),
                        universe: 1,
                        address: 1,
                        ..Default::default()
                    },
                    DmxChannel {
                        channel_type: "red".into(),
                        universe: 1,
                        address: 2,
                        ..Default::default()
                    },
                    DmxChannel {
                        channel_type: "pan".into(),
                        universe: 1,
                        address: 3,
                        physical_min: Some(-270.0),
                        physical_max: Some(270.0),
                        ..Default::default()
                    },
                    DmxChannel {
                        channel_type: "tilt".into(),
                        universe: 1,
                        address: 4,
                        physical_min: Some(-135.0),
                        physical_max: Some(135.0),
                        ..Default::default()
                    },
                    DmxChannel {
                        channel_type: "zoom".into(),
                        universe: 1,
                        address: 5,
                        physical_min: Some(10.0),
                        physical_max: Some(50.0),
                        ..Default::default()
                    },
                    DmxChannel {
                        channel_type: "generic".into(),
                        label: "gobo_index/speed".into(),
                        universe: 1,
                        address: 6,
                        ..Default::default()
                    },
                    DmxChannel {
                        channel_type: "frost".into(),
                        label: "Frost".into(),
                        universe: 1,
                        address: 7,
                        ..Default::default()
                    },
                ],
                virtual_patch: false,
                placed: true,
                layer: String::new(),
                notes: String::new(),
            }],
        };

        let mut frame = [0u8; DMX_CHANNELS];
        frame[0] = 255; // intensity
        frame[1] = 255; // red
        frame[2] = 128; // pan ~ 0
        frame[3] = 170; // tilt > 0
        frame[4] = 255; // zoom = 50°
        frame[5] = 200; // continuous spin (> 0.5)
        frame[6] = 255; // full frost

        let res = evaluate_fixtures(&patch, 2.0, |u| (u == 1).then_some(frame));
        assert_eq!(res.len(), 1);
        assert!((res[0].intensity - 1.0).abs() < 1e-4);
        assert!((res[0].color[0] - 1.0).abs() < 1e-4);
        assert!((res[0].beam_angle_deg - 50.0).abs() < 1e-4);
        assert!(res[0].tilt_deg > 40.0);
        assert!(res[0].gobos[0].rot_rad > 1.0);
        assert!((res[0].gobo_blur_lod - 3.5).abs() < 1e-3);
    }

    fn ch_simple(
        kind: &str,
        label: &str,
        addr: u16,
        ranges: Vec<viz_core::ChannelRange>,
    ) -> DmxChannel {
        DmxChannel {
            channel_type: kind.into(),
            label: label.into(),
            universe: 1,
            address: addr,
            ranges,
            ..Default::default()
        }
    }

    fn optics_fixture(extra: Vec<DmxChannel>) -> Patch {
        let mut chans = vec![
            ch_simple("intensity", "intens", 1, vec![]),
            DmxChannel {
                channel_type: "zoom".into(),
                universe: 1,
                address: 2,
                physical_min: Some(10.0),
                physical_max: Some(50.0),
                ..Default::default()
            },
        ];
        chans.extend(extra);
        let mut patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
            fixtures: Vec::new(),
        };
        patch.fixtures.push(Fixture {
            id: "olc:1".into(),
            channel: Some(1),
            unit: None,
            name: "Optics".into(),
            model: String::new(),
            fixture_type: FixtureType::MovingHead,
            gdtf: None,
            mode: None,
            address: Some(DmxAddress {
                universe: 1,
                channel: 1,
            }),
            footprint: Some(4),
            position: Vec3::new(0.0, 0.0, 4.0),
            focus_point: Vec3::ZERO,
            focus_point_uid: String::new(),
            orientation: Orientation::default(),
            beam_angle: 25.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 1.0,
            beam_rotation: 0.0,
            shutters: Default::default(),
            static_gobo: String::new(),
            static_gobo_rotation: 0.0,
            static_iris: 100.0,
            beam_softness: 0.0,
            accessories: Vec::new(),
            gel: String::new(),
            gel_color: String::new(),
            channels: chans,
            virtual_patch: false,
            placed: true,
            layer: String::new(),
            notes: String::new(),
        });
        patch
    }

    fn eval_optics(patch: &Patch, dmx: [u8; 4]) -> ResolvedFixture {
        let mut frame = [0u8; DMX_CHANNELS];
        frame[..4].copy_from_slice(&dmx);
        evaluate_fixtures(patch, 0.0, |u| (u == 1).then_some(frame)).remove(0)
    }

    #[test]
    fn iris_narrows_beam_and_keeps_peak_brightness() {
        let iris = ch_simple("iris", "Iris", 3, vec![]);
        let patch = optics_fixture(vec![iris]);
        // zoom 0 => 10 deg. Iris fully open (255) => unchanged.
        let open = eval_optics(&patch, [255, 0, 255, 0]);
        assert!((open.beam_angle_deg - 10.0).abs() < 1e-3);
        // Half aperture => tan(half) halves.
        let half = eval_optics(&patch, [255, 0, 128, 0]);
        let expect = 2.0 * ((5.0f32.to_radians().tan() * (128.0 / 255.0)).atan()).to_degrees();
        assert!(
            (half.beam_angle_deg - expect).abs() < 1e-2,
            "{}",
            half.beam_angle_deg
        );
        // Peak intensity per solid angle is unchanged by the iris.
        assert!((half.photometric_gain - open.photometric_gain).abs() < 1e-3);
        // Fully closed is clamped, never zero.
        let closed = eval_optics(&patch, [255, 0, 0, 0]);
        assert!(closed.beam_angle_deg >= 2.0 && closed.beam_angle_deg < open.beam_angle_deg);
    }

    #[test]
    fn iris_scale_is_inverted_when_zero_is_labelled_open() {
        use viz_core::ChannelRange;
        let ranges = vec![
            ChannelRange {
                label: "Open".into(),
                min: 0,
                max: 0,
                ..Default::default()
            },
            ChannelRange {
                label: "Iris 100% to 5%".into(),
                min: 1,
                max: 255,
                ..Default::default()
            },
        ];
        let patch = optics_fixture(vec![ch_simple("iris", "Iris", 3, ranges)]);
        let open = eval_optics(&patch, [255, 0, 0, 0]);
        let closed = eval_optics(&patch, [255, 0, 255, 0]);
        assert!((open.beam_angle_deg - 10.0).abs() < 1e-3);
        assert!(closed.beam_angle_deg < 5.0);
    }

    #[test]
    fn no_iris_channel_leaves_beam_untouched() {
        let patch = optics_fixture(vec![]);
        let r = eval_optics(&patch, [255, 0, 0, 0]);
        assert!((r.beam_angle_deg - 10.0).abs() < 1e-3);
        assert!(r.prism.is_none());
    }

    #[test]
    fn prism_engaged_from_named_ranges_with_facet_count() {
        use viz_core::ChannelRange;
        let ranges = vec![
            ChannelRange {
                label: "Open".into(),
                min: 0,
                max: 9,
                ..Default::default()
            },
            ChannelRange {
                label: "3-facet prism".into(),
                min: 10,
                max: 99,
                ..Default::default()
            },
            ChannelRange {
                label: "Prism 5".into(),
                min: 100,
                max: 255,
                ..Default::default()
            },
        ];
        let patch = optics_fixture(vec![ch_simple("prism", "Prism1", 4, ranges)]);
        assert!(eval_optics(&patch, [255, 0, 0, 0]).prism.is_none());
        assert_eq!(
            eval_optics(&patch, [255, 0, 0, 50]).prism.unwrap().facets,
            3
        );
        assert_eq!(
            eval_optics(&patch, [255, 0, 0, 200]).prism.unwrap().facets,
            5
        );
    }

    #[test]
    fn prism_without_ranges_uses_dmx_threshold() {
        let patch = optics_fixture(vec![ch_simple("prism", "Prism1", 4, vec![])]);
        assert!(eval_optics(&patch, [255, 0, 0, 0]).prism.is_none());
        let p = eval_optics(&patch, [255, 0, 0, 128]).prism.unwrap();
        assert_eq!(p.facets, 3);
        assert!(p.radius_deg >= 3.0);
    }

    #[test]
    fn evaluates_second_gobo_wheel_and_dual_wheel_superposition() {
        use viz_core::ChannelRange;

        let w1_ranges = vec![
            ChannelRange {
                label: "Open".into(),
                min: 0,
                max: 127,
                gobo_id: "builtin:open".into(),
                ..Default::default()
            },
            ChannelRange {
                label: "Stars".into(),
                min: 128,
                max: 255,
                gobo_id: "builtin:stars".into(),
                ..Default::default()
            },
        ];
        let w2_ranges = vec![
            ChannelRange {
                label: "Open".into(),
                min: 0,
                max: 127,
                gobo_id: "builtin:open".into(),
                ..Default::default()
            },
            ChannelRange {
                label: "Bars".into(),
                min: 128,
                max: 255,
                gobo_id: "builtin:bars".into(),
                ..Default::default()
            },
        ];
        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
            fixtures: vec![Fixture {
                id: "olc:2".into(),
                channel: Some(2),
                unit: None,
                name: "Dual Gobo".into(),
                model: String::new(),
                fixture_type: FixtureType::MovingHead,
                gdtf: None,
                mode: None,
                address: Some(DmxAddress {
                    universe: 1,
                    channel: 1,
                }),
                footprint: Some(5),
                position: Vec3::new(0.0, 0.0, 4.0),
                focus_point: Vec3::ZERO,
                focus_point_uid: String::new(),
                orientation: Orientation::default(),
                beam_angle: 25.0,
                beam_angle_min: None,
                beam_angle_max: None,
                luminous_flux: None,
                beam_ratio: 1.0,
                beam_rotation: 0.0,
                shutters: Default::default(),
                static_gobo: String::new(),
                static_gobo_rotation: 0.0,
                static_iris: 100.0,
                beam_softness: 0.0,
                accessories: Vec::new(),
                gel: String::new(),
                gel_color: String::new(),
                channels: vec![
                    ch_simple("intensity", "Dimmer", 1, vec![]),
                    ch_simple("gobo_wheel", "Gobo1", 2, w1_ranges),
                    ch_simple("gobo_wheel", "Gobo1WheelSpin", 3, vec![]),
                    ch_simple("gobo_wheel", "Gobo2", 4, w2_ranges),
                    ch_simple("gobo_wheel", "Gobo2WheelIndex", 5, vec![]),
                ],
                virtual_patch: false,
                placed: true,
                layer: String::new(),
                notes: String::new(),
            }],
        };

        // Case A: wheel 1 Open (0), wheel 2 Bars (200) -> gobos[0] gets wheel 2 + wheel 2 rot
        let mut frame = [0u8; DMX_CHANNELS];
        frame[0] = 255;
        frame[1] = 0; // W1 Open
        frame[2] = 220; // W1 rot (unused since W1 open)
        frame[3] = 200; // W2 Bars
        frame[4] = 64; // W2 index (~0.25 * 2pi)
        let res_a = evaluate_fixtures(&patch, 2.0, |u| (u == 1).then_some(frame));
        assert_eq!(res_a[0].gobos[0].gobo_id, "builtin:bars");
        let expected_w2_rot = (64.0 / 255.0) * 2.0 * std::f32::consts::TAU;
        assert!((res_a[0].gobos[0].rot_rad - expected_w2_rot).abs() < 1e-3);
        assert!(res_a[0].gobos[1].gobo_id.is_empty());

        // Case B: both wheels active -> gobos[0] = Stars + W1 spin, gobos[1] = Bars + W2 index
        frame[1] = 200; // W1 Stars
        let res_b = evaluate_fixtures(&patch, 2.0, |u| (u == 1).then_some(frame));
        assert_eq!(res_b[0].gobos[0].gobo_id, "builtin:stars");
        assert!(res_b[0].gobos[0].rot_rad > 1.0);
        assert_eq!(res_b[0].gobos[1].gobo_id, "builtin:bars");
        assert!((res_b[0].gobos[1].rot_rad - expected_w2_rot).abs() < 1e-3);
    }

    #[test]
    fn evaluates_eos_gobo_select_2_and_ignores_prism_rotation() {
        use viz_core::ChannelRange;

        let w1_ranges = vec![
            ChannelRange {
                label: "Open".into(),
                min: 0,
                max: 127,
                gobo_id: "builtin:open".into(),
                ..Default::default()
            },
            ChannelRange {
                label: "Grid".into(),
                min: 128,
                max: 255,
                gobo_id: "builtin:grid".into(),
                ..Default::default()
            },
        ];
        let w2_ranges = vec![
            ChannelRange {
                label: "Open".into(),
                min: 0,
                max: 127,
                gobo_id: "builtin:open".into(),
                ..Default::default()
            },
            ChannelRange {
                label: "Ring".into(),
                min: 128,
                max: 255,
                gobo_id: "builtin:ring".into(),
                ..Default::default()
            },
        ];
        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
            fixtures: vec![Fixture {
                id: "olc:3".into(),
                channel: Some(3),
                unit: None,
                name: "Eos Spot".into(),
                model: String::new(),
                fixture_type: FixtureType::MovingHead,
                gdtf: None,
                mode: None,
                address: Some(DmxAddress {
                    universe: 1,
                    channel: 1,
                }),
                footprint: Some(6),
                position: Vec3::new(0.0, 0.0, 4.0),
                focus_point: Vec3::ZERO,
                focus_point_uid: String::new(),
                orientation: Orientation::default(),
                beam_angle: 25.0,
                beam_angle_min: None,
                beam_angle_max: None,
                luminous_flux: None,
                beam_ratio: 1.0,
                beam_rotation: 0.0,
                shutters: Default::default(),
                static_gobo: String::new(),
                static_gobo_rotation: 0.0,
                static_iris: 100.0,
                beam_softness: 0.0,
                accessories: Vec::new(),
                gel: String::new(),
                gel_color: String::new(),
                channels: vec![
                    ch_simple("intensity", "intens", 1, vec![]),
                    ch_simple("gobo_wheel", "gobo_select", 2, w1_ranges),
                    ch_simple("generic", "gobo_index/speed", 3, vec![]),
                    ch_simple("generic", "gobo_select_2", 4, w2_ranges),
                    ch_simple("generic", "gobo_index/speed_2", 5, vec![]),
                    ch_simple("generic", "beam_fx_index/speed", 6, vec![]),
                ],
                virtual_patch: false,
                placed: true,
                layer: String::new(),
                notes: String::new(),
            }],
        };

        let mut frame = [0u8; DMX_CHANNELS];
        frame[0] = 255;
        frame[1] = 0; // W1 Open
        frame[2] = 0;
        frame[3] = 200; // W2 Ring (generic gobo_select_2)
        frame[4] = 0; // W2 rot = 0
        frame[5] = 240; // Prism rotation must NOT bleed into gobo rotation!

        let res = evaluate_fixtures(&patch, 3.0, |u| (u == 1).then_some(frame));
        assert_eq!(res[0].gobos[0].gobo_id, "builtin:ring");
        assert!((res[0].gobos[0].rot_rad - 0.0).abs() < 1e-5);
    }

    #[test]
    fn evaluates_conventional_gel_color_and_default_tungsten() {
        let mk_dimmer = |id: &str, ch: u32, gel_color: &str| Fixture {
            id: id.into(),
            channel: Some(ch),
            unit: None,
            name: id.into(),
            model: String::new(),
            fixture_type: FixtureType::Dimmer,
            gdtf: None,
            mode: None,
            address: Some(DmxAddress {
                universe: 1,
                channel: ch as u16,
            }),
            footprint: Some(1),
            position: Vec3::new(0.0, 0.0, 4.0),
            focus_point: Vec3::ZERO,
            focus_point_uid: String::new(),
            orientation: Orientation::default(),
            beam_angle: 35.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 1.0,
            beam_rotation: 0.0,
            shutters: Default::default(),
            static_gobo: String::new(),
            static_gobo_rotation: 0.0,
            static_iris: 100.0,
            beam_softness: 0.0,
            accessories: Vec::new(),
            gel: String::new(),
            gel_color: gel_color.into(),
            channels: vec![ch_simple("intensity", "intens", ch as u16, vec![])],
            virtual_patch: false,
            placed: true,
            layer: String::new(),
            notes: String::new(),
        };
        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
            fixtures: vec![mk_dimmer("gelled", 1, "#ff6600"), mk_dimmer("open", 2, "")],
        };
        let mut frame = [0u8; DMX_CHANNELS];
        frame[0] = 255;
        frame[1] = 255;

        let res = evaluate_fixtures(&patch, 0.0, |u| (u == 1).then_some(frame));
        assert!((res[0].color[0] - 1.0).abs() < 1e-3);
        assert!((res[0].color[1] - (0x66 as f32 / 255.0)).abs() < 1e-2);
        assert!(res[0].color[2] < 1e-3);
        // Without gel_color -> default warm halogen
        assert!((res[1].color[0] - 1.0).abs() < 1e-4);
        assert!((res[1].color[1] - 0.95).abs() < 1e-4);
        assert!((res[1].color[2] - 0.85).abs() < 1e-4);
    }

    #[test]
    fn evaluates_diffusion_and_silk_gel_optics() {
        let mk_fix = |id: &str, ch: u32, gel: &str| Fixture {
            id: id.into(),
            channel: Some(ch),
            unit: None,
            name: id.into(),
            model: "Profile".into(),
            fixture_type: FixtureType::Dimmer,
            gdtf: None,
            mode: None,
            address: Some(DmxAddress {
                universe: 1,
                channel: ch as u16,
            }),
            footprint: Some(1),
            position: Vec3::new(0.0, 0.0, 5.0),
            focus_point: Vec3::ZERO,
            focus_point_uid: String::new(),
            orientation: Orientation::default(),
            beam_angle: 25.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 1.0,
            beam_rotation: 0.0,
            shutters: Default::default(),
            static_gobo: String::new(),
            static_gobo_rotation: 0.0,
            static_iris: 100.0,
            beam_softness: 0.0,
            accessories: Vec::new(),
            gel: gel.into(),
            gel_color: String::new(),
            channels: vec![ch_simple("intensity", "intens", ch as u16, vec![])],
            virtual_patch: false,
            placed: true,
            layer: String::new(),
            notes: String::new(),
        };

        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            fixtures: vec![
                mk_fix("clear", 1, ""),
                mk_fix("frost", 2, "L216"),
                mk_fix("silk", 3, "712 #228"),
            ],
            pipes: vec![],
            draperies: vec![],
            focus_points: vec![],
            annotations: vec![],
            layers: vec![],
            underlays: Vec::new(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: vec![],
        };
        let mut frame = [0u8; DMX_CHANNELS];
        frame[0] = 255;
        frame[1] = 255;
        frame[2] = 255;
        let res = evaluate_fixtures(&patch, 0.0, |u| (u == 1).then_some(frame));

        // Clear fixture keeps base 25 deg, sharp inner ratio 0.32, isotropic ratio 1.0
        assert!((res[0].beam_angle_deg - 25.0).abs() < 1e-4);
        assert!((res[0].beam_inner_ratio - 0.32).abs() < 1e-4);
        assert!((res[0].beam_ratio - 1.0).abs() < 1e-4);

        // L216 White Diffusion widens beam, softens edges, blurs gobos
        assert!(res[1].beam_angle_deg > 40.0);
        assert!(res[1].beam_inner_ratio < 0.10);
        assert!(res[1].gobo_blur_lod >= 2.5);

        // "712 #228" Brushed Silk widens beam and sets directional ovalization >= 2.0
        assert!(res[2].beam_angle_deg > 30.0);
        assert!(res[2].beam_ratio >= 2.0);
        assert!(res[2].beam_inner_ratio < 0.25);
    }

    #[test]
    fn evaluates_gobo_index_stop_and_bidirectional_cw_ccw_rotation() {
        use viz_core::ChannelRange;

        let gobo_ranges = vec![
            ChannelRange {
                label: "Open".into(),
                min: 0,
                max: 9,
                gobo_id: "builtin:open".into(),
                ..Default::default()
            },
            ChannelRange {
                label: "Stardust".into(),
                min: 20,
                max: 29,
                gobo_id: "builtin:stars".into(),
                ..Default::default()
            },
        ];
        let pos_ranges = vec![
            ChannelRange {
                label: "Gobo1Index".into(),
                min: 0,
                max: 127,
                ..Default::default()
            },
            ChannelRange {
                label: "Gobo1Rotation".into(),
                min: 128,
                max: 255,
                ..Default::default()
            },
        ];
        let pos_fine = DmxChannel {
            channel_type: "generic".into(),
            label: "Gobo1Pos".into(),
            universe: 1,
            address: 4,
            fine: true,
            ..Default::default()
        };
        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
            fixtures: vec![Fixture {
                id: "olc:4".into(),
                channel: Some(4),
                unit: None,
                name: "Diablo".into(),
                model: String::new(),
                fixture_type: FixtureType::MovingHead,
                gdtf: None,
                mode: None,
                address: Some(DmxAddress {
                    universe: 1,
                    channel: 1,
                }),
                footprint: Some(4),
                position: Vec3::new(0.0, 0.0, 4.0),
                focus_point: Vec3::ZERO,
                focus_point_uid: String::new(),
                orientation: Orientation::default(),
                beam_angle: 25.0,
                beam_angle_min: None,
                beam_angle_max: None,
                luminous_flux: None,
                beam_ratio: 1.0,
                beam_rotation: 0.0,
                shutters: Default::default(),
                static_gobo: String::new(),
                static_gobo_rotation: 0.0,
                static_iris: 100.0,
                beam_softness: 0.0,
                accessories: Vec::new(),
                gel: String::new(),
                gel_color: String::new(),
                channels: vec![
                    ch_simple("intensity", "intens", 1, vec![]),
                    ch_simple("gobo_wheel", "Gobo1", 2, gobo_ranges),
                    ch_simple("generic", "Gobo1Pos", 3, pos_ranges),
                    pos_fine,
                ],
                virtual_patch: false,
                placed: true,
                layer: String::new(),
                notes: String::new(),
            }],
        };

        let mut frame = [0u8; DMX_CHANNELS];
        frame[0] = 255;
        frame[1] = 24; // Stardust

        let set_u16 = |fr: &mut [u8; DMX_CHANNELS], val: u16| {
            fr[2] = (val >> 8) as u8;
            fr[3] = (val & 0xff) as u8;
        };

        // 1. Index (26760 -> norm ~0.408): constant angle regardless of time_sec
        set_u16(&mut frame, 26760);
        let idx_t0 =
            evaluate_fixtures(&patch, 0.0, |u| (u == 1).then_some(frame))[0].gobos[0].rot_rad;
        let idx_t5 =
            evaluate_fixtures(&patch, 5.0, |u| (u == 1).then_some(frame))[0].gobos[0].rot_rad;
        assert!((idx_t0 - idx_t5).abs() < 1e-5);

        // 2. Stop (49152 -> norm 0.75): zero rotation even at t = 5.0
        set_u16(&mut frame, 49152);
        let stop_rot =
            evaluate_fixtures(&patch, 5.0, |u| (u == 1).then_some(frame))[0].gobos[0].rot_rad;
        assert!(stop_rot.abs() < 1e-5);

        // 3. Cue 114 symmetric values: Ch4=50899 (CCW > 0) and Ch5=47378 (CW < 0)
        set_u16(&mut frame, 50899);
        let ccw_rot =
            evaluate_fixtures(&patch, 2.0, |u| (u == 1).then_some(frame))[0].gobos[0].rot_rad;
        set_u16(&mut frame, 47378);
        let cw_rot =
            evaluate_fixtures(&patch, 2.0, |u| (u == 1).then_some(frame))[0].gobos[0].rot_rad;
        assert!(ccw_rot > 0.5);
        assert!(cw_rot < -0.5);
        assert!((ccw_rot + cw_rot).abs() < 0.5);

        // 4. Incremental GoboPhaseTracker must NOT jump by `t * dω/dt` when speed ramps at t=1000s
        let mut tracker = GoboPhaseTracker::new();
        set_u16(&mut frame, 50200); // Slow CCW
        let a0 = evaluate_fixtures_with_state(&patch, 1000.0, Some(&mut tracker), |u| {
            (u == 1).then_some(frame)
        })[0]
            .gobos[0]
            .rot_rad;
        set_u16(&mut frame, 52000); // Faster CCW 50ms later
        let a1 = evaluate_fixtures_with_state(&patch, 1000.05, Some(&mut tracker), |u| {
            (u == 1).then_some(frame)
        })[0]
            .gobos[0]
            .rot_rad;
        let delta = (a1 - a0).abs();
        assert!(
            delta < 0.25,
            "angle jumped wildly during speed ramp at t=1000s: delta={delta}"
        );
        // Entering stop deadzone holds current angle instead of snapping back to 0
        set_u16(&mut frame, 49152);
        let a_stop = evaluate_fixtures_with_state(&patch, 1000.10, Some(&mut tracker), |u| {
            (u == 1).then_some(frame)
        })[0]
            .gobos[0]
            .rot_rad;
        assert!((a_stop - a1).abs() < 1e-5);
    }

    #[test]
    fn evaluates_shutter_closed_open_strobe_pulse_and_random() {
        use viz_core::ChannelRange;

        let strobe_ranges = vec![
            ChannelRange {
                label: "Shutter Closed".into(),
                min: 0,
                max: 19,
                ..Default::default()
            },
            ChannelRange {
                label: "Open".into(),
                min: 20,
                max: 39,
                ..Default::default()
            },
            ChannelRange {
                label: "Strobe".into(),
                min: 40,
                max: 139,
                physical_min: Some(2.0),
                physical_max: Some(10.0),
                ..Default::default()
            },
            ChannelRange {
                label: "Pulse Open".into(),
                min: 140,
                max: 199,
                physical_min: Some(1.0),
                physical_max: Some(5.0),
                ..Default::default()
            },
            ChannelRange {
                label: "Random Strobe".into(),
                min: 200,
                max: 255,
                physical_min: Some(4.0),
                physical_max: Some(12.0),
                ..Default::default()
            },
        ];

        let make_fixture = |id: u32| Fixture {
            id: format!("olc:{id}"),
            channel: Some(id),
            unit: None,
            name: format!("Spot {id}"),
            model: String::new(),
            fixture_type: FixtureType::MovingHead,
            gdtf: None,
            mode: None,
            address: Some(DmxAddress {
                universe: 1,
                channel: 1,
            }),
            footprint: Some(2),
            position: Vec3::new(0.0, 0.0, 4.0),
            focus_point: Vec3::ZERO,
            focus_point_uid: String::new(),
            orientation: Orientation::default(),
            beam_angle: 25.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 1.0,
            beam_rotation: 0.0,
            shutters: Default::default(),
            static_gobo: String::new(),
            static_gobo_rotation: 0.0,
            static_iris: 100.0,
            beam_softness: 0.0,
            accessories: Vec::new(),
            gel: String::new(),
            gel_color: String::new(),
            channels: vec![
                ch_simple("intensity", "Intens", 1, vec![]),
                ch_simple("strobe", "Shutter", 2, strobe_ranges.clone()),
            ],
            virtual_patch: false,
            placed: true,
            layer: String::new(),
            notes: String::new(),
        };

        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
            fixtures: vec![make_fixture(10), make_fixture(11)],
        };

        let mut frame = [0u8; DMX_CHANNELS];
        frame[0] = 255;

        // 1. Closed (DMX 5) -> 0.0; Open (DMX 25) -> 1.0
        frame[1] = 5;
        let closed = evaluate_fixtures(&patch, 0.0, |u| (u == 1).then_some(frame))[0].intensity;
        assert!(closed.abs() < 1e-5);

        frame[1] = 25;
        let open = evaluate_fixtures(&patch, 0.0, |u| (u == 1).then_some(frame))[0].intensity;
        assert!((open - 1.0).abs() < 1e-5);

        // 2. Strobe at max of range (DMX 139 -> 10 Hz, period 0.1s, duty 25% = 0.025s)
        frame[1] = 139;
        let s_on = evaluate_fixtures(&patch, 0.02, |u| (u == 1).then_some(frame))[0].intensity;
        let s_off = evaluate_fixtures(&patch, 0.08, |u| (u == 1).then_some(frame))[0].intensity;
        assert!((s_on - 1.0).abs() < 1e-5);
        assert!(s_off.abs() < 1e-5);

        // 3. Pulse Open (DMX 140 -> 1.0 Hz) -> smooth ramp
        frame[1] = 140;
        let p_low = evaluate_fixtures(&patch, 0.1, |u| (u == 1).then_some(frame))[0].intensity;
        let p_high = evaluate_fixtures(&patch, 0.9, |u| (u == 1).then_some(frame))[0].intensity;
        assert!(p_low < 0.25);
        assert!(p_high > 0.75);

        // 4. Random strobe produces both ON and OFF and desynchronizes fixtures
        frame[1] = 230;
        let mut saw_on = false;
        let mut saw_off = false;
        let mut saw_diff = false;
        for step in 0..40 {
            let t = step as f32 * 0.13;
            let res = evaluate_fixtures(&patch, t, |u| (u == 1).then_some(frame));
            let i0 = res[0].intensity;
            let i1 = res[1].intensity;
            if i0 > 0.5 {
                saw_on = true;
            } else {
                saw_off = true;
            }
            if (i0 - i1).abs() > 0.5 {
                saw_diff = true;
            }
        }
        assert!(saw_on && saw_off && saw_diff);
    }

    #[test]
    fn evaluates_strobe_without_ranges() {
        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
            fixtures: vec![Fixture {
                id: "olc:12".into(),
                channel: Some(12),
                unit: None,
                name: "Simple Strobe".into(),
                model: String::new(),
                fixture_type: FixtureType::Strobe,
                gdtf: None,
                mode: None,
                address: Some(DmxAddress {
                    universe: 1,
                    channel: 1,
                }),
                footprint: Some(2),
                position: Vec3::new(0.0, 0.0, 4.0),
                focus_point: Vec3::ZERO,
                focus_point_uid: String::new(),
                orientation: Orientation::default(),
                beam_angle: 25.0,
                beam_angle_min: None,
                beam_angle_max: None,
                luminous_flux: None,
                beam_ratio: 1.0,
                beam_rotation: 0.0,
                shutters: Default::default(),
                static_gobo: String::new(),
                static_gobo_rotation: 0.0,
                static_iris: 100.0,
                beam_softness: 0.0,
                accessories: Vec::new(),
                gel: String::new(),
                gel_color: String::new(),
                channels: vec![
                    ch_simple("intensity", "Intens", 1, vec![]),
                    DmxChannel {
                        channel_type: "strobe".into(),
                        label: "Strobe".into(),
                        universe: 1,
                        address: 2,
                        physical_min: Some(1.0),
                        physical_max: Some(10.0),
                        ..Default::default()
                    },
                ],
                virtual_patch: false,
                placed: true,
                layer: String::new(),
                notes: String::new(),
            }],
        };

        let mut frame = [0u8; DMX_CHANNELS];
        frame[0] = 255;

        // DMX 0 -> open
        frame[1] = 0;
        let open = evaluate_fixtures(&patch, 0.08, |u| (u == 1).then_some(frame))[0].intensity;
        assert!((open - 1.0).abs() < 1e-5);

        // DMX 255 -> 10 Hz strobe
        frame[1] = 255;
        let on = evaluate_fixtures(&patch, 0.01, |u| (u == 1).then_some(frame))[0].intensity;
        let off = evaluate_fixtures(&patch, 0.06, |u| (u == 1).then_some(frame))[0].intensity;
        assert!((on - 1.0).abs() < 1e-5);
        assert!(off.abs() < 1e-5);
    }

    #[test]
    fn evaluates_shutter_without_ranges_respects_nonzero_home_and_rnd_label() {
        use viz_core::ChannelRange;

        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
            fixtures: vec![
                Fixture {
                    id: "olc:20".into(),
                    channel: Some(20),
                    unit: None,
                    name: "NoRange Home 255".into(),
                    model: String::new(),
                    fixture_type: FixtureType::MovingHead,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress {
                        universe: 1,
                        channel: 1,
                    }),
                    footprint: Some(2),
                    position: Vec3::new(0.0, 0.0, 4.0),
                    focus_point: Vec3::ZERO,
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 25.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: None,
                    beam_ratio: 1.0,
                    beam_rotation: 0.0,
                    shutters: Default::default(),
                    static_gobo: String::new(),
                    static_gobo_rotation: 0.0,
                    static_iris: 100.0,
                    beam_softness: 0.0,
                    accessories: Vec::new(),
                    gel: String::new(),
                    gel_color: String::new(),
                    channels: vec![
                        ch_simple("intensity", "Intens", 1, vec![]),
                        DmxChannel {
                            channel_type: "strobe".into(),
                            label: "Shutter_Strobe".into(),
                            universe: 1,
                            address: 2,
                            default_value: Some(255),
                            ..Default::default()
                        },
                    ],
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
                Fixture {
                    id: "olc:21".into(),
                    channel: Some(21),
                    unit: None,
                    name: "Eos Rnd Plus".into(),
                    model: String::new(),
                    fixture_type: FixtureType::MovingHead,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress {
                        universe: 1,
                        channel: 3,
                    }),
                    footprint: Some(2),
                    position: Vec3::new(0.0, 0.0, 4.0),
                    focus_point: Vec3::ZERO,
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 25.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: None,
                    beam_ratio: 1.0,
                    beam_rotation: 0.0,
                    shutters: Default::default(),
                    static_gobo: String::new(),
                    static_gobo_rotation: 0.0,
                    static_iris: 100.0,
                    beam_softness: 0.0,
                    accessories: Vec::new(),
                    gel: String::new(),
                    gel_color: String::new(),
                    channels: vec![
                        ch_simple("intensity", "Intens", 3, vec![]),
                        DmxChannel {
                            channel_type: "strobe".into(),
                            label: "Shutter_Strobe".into(),
                            universe: 1,
                            address: 4,
                            physical_min: Some(201.0),
                            physical_max: Some(240.0),
                            ranges: vec![ChannelRange {
                                label: "Rnd +".into(),
                                min: 121,
                                max: 160,
                                ..Default::default()
                            }],
                            ..Default::default()
                        },
                    ],
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
            ],
        };

        let mut frame = [0u8; DMX_CHANNELS];
        frame[0] = 255;
        frame[1] = 255; // Home = Open
        frame[2] = 255;
        frame[3] = 140; // Rnd +

        // Fixture 20 stays open (1.0) across all timestamps
        for t in [0.01, 0.06, 0.25, 0.77] {
            let i0 = evaluate_fixtures(&patch, t, |u| (u == 1).then_some(frame))[0].intensity;
            assert!((i0 - 1.0).abs() < 1e-5);
        }

        // Fixture 21 ("Rnd +") produces both ON and OFF frames
        let mut saw_on = false;
        let mut saw_off = false;
        for step in 0..40 {
            let t = step as f32 * 0.13;
            let i1 = evaluate_fixtures(&patch, t, |u| (u == 1).then_some(frame))[1].intensity;
            if i1 > 0.5 {
                saw_on = true;
            } else {
                saw_off = true;
            }
        }
        assert!(saw_on && saw_off);
    }

    #[test]
    fn strobe_hz_uses_period_linear_curve() {
        assert!((resolve_freq_hz(0.0, Some(0.5), Some(25.0), None, None) - 0.5).abs() < 1e-4);
        assert!((resolve_freq_hz(1.0, Some(0.5), Some(25.0), None, None) - 25.0).abs() < 1e-4);
        // At 50% of 0.5..25 Hz: T = 1.02s -> ~0.98 Hz
        let mid = resolve_freq_hz(0.5, Some(0.5), Some(25.0), None, None);
        assert!((mid - 0.9804).abs() < 0.02, "got {mid}");
        // Ayrton Ghibli DMX 98 in 21..117 (u = 77/96 ≈ 0.8021) -> ~2.34 Hz (~140 BPM)
        let u_98 = (98.0 - 21.0) / (117.0 - 21.0);
        let hz_98 = resolve_freq_hz(u_98, Some(0.5), Some(25.0), None, None);
        assert!((hz_98 - 2.34).abs() < 0.05, "got {hz_98}");
    }

    #[test]
    fn high_frequency_strobe_has_no_dropped_flashes_and_hdr_boost() {
        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            fixtures: vec![Fixture {
                id: "s1".into(),
                channel: Some(1),
                unit: None,
                name: "Atomic".into(),
                model: String::new(),
                fixture_type: FixtureType::Strobe,
                gdtf: None,
                mode: None,
                address: Some(DmxAddress {
                    universe: 1,
                    channel: 1,
                }),
                footprint: Some(3),
                position: Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 5.0,
                },
                focus_point: Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                focus_point_uid: String::new(),
                orientation: Default::default(),
                beam_angle: 30.0,
                beam_angle_min: None,
                beam_angle_max: None,
                luminous_flux: Some(20000.0),
                beam_ratio: 1.0,
                beam_rotation: 0.0,
                shutters: Default::default(),
                static_gobo: String::new(),
                static_gobo_rotation: 0.0,
                static_iris: 100.0,
                beam_softness: 0.0,
                accessories: Vec::new(),
                gel: String::new(),
                gel_color: String::new(),
                channels: vec![
                    ch_simple("intensity", "Dimmer", 1, vec![]),
                    DmxChannel {
                        channel_type: "strobe".into(),
                        label: "Strobe".into(),
                        universe: 1,
                        address: 2,
                        physical_min: Some(1.0),
                        physical_max: Some(25.0),
                        ..Default::default()
                    },
                    DmxChannel {
                        channel_type: "strobe_duration".into(),
                        label: "StrobeDuration".into(),
                        universe: 1,
                        address: 3,
                        physical_min: Some(0.007),
                        physical_max: Some(0.65),
                        ..Default::default()
                    },
                ],
                virtual_patch: false,
                placed: true,
                layer: String::new(),
                notes: String::new(),
            }],
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
        };
        let mut frame = [0u8; DMX_CHANNELS];
        frame[0] = 255;
        frame[1] = 245; // ~22 Hz
        frame[2] = 0; // 7 ms xenon flash -> sharp pulse + HDR boost

        let mut tracker = GoboPhaseTracker::default();
        let mut lit_frames = 0usize;
        let mut saw_boost = false;
        for step in 0..30 {
            let t = step as f32 / 60.0;
            let res = evaluate_fixtures_with_state(&patch, t, Some(&mut tracker), |u| {
                (u == 1).then_some(frame)
            });
            if res[0].intensity > 0.05 {
                lit_frames += 1;
            }
            if res[0].strobe_boost > 1.2 {
                saw_boost = true;
            }
        }
        assert!(
            lit_frames >= 12,
            "expected vibrant 22 Hz scintillation, got {lit_frames} lit frames"
        );
        assert!(
            saw_boost,
            "expected HDR strobe_boost > 1.2 on sharp flashes"
        );

        // Max StrobeDuration (255) -> continuous blinder
        frame[2] = 255;
        let blinder = evaluate_fixtures_with_state(&patch, 1.05, Some(&mut tracker), |u| {
            (u == 1).then_some(frame)
        });
        assert!((blinder[0].intensity - 1.0).abs() < 1e-5);
        assert!((blinder[0].strobe_boost - 1.0).abs() < 1e-5);
    }

    #[test]
    fn dimmer_pulse_effect_applies_led_transient_boost_and_halogen_inertia() {
        let patch = Patch {
            version: 1,
            stage: Stage::default(),
            scenery_count: 0,
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            fixtures: vec![
                Fixture {
                    id: "led1".into(),
                    channel: Some(1),
                    unit: None,
                    name: "LED Wash".into(),
                    model: String::new(),
                    fixture_type: FixtureType::LedPar,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress {
                        universe: 1,
                        channel: 1,
                    }),
                    footprint: Some(4),
                    position: Vec3::ZERO,
                    focus_point: Vec3::ZERO,
                    focus_point_uid: String::new(),
                    orientation: Default::default(),
                    beam_angle: 25.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: Some(10000.0),
                    beam_ratio: 1.0,
                    beam_rotation: 0.0,
                    shutters: Default::default(),
                    static_gobo: String::new(),
                    static_gobo_rotation: 0.0,
                    static_iris: 100.0,
                    beam_softness: 0.0,
                    accessories: Vec::new(),
                    gel: String::new(),
                    gel_color: String::new(),
                    channels: vec![
                        ch_simple("intensity", "Dimmer", 1, vec![]),
                        ch_simple("red", "Red", 2, vec![]),
                    ],
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
                Fixture {
                    id: "hal1".into(),
                    channel: Some(2),
                    unit: None,
                    name: "Halogen Par".into(),
                    model: String::new(),
                    fixture_type: FixtureType::Dimmer,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress {
                        universe: 1,
                        channel: 5,
                    }),
                    footprint: Some(1),
                    position: Vec3::ZERO,
                    focus_point: Vec3::ZERO,
                    focus_point_uid: String::new(),
                    orientation: Default::default(),
                    beam_angle: 25.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: Some(10000.0),
                    beam_ratio: 1.0,
                    beam_rotation: 0.0,
                    shutters: Default::default(),
                    static_gobo: String::new(),
                    static_gobo_rotation: 0.0,
                    static_iris: 100.0,
                    beam_softness: 0.0,
                    accessories: Vec::new(),
                    gel: String::new(),
                    gel_color: String::new(),
                    channels: vec![ch_simple("intensity", "Dimmer", 5, vec![])],
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
            ],
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
        };
        let mut frame = [0u8; DMX_CHANNELS];
        frame[1] = 255;
        let mut tracker = GoboPhaseTracker::default();

        // Frame 0: dark
        let _ = evaluate_fixtures_with_state(&patch, 0.0, Some(&mut tracker), |u| {
            (u == 1).then_some(frame)
        });
        // Frame 1 (16.7ms later): sudden 0 -> 255 pulse
        frame[0] = 255;
        frame[4] = 255;
        let res_on = evaluate_fixtures_with_state(&patch, 1.0 / 60.0, Some(&mut tracker), |u| {
            (u == 1).then_some(frame)
        });
        assert!(
            res_on[0].strobe_boost > 1.3,
            "LED pulse should trigger transient HDR boost"
        );
        assert!(
            (res_on[1].strobe_boost - 1.0).abs() < 1e-5,
            "Halogen has no HDR LED spike"
        );
        assert!(
            res_on[1].intensity < 0.75,
            "Halogen filament ramps gradually"
        );

        // Frame 2 (33.3ms): DMX drops back to 0 -> Halogen retains warm filament afterglow
        frame[0] = 0;
        frame[4] = 0;
        let res_off = evaluate_fixtures_with_state(&patch, 2.0 / 60.0, Some(&mut tracker), |u| {
            (u == 1).then_some(frame)
        });
        assert!(res_off[1].intensity > res_off[0].intensity);
        assert!(
            res_off[1].color[2] < 0.85,
            "Halogen dims with warm red-shift"
        );
    }

    #[test]
    fn evaluates_static_iris_gobo_rotation_and_soft_barndoors() {
        let mut pc = Fixture {
            id: "olc:1".into(),
            channel: Some(1),
            unit: None,
            name: "PC 1kW".into(),
            model: "310 HPC".into(),
            fixture_type: FixtureType::Dimmer,
            gdtf: None,
            mode: None,
            address: Some(DmxAddress {
                universe: 1,
                channel: 1,
            }),
            footprint: Some(1),
            position: Vec3::new(0.0, 0.0, 5.0),
            focus_point: Vec3::new(0.0, 0.0, 0.0),
            focus_point_uid: String::new(),
            orientation: Orientation::default(),
            beam_angle: 40.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 1.0,
            beam_rotation: 0.0,
            shutters: Shutters {
                blades: [[0.4, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]],
                rotation: 0.0,
            },
            static_gobo: "builtin:dots".into(),
            static_gobo_rotation: 45.0,
            static_iris: 50.0,
            beam_softness: 0.0,
            accessories: vec!["barndoor".into()],
            gel: String::new(),
            gel_color: String::new(),
            channels: vec![ch_simple("intensity", "Dimmer", 1, vec![])],
            virtual_patch: false,
            placed: true,
            layer: String::new(),
            notes: String::new(),
        };
        let patch = Patch {
            version: 1,
            fixtures: vec![pc.clone()],
            ..Patch::default()
        };
        let res = evaluate_fixtures(&patch, 0.0, |_| None);
        assert_eq!(res.len(), 1);
        assert!(res[0].soft_shutters);
        assert!(res[0].shutters.is_active());
        assert!((res[0].gate_angle_deg - 40.0).abs() < 1e-4);
        assert!(res[0].beam_angle_deg < 30.0);
        assert!((res[0].gobos[0].rot_rad - 45.0f32.to_radians()).abs() < 1e-4);

        // Without barndoor accessory on non-Profile, shutters are not applied
        pc.accessories.clear();
        let patch_no_bd = Patch {
            fixtures: vec![pc],
            ..patch
        };
        let res_no_bd = evaluate_fixtures(&patch_no_bd, 0.0, |_| None);
        assert!(!res_no_bd[0].soft_shutters);
        assert!(!res_no_bd[0].shutters.is_active());
    }

    #[test]
    fn profile_beam_softness_drives_edge_shutters_and_gobo_blur() {
        let mut prof = Fixture {
            id: "olc:10".into(),
            channel: Some(10),
            unit: None,
            name: "ETC Source Four".into(),
            model: "Source Four 26".into(),
            fixture_type: FixtureType::Dimmer,
            gdtf: None,
            mode: None,
            address: Some(DmxAddress {
                universe: 1,
                channel: 10,
            }),
            footprint: Some(1),
            position: Vec3::new(0.0, 0.0, 5.0),
            focus_point: Vec3::new(0.0, 0.0, 0.0),
            focus_point_uid: String::new(),
            orientation: Orientation::default(),
            beam_angle: 26.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 1.0,
            beam_rotation: 0.0,
            shutters: Shutters::default(),
            static_gobo: "builtin:dots".into(),
            static_gobo_rotation: 0.0,
            static_iris: 100.0,
            beam_softness: 0.0,
            accessories: Vec::new(),
            gel: String::new(),
            gel_color: String::new(),
            channels: vec![ch_simple("intensity", "Dimmer", 10, vec![])],
            virtual_patch: false,
            placed: true,
            layer: String::new(),
            notes: String::new(),
        };
        let p_sharp = Patch {
            version: 1,
            fixtures: vec![prof.clone()],
            ..Patch::default()
        };
        let r_sharp = evaluate_fixtures(&p_sharp, 0.0, |_| None);
        assert!(r_sharp[0].beam_inner_ratio >= 0.31);
        assert!((r_sharp[0].gobo_blur_lod - 0.0).abs() < 1e-4);
        assert!((r_sharp[0].shutter_softness - 0.0).abs() < 1e-4);

        prof.beam_softness = 1.0;
        let p_soft = Patch {
            version: 2,
            fixtures: vec![prof],
            ..Patch::default()
        };
        let r_soft = evaluate_fixtures(&p_soft, 0.0, |_| None);
        assert!(r_soft[0].beam_inner_ratio <= 0.10);
        assert!(r_soft[0].gobo_blur_lod >= 2.5);
        assert!((r_soft[0].shutter_softness - 1.0).abs() < 1e-4);
    }
}
