//! Pure-Rust colorimetry (sRGB, HSV, CIE XYZ/xyY, CCT) and multi-emitter mixing solver.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::channel::ChannelType;

/// Gamma-encoded sRGB color with components in `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Srgb {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Srgb {
    /// Construct a clamped `[0.0, 1.0]` sRGB color.
    pub fn new(r: f32, g: f32, b: f32) -> Self {
        Self {
            r: r.clamp(0.0, 1.0),
            g: g.clamp(0.0, 1.0),
            b: b.clamp(0.0, 1.0),
        }
    }

    /// Construct from 8-bit `0..=255` sRGB channels.
    pub fn from_u8(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
        }
    }

    /// Convert to 8-bit `0..=255` sRGB channels.
    pub fn to_u8(self) -> [u8; 3] {
        [
            (self.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }

    /// Convert sRGB to linear light `[r, g, b]` per IEC 61966-2-1.
    pub fn to_linear(self) -> [f32; 3] {
        [
            srgb_to_linear_ch(self.r),
            srgb_to_linear_ch(self.g),
            srgb_to_linear_ch(self.b),
        ]
    }

    /// Convert linear light `[r, g, b]` to gamma-encoded [`Srgb`].
    pub fn from_linear(rgb: [f32; 3]) -> Self {
        Self::new(
            linear_to_srgb_ch(rgb[0]),
            linear_to_srgb_ch(rgb[1]),
            linear_to_srgb_ch(rgb[2]),
        )
    }

    /// Convert sRGB (D65) to [`CieXyz`].
    pub fn to_xyz(self) -> CieXyz {
        let [lr, lg, lb] = self.to_linear();
        CieXyz {
            x: 0.412_456_4 * lr + 0.357_576_1 * lg + 0.180_437_5 * lb,
            y: 0.212_672_9 * lr + 0.715_152_2 * lg + 0.072_175_0 * lb,
            z: 0.019_333_9 * lr + 0.119_192 * lg + 0.950_304_1 * lb,
        }
    }

    /// Convert [`CieXyz`] (D65) to clamped [`Srgb`].
    pub fn from_xyz(xyz: CieXyz) -> Self {
        let lr = 3.240_454_2 * xyz.x - 1.537_138_5 * xyz.y - 0.498_531_4 * xyz.z;
        let lg = -0.969_266 * xyz.x + 1.876_010_8 * xyz.y + 0.041_556_0 * xyz.z;
        let lb = 0.055_643_4 * xyz.x - 0.204_025_9 * xyz.y + 1.057_225_2 * xyz.z;
        Self::from_linear([lr, lg, lb])
    }
}

fn srgb_to_linear_ch(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_ch(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Hue (`0..360`), Saturation (`0..=1`), Value (`0..=1`) color representation.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Hsv {
    pub h: f32,
    pub s: f32,
    pub v: f32,
}

impl Hsv {
    /// Convert [`Hsv`] to [`Srgb`].
    pub fn to_srgb(self) -> Srgb {
        let h = self.h.rem_euclid(360.0);
        let s = self.s.clamp(0.0, 1.0);
        let v = self.v.clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = v - c;
        let (r1, g1, b1) = match h {
            h if h < 60.0 => (c, x, 0.0),
            h if h < 120.0 => (x, c, 0.0),
            h if h < 180.0 => (0.0, c, x),
            h if h < 240.0 => (0.0, x, c),
            h if h < 300.0 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        Srgb::new(r1 + m, g1 + m, b1 + m)
    }

    /// Convert [`Srgb`] to [`Hsv`].
    pub fn from_srgb(rgb: Srgb) -> Self {
        let r = rgb.r.clamp(0.0, 1.0);
        let g = rgb.g.clamp(0.0, 1.0);
        let b = rgb.b.clamp(0.0, 1.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;

        let h = if d < 1e-6 {
            0.0
        } else if (max - r).abs() < 1e-6 {
            60.0 * (((g - b) / d).rem_euclid(6.0))
        } else if (max - g).abs() < 1e-6 {
            60.0 * (((b - r) / d) + 2.0)
        } else {
            60.0 * (((r - g) / d) + 4.0)
        };
        let s = if max < 1e-6 { 0.0 } else { d / max };
        Self { h, s, v: max }
    }
}

/// CIE 1931 XYZ tristimulus color.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct CieXyz {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl CieXyz {
    /// Convert [`CieXyz`] to chromaticity + luminance [`CieXyY`].
    pub fn to_xyy(self) -> CieXyY {
        let sum = self.x + self.y + self.z;
        if sum <= 1e-6 {
            return CieXyY {
                x: 0.3127,
                y: 0.3290,
                big_y: 0.0,
            };
        }
        CieXyY {
            x: self.x / sum,
            y: self.y / sum,
            big_y: self.y,
        }
    }
}

/// CIE 1931 chromaticity `(x, y)` and luminance `Y`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CieXyY {
    pub x: f32,
    pub y: f32,
    pub big_y: f32,
}

impl Default for CieXyY {
    fn default() -> Self {
        Self {
            x: 0.3127,
            y: 0.3290,
            big_y: 1.0,
        }
    }
}

impl CieXyY {
    /// Convert [`CieXyY`] to [`CieXyz`].
    pub fn to_xyz(self) -> CieXyz {
        if self.y <= 1e-6 {
            return CieXyz::default();
        }
        let scale = self.big_y / self.y;
        CieXyz {
            x: self.x * scale,
            y: self.big_y,
            z: (1.0 - self.x - self.y) * scale,
        }
    }
}

/// Approximate blackbody correlated color temperature (`1000..=40000 K`) as [`Srgb`].
pub fn cct_to_srgb(kelvin: f32) -> Srgb {
    let temp = kelvin.clamp(1000.0, 40_000.0) / 100.0;
    let r = if temp <= 66.0 {
        255.0
    } else {
        329.698_73 * (temp - 60.0).powf(-0.133_204_76)
    };
    let g = if temp <= 66.0 {
        99.470_8 * temp.ln() - 161.119_57
    } else {
        288.122_16 * (temp - 60.0).powf(-0.075_514_846)
    };
    let b = if temp >= 66.0 {
        255.0
    } else if temp <= 19.0 {
        0.0
    } else {
        138.517_73 * (temp - 10.0).ln() - 305.044_8
    };
    Srgb::new(r / 255.0, g / 255.0, b / 255.0)
}

/// Single LED emitter chromaticity and luminous weight for multi-emitter mixing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmitterProfile {
    pub channel_type: ChannelType,
    pub xy: CieXyY,
    pub relative_lumen: f32,
    #[serde(default)]
    pub spectrum: Option<Vec<f32>>,
}

/// Fixture color emitter profile supporting RGB, RGBW, RGBWA, and CMY mixing.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FixtureColorProfile {
    pub emitters: Vec<EmitterProfile>,
    #[serde(default)]
    pub native_white: Option<CieXyY>,
}

impl FixtureColorProfile {
    /// Standard sRGB-calibrated RGBW emitter profile.
    pub fn default_rgbw() -> Self {
        Self {
            emitters: vec![
                EmitterProfile {
                    channel_type: ChannelType::Red,
                    xy: CieXyY {
                        x: 0.64,
                        y: 0.33,
                        big_y: 0.2126,
                    },
                    relative_lumen: 0.2126,
                    spectrum: None,
                },
                EmitterProfile {
                    channel_type: ChannelType::Green,
                    xy: CieXyY {
                        x: 0.30,
                        y: 0.60,
                        big_y: 0.7152,
                    },
                    relative_lumen: 0.7152,
                    spectrum: None,
                },
                EmitterProfile {
                    channel_type: ChannelType::Blue,
                    xy: CieXyY {
                        x: 0.15,
                        y: 0.06,
                        big_y: 0.0722,
                    },
                    relative_lumen: 0.0722,
                    spectrum: None,
                },
                EmitterProfile {
                    channel_type: ChannelType::White,
                    xy: CieXyY {
                        x: 0.3127,
                        y: 0.3290,
                        big_y: 1.0,
                    },
                    relative_lumen: 1.0,
                    spectrum: None,
                },
            ],
            native_white: None,
        }
    }

    /// Solve normalized `[0.0, 1.0]` emitter channel values for a target [`Srgb`].
    ///
    /// Extracts the achromatic component into `White` when present, distributes warm
    /// orange/yellow energy into `Amber` when present, and handles subtractive CMY.
    pub fn solve_srgb(&self, target: Srgb) -> Vec<(ChannelType, f32)> {
        let r = target.r.clamp(0.0, 1.0);
        let g = target.g.clamp(0.0, 1.0);
        let b = target.b.clamp(0.0, 1.0);

        let has = |ct: ChannelType| self.emitters.iter().any(|e| e.channel_type == ct);

        let mut out = Vec::with_capacity(self.emitters.len());
        let white = if has(ChannelType::White) {
            r.min(g).min(b)
        } else {
            0.0
        };
        let mut rem_r = r - white;
        let mut rem_g = g - white;
        let rem_b = b - white;

        let amber = if has(ChannelType::Amber) && rem_r > 0.0 && rem_g > 0.0 {
            let a = (rem_r * 0.8).min(rem_g * 1.4).min(1.0);
            rem_r = (rem_r - a * 0.8).max(0.0);
            rem_g = (rem_g - a * 0.5).max(0.0);
            a
        } else {
            0.0
        };

        for em in &self.emitters {
            let val = match em.channel_type {
                ChannelType::Red => rem_r,
                ChannelType::Green => rem_g,
                ChannelType::Blue => rem_b,
                ChannelType::White => white,
                ChannelType::Amber => amber,
                ChannelType::Cyan => 1.0 - r,
                ChannelType::Magenta => 1.0 - g,
                ChannelType::Yellow => 1.0 - b,
                _ => 0.0,
            };
            out.push((em.channel_type, val.clamp(0.0, 1.0)));
        }
        out
    }
}

/// Compute the 2D CIE 1931 `(x, y)` convex hull gamut polygon for `profile`.
pub fn cie_gamut_polygon(profile: &FixtureColorProfile) -> Vec<[f32; 2]> {
    let mut pts: Vec<[f32; 2]> = profile
        .emitters
        .iter()
        .filter(|e| e.xy.y > 1e-5)
        .map(|e| [e.xy.x, e.xy.y])
        .collect();
    if pts.len() <= 2 {
        return pts;
    }
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);

    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| -> f32 {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut lower = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Solve non-negative multi-emitter channel weights `[0.0, 1.0]` for a target CIE 1931 `(x, y)` coordinate.
pub fn solve_multi_emitter_xy(
    target_xy: [f32; 2],
    profile: &FixtureColorProfile,
) -> BTreeMap<ChannelType, f32> {
    let mut out = BTreeMap::new();
    if profile.emitters.is_empty() || target_xy[1] <= 1e-5 {
        return out;
    }
    let target_xyz = CieXyY {
        x: target_xy[0].clamp(0.01, 0.99),
        y: target_xy[1].clamp(0.01, 0.99),
        big_y: 1.0,
    }
    .to_xyz();
    let t = [target_xyz.x, target_xyz.y, target_xyz.z];

    let cols: Vec<[f32; 3]> = profile
        .emitters
        .iter()
        .map(|e| {
            let xyz = CieXyY {
                x: e.xy.x,
                y: e.xy.y,
                big_y: e.relative_lumen.max(1e-4),
            }
            .to_xyz();
            [xyz.x, xyz.y, xyz.z]
        })
        .collect();

    let n = cols.len();
    let mut w = vec![1.0_f32 / (n as f32); n];
    // Projected gradient descent on ||M w - t||^2 with w >= 0
    let lr = 0.25_f32;
    for _ in 0..60 {
        let mut pred = [0.0_f32; 3];
        for (wi, ci) in w.iter().zip(&cols) {
            pred[0] += wi * ci[0];
            pred[1] += wi * ci[1];
            pred[2] += wi * ci[2];
        }
        let err = [pred[0] - t[0], pred[1] - t[1], pred[2] - t[2]];
        for (wi, ci) in w.iter_mut().zip(&cols) {
            let grad = ci[0] * err[0] + ci[1] * err[1] + ci[2] * err[2];
            *wi = (*wi - lr * grad).max(0.0);
        }
    }

    let peak = w.iter().copied().fold(0.0_f32, f32::max);
    if peak > 1e-6 {
        for wi in &mut w {
            *wi = (*wi / peak).clamp(0.0, 1.0);
        }
    }
    for (em, val) in profile.emitters.iter().zip(w) {
        out.insert(em.channel_type, val);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_xyz_xyy_and_hsv_roundtrip() {
        let c = Srgb::from_u8(200, 100, 50);
        let xyz = c.to_xyz();
        let xyy = xyz.to_xyy();
        let back = Srgb::from_xyz(xyy.to_xyz());
        assert!((c.r - back.r).abs() < 1e-3);
        assert!((c.g - back.g).abs() < 1e-3);
        assert!((c.b - back.b).abs() < 1e-3);

        let hsv = Hsv::from_srgb(c);
        let rgb2 = hsv.to_srgb();
        assert!((c.r - rgb2.r).abs() < 1e-4);
        assert!((c.g - rgb2.g).abs() < 1e-4);
        assert!((c.b - rgb2.b).abs() < 1e-4);
    }

    #[test]
    fn cct_and_rgbw_solver_behave_as_expected() {
        let warm = cct_to_srgb(2700.0);
        let cool = cct_to_srgb(8000.0);
        assert!(warm.r > warm.b);
        assert!(cool.b >= cool.r * 0.95);

        let prof = FixtureColorProfile::default_rgbw();
        let white_mix = prof.solve_srgb(Srgb::new(1.0, 1.0, 1.0));
        assert!(
            white_mix
                .iter()
                .any(|(ct, v)| *ct == ChannelType::White && (*v - 1.0).abs() < 1e-6)
        );
        assert!(
            white_mix
                .iter()
                .any(|(ct, v)| *ct == ChannelType::Red && *v < 1e-6)
        );

        let poly = cie_gamut_polygon(&prof);
        assert_eq!(poly.len(), 3); // Red, Green, Blue form outer triangle around White

        let red_mix = solve_multi_emitter_xy([0.64, 0.33], &prof);
        assert!(red_mix[&ChannelType::Red] > 0.8);
        assert!(red_mix[&ChannelType::Blue] < 0.15);
    }
}
