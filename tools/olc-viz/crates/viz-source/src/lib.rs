//! Visualizer data sources: DMX levels and patch.
//!
//! The UI only depends on the [`DmxSource`] trait. Currently the implementation
//! is fed via ZeroMQ ([`zmq`]); later, an in-memory channel (embedded
//! visualizer inside OLC) or sACN (third-party consoles) can feed it without
//! changing the UI.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedSender;
use viz_core::{DMX_CHANNELS, DmxFrame, FixtureModel3D, FixtureModelQuality, Patch, SceneryMesh};

mod commands;
pub mod zmq;

pub use commands::VizCommand;

/// What the UI knows about a data source.
pub trait DmxSource: Send + Sync {
    /// Latest received frame for a universe.
    fn universe(&self, id: u16) -> Option<DmxFrame>;
    /// Sorted list of universes that have received at least one frame.
    fn universes(&self) -> Vec<u16>;
    /// Current patch (cheap clone).
    fn patch(&self) -> Arc<Patch>;
    fn patch_version(&self) -> u64;
    fn status(&self) -> SourceStatus;
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SourceStatus {
    pub connected: bool,
    /// Total number of frames received since startup.
    pub frames: u64,
    /// DMX output rate reported by the source (0 if unknown).
    pub hz: f32,
}

#[derive(Default)]
struct Inner {
    universes: HashMap<u16, DmxFrame>,
    patch: Arc<Patch>,
    status: SourceStatus,
    cmd_tx: Option<UnboundedSender<VizCommand>>,
    gobo_images: Arc<HashMap<String, Vec<u8>>>,
    scenery: Arc<Vec<SceneryMesh>>,
    scene_assets: Arc<HashMap<String, viz_core::SceneAsset>>,
    scene_assets_hash: String,
    fixture_models: Arc<HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>>,
    unavailable_models: HashSet<(String, FixtureModelQuality)>,
    model_quality: FixtureModelQuality,
    last_command_error: Option<String>,
    pending_select_id: Option<String>,
    /// Active optimistic fixture edits preserved across stale incoming ZMQ snapshots
    /// until confirmed or the grace window expires (prevents slider/drag bounce-back).
    optimistic_edits: HashMap<String, PendingFixtureOverlay>,
}

/// Grace window during which a freshly-applied local edit resists stale in-flight
/// ZMQ snapshots unless the incoming snapshot already matches the edited value.
const OPTIMISTIC_GRACE: Duration = Duration::from_millis(240);

/// Partial optimistic update for a single fixture's local cached state.
#[derive(Debug, Clone, Default)]
pub struct FixtureLocalEdit {
    pub position: Option<[f32; 3]>,
    pub focus_point: Option<[f32; 3]>,
    pub clear_focus_link: bool,
    pub orientation: Option<[f32; 3]>,
    pub beam_angle: Option<f32>,
    pub beam_ratio: Option<f32>,
    pub beam_rotation: Option<f32>,
    pub shutters: Option<viz_core::Shutters>,
    pub gel: Option<String>,
    pub notes: Option<String>,
    pub static_gobo: Option<String>,
    pub static_gobo_rotation: Option<f32>,
    pub static_iris: Option<f32>,
    pub beam_softness: Option<f32>,
    pub accessories: Option<Vec<String>>,
    pub placed: Option<bool>,
}

#[derive(Default)]
struct PendingFixtureOverlay {
    position: Option<([f32; 3], Instant)>,
    focus_point: Option<([f32; 3], bool, Instant)>,
    orientation: Option<([f32; 3], Instant)>,
    beam_angle: Option<(f32, Instant)>,
    beam_ratio: Option<(f32, Instant)>,
    beam_rotation: Option<(f32, Instant)>,
    shutters: Option<(viz_core::Shutters, Instant)>,
    gel: Option<(String, Instant)>,
    notes: Option<(String, Instant)>,
    static_gobo: Option<(String, Instant)>,
    static_gobo_rotation: Option<(f32, Instant)>,
    static_iris: Option<(f32, Instant)>,
    beam_softness: Option<(f32, Instant)>,
    accessories: Option<(Vec<String>, Instant)>,
    placed: Option<(bool, Instant)>,
}

fn vec3_close(a: viz_core::Vec3, b: [f32; 3]) -> bool {
    (a.x - b[0]).abs() < 1e-3 && (a.y - b[1]).abs() < 1e-3 && (a.z - b[2]).abs() < 1e-3
}

fn ori_close(a: viz_core::Orientation, b: [f32; 3]) -> bool {
    (a.yaw - b[0]).abs() < 1e-2 && (a.pitch - b[1]).abs() < 1e-2 && (a.roll - b[2]).abs() < 1e-2
}

fn shutters_close(a: &viz_core::Shutters, b: &viz_core::Shutters) -> bool {
    (a.rotation - b.rotation).abs() < 1e-2
        && a.blades
            .iter()
            .zip(b.blades.iter())
            .all(|(x, y)| (x[0] - y[0]).abs() < 1e-3 && (x[1] - y[1]).abs() < 1e-2)
}

impl PendingFixtureOverlay {
    /// Re-apply any unexpired, unconfirmed optimistic fields onto an incoming snapshot fixture.
    /// Clears fields that have expired or are already confirmed by the incoming snapshot.
    /// Returns `true` if at least one pending field remains active.
    fn reconcile(&mut self, f: &mut viz_core::Fixture, now: Instant) -> bool {
        if let Some((pos, ts)) = self.position {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || vec3_close(f.position, pos) {
                self.position = None;
            } else {
                f.position = viz_core::Vec3::new(pos[0], pos[1], pos[2]);
            }
        }
        if let Some((fp, clear_link, ts)) = self.focus_point {
            if now.duration_since(ts) > OPTIMISTIC_GRACE
                || (vec3_close(f.focus_point, fp) && (!clear_link || f.focus_point_uid.is_empty()))
            {
                self.focus_point = None;
            } else {
                f.focus_point = viz_core::Vec3::new(fp[0], fp[1], fp[2]);
                if clear_link {
                    f.focus_point_uid.clear();
                }
            }
        }
        if let Some((ori, ts)) = self.orientation {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || ori_close(f.orientation, ori) {
                self.orientation = None;
            } else {
                f.orientation = viz_core::Orientation {
                    yaw: ori[0],
                    pitch: ori[1],
                    roll: ori[2],
                };
            }
        }
        if let Some((ang, ts)) = self.beam_angle {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || (f.beam_angle - ang).abs() < 1e-2 {
                self.beam_angle = None;
            } else {
                f.beam_angle = ang;
            }
        }
        if let Some((ratio, ts)) = self.beam_ratio {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || (f.beam_ratio - ratio).abs() < 1e-3 {
                self.beam_ratio = None;
            } else {
                f.beam_ratio = ratio;
            }
        }
        if let Some((rot, ts)) = self.beam_rotation {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || (f.beam_rotation - rot).abs() < 1e-2 {
                self.beam_rotation = None;
            } else {
                f.beam_rotation = rot;
            }
        }
        if let Some((sh, ts)) = self.shutters {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || shutters_close(&f.shutters, &sh) {
                self.shutters = None;
            } else {
                f.shutters = sh;
            }
        }
        if let Some((ref g, ts)) = self.gel {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || f.gel == *g {
                self.gel = None;
            } else {
                f.gel.clone_from(g);
                if g.is_empty() {
                    f.gel_color.clear();
                }
            }
        }
        if let Some((ref n, ts)) = self.notes {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || f.notes == *n {
                self.notes = None;
            } else {
                f.notes.clone_from(n);
            }
        }
        if let Some((ref sg, ts)) = self.static_gobo {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || f.static_gobo == *sg {
                self.static_gobo = None;
            } else {
                f.static_gobo.clone_from(sg);
            }
        }
        if let Some((rot, ts)) = self.static_gobo_rotation {
            if now.duration_since(ts) > OPTIMISTIC_GRACE
                || (f.static_gobo_rotation - rot).abs() < 1e-2
            {
                self.static_gobo_rotation = None;
            } else {
                f.static_gobo_rotation = rot;
            }
        }
        if let Some((iris, ts)) = self.static_iris {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || (f.static_iris - iris).abs() < 1e-2 {
                self.static_iris = None;
            } else {
                f.static_iris = iris;
            }
        }
        if let Some((soft, ts)) = self.beam_softness {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || (f.beam_softness - soft).abs() < 1e-2 {
                self.beam_softness = None;
            } else {
                f.beam_softness = soft;
            }
        }
        if let Some((ref accs, ts)) = self.accessories {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || f.accessories == *accs {
                self.accessories = None;
            } else {
                f.accessories.clone_from(accs);
            }
        }
        if let Some((pl, ts)) = self.placed {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || f.placed == pl {
                self.placed = None;
            } else {
                f.placed = pl;
            }
        }
        self.position.is_some()
            || self.focus_point.is_some()
            || self.orientation.is_some()
            || self.beam_angle.is_some()
            || self.beam_ratio.is_some()
            || self.beam_rotation.is_some()
            || self.shutters.is_some()
            || self.gel.is_some()
            || self.notes.is_some()
            || self.static_gobo.is_some()
            || self.static_gobo_rotation.is_some()
            || self.static_iris.is_some()
            || self.beam_softness.is_some()
            || self.accessories.is_some()
            || self.placed.is_some()
    }
}

/// Shared state between the receiver thread and the UI.
#[derive(Clone, Default)]
pub struct SharedState(Arc<RwLock<Inner>>);

impl SharedState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_universe(&self, id: u16, frame: DmxFrame) {
        if let Ok(mut s) = self.0.write() {
            s.universes.insert(id, frame);
            s.status.frames += 1;
        }
    }

    pub fn remove_universe(&self, id: u16) {
        if let Ok(mut s) = self.0.write() {
            s.universes.remove(&id);
        }
    }

    /// Retain only universes in the given list (those OLC declares active).
    pub fn retain_universes(&self, keep: &[u16]) {
        if let Ok(mut s) = self.0.write() {
            s.universes.retain(|id, _| keep.contains(id));
        }
    }

    pub fn clear_universes(&self) {
        if let Ok(mut s) = self.0.write() {
            s.universes.clear();
        }
    }

    pub fn set_command_error(&self, err: Option<String>) {
        if let Ok(mut s) = self.0.write() {
            s.last_command_error = err;
        }
    }

    pub fn last_command_error(&self) -> Option<String> {
        self.0
            .read()
            .ok()
            .and_then(|s| s.last_command_error.clone())
    }

    pub fn set_pending_select_id(&self, id: Option<String>) {
        if let Ok(mut s) = self.0.write() {
            s.pending_select_id = id;
        }
    }

    pub fn take_pending_select_id(&self) -> Option<String> {
        self.0
            .write()
            .ok()
            .and_then(|mut s| s.pending_select_id.take())
    }

    pub fn set_patch(&self, mut patch: Patch) {
        if let Ok(mut s) = self.0.write() {
            if !s.optimistic_edits.is_empty() {
                let now = Instant::now();
                s.optimistic_edits.retain(|fid, ov| {
                    if let Some(f) = patch.fixtures.iter_mut().find(|f| &f.id == fid) {
                        ov.reconcile(f, now)
                    } else {
                        false
                    }
                });
            }
            s.patch = Arc::new(patch);
        }
    }

    /// Optimistically create or update a 2D/3D background underlay locally.
    pub fn apply_underlay_upsert_local(&self, underlay: viz_core::PlanUnderlay) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(existing) = next.underlays.iter_mut().find(|u| u.uid == underlay.uid) {
                *existing = underlay;
            } else {
                next.underlays.push(underlay);
            }
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically delete a background underlay locally by uid.
    pub fn apply_underlay_delete_local(&self, uid: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            next.underlays.retain(|u| u.uid != uid);
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically update `stage.user_origin` in the local cached `Patch`.
    pub fn apply_user_origin_local(&self, origin: [f32; 2]) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            next.stage.user_origin = origin;
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically update fixture properties in the local cached `Patch`
    /// and record an anti-bounce overlay so in-flight stale ZMQ snapshots never
    /// snap sliders or 3D/2D previews back during continuous edits.
    pub fn apply_fixture_edit_local(&self, fixture_id: &str, edit: FixtureLocalEdit) {
        if let Ok(mut s) = self.0.write() {
            let now = Instant::now();
            let mut next = (*s.patch).clone();
            if let Some(f) = next.fixtures.iter_mut().find(|f| f.id == fixture_id) {
                let ov = s
                    .optimistic_edits
                    .entry(fixture_id.to_string())
                    .or_default();
                if let Some(pos) = edit.position {
                    f.position = viz_core::Vec3::new(pos[0], pos[1], pos[2]);
                    ov.position = Some((pos, now));
                    if edit.placed.is_none() {
                        f.placed = true;
                        ov.placed = Some((true, now));
                    }
                }
                if let Some(pl) = edit.placed {
                    f.placed = pl;
                    ov.placed = Some((pl, now));
                }
                if let Some(fp) = edit.focus_point {
                    f.focus_point = viz_core::Vec3::new(fp[0], fp[1], fp[2]);
                    if edit.clear_focus_link {
                        f.focus_point_uid.clear();
                    }
                    ov.focus_point = Some((fp, edit.clear_focus_link, now));
                }
                if let Some(ori) = edit.orientation {
                    f.orientation = viz_core::Orientation {
                        yaw: ori[0],
                        pitch: ori[1],
                        roll: ori[2],
                    };
                    ov.orientation = Some((ori, now));
                }
                if let Some(ang) = edit.beam_angle {
                    f.beam_angle = ang;
                    ov.beam_angle = Some((ang, now));
                }
                if let Some(ratio) = edit.beam_ratio {
                    f.beam_ratio = ratio;
                    ov.beam_ratio = Some((ratio, now));
                }
                if let Some(rot) = edit.beam_rotation {
                    f.beam_rotation = rot;
                    ov.beam_rotation = Some((rot, now));
                }
                if let Some(sh) = edit.shutters {
                    f.shutters = sh;
                    ov.shutters = Some((sh, now));
                }
                if let Some(gel) = edit.gel {
                    if gel.is_empty() {
                        f.gel_color.clear();
                    }
                    f.gel.clone_from(&gel);
                    ov.gel = Some((gel, now));
                }
                if let Some(notes) = edit.notes {
                    f.notes.clone_from(&notes);
                    ov.notes = Some((notes, now));
                }
                if let Some(sg) = edit.static_gobo {
                    f.static_gobo.clone_from(&sg);
                    ov.static_gobo = Some((sg, now));
                }
                if let Some(rot) = edit.static_gobo_rotation {
                    f.static_gobo_rotation = rot;
                    ov.static_gobo_rotation = Some((rot, now));
                }
                if let Some(iris) = edit.static_iris {
                    f.static_iris = iris;
                    ov.static_iris = Some((iris, now));
                }
                if let Some(soft) = edit.beam_softness {
                    f.beam_softness = soft;
                    ov.beam_softness = Some((soft, now));
                }
                if let Some(accs) = edit.accessories {
                    f.accessories.clone_from(&accs);
                    ov.accessories = Some((accs, now));
                }
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update fixture 3D positions in the local cached `Patch`
    /// so drag-drop never snaps back while waiting for the async ZMQ snapshot.
    pub fn apply_fixture_positions_local(&self, updates: &[(String, [f32; 3])]) {
        if updates.is_empty() {
            return;
        }
        if let Ok(mut s) = self.0.write() {
            let now = Instant::now();
            let mut next = (*s.patch).clone();
            for (fid, pos) in updates {
                if let Some(f) = next.fixtures.iter_mut().find(|f| &f.id == fid) {
                    f.position = viz_core::Vec3::new(pos[0], pos[1], pos[2]);
                    f.placed = true;
                    let ov = s.optimistic_edits.entry(fid.clone()).or_default();
                    ov.position = Some((*pos, now));
                    ov.placed = Some((true, now));
                }
            }
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically update fixture focus points in the local cached `Patch`.
    pub fn apply_fixture_focus_local(&self, updates: &[(String, [f32; 3])]) {
        if updates.is_empty() {
            return;
        }
        if let Ok(mut s) = self.0.write() {
            let now = Instant::now();
            let mut next = (*s.patch).clone();
            for (fid, fp) in updates {
                if let Some(f) = next.fixtures.iter_mut().find(|f| &f.id == fid) {
                    f.focus_point = viz_core::Vec3::new(fp[0], fp[1], fp[2]);
                    f.focus_point_uid.clear();
                    let ov = s.optimistic_edits.entry(fid.clone()).or_default();
                    ov.focus_point = Some((*fp, true, now));
                }
            }
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically upsert a plan layer in the local cached `Patch`.
    pub fn apply_layer_local(&self, layer: viz_core::PlanLayer) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if next.layers.is_empty() {
                next.layers = viz_core::default_plan_layers();
            }
            if let Some(existing) = next.layers.iter_mut().find(|l| l.id == layer.id) {
                *existing = layer;
            } else {
                next.layers.push(layer);
            }
            next.layers.sort_by_key(|l| l.order);
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically remove a user plan layer and reassign its fixtures/pipes locally.
    pub fn apply_layer_delete_local(&self, id: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            next.layers.retain(|l| l.id != id || l.builtin);
            for f in &mut next.fixtures {
                if f.layer == id {
                    f.layer.clear();
                }
            }
            for p in &mut next.pipes {
                if p.layer == id {
                    p.layer.clear();
                }
            }
            for d in &mut next.draperies {
                if d.layer == id {
                    d.layer.clear();
                }
            }
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically update a fixture's assigned layer locally.
    pub fn apply_fixture_layer_local(&self, fixture_id: &str, layer: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(f) = next.fixtures.iter_mut().find(|f| f.id == fixture_id) {
                f.layer = layer.to_string();
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update a pipe's assigned layer locally.
    pub fn apply_pipe_layer_local(&self, uid: &str, layer: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(p) = next.pipes.iter_mut().find(|p| p.uid == uid) {
                p.layer = layer.to_string();
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update a drapery locally so 2D/3D UI never snaps back while waiting for ZMQ.
    pub fn apply_drapery_local(&self, updated: viz_core::Drapery) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(d) = next.draperies.iter_mut().find(|d| d.uid == updated.uid) {
                *d = updated;
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update an existing `SceneObject` locally.
    pub fn apply_scene_object_local(&self, updated: viz_core::SceneObject) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(o) = next.scene_objects.iter_mut().find(|o| o.uid == updated.uid) {
                *o = updated;
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically delete a `SceneObject` locally.
    pub fn apply_scene_object_delete_local(&self, uid: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            let before = next.scene_objects.len();
            next.scene_objects.retain(|o| o.uid != uid);
            if next.scene_objects.len() != before {
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically remove a drapery locally.
    pub fn apply_drapery_delete_local(&self, uid: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            let before = next.draperies.len();
            next.draperies.retain(|d| d.uid != uid);
            if next.draperies.len() != before {
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update a named focus point and re-aim all linked fixtures locally.
    pub fn apply_focus_point_local(&self, updated: viz_core::FocusPoint) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(fp) = next
                .focus_points
                .iter_mut()
                .find(|fp| fp.uid == updated.uid)
            {
                let new_pos = viz_core::Vec3::new(updated.x, updated.y, updated.z);
                let uid = updated.uid.clone();
                *fp = updated;
                for f in &mut next.fixtures {
                    if f.focus_point_uid == uid {
                        f.focus_point = new_pos;
                    }
                }
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically delete a named focus point and detach linked fixtures locally.
    pub fn apply_focus_point_delete_local(&self, uid: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            let before = next.focus_points.len();
            next.focus_points.retain(|fp| fp.uid != uid);
            if next.focus_points.len() != before {
                for f in &mut next.fixtures {
                    if f.focus_point_uid == uid {
                        f.focus_point_uid.clear();
                    }
                }
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update a persistent 2D annotation locally for smooth dragging.
    pub fn apply_annotation_local(&self, updated: viz_core::PlanAnnotation) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(a) = next.annotations.iter_mut().find(|a| a.uid == updated.uid) {
                *a = updated;
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically remove a persistent 2D annotation locally.
    pub fn apply_annotation_delete_local(&self, uid: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            let before = next.annotations.len();
            next.annotations.retain(|a| a.uid != uid);
            if next.annotations.len() != before {
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically link or unlink a fixture to a named focus point locally.
    pub fn apply_fixture_focus_link_local(
        &self,
        fixture_id: &str,
        focus_point_uid: &str,
        focus_pos: Option<[f32; 3]>,
    ) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(f) = next.fixtures.iter_mut().find(|f| f.id == fixture_id) {
                f.focus_point_uid = focus_point_uid.to_string();
                if let Some(p) = focus_pos {
                    f.focus_point = viz_core::Vec3::new(p[0], p[1], p[2]);
                }
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update an explicit lighting pipe (and optionally rigged fixtures)
    /// in the local cached `Patch` so 2D/3D UI never snaps back while waiting for ZMQ.
    pub fn apply_pipe_local(&self, uid: &str, p0: [f32; 3], p1: [f32; 3], move_fixtures: bool) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            let Some(pipe) = next.pipes.iter_mut().find(|p| p.uid == uid) else {
                return;
            };
            let old_pipe = pipe.clone();
            let old_p0 = old_pipe.p0();
            let old_p1 = old_pipe.p1();

            let np0 = [p0[0], p0[1], p0[2].max(0.0)];
            let np1 = [p1[0], p1[1], p1[2].max(0.0)];
            pipe.x_min = np0[0];
            pipe.x_max = np1[0];
            pipe.y = np0[1];
            pipe.z = np0[2];
            pipe.y2 = ((np1[1] - np0[1]).abs() > 1e-4).then_some(np1[1]);
            pipe.z2 = ((np1[2] - np0[2]).abs() > 1e-4).then_some(np1[2]);

            let d0 = [np0[0] - old_p0[0], np0[1] - old_p0[1], np0[2] - old_p0[2]];
            let d1 = [np1[0] - old_p1[0], np1[1] - old_p1[1], np1[2] - old_p1[2]];
            let is_pure_translation = (d0[0] - d1[0]).abs() <= 1e-3
                && (d0[1] - d1[1]).abs() <= 1e-3
                && (d0[2] - d1[2]).abs() <= 1e-3;
            let [dx, dy, dz] = if is_pure_translation {
                d0
            } else {
                [0.0, 0.0, 0.0]
            };
            if move_fixtures && (dx.abs() > 1e-5 || dy.abs() > 1e-5 || dz.abs() > 1e-5) {
                for f in &mut next.fixtures {
                    let (_, cz, dist_xy, _) =
                        old_pipe.project_point_2d([f.position.x, f.position.y]);
                    if dist_xy <= 0.40 && (f.position.z - cz).abs() <= 0.45 {
                        f.position.x += dx;
                        f.position.y += dy;
                        f.position.z = (f.position.z + dz).max(0.0);
                    }
                }
            }
            s.patch = Arc::new(next);
        }
    }

    pub fn set_connected(&self, connected: bool) {
        if let Ok(mut s) = self.0.write() {
            s.status.connected = connected;
        }
    }

    pub fn set_hz(&self, hz: f32) {
        if let Ok(mut s) = self.0.write() {
            s.status.hz = hz;
        }
    }

    pub fn set_command_sender(&self, tx: Option<UnboundedSender<VizCommand>>) {
        if let Ok(mut s) = self.0.write() {
            s.cmd_tx = tx;
        }
    }

    /// Asynchronously send a command to OLC. `false` if no active transport.
    pub fn send_command(&self, cmd: VizCommand) -> bool {
        let tx = self.0.read().ok().and_then(|s| s.cmd_tx.clone());
        match tx {
            Some(tx) => tx.send(cmd).is_ok(),
            None => false,
        }
    }

    pub fn gobo_images(&self) -> Arc<HashMap<String, Vec<u8>>> {
        self.0
            .read()
            .map(|s| s.gobo_images.clone())
            .unwrap_or_default()
    }

    pub fn scenery(&self) -> Arc<Vec<SceneryMesh>> {
        self.0.read().map(|s| s.scenery.clone()).unwrap_or_default()
    }

    pub fn scene_assets(&self) -> Arc<HashMap<String, viz_core::SceneAsset>> {
        self.0
            .read()
            .map(|s| s.scene_assets.clone())
            .unwrap_or_default()
    }

    pub fn scene_assets_hash(&self) -> String {
        self.0
            .read()
            .map(|s| s.scene_assets_hash.clone())
            .unwrap_or_default()
    }

    pub fn set_scene_assets(&self, hash: String, assets: HashMap<String, viz_core::SceneAsset>) {
        if let Ok(mut s) = self.0.write() {
            s.scene_assets_hash = hash;
            s.scene_assets = Arc::new(assets);
        }
    }

    pub fn set_scenery(&self, meshes: Vec<SceneryMesh>) {
        if let Ok(mut s) = self.0.write() {
            s.scenery = Arc::new(meshes);
        }
    }

    pub fn has_gobo_image(&self, gobo_id: &str) -> bool {
        self.0
            .read()
            .is_ok_and(|s| s.gobo_images.contains_key(gobo_id))
    }

    pub fn insert_gobo_image(&self, gobo_id: String, bytes: Vec<u8>) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.gobo_images).clone();
            next.insert(gobo_id, bytes);
            s.gobo_images = Arc::new(next);
        }
    }

    pub fn fixture_models(
        &self,
    ) -> Arc<HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>> {
        self.0
            .read()
            .map(|s| s.fixture_models.clone())
            .unwrap_or_default()
    }

    pub fn has_or_failed_fixture_model(&self, gdtf_id: &str, quality: FixtureModelQuality) -> bool {
        self.0.read().is_ok_and(|s| {
            let key = (gdtf_id.to_string(), quality);
            s.fixture_models.contains_key(&key) || s.unavailable_models.contains(&key)
        })
    }

    pub fn insert_fixture_model(
        &self,
        gdtf_id: String,
        quality: FixtureModelQuality,
        model: FixtureModel3D,
    ) {
        if let Ok(mut s) = self.0.write() {
            let key = (gdtf_id, quality);
            s.unavailable_models.remove(&key);
            let mut next = (*s.fixture_models).clone();
            next.insert(key, Arc::new(model));
            s.fixture_models = Arc::new(next);
        }
    }

    pub fn mark_fixture_model_unavailable(&self, gdtf_id: String, quality: FixtureModelQuality) {
        if let Ok(mut s) = self.0.write() {
            s.unavailable_models.insert((gdtf_id, quality));
        }
    }

    pub fn clear_unavailable_models(&self) {
        if let Ok(mut s) = self.0.write() {
            s.unavailable_models.clear();
        }
    }

    pub fn model_quality(&self) -> FixtureModelQuality {
        self.0.read().map(|s| s.model_quality).unwrap_or_default()
    }

    pub fn set_model_quality(&self, quality: FixtureModelQuality) {
        if let Ok(mut s) = self.0.write() {
            s.model_quality = quality;
        }
        if quality != FixtureModelQuality::Procedural {
            self.send_command(VizCommand::FetchGdtfModels { quality });
        }
    }

    /// Generate a demo signal (moving heads + 3D patch on universe 1)
    /// for developing the UI without OLC.
    pub fn spawn_demo(&self) -> std::thread::JoinHandle<()> {
        use viz_core::{DmxAddress, DmxChannel, Fixture, FixtureType, Orientation, Stage, Vec3};

        let demo_patch = Patch {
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
                    id: "demo:1".into(),
                    channel: Some(1),
                    unit: Some(1),
                    name: "Moving Head SL".into(),
                    model: String::new(),
                    fixture_type: FixtureType::MovingHead,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress {
                        universe: 1,
                        channel: 1,
                    }),
                    footprint: Some(6),
                    position: Vec3::new(-3.5, 2.0, 5.0),
                    focus_point: Vec3::new(-1.0, 0.0, 0.0),
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 22.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: None,
                    beam_ratio: 1.0,
                    beam_rotation: 0.0,
                    shutters: Default::default(),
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
                            channel_type: "green".into(),
                            universe: 1,
                            address: 3,
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "blue".into(),
                            universe: 1,
                            address: 4,
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "pan".into(),
                            universe: 1,
                            address: 5,
                            physical_min: Some(-90.0),
                            physical_max: Some(90.0),
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "tilt".into(),
                            universe: 1,
                            address: 6,
                            physical_min: Some(0.0),
                            physical_max: Some(75.0),
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "gobo_wheel".into(),
                            label: "Gobo_Select".into(),
                            universe: 1,
                            address: 18,
                            ranges: vec![
                                viz_core::ChannelRange {
                                    label: "Stars".into(),
                                    min: 0,
                                    max: 63,
                                    gobo_id: "builtin:stars".into(),
                                    ..Default::default()
                                },
                                viz_core::ChannelRange {
                                    label: "Radial".into(),
                                    min: 64,
                                    max: 127,
                                    gobo_id: "builtin:radial".into(),
                                    ..Default::default()
                                },
                                viz_core::ChannelRange {
                                    label: "Grid".into(),
                                    min: 128,
                                    max: 191,
                                    gobo_id: "builtin:grid".into(),
                                    ..Default::default()
                                },
                                viz_core::ChannelRange {
                                    label: "Breakup".into(),
                                    min: 192,
                                    max: 255,
                                    gobo_id: "builtin:breakup".into(),
                                    ..Default::default()
                                },
                            ],
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "generic".into(),
                            label: "gobo_index/speed".into(),
                            universe: 1,
                            address: 19,
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "frost".into(),
                            label: "Frost".into(),
                            universe: 1,
                            address: 20,
                            ..Default::default()
                        },
                    ],
                    static_gobo: String::new(),
                    static_gobo_rotation: 0.0,
                    static_iris: 100.0,
                    beam_softness: 0.0,
                    accessories: Vec::new(),
                    gel: String::new(),
                    gel_color: String::new(),
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
                Fixture {
                    id: "demo:2".into(),
                    channel: Some(2),
                    unit: Some(2),
                    name: "Moving Head SR".into(),
                    model: String::new(),
                    fixture_type: FixtureType::MovingHead,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress {
                        universe: 1,
                        channel: 7,
                    }),
                    footprint: Some(6),
                    position: Vec3::new(3.5, 2.0, 5.0),
                    focus_point: Vec3::new(1.0, 0.0, 0.0),
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 22.0,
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
                            address: 7,
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "red".into(),
                            universe: 1,
                            address: 8,
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "green".into(),
                            universe: 1,
                            address: 9,
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "blue".into(),
                            universe: 1,
                            address: 10,
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "pan".into(),
                            universe: 1,
                            address: 11,
                            physical_min: Some(-90.0),
                            physical_max: Some(90.0),
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "tilt".into(),
                            universe: 1,
                            address: 12,
                            physical_min: Some(0.0),
                            physical_max: Some(75.0),
                            ..Default::default()
                        },
                    ],
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
                Fixture {
                    id: "demo:3".into(),
                    channel: Some(3),
                    unit: Some(3),
                    name: "Front Center".into(),
                    model: String::new(),
                    fixture_type: FixtureType::LedPar,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress {
                        universe: 1,
                        channel: 13,
                    }),
                    footprint: Some(4),
                    position: Vec3::new(0.0, -4.0, 4.5),
                    focus_point: Vec3::new(0.0, 0.0, 0.0),
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 32.0,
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
                            address: 13,
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "red".into(),
                            universe: 1,
                            address: 14,
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "green".into(),
                            universe: 1,
                            address: 15,
                            ..Default::default()
                        },
                        DmxChannel {
                            channel_type: "blue".into(),
                            universe: 1,
                            address: 16,
                            ..Default::default()
                        },
                    ],
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
                Fixture {
                    id: "demo:4".into(),
                    channel: Some(4),
                    unit: Some(4),
                    name: "Douche Jardin".into(),
                    model: String::new(),
                    fixture_type: FixtureType::Dimmer,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress {
                        universe: 1,
                        channel: 17,
                    }),
                    footprint: Some(1),
                    position: Vec3::new(-2.5, 0.0, 5.5),
                    focus_point: Vec3::new(-2.5, 0.0, 0.0),
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 28.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: None,
                    beam_ratio: 1.0,
                    beam_rotation: 0.0,
                    shutters: Default::default(),
                    static_gobo: "builtin:breakup".into(),
                    static_gobo_rotation: 0.0,
                    static_iris: 100.0,
                    beam_softness: 0.0,
                    accessories: Vec::new(),
                    gel: String::new(),
                    gel_color: String::new(),
                    channels: vec![DmxChannel {
                        channel_type: "intensity".into(),
                        universe: 1,
                        address: 17,
                        ..Default::default()
                    }],
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
            ],
        };
        self.set_patch(demo_patch);

        let state = self.clone();
        std::thread::spawn(move || {
            state.set_connected(true);
            state.set_hz(44.0);
            let mut t: f32 = 0.0;
            loop {
                let mut frame = [0u8; DMX_CHANNELS];
                // Lyre 1 : bleu/cyan oscillant
                frame[0] = 240;
                frame[1] = 40;
                frame[2] = 180;
                frame[3] = 255;
                frame[4] = (128.0 + 40.0 * t.sin()) as u8;
                frame[5] = (140.0 + 35.0 * (t * 0.7).cos()) as u8;
                // Lyre 2 : magenta/ambre oscillant
                frame[6] = 240;
                frame[7] = 255;
                frame[8] = 60;
                frame[9] = 170;
                frame[10] = (128.0 - 40.0 * t.sin()) as u8;
                frame[11] = (140.0 + 35.0 * (t * 0.7).cos()) as u8;
                // Front center: warm white
                frame[12] = 220;
                frame[13] = 255;
                frame[14] = 230;
                frame[15] = 200;
                // Wash
                frame[16] = (140.0 + 110.0 * (t * 0.5).sin().abs()) as u8;
                // Moving Head 1 gobo wheel: slow cycle over 4 gobos + continuous rotation + light frost
                frame[17] = (((t * 0.25) as u32 % 4) * 64 + 20) as u8;
                frame[18] = 175;
                frame[19] = (30.0 * (t * 0.4).sin().abs()) as u8;

                state.set_universe(1, frame);
                t += 0.04;
                std::thread::sleep(std::time::Duration::from_millis(23));
            }
        })
    }
}

impl DmxSource for SharedState {
    fn universe(&self, id: u16) -> Option<DmxFrame> {
        self.0.read().ok()?.universes.get(&id).copied()
    }

    fn universes(&self) -> Vec<u16> {
        let mut ids: Vec<u16> = self
            .0
            .read()
            .map(|s| s.universes.keys().copied().collect())
            .unwrap_or_default();
        ids.sort_unstable();
        ids
    }

    fn patch(&self) -> Arc<Patch> {
        self.0.read().map(|s| s.patch.clone()).unwrap_or_default()
    }

    fn patch_version(&self) -> u64 {
        self.0.read().map_or(0, |s| s.patch.version)
    }

    fn status(&self) -> SourceStatus {
        self.0.read().map(|s| s.status).unwrap_or_default()
    }
}
