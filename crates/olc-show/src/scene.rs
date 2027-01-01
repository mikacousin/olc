//! 3D stage geometry, trusses, focus points, and draperies stored in [`Lightshow`](crate::Lightshow).

use serde::{Deserialize, Serialize};

/// Stage bounding dimensions in meters (Z-up).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageConfig {
    pub width: f32,
    pub depth: f32,
    pub height: f32,
}

impl Default for StageConfig {
    fn default() -> Self {
        Self {
            width: 12.0,
            depth: 10.0,
            height: 8.0,
        }
    }
}

fn default_roughness() -> f32 {
    0.75
}

fn default_opacity() -> f32 {
    1.0
}

/// 3D scenery triangle mesh (imported from MVR `.glb`/`.3ds` or `.esf3d` Augment3d).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowMesh {
    pub name: String,
    pub layer: String,
    pub color: [f32; 3],
    pub vertices: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub emissive: [f32; 3],
}

impl Default for ShowMesh {
    fn default() -> Self {
        Self {
            name: String::new(),
            layer: String::new(),
            color: [0.0; 3],
            vertices: Vec::new(),
            normals: Vec::new(),
            indices: Vec::new(),
            roughness: default_roughness(),
            metallic: 0.0,
            opacity: default_opacity(),
            emissive: [0.0; 3],
        }
    }
}

/// Named 3D focus target point in meters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowFocusPoint {
    pub uuid: String,
    pub name: String,
    pub position: [f32; 3],
}

/// Structural truss or lighting pipe in meters / degrees.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowTruss {
    pub uuid: String,
    pub name: String,
    pub layer: String,
    pub position: [f32; 3],
    pub orientation: [f32; 3],
}

/// Masking curtain / border / backdrop detected in 3D scenery.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowDrapery {
    pub name: String,
    pub layer: String,
    pub kind: String,
    pub position: [f32; 3],
    pub size: [f32; 3],
    pub color: [f32; 3],
}

/// 2D plot annotation text placed on a named layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlotAnnotation {
    pub text: String,
    pub layer: String,
    pub position: [f32; 2],
    pub color: [f32; 3],
}
