//! Dimmer and attribute transfer curves (`Linear`, `SquareRoot`, `Limit`, `Segments`,
//! `Interpolate`, `Stepped`) with 8-bit LUT generation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Transfer curve mathematical definition.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CurveKind {
    #[default]
    Linear,
    SquareRoot,
    Limit {
        limit: f32,
    },
    Segments {
        points: Vec<(f32, f32)>,
    },
    Interpolate {
        points: Vec<(f32, f32)>,
    },
    Stepped {
        points: Vec<(f32, f32)>,
    },
}

/// Named transfer curve stored in [`CurveManager`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub id: u16,
    pub name: String,
    pub editable: bool,
    pub kind: CurveKind,
}

impl Curve {
    /// Construct a linear curve (`y = x`).
    pub fn linear(id: u16, name: impl Into<String>, editable: bool) -> Self {
        Self {
            id,
            name: name.into(),
            editable,
            kind: CurveKind::Linear,
        }
    }

    /// Evaluate the curve at normalized input `x` in `[0.0, 1.0]`.
    pub fn evaluate_normalized(&self, x: f32) -> f32 {
        let x = if x.is_finite() {
            x.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let y = match &self.kind {
            CurveKind::Linear => x,
            CurveKind::SquareRoot => x.sqrt(),
            CurveKind::Limit { limit } => x.min(limit.clamp(0.0, 1.0)),
            CurveKind::Segments { points } => eval_segments(points, x),
            CurveKind::Interpolate { points } => eval_smooth(points, x),
            CurveKind::Stepped { points } => eval_stepped(points, x),
        };
        y.clamp(0.0, 1.0)
    }

    /// Sample the curve across all 256 8-bit DMX input levels.
    pub fn values_u8(&self) -> [u8; 256] {
        let mut lut = [0u8; 256];
        for (i, slot) in lut.iter_mut().enumerate() {
            let x = (i as f32) / 255.0;
            *slot = (self.evaluate_normalized(x) * 255.0).round() as u8;
        }
        lut
    }
}

fn sorted_points(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut pts: Vec<(f32, f32)> = points
        .iter()
        .map(|&(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
        .collect();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    pts
}

fn eval_segments(points: &[(f32, f32)], x: f32) -> f32 {
    let pts = sorted_points(points);
    if pts.is_empty() {
        return x;
    }
    if x <= pts[0].0 {
        return pts[0].1;
    }
    for win in pts.windows(2) {
        let (x0, y0) = win[0];
        let (x1, y1) = win[1];
        if x <= x1 {
            let dx = x1 - x0;
            if dx <= 1e-6 {
                return y1;
            }
            let t = (x - x0) / dx;
            return y0 + t * (y1 - y0);
        }
    }
    pts.last().map_or(x, |p| p.1)
}

fn eval_smooth(points: &[(f32, f32)], x: f32) -> f32 {
    let pts = sorted_points(points);
    if pts.is_empty() {
        return x;
    }
    if x <= pts[0].0 {
        return pts[0].1;
    }
    for win in pts.windows(2) {
        let (x0, y0) = win[0];
        let (x1, y1) = win[1];
        if x <= x1 {
            let dx = x1 - x0;
            if dx <= 1e-6 {
                return y1;
            }
            let t = (x - x0) / dx;
            let s = t * t * (3.0 - 2.0 * t);
            return y0 + s * (y1 - y0);
        }
    }
    pts.last().map_or(x, |p| p.1)
}

fn eval_stepped(points: &[(f32, f32)], x: f32) -> f32 {
    let pts = sorted_points(points);
    if pts.is_empty() {
        return x;
    }
    let mut y = pts[0].1;
    for &(px, py) in &pts {
        if x + 1e-6 >= px {
            y = py;
        } else {
            break;
        }
    }
    y
}

/// Registry of transfer curves indexed by curve ID (`0` = default linear).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CurveManager {
    curves: BTreeMap<u16, Curve>,
}

impl CurveManager {
    /// Create a manager pre-populated with default `Linear` (`0`) and `SquareRoot` (`1`) curves.
    pub fn with_defaults() -> Self {
        let mut mgr = Self::default();
        mgr.insert(Curve::linear(0, "Linear", false));
        mgr.insert(Curve {
            id: 1,
            name: "Square Root".into(),
            editable: false,
            kind: CurveKind::SquareRoot,
        });
        mgr
    }

    /// Insert or replace a curve.
    pub fn insert(&mut self, curve: Curve) -> Option<Curve> {
        self.curves.insert(curve.id, curve)
    }

    /// Retrieve a curve by ID.
    pub fn get(&self, id: u16) -> Option<&Curve> {
        self.curves.get(&id)
    }

    /// Mutably retrieve a curve by ID.
    pub fn get_mut(&mut self, id: u16) -> Option<&mut Curve> {
        self.curves.get_mut(&id)
    }

    /// Iterate over `(id, curve)` pairs in ascending ID order.
    pub fn iter(&self) -> impl Iterator<Item = (&u16, &Curve)> {
        self.curves.iter()
    }

    /// Remove a curve by ID.
    pub fn remove(&mut self, id: u16) -> Option<Curve> {
        self.curves.remove(&id)
    }

    /// Evaluate `curve_id` at `x` (falls back to linear `x` when ID is unknown).
    pub fn evaluate(&self, curve_id: u16, x: f32) -> f32 {
        self.curves
            .get(&curve_id)
            .map_or_else(|| x.clamp(0.0, 1.0), |c| c.evaluate_normalized(x))
    }

    /// Return the number of registered curves.
    pub fn len(&self) -> usize {
        self.curves.len()
    }

    /// Return `true` if no curves are registered.
    pub fn is_empty(&self) -> bool {
        self.curves.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_curve_kinds_evaluate_cleanly() {
        let mgr = CurveManager::with_defaults();
        assert!((mgr.evaluate(0, 0.5) - 0.5).abs() < 1e-6);
        assert!((mgr.evaluate(1, 0.25) - 0.5).abs() < 1e-6);

        let limit = Curve {
            id: 2,
            name: "Cap 50%".into(),
            editable: true,
            kind: CurveKind::Limit { limit: 0.5 },
        };
        assert!((limit.evaluate_normalized(0.9) - 0.5).abs() < 1e-6);

        let seg = Curve {
            id: 3,
            name: "Pre-heat".into(),
            editable: true,
            kind: CurveKind::Segments {
                points: vec![(0.0, 0.1), (1.0, 1.0)],
            },
        };
        assert!((seg.evaluate_normalized(0.5) - 0.55).abs() < 1e-5);

        let smooth = Curve {
            id: 4,
            name: "Smooth".into(),
            editable: true,
            kind: CurveKind::Interpolate {
                points: vec![(0.0, 0.0), (1.0, 1.0)],
            },
        };
        assert!((smooth.evaluate_normalized(0.5) - 0.5).abs() < 1e-5);

        let step = Curve {
            id: 5,
            name: "Non-Dim".into(),
            editable: true,
            kind: CurveKind::Stepped {
                points: vec![(0.0, 0.0), (0.5, 1.0)],
            },
        };
        assert!((step.evaluate_normalized(0.4) - 0.0).abs() < 1e-6);
        assert!((step.evaluate_normalized(0.5) - 1.0).abs() < 1e-6);
        assert_eq!(step.values_u8()[255], 255);
    }
}
