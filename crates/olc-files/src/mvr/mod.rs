//! DIN SPEC 15801 (MVR) `GeneralSceneDescription.xml`, embedded GDTF, and 3D mesh importer.

pub mod glb;
pub mod matrix;
pub mod mesh3ds;

use std::collections::{BTreeMap, HashMap};

use olc_devices::builtin::dimmer_definition;
use olc_devices::{DmxAddress, FixtureDefinition, FixtureLibrary, LightingDevice, PatchPart};
use olc_show::{Lightshow, ShowDrapery, ShowFocusPoint, ShowMesh, ShowTruss, StageConfig};
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::error::FileError;
use crate::gdtf::parse_gdtf_bytes;
use crate::zip_reader::ZipArchive;

pub use glb::{MvrMesh, compute_smooth_normals, decode_glb, decode_gltf};
pub use matrix::{
    IDENTITY, Mat4x3, apply_mat_to_normal, apply_mat_to_point, cie_xyy_to_hex, matrix_to_pos_ori,
    mul_mvr_matrix, parse_mvr_matrix, parse_mvr_matrix_translation,
};
pub use mesh3ds::decode_3ds;

/// Parsed fixture entry inside an MVR scene.
#[derive(Debug, Clone, PartialEq)]
pub struct MvrFixture {
    pub uuid: String,
    pub name: String,
    pub fixture_id: Option<u32>,
    pub gdtf_spec: String,
    pub gdtf_mode: String,
    pub position: [f32; 3],
    pub orientation: [f32; 3],
    pub focus_point: Option<[f32; 3]>,
    pub focus_uuid: Option<String>,
    pub address: Option<DmxAddress>,
    pub addresses: Vec<DmxAddress>,
    pub layer: String,
    pub class_name: String,
    pub position_name: String,
    pub gel: String,
    pub gel_color: String,
    pub is_accessory: bool,
}

/// Parsed `<FocusPoint>` target inside an MVR scene.
#[derive(Debug, Clone, PartialEq)]
pub struct MvrFocusPoint {
    pub uuid: String,
    pub name: String,
    pub position: [f32; 3],
}

/// Parsed `<Truss>` or `<Support>` structural element inside an MVR scene.
#[derive(Debug, Clone, PartialEq)]
pub struct MvrTruss {
    pub uuid: String,
    pub name: String,
    pub layer: String,
    pub position: [f32; 3],
    pub orientation: [f32; 3],
}

/// Detected curtain / masking drapery derived from MVR scenery meshes.
#[derive(Debug, Clone, PartialEq)]
pub struct MvrDrapery {
    pub name: String,
    pub layer: String,
    pub kind: String,
    pub position: [f32; 3],
    pub size: [f32; 3],
    pub color: [f32; 3],
}

/// Parsed MVR scene containing layers, fixtures, focus points, trusses, 3D meshes, draperies, and embedded `.gdtf` definitions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MvrScene {
    pub layers: Vec<String>,
    pub fixtures: Vec<MvrFixture>,
    pub focus_points: Vec<MvrFocusPoint>,
    pub trusses: Vec<MvrTruss>,
    pub meshes: Vec<MvrMesh>,
    pub draperies: Vec<MvrDrapery>,
    pub universe_map: BTreeMap<u16, String>,
    pub embedded_gdtfs: BTreeMap<String, FixtureDefinition>,
    /// Internal geometry references `(file_path, world_mat, name, layer)` resolved during [`parse_mvr_bytes`].
    geometry_refs: Vec<GeometryRef>,
}

#[derive(Debug, Clone, PartialEq)]
struct GeometryRef {
    file: String,
    world_mat: Mat4x3,
    name: String,
    layer: String,
}

#[derive(Debug, Default)]
struct XmlNode {
    tag: String,
    attrs: HashMap<String, String>,
    text: String,
    children: Vec<XmlNode>,
}

impl XmlNode {
    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).map(String::as_str)
    }

    fn child(&self, tag: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.tag == tag)
    }

    fn child_text(&self, tag: &str) -> Option<&str> {
        self.child(tag)
            .map(|c| c.text.trim())
            .filter(|s| !s.is_empty())
    }
}

fn parse_xml_tree(xml: &str) -> Result<XmlNode, FileError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut stack: Vec<XmlNode> = Vec::new();
    let mut root: Option<XmlNode> = None;
    let mut buf = Vec::new();

    let extract_attrs = |e: &quick_xml::events::BytesStart<'_>| -> HashMap<String, String> {
        let mut map = HashMap::new();
        for a in e.attributes().flatten() {
            let k = String::from_utf8_lossy(a.key.as_ref()).into_owned();
            if let Ok(v) = a.normalized_value(quick_xml::XmlVersion::Explicit1_0) {
                map.insert(k, v.into_owned());
            }
        }
        map
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                stack.push(XmlNode {
                    tag,
                    attrs: extract_attrs(e),
                    text: String::new(),
                    children: Vec::new(),
                });
            }
            Ok(Event::Empty(ref e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let node = XmlNode {
                    tag,
                    attrs: extract_attrs(e),
                    text: String::new(),
                    children: Vec::new(),
                };
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else if root.is_none() {
                    root = Some(node);
                }
            }
            Ok(Event::Text(ref t)) => {
                if let Some(top) = stack.last_mut()
                    && let Ok(txt) = std::str::from_utf8(t.as_ref())
                {
                    top.text.push_str(txt);
                }
            }
            Ok(Event::End(_)) => {
                if let Some(node) = stack.pop() {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(node);
                    } else {
                        root = Some(node);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(FileError::InvalidFormat(format!("MVR XML error: {err}"))),
            _ => {}
        }
        buf.clear();
    }

    root.ok_or_else(|| FileError::InvalidFormat("Empty MVR XML".into()))
}

/// Parse an MVR DMX address (`"513"` linear or `"2.1"` universe.channel).
pub fn parse_mvr_dmx_address(raw: &str) -> Option<DmxAddress> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((u_str, ch_str)) = trimmed.split_once('.') {
        let u = u_str.trim().parse::<u16>().ok()?;
        let ch = ch_str.trim().parse::<u16>().ok()?;
        return DmxAddress::new(u, ch).ok();
    }
    let val = trimmed.parse::<u32>().ok()?;
    if val == 0 {
        return None;
    }
    let zero = val - 1;
    let universe = u16::try_from(zero / 512 + 1).ok()?;
    let addr = u16::try_from(zero % 512 + 1).ok()?;
    DmxAddress::new(universe, addr).ok()
}

fn is_annotation_layer(layer: &str) -> bool {
    let low = layer.trim().to_ascii_lowercase();
    matches!(
        low.as_str(),
        "annotation"
            | "annotations"
            | "text"
            | "dimensions"
            | "title block"
            | "notes"
            | "grid"
            | "plot"
            | "label"
            | "labels"
    )
}

fn is_accessory_fixture(name: &str, gdtf_spec: &str, has_dmx: bool) -> bool {
    if has_dmx {
        return false;
    }
    let hay = format!("{name} {gdtf_spec}").to_ascii_lowercase();
    [
        "barndoor",
        "barn door",
        "gel frame",
        "color frame",
        "top hat",
        "clamp",
        "safety",
        "coupler",
        "iris",
        "goboholder",
    ]
    .iter()
    .any(|kw| hay.contains(kw))
}

#[derive(Default)]
struct AuxData {
    classes: HashMap<String, String>,
    positions: HashMap<String, String>,
    symdefs: HashMap<String, Vec<(String, Mat4x3)>>,
}

fn collect_aux_data(root: &XmlNode) -> AuxData {
    let mut aux = AuxData::default();
    let Some(aux_node) = root
        .child("AUXData")
        .or_else(|| root.child("Scene").and_then(|s| s.child("AUXData")))
    else {
        return aux;
    };
    for child in &aux_node.children {
        match child.tag.as_str() {
            "Class" => {
                if let (Some(uuid), Some(name)) = (child.attr("uuid"), child.attr("name")) {
                    aux.classes.insert(uuid.to_string(), name.to_string());
                }
            }
            "Position" => {
                if let (Some(uuid), Some(name)) = (child.attr("uuid"), child.attr("name")) {
                    aux.positions.insert(uuid.to_string(), name.to_string());
                }
            }
            "Symdef" => {
                if let Some(uuid) = child.attr("uuid") {
                    let mut geoms = Vec::new();
                    collect_symdef_geometries(child, IDENTITY, &mut geoms);
                    aux.symdefs.insert(uuid.to_string(), geoms);
                }
            }
            _ => {}
        }
    }
    aux
}

fn collect_symdef_geometries(node: &XmlNode, parent_mat: Mat4x3, out: &mut Vec<(String, Mat4x3)>) {
    let local = node.child_text("Matrix").map_or(IDENTITY, parse_mvr_matrix);
    let world = mul_mvr_matrix(parent_mat, local);
    if node.tag == "Geometry3D"
        && let Some(file) = node.attr("fileName").or_else(|| node.attr("file"))
    {
        out.push((file.to_string(), world));
    }
    for ch in &node.children {
        collect_symdef_geometries(ch, world, out);
    }
}

fn parse_overwrites_gel(fixture_node: &XmlNode) -> String {
    let Some(overwrites) = fixture_node.child("Overwrites") else {
        return String::new();
    };
    for ow in &overwrites.children {
        if ow.tag == "Overwrite"
            && let Some(target) = ow.attr("target").or_else(|| ow.attr("universal"))
        {
            let trimmed = target.trim();
            if let Some(last) = trimmed.rsplit('.').next()
                && !last.is_empty()
            {
                return last.to_string();
            }
        }
    }
    String::new()
}

fn parse_custom_commands_gel(fixture_node: &XmlNode) -> String {
    let Some(cmds) = fixture_node.child("CustomCommands") else {
        return String::new();
    };
    for cmd in &cmds.children {
        if cmd.tag == "CustomCommand" {
            let txt = cmd.text.trim();
            if let Some((_, val)) = txt.split_once('=')
                && txt.to_ascii_lowercase().contains("gel")
            {
                return val.trim().to_string();
            }
        }
    }
    String::new()
}

fn parse_addresses(fixture_node: &XmlNode) -> Vec<DmxAddress> {
    let mut out = Vec::new();
    if let Some(addrs) = fixture_node.child("Addresses") {
        for ch in &addrs.children {
            if ch.tag == "Address"
                && let Some(addr) = parse_mvr_dmx_address(&ch.text)
            {
                out.push(addr);
            }
        }
    }
    out
}

fn collect_geometries(
    node: &XmlNode,
    world_mat: Mat4x3,
    name: &str,
    layer: &str,
    aux: &AuxData,
    out: &mut Vec<GeometryRef>,
) {
    if is_annotation_layer(layer) {
        return;
    }
    if let Some(geoms) = node.child("Geometries") {
        for g in &geoms.children {
            let g_mat = g.child_text("Matrix").map_or(IDENTITY, parse_mvr_matrix);
            let composed = mul_mvr_matrix(world_mat, g_mat);
            match g.tag.as_str() {
                "Geometry3D" => {
                    if let Some(file) = g.attr("fileName").or_else(|| g.attr("file")) {
                        out.push(GeometryRef {
                            file: file.to_string(),
                            world_mat: composed,
                            name: name.to_string(),
                            layer: layer.to_string(),
                        });
                    }
                }
                "Symbol" => {
                    if let Some(sym_uuid) = g.attr("symdef")
                        && let Some(sym_geoms) = aux.symdefs.get(sym_uuid)
                    {
                        for (file, s_mat) in sym_geoms {
                            out.push(GeometryRef {
                                file: file.clone(),
                                world_mat: mul_mvr_matrix(composed, *s_mat),
                                name: name.to_string(),
                                layer: layer.to_string(),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn walk_scene_node(
    node: &XmlNode,
    parent_mat: Mat4x3,
    current_layer: &str,
    aux: &AuxData,
    scene: &mut MvrScene,
) {
    let local = node.child_text("Matrix").map_or(IDENTITY, parse_mvr_matrix);
    let world = mul_mvr_matrix(parent_mat, local);
    let mut layer = current_layer.to_string();

    match node.tag.as_str() {
        "Layer" => {
            layer = node.attr("name").unwrap_or("Layer").to_string();
            if !scene.layers.contains(&layer) {
                scene.layers.push(layer.clone());
            }
        }
        "Fixture" => {
            let uuid = node.attr("uuid").unwrap_or_default().to_string();
            let name = node.attr("name").unwrap_or("Fixture").to_string();
            let align_mat = parse_alignments_matrix(node);
            let (position, orientation) = matrix_to_pos_ori(mul_mvr_matrix(world, align_mat));
            let addresses = parse_addresses(node);
            let gdtf_spec = node.child_text("GDTFSpec").unwrap_or_default().to_string();
            let gdtf_mode = node.child_text("GDTFMode").unwrap_or_default().to_string();
            let fixture_id = node
                .child_text("FixtureID")
                .and_then(|s| s.parse::<u32>().ok());
            let focus_uuid = node.child_text("Focus").map(str::to_string);
            let class_name = node
                .child_text("Classing")
                .and_then(|u| aux.classes.get(u))
                .cloned()
                .unwrap_or_default();
            let position_name = node
                .child_text("Position")
                .and_then(|u| aux.positions.get(u))
                .cloned()
                .unwrap_or_default();
            let mut gel = parse_overwrites_gel(node);
            if gel.is_empty() {
                gel = parse_custom_commands_gel(node);
            }
            let gel_color = node
                .child_text("Color")
                .and_then(cie_xyy_to_hex)
                .unwrap_or_default();
            let is_accessory = is_accessory_fixture(&name, &gdtf_spec, !addresses.is_empty());

            scene.fixtures.push(MvrFixture {
                uuid,
                name,
                fixture_id,
                gdtf_spec,
                gdtf_mode,
                position,
                orientation,
                focus_point: None,
                focus_uuid,
                address: addresses.first().copied(),
                addresses,
                layer: layer.clone(),
                class_name,
                position_name,
                gel,
                gel_color,
                is_accessory,
            });
        }
        "FocusPoint" => {
            let uuid = node.attr("uuid").unwrap_or_default().to_string();
            let name = node.attr("name").unwrap_or("FocusPoint").to_string();
            let (position, _) = matrix_to_pos_ori(world);
            scene.focus_points.push(MvrFocusPoint {
                uuid,
                name,
                position,
            });
        }
        "Truss" | "Support" => {
            let uuid = node.attr("uuid").unwrap_or_default().to_string();
            let name = node.attr("name").unwrap_or(&node.tag).to_string();
            let align_mat = parse_alignments_matrix(node);
            let aligned_world = mul_mvr_matrix(world, align_mat);
            let (position, orientation) = matrix_to_pos_ori(aligned_world);
            scene.trusses.push(MvrTruss {
                uuid,
                name: name.clone(),
                layer: layer.clone(),
                position,
                orientation,
            });
            collect_geometries(
                node,
                aligned_world,
                &name,
                &layer,
                aux,
                &mut scene.geometry_refs,
            );
        }
        "Protocols" | "Network" => {
            collect_protocols(node, scene);
        }
        "SceneObject" | "VideoScreen" => {
            let name = node.attr("name").unwrap_or(&node.tag).to_string();
            collect_geometries(node, world, &name, &layer, aux, &mut scene.geometry_refs);
        }
        _ => {}
    }

    for child in &node.children {
        if child.tag == "AUXData" || child.tag == "Matrix" || child.tag == "Geometries" {
            continue;
        }
        walk_scene_node(child, world, &layer, aux, scene);
    }
}

fn resolve_focus_points(scene: &mut MvrScene) {
    let fp_map: HashMap<String, [f32; 3]> = scene
        .focus_points
        .iter()
        .map(|fp| (fp.uuid.clone(), fp.position))
        .collect();

    for fix in &mut scene.fixtures {
        let Some(fuuid) = &fix.focus_uuid else {
            continue;
        };
        let Some(&target) = fp_map.get(fuuid) else {
            continue;
        };
        fix.focus_point = Some(target);
        // Compute aim orientation if no explicit rotation was set
        if fix.orientation == [0.0, 0.0, 0.0] {
            let dx = target[0] - fix.position[0];
            let dy = target[1] - fix.position[1];
            let dz = target[2] - fix.position[2];
            let horiz = (dx * dx + dy * dy).sqrt();
            if horiz > 1e-4 || dz.abs() > 1e-4 {
                let yaw = dy.atan2(dx).to_degrees();
                let pitch = (-dz).atan2(horiz).to_degrees();
                fix.orientation = [yaw, pitch, 0.0];
            }
        }
    }
}

fn classify_drapery(mesh: &MvrMesh) -> Option<MvrDrapery> {
    if mesh.vertices.is_empty() {
        return None;
    }
    let mut min_v = [f32::MAX; 3];
    let mut max_v = [f32::MIN; 3];
    for v in &mesh.vertices {
        for i in 0..3 {
            min_v[i] = min_v[i].min(v[i]);
            max_v[i] = max_v[i].max(v[i]);
        }
    }
    let sx = (max_v[0] - min_v[0]).abs();
    let sy = (max_v[1] - min_v[1]).abs();
    let sz = (max_v[2] - min_v[2]).abs();
    let pos = [
        (min_v[0] + max_v[0]) * 0.5,
        (min_v[1] + max_v[1]) * 0.5,
        (min_v[2] + max_v[2]) * 0.5,
    ];

    let hay = format!("{} {}", mesh.name, mesh.layer).to_ascii_lowercase();
    let keyword_match = [
        "drape",
        "curtain",
        "pendrillon",
        "border",
        "frise",
        "leg",
        "backdrop",
        "cyclo",
    ]
    .iter()
    .any(|kw| hay.contains(kw));

    let thin_vertical = (sx.min(sy) < 0.25) && sz >= 1.5 && sx.max(sy) >= 0.5;
    let is_dark = mesh.color[0] < 0.25 && mesh.color[1] < 0.25 && mesh.color[2] < 0.25;

    if keyword_match || (thin_vertical && is_dark) {
        let kind = if hay.contains("border") || hay.contains("frise") {
            "border"
        } else if hay.contains("cyclo") || hay.contains("backdrop") {
            "backdrop"
        } else {
            "curtain"
        };
        Some(MvrDrapery {
            name: mesh.name.clone(),
            layer: mesh.layer.clone(),
            kind: kind.to_string(),
            position: pos,
            size: [sx, sy, sz],
            color: mesh.color,
        })
    } else {
        None
    }
}

/// Parse `GeneralSceneDescription.xml` into an [`MvrScene`].
pub fn parse_mvr_xml(xml: &str) -> Result<MvrScene, FileError> {
    let root = parse_xml_tree(xml)?;
    let aux = collect_aux_data(&root);
    let mut scene = MvrScene::default();
    walk_scene_node(&root, IDENTITY, "Default", &aux, &mut scene);
    resolve_focus_points(&mut scene);
    Ok(scene)
}

struct ZipIndex {
    exact_lower: HashMap<String, String>,
    base_lower: HashMap<String, String>,
}

impl ZipIndex {
    fn from_zip(zip: &ZipArchive<'_>) -> Self {
        let entries = zip.entry_names();
        let mut exact_lower = HashMap::with_capacity(entries.len());
        let mut base_lower = HashMap::with_capacity(entries.len());
        for name in entries {
            let norm = name.replace('\\', "/").to_ascii_lowercase();
            let base = norm.rsplit('/').next().unwrap_or(&norm).to_string();
            exact_lower.insert(norm, name.to_string());
            base_lower.entry(base).or_insert_with(|| name.to_string());
        }
        Self {
            exact_lower,
            base_lower,
        }
    }

    fn resolve(&self, wanted: &str) -> Option<&str> {
        let norm = wanted.replace('\\', "/").to_ascii_lowercase();
        if let Some(exact) = self.exact_lower.get(&norm) {
            return Some(exact.as_str());
        }
        let base = norm.rsplit('/').next().unwrap_or(&norm);
        self.base_lower.get(base).map(String::as_str)
    }
}

/// Parse an `.mvr` ZIP archive from raw bytes, including embedded `.gdtf` and `.glb`/`.gltf`/`.3ds` 3D meshes.
pub fn parse_mvr_bytes(archive_bytes: &[u8]) -> Result<MvrScene, FileError> {
    let zip = ZipArchive::from_bytes(archive_bytes)?;
    let index = ZipIndex::from_zip(&zip);
    let xml_entry = index
        .resolve("GeneralSceneDescription.xml")
        .ok_or_else(|| FileError::InvalidFormat("Missing GeneralSceneDescription.xml".into()))?;
    let xml_bytes = zip.read_entry(xml_entry)?;
    let xml = String::from_utf8(xml_bytes).map_err(|e| {
        FileError::InvalidFormat(format!("GeneralSceneDescription.xml is not UTF-8: {e}"))
    })?;
    let mut scene = parse_mvr_xml(&xml)?;

    for name in zip.entry_names() {
        if name.to_ascii_lowercase().ends_with(".gdtf")
            && let Ok(gdtf_bytes) = zip.read_entry(name)
            && let Ok(def) = parse_gdtf_bytes(&gdtf_bytes)
        {
            scene.embedded_gdtfs.insert(name.to_string(), def);
        }
    }

    // Decode referenced 3D geometry meshes (.glb / .gltf / .3ds) with O(1) ZIP lookup and mesh cache
    let geom_refs = std::mem::take(&mut scene.geometry_refs);
    let mut mesh_cache: HashMap<String, Vec<MvrMesh>> = HashMap::new();
    for gref in geom_refs {
        let Some(entry_name) = index.resolve(&gref.file) else {
            continue;
        };
        if !mesh_cache.contains_key(entry_name) {
            let decoded = if let Ok(raw) = zip.read_entry(entry_name) {
                let lower = entry_name.to_ascii_lowercase();
                if lower.ends_with(".glb") {
                    decode_glb(&raw).unwrap_or_default()
                } else if lower.ends_with(".gltf") {
                    decode_gltf(&raw, None).unwrap_or_default()
                } else if lower.ends_with(".3ds") {
                    decode_3ds(&raw).unwrap_or_default()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };
            mesh_cache.insert(entry_name.to_string(), decoded);
        }
        let Some(cached_meshes) = mesh_cache.get(entry_name) else {
            continue;
        };
        for base_mesh in cached_meshes {
            let mut m = base_mesh.clone();
            if m.name.is_empty() || m.name == "Mesh" {
                m.name.clone_from(&gref.name);
            }
            m.layer.clone_from(&gref.layer);
            for v in &mut m.vertices {
                *v = apply_mat_to_point(gref.world_mat, *v);
            }
            for n in &mut m.normals {
                *n = apply_mat_to_normal(gref.world_mat, *n);
            }
            if let Some(drape) = classify_drapery(&m) {
                scene.draperies.push(drape);
            }
            scene.meshes.push(m);
        }
    }

    Ok(scene)
}

fn find_embedded_gdtf<'a>(
    embedded: &'a BTreeMap<String, FixtureDefinition>,
    spec: &str,
) -> Option<&'a FixtureDefinition> {
    if let Some(def) = embedded.get(spec) {
        return Some(def);
    }
    let norm = spec.replace('\\', "/").to_ascii_lowercase();
    let base = norm.rsplit('/').next().unwrap_or(&norm);
    embedded
        .iter()
        .find(|(k, _)| k.replace('\\', "/").to_ascii_lowercase() == norm)
        .or_else(|| {
            embedded.iter().find(|(k, _)| {
                k.replace('\\', "/")
                    .rsplit('/')
                    .next()
                    .unwrap_or(k)
                    .to_ascii_lowercase()
                    == base
            })
        })
        .map(|(_, v)| v)
}

/// Instantiate and patch every non-accessory [`MvrFixture`] into `show`, returning the count imported.
pub fn import_mvr_into_show(
    scene: &MvrScene,
    show: &mut Lightshow,
    library: &FixtureLibrary,
) -> usize {
    let fallback_dimmer = dimmer_definition();
    let mut next_id = show
        .patch
        .iter()
        .map(|(&id, _)| id)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let mut imported = 0usize;

    for mvr_fix in &scene.fixtures {
        if mvr_fix.is_accessory {
            continue;
        }
        let id = mvr_fix
            .fixture_id
            .filter(|&fid| show.patch.get(fid).is_none())
            .unwrap_or_else(|| {
                let assigned = next_id;
                next_id = next_id.saturating_add(1);
                assigned
            });

        let def = find_embedded_gdtf(&scene.embedded_gdtfs, &mvr_fix.gdtf_spec)
            .or_else(|| {
                let base = mvr_fix
                    .gdtf_spec
                    .rsplit('/')
                    .next()
                    .unwrap_or(&mvr_fix.gdtf_spec)
                    .trim_end_matches(".gdtf")
                    .trim_end_matches(".GDTF");
                library.search(base).into_iter().next()
            })
            .unwrap_or(&fallback_dimmer);

        let mode_opt = if mvr_fix.gdtf_mode.is_empty() || def.mode(&mvr_fix.gdtf_mode).is_none() {
            None
        } else {
            Some(mvr_fix.gdtf_mode.as_str())
        };

        if let Ok(mut dev) = LightingDevice::from_definition(
            id,
            mvr_fix.name.clone(),
            def,
            mode_opt,
            mvr_fix.address,
        ) {
            dev.position = mvr_fix.position;
            dev.orientation = mvr_fix.orientation;
            dev.focus_point = mvr_fix.focus_point;
            if !mvr_fix.gel.is_empty() {
                dev.gel.clone_from(&mvr_fix.gel);
            } else if !mvr_fix.gel_color.is_empty() {
                dev.gel.clone_from(&mvr_fix.gel_color);
            }
            for (idx, &extra_addr) in mvr_fix.addresses.iter().skip(1).enumerate() {
                let part_num = (idx as u16).saturating_add(2);
                let _ = dev.add_part(PatchPart::new(part_num, extra_addr));
            }
            if show.patch.add_device(dev).is_ok() {
                imported += 1;
            }
        }
    }

    for mesh in &scene.meshes {
        show.scenery.push(ShowMesh {
            name: mesh.name.clone(),
            layer: mesh.layer.clone(),
            color: mesh.color,
            vertices: mesh.vertices.clone(),
            normals: mesh.normals.clone(),
            indices: mesh.indices.clone(),
            ..Default::default()
        });
    }
    for fp in &scene.focus_points {
        show.focus_points.push(ShowFocusPoint {
            uuid: fp.uuid.clone(),
            name: fp.name.clone(),
            position: fp.position,
        });
    }
    for tr in &scene.trusses {
        show.trusses.push(ShowTruss {
            uuid: tr.uuid.clone(),
            name: tr.name.clone(),
            layer: tr.layer.clone(),
            position: tr.position,
            orientation: tr.orientation,
        });
    }
    for dr in &scene.draperies {
        show.draperies.push(ShowDrapery {
            name: dr.name.clone(),
            layer: dr.layer.clone(),
            kind: dr.kind.clone(),
            position: dr.position,
            size: dr.size,
            color: dr.color,
        });
    }
    for (&univ, label) in &scene.universe_map {
        show.universe_map.insert(univ, label.clone());
    }
    for layer in &scene.layers {
        show.plot_layers.entry(layer.clone()).or_insert(true);
    }
    for mesh in &scene.meshes {
        let kind = classify_mesh_layer_kind(&mesh.name, &mesh.layer);
        show.plot_layers.entry(kind.to_string()).or_insert(true);
    }
    if let Some(bounds) = detect_stage_bounds(scene) {
        show.stage = bounds;
    }

    imported
}

fn parse_alignments_matrix(node: &XmlNode) -> Mat4x3 {
    let Some(aligns) = node.child("Alignments") else {
        return IDENTITY;
    };
    let mut combined = IDENTITY;
    for al in &aligns.children {
        if al.tag == "Alignment"
            && let Some(mat_text) = al.child_text("Matrix")
        {
            combined = mul_mvr_matrix(combined, parse_mvr_matrix(mat_text));
        }
    }
    combined
}

fn collect_protocols(node: &XmlNode, scene: &mut MvrScene) {
    for child in &node.children {
        if let Some(univ) = child
            .attr("universe")
            .or_else(|| child.attr("id"))
            .or_else(|| child.attr("dmxUniverse"))
            .and_then(|s| s.parse::<u16>().ok())
        {
            let label = child
                .attr("name")
                .or_else(|| child.attr("protocol"))
                .or_else(|| child.attr("type"))
                .unwrap_or(&child.tag);
            scene.universe_map.insert(univ, label.to_string());
        }
        collect_protocols(child, scene);
    }
}

/// Classify an MVR mesh into `"rigging"`, `"av"`, `"stage"`, or `"scenery"`.
pub fn classify_mesh_layer_kind(name: &str, layer: &str) -> &'static str {
    let hay = format!("{name} {layer}").to_ascii_lowercase();
    if hay.contains("truss") || hay.contains("rig") || hay.contains("hoist") || hay.contains("pipe")
    {
        "rigging"
    } else if hay.contains("video")
        || hay.contains("screen")
        || hay.contains("led wall")
        || hay.contains("audio")
        || hay.contains("speaker")
    {
        "av"
    } else if hay.contains("stage") || hay.contains("floor") || hay.contains("deck") {
        "stage"
    } else {
        "scenery"
    }
}

/// Estimate [`StageConfig`] bounding dimensions from MVR stage meshes or fixtures.
pub fn detect_stage_bounds(scene: &MvrScene) -> Option<StageConfig> {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut max_z = 0.0_f32;
    let mut has_pts = false;

    let stage_meshes: Vec<&MvrMesh> = scene
        .meshes
        .iter()
        .filter(|m| classify_mesh_layer_kind(&m.name, &m.layer) == "stage")
        .collect();
    let mesh_source: Vec<&MvrMesh> = if stage_meshes.is_empty() {
        scene.meshes.iter().collect()
    } else {
        stage_meshes
    };

    for mesh in mesh_source {
        for v in &mesh.vertices {
            min_x = min_x.min(v[0]);
            max_x = max_x.max(v[0]);
            min_y = min_y.min(v[1]);
            max_y = max_y.max(v[1]);
            max_z = max_z.max(v[2]);
            has_pts = true;
        }
    }

    for fix in &scene.fixtures {
        min_x = min_x.min(fix.position[0]);
        max_x = max_x.max(fix.position[0]);
        min_y = min_y.min(fix.position[1]);
        max_y = max_y.max(fix.position[1]);
        max_z = max_z.max(fix.position[2]);
        has_pts = true;
    }

    if !has_pts {
        return None;
    }

    Some(StageConfig {
        width: (max_x - min_x).clamp(4.0, 60.0),
        depth: (max_y - min_y).clamp(4.0, 60.0),
        height: (max_z + 1.0).clamp(4.0, 25.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip_reader::build_test_zip;

    #[test]
    fn parses_mvr_archive_with_embedded_gdtf_and_imports_into_show() {
        let gdtf_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<GDTF DataVersion="1.2">
  <FixtureType Manufacturer="Generic" Name="Wash">
    <DMXModes>
      <DMXMode Name="Basic">
        <DMXChannels>
          <DMXChannel Offset="1" Default="0/1">
            <LogicalChannel Attribute="Dimmer"><ChannelFunction Attribute="Dimmer" DMXFrom="0/1"/></LogicalChannel>
          </DMXChannel>
        </DMXChannels>
      </DMXMode>
    </DMXModes>
  </FixtureType>
</GDTF>"#;
        let gdtf_zip = build_test_zip(&[("description.xml", gdtf_xml.as_bytes())]);

        let mvr_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Layers>
      <Layer name="Front">
        <ChildList>
          <Fixture uuid="abc-1" name="Wash 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{2000,-3000,5500}</Matrix>
            <GDTFSpec>Wash.gdtf</GDTFSpec>
            <GDTFMode>Basic</GDTFMode>
            <FixtureID>10</FixtureID>
            <Addresses><Address break="0">513</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>"#;

        let mvr_zip = build_test_zip(&[
            ("GeneralSceneDescription.xml", mvr_xml.as_bytes()),
            ("Wash.gdtf", &gdtf_zip),
        ]);

        let scene = parse_mvr_bytes(&mvr_zip).expect("parse mvr");
        assert_eq!(scene.layers, vec!["Front"]);
        assert_eq!(scene.fixtures.len(), 1);
        assert_eq!(scene.fixtures[0].position, [2.0, -3.0, 5.5]);
        assert_eq!(
            scene.fixtures[0].address,
            Some(DmxAddress::new(2, 1).expect("u2 ch1"))
        );

        let mut show = Lightshow::new("MVR Import");
        let count = import_mvr_into_show(&scene, &mut show, &FixtureLibrary::new());
        assert_eq!(count, 1);
        let dev = show.patch.get(10).expect("fixture 10 patched");
        assert_eq!(dev.position, [2.0, -3.0, 5.5]);
    }

    #[test]
    fn parses_alignments_protocols_and_detects_stage_bounds() {
        let mvr_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<GeneralSceneDescription verMajor="1" verMinor="6">
  <Scene>
    <Protocols>
      <Protocol name="sACN Stage" universe="1" />
      <Protocol name="Art-Net Truss" universe="2" />
    </Protocols>
    <Layers>
      <Layer name="Rigging">
        <ChildList>
          <Fixture uuid="f-1" name="Spot 1">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{1000,0,5000}</Matrix>
            <Alignments>
              <Alignment><Matrix>{1,0,0}{0,1,0}{0,0,1}{500,2000,0}</Matrix></Alignment>
            </Alignments>
            <FixtureID>1</FixtureID>
            <Addresses><Address break="0">1</Address></Addresses>
          </Fixture>
          <Fixture uuid="f-2" name="Spot 2">
            <Matrix>{1,0,0}{0,1,0}{0,0,1}{-8000,-4000,7000}</Matrix>
            <FixtureID>2</FixtureID>
            <Addresses><Address break="0">2</Address></Addresses>
          </Fixture>
        </ChildList>
      </Layer>
    </Layers>
  </Scene>
</GeneralSceneDescription>"#;

        let mvr_zip = build_test_zip(&[("GeneralSceneDescription.xml", mvr_xml.as_bytes())]);
        let scene = parse_mvr_bytes(&mvr_zip).expect("parse mvr with alignments");
        assert_eq!(scene.fixtures[0].position, [1.5, 2.0, 5.0]);
        assert_eq!(
            scene.universe_map.get(&1).map(String::as_str),
            Some("sACN Stage")
        );
        assert_eq!(
            scene.universe_map.get(&2).map(String::as_str),
            Some("Art-Net Truss")
        );
        let bounds = detect_stage_bounds(&scene).expect("stage bounds");
        assert!((bounds.width - 9.5).abs() < 1e-3);
        assert!((bounds.depth - 6.0).abs() < 1e-3);
        assert!((bounds.height - 8.0).abs() < 1e-3);
    }
}
