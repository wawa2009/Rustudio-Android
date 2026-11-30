//! 3D mesh export (Wavefront OBJ + MTL, glTF 2.0 / GLB) and minimal glTF 2.0 /
//! GLB mesh import, with zero extra crate dependencies.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use rbx_dom_weak::types::Ref;
use rustudio_core::doc::Document;
use rustudio_core::mesh::{MeshAsset, MeshData};
use rustudio_render::render::MeshKind;
use rustudio_render::scene::Scene;

/// One world-space part mesh ready to write to OBJ or glTF.
pub struct ExportPart {
    pub name: String,
    /// World-space triangle list (3 vertices per triangle).
    pub positions: Vec<Vec3>,
    /// World-space unit normals (same length as `positions`).
    pub normals: Vec<Vec3>,
    /// Texture coordinates (same length as `positions`; top-left origin).
    pub uvs: Vec<Vec2>,
    /// Linear RGB colour (`PartDraw.color`).
    pub color: [f32; 3],
    /// Opacity in `0.0..=1.0`.
    pub alpha: f32,
}

/// One bone in a glTF `skins` hierarchy.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedBone {
    pub name: String,
    /// Parent bone index within `ImportedSkin::bones`, or `None` for root bones.
    pub parent: Option<usize>,
    /// Bind-pose frame in mesh space (from `inverseBindMatrices.inverse()` or node world transform).
    pub rot: Mat3,
    pub pos: Vec3,
    /// Local bind transform relative to the parent bone (or bind space for root bones).
    pub local_rot: Mat3,
    pub local_pos: Vec3,
}

/// Skinning data decoded from a glTF `skins` entry and primitive `JOINTS_0` / `WEIGHTS_0`.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedSkin {
    pub bones: Vec<ImportedBone>,
    /// Per-corner (same length as `ImportedMesh::positions`) up to 4 bone indices.
    pub corner_bones: Vec<[u16; 4]>,
    /// Per-corner (same length as `ImportedMesh::positions`) up to 4 bone weights.
    pub corner_weights: Vec<[f32; 4]>,
}

/// One mesh decoded from a `.glb` or `.gltf` file.
pub struct ImportedMesh {
    pub name: String,
    /// Triangle list (3 vertices per triangle).
    pub positions: Vec<Vec3>,
    /// Unit normals (same length as `positions`).
    pub normals: Vec<Vec3>,
    /// Texture coordinates (same length as `positions`; top-left origin).
    pub uvs: Vec<Vec2>,
    /// Optional per-vertex sRGB RGBA8 colours (empty when uniform/white; same
    /// length as `positions` when present).
    pub colors: Vec<[u8; 4]>,
    /// Optional sRGB base colour in `0.0..=1.0`.
    pub color: Option<[f32; 3]>,
    /// Optional embedded base-colour texture bytes (PNG/JPEG/etc.).
    pub texture: Option<Vec<u8>>,
    /// Optional embedded normal map texture bytes.
    pub normal_texture: Option<Vec<u8>>,
    /// Optional embedded metallic-roughness texture bytes (G=Roughness, B=Metalness).
    pub metallic_roughness_texture: Option<Vec<u8>>,
    /// Whether the glTF material requested double-sided rendering.
    pub double_sided: bool,
    /// Opacity in `0.0..=1.0` (`1.0` for OPAQUE/MASK; `baseColorFactor[3]` for BLEND).
    pub alpha: f32,
    /// Optional skinning hierarchy and per-corner weights when the node references a glTF skin.
    pub skin: Option<ImportedSkin>,
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Collects world-transformed geometry for all `BasePart`s under `roots`
/// (including `roots` themselves and their descendants), or every 3D world
/// part in `scene` when `roots` is empty.
pub fn collect_parts(doc: &Document, scene: &Scene, roots: &[Ref]) -> Vec<ExportPart> {
    let mut filter: HashSet<Ref> = HashSet::new();
    if !roots.is_empty() {
        for &r in roots {
            filter.insert(r);
            for d in doc.dom.descendants_of(r) {
                filter.insert(d.referent());
            }
        }
    }
    let doc_dir = doc.path.as_deref().and_then(Path::parent);
    let mut out = Vec::new();
    for sp in &scene.parts {
        if sp.layer.is_some() {
            continue;
        }
        if !filter.is_empty() && !filter.contains(&sp.r) {
            continue;
        }
        let name = doc
            .dom
            .get_by_ref(sp.r)
            .map(|i| i.name.clone())
            .unwrap_or_else(|| "Part".into());
        let xf = sp.draw.xf;
        let size = sp.draw.size;
        let (positions, normals, uvs) = if let Some(asset) = &sp.mesh_asset {
            if let Some(m) = load_cached_mesh(asset, doc_dir) {
                transform_mesh_data(&m, asset, xf.pos, xf.rot, size)
            } else {
                primitive_world(sp.draw.mesh, xf.pos, xf.rot, size)
            }
        } else {
            primitive_world(sp.draw.mesh, xf.pos, xf.rot, size)
        };
        if positions.is_empty() {
            continue;
        }
        out.push(ExportPart {
            name,
            positions,
            normals,
            uvs,
            color: sp.draw.color,
            alpha: sp.draw.alpha.clamp(0.0, 1.0),
        });
    }
    out
}

fn load_cached_mesh(asset: &MeshAsset, doc_dir: Option<&Path>) -> Option<MeshData> {
    let id = asset.id.as_str();
    let bytes: Vec<u8> = rustudio_core::assets::generated(id)
        .map(|b| b.to_vec())
        .or_else(|| match rustudio_core::assets::asset_ref(id) {
            Some(a) => rustudio_core::assets::local_asset_path(a.id)
                .and_then(|p| std::fs::read(p).ok())
                .or_else(|| std::fs::read(rustudio_core::assets::cache_path(a)).ok()),
            None => rustudio_core::assets::resolve(id, doc_dir).and_then(|p| std::fs::read(p).ok()),
        })?;
    let m = rustudio_core::mesh::parse(&bytes).ok()?;
    if m.positions.len() < 3 {
        return None;
    }
    Some(m)
}

fn transform_mesh_data(
    m: &MeshData,
    asset: &MeshAsset,
    pos: Vec3,
    rot: Mat3,
    size: Vec3,
) -> (Vec<Vec3>, Vec<Vec3>, Vec<Vec2>) {
    let n = m.positions.len() - (m.positions.len() % 3);
    let mut positions = Vec::with_capacity(n);
    let mut normals = Vec::with_capacity(n);
    let mut uvs = Vec::with_capacity(n);
    let ext = (m.max - m.min).max(Vec3::splat(1e-4));
    let center = if asset.origin { Vec3::ZERO } else { (m.max + m.min) * 0.5 };
    let scale_vec = if asset.fit_to_part {
        size / ext
    } else {
        asset.scale
    };
    let inv_scale = Vec3::new(
        if scale_vec.x.abs() > 1e-6 { 1.0 / scale_vec.x } else { 1.0 },
        if scale_vec.y.abs() > 1e-6 { 1.0 / scale_vec.y } else { 1.0 },
        if scale_vec.z.abs() > 1e-6 { 1.0 / scale_vec.z } else { 1.0 },
    );
    for i in 0..n {
        let lp = if asset.fit_to_part {
            (m.positions[i] - center) * scale_vec
        } else {
            (m.positions[i] - center) * asset.scale + asset.offset
        };
        positions.push(pos + rot * lp);
        let ln = m.normals.get(i).copied().unwrap_or(Vec3::Y);
        normals.push((rot * (ln * inv_scale)).normalize_or_zero());
        uvs.push(m.uvs.get(i).copied().unwrap_or(Vec2::ZERO));
    }
    (positions, normals, uvs)
}

fn primitive_world(
    kind: MeshKind,
    pos: Vec3,
    rot: Mat3,
    size: Vec3,
) -> (Vec<Vec3>, Vec<Vec3>, Vec<Vec2>) {
    let (lp, ln, luv) = primitive_unit(kind);
    let inv_size = Vec3::new(
        if size.x.abs() > 1e-6 { 1.0 / size.x } else { 1.0 },
        if size.y.abs() > 1e-6 { 1.0 / size.y } else { 1.0 },
        if size.z.abs() > 1e-6 { 1.0 / size.z } else { 1.0 },
    );
    let positions = lp.into_iter().map(|p| pos + rot * (p * size)).collect();
    let normals = ln
        .into_iter()
        .map(|n| (rot * (n * inv_size)).normalize_or_zero())
        .collect();
    (positions, normals, luv)
}

#[derive(Default)]
struct PrimBuilder {
    pos: Vec<Vec3>,
    norm: Vec<Vec3>,
    uv: Vec<Vec2>,
    center: Vec3,
}

impl PrimBuilder {
    fn tri(&mut self, a: (Vec3, Vec3, Vec2), b: (Vec3, Vec3, Vec2), c: (Vec3, Vec3, Vec2)) {
        self.pos.extend_from_slice(&[a.0, b.0, c.0]);
        self.norm.extend_from_slice(&[a.1, b.1, c.1]);
        self.uv.extend_from_slice(&[a.2, b.2, c.2]);
    }

    fn flat(&mut self, pts: &[Vec3]) {
        if pts.len() < 3 {
            return;
        }
        let mut n = (pts[1] - pts[0]).cross(pts[2] - pts[0]).normalize_or_zero();
        let mid: Vec3 = pts.iter().copied().sum::<Vec3>() / pts.len() as f32;
        let flip = n.dot(mid - self.center) < 0.0;
        if flip {
            n = -n;
        }
        let uvs = [
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 0.0),
        ];
        for i in 1..pts.len() - 1 {
            let (p0, p1, p2) = if flip {
                (pts[0], pts[i + 1], pts[i])
            } else {
                (pts[0], pts[i], pts[i + 1])
            };
            let (u0, u1, u2) = if flip {
                (uvs[0], uvs[(i + 1).min(3)], uvs[i.min(3)])
            } else {
                (uvs[0], uvs[i.min(3)], uvs[(i + 1).min(3)])
            };
            self.tri((p0, n, u0), (p1, n, u1), (p2, n, u2));
        }
    }
}

fn primitive_unit(kind: MeshKind) -> (Vec<Vec3>, Vec<Vec3>, Vec<Vec2>) {
    let h = 0.5f32;
    let v = Vec3::new;
    let mut b = PrimBuilder::default();
    match kind {
        MeshKind::Block => {
            for axis in 0..3 {
                for s in [-h, h] {
                    let corner = |a: f32, c: f32| {
                        let mut p = Vec3::ZERO;
                        p[axis] = s;
                        p[(axis + 1) % 3] = a;
                        p[(axis + 2) % 3] = c;
                        p
                    };
                    b.flat(&[
                        corner(-h, -h),
                        corner(h, -h),
                        corner(h, h),
                        corner(-h, h),
                    ]);
                }
            }
        }
        MeshKind::Ball => {
            let (rings, segs) = (10usize, 24usize);
            let sp = |i: usize, j: usize| {
                let th = std::f32::consts::PI * i as f32 / rings as f32;
                let ph = std::f32::consts::TAU * j as f32 / segs as f32;
                let n = Vec3::new(th.sin() * ph.cos(), th.cos(), th.sin() * ph.sin());
                let uv = Vec2::new(j as f32 / segs as f32, i as f32 / rings as f32);
                (n * h, n, uv)
            };
            for i in 0..rings {
                for j in 0..segs {
                    let (p0, p1, p2, p3) = (sp(i, j), sp(i + 1, j), sp(i + 1, j + 1), sp(i, j + 1));
                    if i != 0 {
                        b.tri(p0, p1, p3);
                    }
                    if i != rings - 1 {
                        b.tri(p1, p2, p3);
                    }
                }
            }
        }
        MeshKind::Cylinder => {
            let segs = 24usize;
            let ring = |j: usize| {
                let a = std::f32::consts::TAU * j as f32 / segs as f32;
                Vec3::new(0.0, a.cos(), a.sin())
            };
            for j in 0..segs {
                let (n0, n1) = (ring(j), ring(j + 1));
                let (p0, p1) = (n0 * h, n1 * h);
                let u0 = j as f32 / segs as f32;
                let u1 = (j + 1) as f32 / segs as f32;
                b.tri(
                    (p0 + v(-h, 0.0, 0.0), n0, Vec2::new(u0, 0.0)),
                    (p0 + v(h, 0.0, 0.0), n0, Vec2::new(u0, 1.0)),
                    (p1 + v(h, 0.0, 0.0), n1, Vec2::new(u1, 1.0)),
                );
                b.tri(
                    (p0 + v(-h, 0.0, 0.0), n0, Vec2::new(u0, 0.0)),
                    (p1 + v(h, 0.0, 0.0), n1, Vec2::new(u1, 1.0)),
                    (p1 + v(-h, 0.0, 0.0), n1, Vec2::new(u1, 0.0)),
                );
                for s in [-h, h] {
                    let n = v(s.signum(), 0.0, 0.0);
                    let c_uv = Vec2::new(0.5, 0.5);
                    let uv0 = Vec2::new(0.5 + n0.y * 0.5, 0.5 + n0.z * 0.5);
                    let uv1 = Vec2::new(0.5 + n1.y * 0.5, 0.5 + n1.z * 0.5);
                    if s > 0.0 {
                        b.tri(
                            (v(s, 0.0, 0.0), n, c_uv),
                            (p0 + v(s, 0.0, 0.0), n, uv0),
                            (p1 + v(s, 0.0, 0.0), n, uv1),
                        );
                    } else {
                        b.tri(
                            (v(s, 0.0, 0.0), n, c_uv),
                            (p1 + v(s, 0.0, 0.0), n, uv1),
                            (p0 + v(s, 0.0, 0.0), n, uv0),
                        );
                    }
                }
            }
        }
        MeshKind::Wedge => {
            b.center = v(0.0, -0.2, 0.2);
            b.flat(&[v(-h, -h, -h), v(h, -h, -h), v(h, -h, h), v(-h, -h, h)]);
            b.flat(&[v(-h, -h, h), v(h, -h, h), v(h, h, h), v(-h, h, h)]);
            b.flat(&[v(-h, -h, -h), v(h, -h, -h), v(h, h, h), v(-h, h, h)]);
            b.flat(&[v(-h, -h, -h), v(-h, -h, h), v(-h, h, h)]);
            b.flat(&[v(h, -h, -h), v(h, -h, h), v(h, h, h)]);
        }
        MeshKind::CornerWedge => {
            b.center = v(0.25, -0.3, -0.25);
            let apex = v(h, h, -h);
            let (b0, b1, b2, b3) = (v(-h, -h, -h), v(h, -h, -h), v(h, -h, h), v(-h, -h, h));
            b.flat(&[b0, b1, b2, b3]);
            b.flat(&[apex, b1, b2]);
            b.flat(&[apex, b0, b1]);
            b.flat(&[apex, b2, b3]);
            b.flat(&[apex, b3, b0]);
        }
    }
    (b.pos, b.norm, b.uv)
}

fn safe_obj_name(s: &str, idx: usize) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if cleaned.is_empty() {
        format!("Part_{idx}")
    } else {
        format!("{cleaned}_{idx}")
    }
}

/// Writes Wavefront `.obj` and a sibling `.mtl` file.
pub fn write_obj(path: &Path, parts: &[ExportPart]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let mtl_path = path.with_extension("mtl");
    let mtl_name = mtl_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("materials.mtl");

    let mut obj = String::with_capacity(parts.len() * 512);
    let mut mtl = String::with_capacity(parts.len() * 128);
    let _ = writeln!(obj, "# Exported by rustudio");
    let _ = writeln!(obj, "mtllib {mtl_name}");
    let _ = writeln!(mtl, "# Materials exported by rustudio");

    let mut base_idx = 1usize;
    for (i, part) in parts.iter().enumerate() {
        let count = part.positions.len() - (part.positions.len() % 3);
        if count == 0 {
            continue;
        }
        let obj_name = safe_obj_name(&part.name, i);
        let mat_name = format!("mat_{i}");
        let _ = writeln!(obj, "\no {obj_name}");
        let _ = writeln!(obj, "usemtl {mat_name}");
        for k in 0..count {
            let p = part.positions[k];
            let _ = writeln!(obj, "v {:.6} {:.6} {:.6}", p.x, p.y, p.z);
        }
        for k in 0..count {
            let n = part.normals.get(k).copied().unwrap_or(Vec3::Y);
            let _ = writeln!(obj, "vn {:.6} {:.6} {:.6}", n.x, n.y, n.z);
        }
        for k in 0..count {
            let uv = part.uvs.get(k).copied().unwrap_or(Vec2::ZERO);
            let _ = writeln!(obj, "vt {:.6} {:.6}", uv.x, 1.0 - uv.y);
        }
        for t in (0..count).step_by(3) {
            let a = base_idx + t;
            let b = a + 1;
            let c = a + 2;
            let _ = writeln!(obj, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}");
        }
        base_idx += count;

        let r = linear_to_srgb(part.color[0]);
        let g = linear_to_srgb(part.color[1]);
        let bl = linear_to_srgb(part.color[2]);
        let _ = writeln!(mtl, "\nnewmtl {mat_name}");
        let _ = writeln!(mtl, "Kd {r:.5} {g:.5} {bl:.5}");
        let _ = writeln!(mtl, "d {:.5}", part.alpha.clamp(0.0, 1.0));
    }

    std::fs::write(path, obj).map_err(|e| format!("write {}: {e}", path.display()))?;
    std::fs::write(&mtl_path, mtl).map_err(|e| format!("write {}: {e}", mtl_path.display()))?;
    Ok(())
}

/// Writes self-contained glTF 2.0 `.glb` (or `.gltf` + sibling `.bin` when
/// `path` ends with `.gltf`).
pub fn write_gltf(path: &Path, parts: &[ExportPart]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }

    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views = Vec::<serde_json::Value>::new();
    let mut accessors = Vec::<serde_json::Value>::new();
    let mut materials = Vec::<serde_json::Value>::new();
    let mut meshes = Vec::<serde_json::Value>::new();
    let mut nodes = Vec::<serde_json::Value>::new();

    for part in parts {
        let count = part.positions.len() - (part.positions.len() % 3);
        if count == 0 {
            continue;
        }
        // Align to 4 bytes before each view.
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let pos_offset = bin.len();
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for &p in &part.positions[..count] {
            lo = lo.min(p);
            hi = hi.max(p);
            for f in [p.x, p.y, p.z] {
                bin.extend_from_slice(&f.to_le_bytes());
            }
        }
        let pos_len = bin.len() - pos_offset;
        let pos_bv = buffer_views.len();
        buffer_views.push(serde_json::json!({
            "buffer": 0,
            "byteOffset": pos_offset,
            "byteLength": pos_len,
            "target": 34962
        }));
        let pos_acc = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": pos_bv,
            "componentType": 5126,
            "count": count,
            "type": "VEC3",
            "min": [lo.x, lo.y, lo.z],
            "max": [hi.x, hi.y, hi.z]
        }));

        let norm_offset = bin.len();
        for k in 0..count {
            let n = part.normals.get(k).copied().unwrap_or(Vec3::Y);
            for f in [n.x, n.y, n.z] {
                bin.extend_from_slice(&f.to_le_bytes());
            }
        }
        let norm_len = bin.len() - norm_offset;
        let norm_bv = buffer_views.len();
        buffer_views.push(serde_json::json!({
            "buffer": 0,
            "byteOffset": norm_offset,
            "byteLength": norm_len,
            "target": 34962
        }));
        let norm_acc = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": norm_bv,
            "componentType": 5126,
            "count": count,
            "type": "VEC3"
        }));

        let uv_offset = bin.len();
        for k in 0..count {
            let uv = part.uvs.get(k).copied().unwrap_or(Vec2::ZERO);
            for f in [uv.x, uv.y] {
                bin.extend_from_slice(&f.to_le_bytes());
            }
        }
        let uv_len = bin.len() - uv_offset;
        let uv_bv = buffer_views.len();
        buffer_views.push(serde_json::json!({
            "buffer": 0,
            "byteOffset": uv_offset,
            "byteLength": uv_len,
            "target": 34962
        }));
        let uv_acc = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": uv_bv,
            "componentType": 5126,
            "count": count,
            "type": "VEC2"
        }));

        let alpha = part.alpha.clamp(0.0, 1.0);
        let mat_idx = materials.len();
        materials.push(serde_json::json!({
            "name": format!("mat_{mat_idx}"),
            "pbrMetallicRoughness": {
                "baseColorFactor": [
                    part.color[0].clamp(0.0, 1.0),
                    part.color[1].clamp(0.0, 1.0),
                    part.color[2].clamp(0.0, 1.0),
                    alpha
                ],
                "metallicFactor": 0.0,
                "roughnessFactor": 0.6
            },
            "alphaMode": if alpha < 0.999 { "BLEND" } else { "OPAQUE" }
        }));

        let mesh_idx = meshes.len();
        meshes.push(serde_json::json!({
            "name": part.name,
            "primitives": [{
                "attributes": {
                    "POSITION": pos_acc,
                    "NORMAL": norm_acc,
                    "TEXCOORD_0": uv_acc
                },
                "material": mat_idx,
                "mode": 4
            }]
        }));
        nodes.push(serde_json::json!({
            "name": part.name,
            "mesh": mesh_idx
        }));
    }

    let node_indices: Vec<usize> = (0..nodes.len()).collect();
    let is_json_gltf = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("gltf"));

    if is_json_gltf {
        let bin_path = path.with_extension("bin");
        let bin_name = bin_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("scene.bin");
        let doc = serde_json::json!({
            "asset": { "version": "2.0", "generator": "rustudio" },
            "scene": 0,
            "scenes": [{ "nodes": node_indices }],
            "nodes": nodes,
            "meshes": meshes,
            "materials": materials,
            "accessors": accessors,
            "bufferViews": buffer_views,
            "buffers": [{ "byteLength": bin.len(), "uri": bin_name }]
        });
        let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
        std::fs::write(&bin_path, &bin).map_err(|e| format!("write {}: {e}", bin_path.display()))?;
        std::fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))?;
        return Ok(());
    }

    // Self-contained GLB (12-byte header + JSON chunk + BIN chunk).
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let doc = serde_json::json!({
        "asset": { "version": "2.0", "generator": "rustudio" },
        "scene": 0,
        "scenes": [{ "nodes": node_indices }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": bin.len() }]
    });
    let mut json_bytes = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    // JSON chunk
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    // BIN chunk
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);

    std::fs::write(path, glb).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(())
}

/// Encodes de-indexed triangles into Roblox "version 2.00" binary mesh bytes,
/// ready for `rustudio_core::assets::register_generated`.
pub fn mesh_data_to_v2(positions: &[Vec3], normals: &[Vec3], uvs: &[Vec2]) -> Vec<u8> {
    let n = positions.len() - (positions.len() % 3);
    let mut b = Vec::with_capacity(32 + n * 36 + (n / 3) * 12);
    b.extend_from_slice(b"version 2.00\n");
    b.extend_from_slice(&12u16.to_le_bytes());
    b.push(36);
    b.push(12);
    b.extend_from_slice(&(n as u32).to_le_bytes());
    b.extend_from_slice(&((n / 3) as u32).to_le_bytes());
    for i in 0..n {
        let p = positions[i];
        let nn = normals.get(i).copied().unwrap_or(Vec3::Y);
        let uv = uvs.get(i).copied().unwrap_or(Vec2::ZERO);
        for f in [p.x, p.y, p.z, nn.x, nn.y, nn.z, uv.x, uv.y, 0.0] {
            b.extend_from_slice(&f.to_le_bytes());
        }
    }
    for t in 0..n / 3 {
        for k in 0..3 {
            b.extend_from_slice(&((t * 3 + k) as u32).to_le_bytes());
        }
    }
    b
}

/// Encodes de-indexed triangles into Roblox "version 2.00" binary mesh bytes
/// with optional per-vertex sRGB RGBA8 colours (40-byte vertices when
/// `colors` contains non-white entries, otherwise 36-byte vertices).
pub fn mesh_data_to_v2_colored(
    positions: &[Vec3],
    normals: &[Vec3],
    uvs: &[Vec2],
    colors: &[[u8; 4]],
) -> Vec<u8> {
    let n = positions.len() - (positions.len() % 3);
    let has_colors = colors.len() >= n && colors[..n].iter().any(|c| *c != [255, 255, 255, 255]);
    if !has_colors {
        return mesh_data_to_v2(positions, normals, uvs);
    }
    let mut b = Vec::with_capacity(32 + n * 40 + (n / 3) * 12);
    b.extend_from_slice(b"version 2.00\n");
    b.extend_from_slice(&12u16.to_le_bytes());
    b.push(40);
    b.push(12);
    b.extend_from_slice(&(n as u32).to_le_bytes());
    b.extend_from_slice(&((n / 3) as u32).to_le_bytes());
    for i in 0..n {
        let p = positions[i];
        let nn = normals.get(i).copied().unwrap_or(Vec3::Y);
        let uv = uvs.get(i).copied().unwrap_or(Vec2::ZERO);
        for f in [p.x, p.y, p.z, nn.x, nn.y, nn.z, uv.x, uv.y, 0.0] {
            b.extend_from_slice(&f.to_le_bytes());
        }
        b.extend_from_slice(&colors[i]);
    }
    for t in 0..n / 3 {
        for k in 0..3 {
            b.extend_from_slice(&((t * 3 + k) as u32).to_le_bytes());
        }
    }
    b
}

/// Encodes de-indexed triangles with optional per-vertex sRGB RGBA8 colours and
/// skinning into Roblox `"version 4.00"` binary mesh bytes via
/// [`rustudio_core::mesh::encode_mesh_v4_skinned`].
pub fn mesh_data_to_v4_skinned(
    positions: &[Vec3],
    normals: &[Vec3],
    uvs: &[Vec2],
    colors: &[[u8; 4]],
    skin: &ImportedSkin,
) -> Vec<u8> {
    let n = positions.len() - (positions.len() % 3);
    let color_slice = if colors.len() >= n && colors[..n].iter().any(|c| *c != [255, 255, 255, 255]) {
        Some(colors)
    } else {
        None
    };
    let bones: Vec<rustudio_core::mesh::SkinBoneInput> = skin
        .bones
        .iter()
        .map(|b| rustudio_core::mesh::SkinBoneInput {
            name: b.name.clone(),
            parent: b.parent,
            rot: b.rot,
            pos: b.pos,
        })
        .collect();
    let weights: Vec<rustudio_core::mesh::SkinWeightInput> = skin
        .corner_bones
        .iter()
        .zip(skin.corner_weights.iter())
        .map(|(&bones, &weights)| rustudio_core::mesh::SkinWeightInput { bones, weights })
        .collect();
    rustudio_core::mesh::encode_mesh_v4_skinned(positions, normals, uvs, color_slice, &bones, &weights)
}

/// Parses a `.zip` archive containing a `.gltf` (plus sibling `.bin` / textures)
/// or `.glb` by extracting to a temporary directory and delegating to [`parse_gltf`].
/// Designed for Android SAF single-file pickers where users bundle `.gltf` + `.bin` + textures.
pub fn parse_zip_gltf(bytes: &[u8]) -> Result<Vec<ImportedMesh>, String> {
    use std::io::Read as _;
    use std::sync::atomic::{AtomicU64, Ordering};

    static ZIP_SEQ: AtomicU64 = AtomicU64::new(1);

    // Locate End of Central Directory (EOCD) signature 0x06054b50.
    if bytes.len() < 22 {
        return Err("Invalid ZIP archive: file too small".into());
    }
    let search_start = bytes.len().saturating_sub(65557);
    let mut eocd_pos = None;
    for i in (search_start..=bytes.len() - 22).rev() {
        if &bytes[i..i + 4] == b"PK" {
            let comment_len = u16::from_le_bytes([bytes[i + 20], bytes[i + 21]]) as usize;
            if i + 22 + comment_len == bytes.len() {
                eocd_pos = Some(i);
                break;
            }
        }
    }
    let eocd = eocd_pos.ok_or("Invalid ZIP archive: missing central directory")?;
    let total_entries = u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]) as usize;
    let cd_size = u32::from_le_bytes([
        bytes[eocd + 12],
        bytes[eocd + 13],
        bytes[eocd + 14],
        bytes[eocd + 15],
    ]) as usize;
    let cd_offset = u32::from_le_bytes([
        bytes[eocd + 16],
        bytes[eocd + 17],
        bytes[eocd + 18],
        bytes[eocd + 19],
    ]) as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&e| e <= bytes.len())
        .ok_or("Invalid ZIP archive: central directory out of bounds")?;

    struct TempDirGuard(std::path::PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let seq = ZIP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_dir = std::env::temp_dir().join(format!("rustudio_gltf_zip_{}_{}", std::process::id(), seq));
    std::fs::create_dir_all(&tmp_dir)
        .map_err(|e| format!("Could not create temp dir for ZIP extraction: {e}"))?;
    let _guard = TempDirGuard(tmp_dir.clone());

    const MAX_TOTAL_BYTES: usize = 256 * 1024 * 1024;
    let mut total_written = 0usize;
    let mut pos = cd_offset;
    let mut candidates: Vec<(usize, std::path::PathBuf)> = Vec::new();

    for _ in 0..total_entries {
        if pos + 46 > cd_end || &bytes[pos..pos + 4] != b"PK" {
            return Err("Invalid ZIP archive: corrupt central directory entry".into());
        }
        let method = u16::from_le_bytes([bytes[pos + 10], bytes[pos + 11]]);
        let comp_size = u32::from_le_bytes([
            bytes[pos + 20],
            bytes[pos + 21],
            bytes[pos + 22],
            bytes[pos + 23],
        ]) as usize;
        let name_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[pos + 30], bytes[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[pos + 32], bytes[pos + 33]]) as usize;
        let local_off = u32::from_le_bytes([
            bytes[pos + 42],
            bytes[pos + 43],
            bytes[pos + 44],
            bytes[pos + 45],
        ]) as usize;
        let name_end = pos + 46 + name_len;
        if name_end > cd_end {
            return Err("Invalid ZIP archive: entry name out of bounds".into());
        }
        let raw_name = String::from_utf8_lossy(&bytes[pos + 46..name_end]).into_owned();
        pos = name_end + extra_len + comment_len;

        // Skip directory entries and macOS resource fork metadata.
        if raw_name.ends_with('/') || raw_name.starts_with("__MACOSX/") || raw_name.contains("/__MACOSX/") {
            continue;
        }
        let normalized_name = raw_name.replace('\\', "/");
        let rel_path = Path::new(&normalized_name);
        if rel_path.is_absolute()
            || rel_path.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            })
        {
            continue;
        }

        // Parse local file header to locate compressed payload.
        if local_off + 30 > bytes.len() || &bytes[local_off..local_off + 4] != b"PK" {
            return Err(format!("Invalid ZIP archive: corrupt local header for {raw_name}"));
        }
        let lh_name_len = u16::from_le_bytes([bytes[local_off + 26], bytes[local_off + 27]]) as usize;
        let lh_extra_len = u16::from_le_bytes([bytes[local_off + 28], bytes[local_off + 29]]) as usize;
        let data_start = local_off + 30 + lh_name_len + lh_extra_len;
        let data_end = data_start
            .checked_add(comp_size)
            .filter(|&e| e <= bytes.len())
            .ok_or_else(|| format!("Invalid ZIP archive: payload out of bounds for {raw_name}"))?;
        let payload = &bytes[data_start..data_end];

        let remaining_budget = MAX_TOTAL_BYTES.saturating_sub(total_written);
        let decoded = match method {
            0 => {
                if payload.len() > remaining_budget {
                    return Err("ZIP archive exceeds 256 MiB extraction limit".into());
                }
                payload.to_vec()
            }
            8 => {
                let mut out_buf = Vec::new();
                flate2::read::DeflateDecoder::new(payload)
                    .take((remaining_budget + 1) as u64)
                    .read_to_end(&mut out_buf)
                    .map_err(|e| format!("ZIP deflate error for {raw_name}: {e}"))?;
                if out_buf.len() > remaining_budget {
                    return Err("ZIP archive exceeds 256 MiB extraction limit".into());
                }
                out_buf
            }
            other => {
                return Err(format!(
                    "Unsupported ZIP compression method {other} for {raw_name} (only Store and Deflate are supported)"
                ));
            }
        };
        total_written += decoded.len();

        let dst = tmp_dir.join(rel_path);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create directory for {raw_name}: {e}"))?;
        }
        std::fs::write(&dst, &decoded)
            .map_err(|e| format!("Could not extract {raw_name}: {e}"))?;

        if let Some(ext) = dst.extension().and_then(|e| e.to_str()) {
            if ext.eq_ignore_ascii_case("gltf") || ext.eq_ignore_ascii_case("glb") {
                let depth = rel_path.components().count();
                candidates.push((depth, dst));
            }
        }
    }

    candidates.sort_by_key(|(depth, p)| (*depth, p.clone()));
    let (_, main_path) = candidates
        .into_iter()
        .next()
        .ok_or("ZIP archive contains no .gltf or .glb file")?;
    let main_bytes = std::fs::read(&main_path)
        .map_err(|e| format!("Could not read extracted glTF file: {e}"))?;
    parse_gltf(&main_path, &main_bytes)
}

/// Parses a glTF 2.0 `.glb` or `.gltf` file into world-transformed meshes.
pub fn parse_gltf(path: &Path, bytes: &[u8]) -> Result<Vec<ImportedMesh>, String> {
    let (json, bin_chunk): (serde_json::Value, Option<&[u8]>) =
        if bytes.len() >= 12 && &bytes[0..4] == b"glTF" {
            let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
            if version != 2 {
                return Err(format!("Unsupported GLB version {version}"));
            }
            let mut offset = 12usize;
            let mut json_val: Option<serde_json::Value> = None;
            let mut bin_slice: Option<&[u8]> = None;
            while offset + 8 <= bytes.len() {
                let len = u32::from_le_bytes([
                    bytes[offset],
                    bytes[offset + 1],
                    bytes[offset + 2],
                    bytes[offset + 3],
                ]) as usize;
                let kind = u32::from_le_bytes([
                    bytes[offset + 4],
                    bytes[offset + 5],
                    bytes[offset + 6],
                    bytes[offset + 7],
                ]);
                offset += 8;
                let end = offset.checked_add(len).ok_or("GLB chunk length overflow")?;
                if end > bytes.len() {
                    return Err("Truncated GLB chunk".into());
                }
                let data = &bytes[offset..end];
                if kind == 0x4E4F_534A && json_val.is_none() {
                    json_val = Some(
                        serde_json::from_slice(data)
                            .map_err(|e| format!("Invalid GLB JSON chunk: {e}"))?,
                    );
                } else if kind == 0x004E_4942 && bin_slice.is_none() {
                    bin_slice = Some(data);
                }
                offset = end;
            }
            (json_val.ok_or("GLB missing JSON chunk")?, bin_slice)
        } else {
            let v: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|e| format!("Invalid glTF JSON: {e}"))?;
            (v, None)
        };

    // Resolve buffer bytes.
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut buffers: Vec<Vec<u8>> = Vec::new();
    if let Some(arr) = json.get("buffers").and_then(|v| v.as_array()) {
        for (i, buf) in arr.iter().enumerate() {
            if let Some(uri) = buf.get("uri").and_then(|u| u.as_str()) {
                if let Some(rest) = uri.strip_prefix("data:") {
                    let b64 = rest
                        .split_once(',')
                        .map(|(_, d)| d)
                        .ok_or("Invalid data URI in glTF buffer")?;
                    buffers.push(decode_base64(b64)?);
                } else {
                    let buf_path = safe_gltf_uri_path(base_dir, uri)?;
                    let data = std::fs::read(&buf_path)
                        .map_err(|e| format!("Could not read glTF buffer {uri}: {e}"))?;
                    buffers.push(data);
                }
            } else if i == 0 {
                buffers.push(bin_chunk.map(|b| b.to_vec()).unwrap_or_default());
            } else {
                buffers.push(Vec::new());
            }
        }
    } else if let Some(b) = bin_chunk {
        buffers.push(b.to_vec());
    }

    // Reject EXT_meshopt_compression with a clear, actionable message.
    if json
        .get("extensionsRequired")
        .and_then(|v| v.as_array())
        .is_some_and(|arr| arr.iter().any(|e| e.as_str() == Some("EXT_meshopt_compression")))
        || json
            .get("bufferViews")
            .and_then(|v| v.as_array())
            .is_some_and(|bvs| {
                bvs.iter().any(|bv| {
                    bv.get("extensions")
                        .and_then(|e| e.get("EXT_meshopt_compression"))
                        .is_some()
                })
            })
    {
        return Err(
            "glTF uses EXT_meshopt_compression which is not supported yet; re-export without Meshopt compression (standard glTF/GLB or Draco)"
                .into(),
        );
    }

    let nodes = json
        .get("nodes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let meshes = json
        .get("meshes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let materials = json
        .get("materials")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    // Determine root node indices from the active scene (or nodes without parents).
    let mut roots: Vec<usize> = Vec::new();
    let scene_idx = json.get("scene").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    if let Some(scene_nodes) = json
        .get("scenes")
        .and_then(|v| v.as_array())
        .and_then(|s| s.get(scene_idx))
        .and_then(|s| s.get("nodes"))
        .and_then(|n| n.as_array())
    {
        for n in scene_nodes {
            if let Some(idx) = n.as_u64() {
                roots.push(idx as usize);
            }
        }
    }
    if roots.is_empty() && !nodes.is_empty() {
        let mut children_set: HashSet<usize> = HashSet::new();
        for node in &nodes {
            if let Some(kids) = node.get("children").and_then(|c| c.as_array()) {
                for k in kids {
                    if let Some(idx) = k.as_u64() {
                        children_set.insert(idx as usize);
                    }
                }
            }
        }
        for i in 0..nodes.len() {
            if !children_set.contains(&i) {
                roots.push(i);
            }
        }
    }

    // Build node parent map for skin bone hierarchy resolution.
    let mut node_parents: HashMap<usize, usize> = HashMap::new();
    for (pi, node) in nodes.iter().enumerate() {
        if let Some(kids) = node.get("children").and_then(|c| c.as_array()) {
            for k in kids {
                if let Some(ki) = k.as_u64() {
                    node_parents.entry(ki as usize).or_insert(pi);
                }
            }
        }
    }

    // Compute world transforms for all reachable nodes (with cycle guard).
    let mut world_xforms: HashMap<usize, Mat4> = HashMap::new();
    let mut visited: Vec<bool> = vec![false; nodes.len()];
    let mut stack: Vec<(usize, Mat4)> = roots.into_iter().rev().map(|r| (r, Mat4::IDENTITY)).collect();
    while let Some((idx, parent_xf)) = stack.pop() {
        let Some(node) = nodes.get(idx) else { continue };
        if visited[idx] {
            continue;
        }
        visited[idx] = true;
        let local = node_local_mat4(node);
        let world = parent_xf * local;
        world_xforms.insert(idx, world);
        if let Some(kids) = node.get("children").and_then(|c| c.as_array()) {
            for k in kids.iter().rev() {
                if let Some(ki) = k.as_u64() {
                    let ki = ki as usize;
                    if ki < nodes.len() && !visited[ki] {
                        stack.push((ki, world));
                    }
                }
            }
        }
    }

    // Parse glTF `skins` (`joints`, `inverseBindMatrices`, `skeleton`).
    let skins = json
        .get("skins")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let parsed_skins: Vec<Vec<ImportedBone>> = skins
        .iter()
        .map(|s| parse_gltf_skin_bones(&json, &buffers, s, &nodes, &node_parents, &world_xforms))
        .collect();

    let mut out = Vec::new();
    if nodes.is_empty() {
        // Fallback: load meshes directly if there are no nodes.
        for (mi, mesh) in meshes.iter().enumerate() {
            let name = mesh
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Mesh")
                .to_string();
            extract_gltf_mesh(
                &json,
                &buffers,
                base_dir,
                mesh,
                &materials,
                &name,
                mi,
                Mat4::IDENTITY,
                None,
                &mut out,
            )?;
        }
    } else {
        for (ni, node) in nodes.iter().enumerate() {
            let Some(mesh_idx) = node.get("mesh").and_then(|v| v.as_u64()).map(|v| v as usize) else {
                continue;
            };
            let Some(mesh) = meshes.get(mesh_idx) else { continue };
            let skin_bones = node
                .get("skin")
                .and_then(|v| v.as_u64())
                .and_then(|si| parsed_skins.get(si as usize))
                .filter(|b| !b.is_empty())
                .map(|b| b.as_slice());
            let world = world_xforms.get(&ni).copied().unwrap_or(Mat4::IDENTITY);
            let name = node
                .get("name")
                .and_then(|v| v.as_str())
                .or_else(|| mesh.get("name").and_then(|v| v.as_str()))
                .unwrap_or("Mesh")
                .to_string();
            extract_gltf_mesh(
                &json,
                &buffers,
                base_dir,
                mesh,
                &materials,
                &name,
                ni,
                world,
                skin_bones,
                &mut out,
            )?;
        }
    }

    if out.is_empty() {
        return Err("glTF file contains no triangle meshes".into());
    }
    Ok(out)
}

fn finite_f32(v: &serde_json::Value, default: f32) -> f32 {
    let f = v.as_f64().map(|x| x as f32).unwrap_or(default);
    if f.is_finite() { f } else { default }
}

fn node_local_mat4(node: &serde_json::Value) -> Mat4 {
    if let Some(m) = node.get("matrix").and_then(|v| v.as_array()) {
        if m.len() == 16 {
            let mut cols = [0.0f32; 16];
            for (i, v) in m.iter().enumerate() {
                cols[i] = finite_f32(v, if i % 5 == 0 { 1.0 } else { 0.0 });
            }
            return Mat4::from_cols_array(&cols);
        }
    }
    let t = node
        .get("translation")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() == 3)
        .map(|a| Vec3::new(finite_f32(&a[0], 0.0), finite_f32(&a[1], 0.0), finite_f32(&a[2], 0.0)))
        .unwrap_or(Vec3::ZERO);
    let r = node
        .get("rotation")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() == 4)
        .map(|a| {
            let q = Quat::from_xyzw(
                finite_f32(&a[0], 0.0),
                finite_f32(&a[1], 0.0),
                finite_f32(&a[2], 0.0),
                finite_f32(&a[3], 1.0),
            );
            let len_sq = q.length_squared();
            if len_sq > 1e-12 && len_sq.is_finite() {
                q.normalize()
            } else {
                Quat::IDENTITY
            }
        })
        .unwrap_or(Quat::IDENTITY);
    let s = node
        .get("scale")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() == 3)
        .map(|a| Vec3::new(finite_f32(&a[0], 1.0), finite_f32(&a[1], 1.0), finite_f32(&a[2], 1.0)))
        .unwrap_or(Vec3::ONE);
    Mat4::from_scale_rotation_translation(s, r, t)
}

fn mat4_to_rot_pos(m: Mat4) -> (Mat3, Vec3) {
    let pos = m.w_axis.truncate();
    let x = m.x_axis.truncate().normalize_or_zero();
    let y = m.y_axis.truncate().normalize_or_zero();
    let z = m.z_axis.truncate().normalize_or_zero();
    let rot = if x.length_squared() > 1e-6 && y.length_squared() > 1e-6 && z.length_squared() > 1e-6
    {
        Mat3::from_cols(x, y, z)
    } else {
        Mat3::IDENTITY
    };
    (rot, if pos.is_finite() { pos } else { Vec3::ZERO })
}

fn parse_gltf_skin_bones(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    skin: &serde_json::Value,
    nodes: &[serde_json::Value],
    node_parents: &HashMap<usize, usize>,
    world_xforms: &HashMap<usize, Mat4>,
) -> Vec<ImportedBone> {
    let Some(joints_arr) = skin.get("joints").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let joints: Vec<usize> = joints_arr
        .iter()
        .filter_map(|v| v.as_u64().map(|x| x as usize))
        .collect();
    if joints.is_empty() {
        return Vec::new();
    }
    let _skeleton_root = skin.get("skeleton").and_then(|v| v.as_u64()).map(|x| x as usize);

    let ibms: Option<Vec<Mat4>> = skin
        .get("inverseBindMatrices")
        .and_then(|v| v.as_u64())
        .and_then(|acc| read_mat4_accessor(json, buffers, acc as usize).ok());

    let joint_to_bone: HashMap<usize, usize> = joints
        .iter()
        .enumerate()
        .map(|(bi, &ni)| (ni, bi))
        .collect();

    let mut bind_mats: Vec<Mat4> = Vec::with_capacity(joints.len());
    for (bi, &ni) in joints.iter().enumerate() {
        let bind_m = ibms
            .as_ref()
            .and_then(|arr| arr.get(bi).copied())
            .filter(|m| m.determinant().abs() > 1e-12)
            .map(|m| m.inverse())
            .or_else(|| world_xforms.get(&ni).copied())
            .unwrap_or(Mat4::IDENTITY);
        bind_mats.push(bind_m);
    }

    let mut bones = Vec::with_capacity(joints.len());
    for (bi, &ni) in joints.iter().enumerate() {
        let name = nodes
            .get(ni)
            .and_then(|n| n.get("name"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("Bone_{bi}"));

        // Walk up node parents to find the nearest ancestor joint in this skin.
        let mut parent_bone = None;
        let mut cur = ni;
        let mut guard = 0;
        while let Some(&p_node) = node_parents.get(&cur) {
            guard += 1;
            if guard > 256 {
                break;
            }
            if let Some(&p_bi) = joint_to_bone.get(&p_node) {
                if p_bi != bi {
                    parent_bone = Some(p_bi);
                    break;
                }
            }
            cur = p_node;
        }

        let bind_m = bind_mats[bi];
        let (rot, pos) = mat4_to_rot_pos(bind_m);
        let local_m = match parent_bone {
            Some(pi) if bind_mats[pi].determinant().abs() > 1e-12 => bind_mats[pi].inverse() * bind_m,
            _ => bind_m,
        };
        let (local_rot, local_pos) = mat4_to_rot_pos(local_m);
        bones.push(ImportedBone {
            name,
            parent: parent_bone,
            rot,
            pos,
            local_rot,
            local_pos,
        });
    }
    bones
}

struct DecodedDracoPrimitive {
    positions: Vec<Vec3>,
    normals: Option<Vec<Vec3>>,
    uvs: Option<Vec<Vec2>>,
    colors: Option<Vec<[f32; 4]>>,
    joints: Option<Vec<[u16; 4]>>,
    weights: Option<Vec<[f32; 4]>>,
    indices: Vec<u32>,
}

fn draco_norm_scale(dt: draco_core::draco_types::DataType) -> f32 {
    use draco_core::draco_types::DataType as T;
    match dt {
        T::Uint8 => 1.0 / 255.0,
        T::Uint16 => 1.0 / 65535.0,
        T::Int8 => 1.0 / 127.0,
        T::Int16 => 1.0 / 32767.0,
        _ => 1.0,
    }
}

fn decode_draco_primitive(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    draco_ext: &serde_json::Value,
    uv_attr: &str,
) -> Result<DecodedDracoPrimitive, String> {
    let bv_idx = draco_ext
        .get("bufferView")
        .and_then(|v| v.as_u64())
        .ok_or("KHR_draco_mesh_compression missing bufferView")? as usize;
    let bv = json
        .get("bufferViews")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(bv_idx))
        .ok_or_else(|| format!("KHR_draco_mesh_compression missing bufferView {bv_idx}"))?;
    let buf_idx = bv.get("buffer").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let buf = buffers
        .get(buf_idx)
        .ok_or_else(|| format!("KHR_draco_mesh_compression missing buffer {buf_idx}"))?;
    let offset = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let len = bv
        .get("byteLength")
        .and_then(|v| v.as_u64())
        .ok_or("KHR_draco_mesh_compression bufferView missing byteLength")? as usize;
    let end = offset
        .checked_add(len)
        .filter(|&e| e <= buf.len())
        .ok_or("KHR_draco_mesh_compression bufferView out of bounds")?;

    let mut dec_buf = draco_core::decoder_buffer::DecoderBuffer::new(&buf[offset..end]);
    let mut dmesh = draco_core::mesh::Mesh::new();
    draco_core::mesh_decoder::MeshDecoder::new()
        .decode(&mut dec_buf, &mut dmesh)
        .map_err(|e| format!("KHR_draco_mesh_compression decode failed: {e:?}"))?;

    let n = dmesh.num_points();
    let d_attrs = draco_ext
        .get("attributes")
        .and_then(|v| v.as_object())
        .ok_or("KHR_draco_mesh_compression missing attributes map")?;

    let find_attr = |name: &str| {
        d_attrs
            .get(name)
            .and_then(|v| v.as_u64())
            .and_then(|uid| dmesh.attribute_by_unique_id(uid as u32))
    };

    let pos_attr = find_attr("POSITION")
        .ok_or("KHR_draco_mesh_compression missing POSITION attribute")?;
    let pos_raw = pos_attr.read_f32s(n, 3);
    let positions: Vec<Vec3> = (0..n)
        .map(|i| Vec3::new(pos_raw[i * 3], pos_raw[i * 3 + 1], pos_raw[i * 3 + 2]))
        .collect();

    let normals = find_attr("NORMAL").map(|a| {
        let raw = a.read_f32s(n, 3);
        (0..n)
            .map(|i| Vec3::new(raw[i * 3], raw[i * 3 + 1], raw[i * 3 + 2]))
            .collect()
    });

    let uvs = find_attr(uv_attr)
        .or_else(|| find_attr("TEXCOORD_0"))
        .map(|a| {
            let scale = if a.normalized() { draco_norm_scale(a.data_type()) } else { 1.0 };
            let raw = a.read_f32s(n, 2);
            (0..n)
                .map(|i| Vec2::new(raw[i * 2] * scale, raw[i * 2 + 1] * scale))
                .collect()
        });

    let colors = find_attr("COLOR_0").map(|a| {
        let comps = (a.num_components() as usize).clamp(3, 4);
        let scale = draco_norm_scale(a.data_type());
        let raw = a.read_f32s(n, comps);
        (0..n)
            .map(|i| {
                let r = (raw[i * comps] * scale).clamp(0.0, 1.0);
                let g = (raw[i * comps + 1] * scale).clamp(0.0, 1.0);
                let b = (raw[i * comps + 2] * scale).clamp(0.0, 1.0);
                let al = if comps == 4 {
                    (raw[i * comps + 3] * scale).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                [r, g, b, al]
            })
            .collect()
    });

    let joints = find_attr("JOINTS_0").map(|a| {
        let raw = a.read_f32s(n, 4);
        (0..n)
            .map(|i| {
                [
                    raw[i * 4].max(0.0) as u16,
                    raw[i * 4 + 1].max(0.0) as u16,
                    raw[i * 4 + 2].max(0.0) as u16,
                    raw[i * 4 + 3].max(0.0) as u16,
                ]
            })
            .collect()
    });

    let weights = find_attr("WEIGHTS_0").map(|a| {
        let scale = draco_norm_scale(a.data_type());
        let raw = a.read_f32s(n, 4);
        (0..n)
            .map(|i| {
                [
                    (raw[i * 4] * scale).max(0.0),
                    (raw[i * 4 + 1] * scale).max(0.0),
                    (raw[i * 4 + 2] * scale).max(0.0),
                    (raw[i * 4 + 3] * scale).max(0.0),
                ]
            })
            .collect()
    });

    let mut indices = Vec::with_capacity(dmesh.num_faces() * 3);
    for f in 0..dmesh.num_faces() {
        let face = dmesh.face(draco_core::geometry_indices::FaceIndex(f as u32));
        for p in face {
            if (p.0 as usize) >= n {
                return Err("KHR_draco_mesh_compression face index out of range".into());
            }
            indices.push(p.0);
        }
    }

    Ok(DecodedDracoPrimitive {
        positions,
        normals,
        uvs,
        colors,
        joints,
        weights,
        indices,
    })
}

#[allow(clippy::too_many_arguments)]
fn extract_gltf_mesh(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    base_dir: &Path,
    mesh: &serde_json::Value,
    materials: &[serde_json::Value],
    base_name: &str,
    _idx: usize,
    world: Mat4,
    skin_bones: Option<&[ImportedBone]>,
    out: &mut Vec<ImportedMesh>,
) -> Result<(), String> {
    let Some(prims) = mesh.get("primitives").and_then(|v| v.as_array()) else {
        return Ok(());
    };
    for (pi, prim) in prims.iter().enumerate() {
        let draco_ext = prim
            .get("extensions")
            .and_then(|e| e.get("KHR_draco_mesh_compression"));
        let mode = if draco_ext.is_some() {
            4
        } else {
            prim.get("mode").and_then(|v| v.as_u64()).unwrap_or(4)
        };
        if !matches!(mode, 4 | 5 | 6) {
            continue;
        }

        let mat = prim
            .get("material")
            .and_then(|v| v.as_u64())
            .and_then(|mi| materials.get(mi as usize));
        let (texture, tex_coord) = match mat.and_then(|m| extract_material_texture_info(json, buffers, base_dir, m)) {
            Some((bytes, tc)) => (Some(bytes), tc),
            None => (None, 0),
        };
        let uv_attr = if tex_coord == 0 {
            "TEXCOORD_0".to_string()
        } else {
            format!("TEXCOORD_{tex_coord}")
        };

        let (raw_pos, raw_norm, raw_uv, raw_col, raw_joints, raw_weights, indices) =
            if let Some(d_ext) = draco_ext {
                let d = decode_draco_primitive(json, buffers, d_ext, &uv_attr)?;
                if d.positions.len() < 3 {
                    continue;
                }
                (
                    d.positions,
                    d.normals,
                    d.uvs,
                    d.colors,
                    d.joints,
                    d.weights,
                    d.indices,
                )
            } else {
                let Some(attrs) = prim.get("attributes") else { continue };
                let Some(pos_acc) = attrs.get("POSITION").and_then(|v| v.as_u64()).map(|v| v as usize) else {
                    continue;
                };
                let raw_pos = read_vec3_accessor(json, buffers, pos_acc)?;
                if raw_pos.len() < 3 {
                    continue;
                }
                let raw_norm = attrs
                    .get("NORMAL")
                    .and_then(|v| v.as_u64())
                    .and_then(|idx| read_vec3_accessor(json, buffers, idx as usize).ok());
                let raw_uv = attrs
                    .get(uv_attr.as_str())
                    .or_else(|| attrs.get("TEXCOORD_0"))
                    .and_then(|v| v.as_u64())
                    .and_then(|idx| read_vec2_accessor(json, buffers, idx as usize).ok());
                let raw_col = attrs
                    .get("COLOR_0")
                    .and_then(|v| v.as_u64())
                    .and_then(|idx| read_color_accessor(json, buffers, idx as usize).ok());
                let raw_joints = attrs
                    .get("JOINTS_0")
                    .and_then(|v| v.as_u64())
                    .and_then(|idx| read_joints_accessor(json, buffers, idx as usize).ok());
                let raw_weights = attrs
                    .get("WEIGHTS_0")
                    .and_then(|v| v.as_u64())
                    .and_then(|idx| read_weights_accessor(json, buffers, idx as usize).ok());
                let indices: Vec<u32> = match prim.get("indices").and_then(|v| v.as_u64()) {
                    Some(idx) => read_indices_accessor(json, buffers, idx as usize)?,
                    None => (0..raw_pos.len() as u32).collect(),
                };
                (raw_pos, raw_norm, raw_uv, raw_col, raw_joints, raw_weights, indices)
            };

        let is_skinned = skin_bones.is_some() && raw_joints.is_some() && raw_weights.is_some();
        // Per glTF 2.0 spec, skinned meshes ignore the mesh node's transform and
        // preserve bind-space vertex positions so inverseBindMatrices align.
        let eff_world = if is_skinned { Mat4::IDENTITY } else { world };
        let normal_mat = Mat3::from_mat4(eff_world).inverse().transpose();
        let flip_winding = eff_world.determinant() < 0.0;

        // Expand TRIANGLES (4), TRIANGLE_STRIP (5), or TRIANGLE_FAN (6) into triangle index triples.
        let mut tri_indices: Vec<[usize; 3]> = Vec::new();
        match mode {
            4 => {
                tri_indices.reserve(indices.len() / 3);
                for tri in indices.chunks_exact(3) {
                    tri_indices.push([tri[0] as usize, tri[1] as usize, tri[2] as usize]);
                }
            }
            5 => {
                if indices.len() >= 3 {
                    tri_indices.reserve(indices.len() - 2);
                    for i in 0..indices.len() - 2 {
                        let (a, b, c) = if i % 2 == 0 {
                            (indices[i] as usize, indices[i + 1] as usize, indices[i + 2] as usize)
                        } else {
                            (indices[i + 1] as usize, indices[i] as usize, indices[i + 2] as usize)
                        };
                        if a != b && b != c && a != c {
                            tri_indices.push([a, b, c]);
                        }
                    }
                }
            }
            6 => {
                if indices.len() >= 3 {
                    tri_indices.reserve(indices.len() - 2);
                    let root = indices[0] as usize;
                    for i in 1..indices.len() - 1 {
                        let (b, c) = (indices[i] as usize, indices[i + 1] as usize);
                        if root != b && b != c && root != c {
                            tri_indices.push([root, b, c]);
                        }
                    }
                }
            }
            _ => continue,
        }

        let mut positions = Vec::with_capacity(tri_indices.len() * 3);
        let mut normals = Vec::with_capacity(tri_indices.len() * 3);
        let mut uvs = Vec::with_capacity(tri_indices.len() * 3);
        let mut linear_vcols: Vec<[f32; 4]> = if raw_col.is_some() {
            Vec::with_capacity(tri_indices.len() * 3)
        } else {
            Vec::new()
        };
        let mut corner_bones: Vec<[u16; 4]> = if is_skinned {
            Vec::with_capacity(tri_indices.len() * 3)
        } else {
            Vec::new()
        };
        let mut corner_weights: Vec<[f32; 4]> = if is_skinned {
            Vec::with_capacity(tri_indices.len() * 3)
        } else {
            Vec::new()
        };
        let num_bones = skin_bones.map(|b| b.len()).unwrap_or(0);

        for [a0, a1, a2] in tri_indices {
            let [i0, i1, i2] = if flip_winding { [a0, a2, a1] } else { [a0, a1, a2] };
            if i0 >= raw_pos.len() || i1 >= raw_pos.len() || i2 >= raw_pos.len() {
                continue;
            }
            let p0 = eff_world.transform_point3(raw_pos[i0]);
            let p1 = eff_world.transform_point3(raw_pos[i1]);
            let p2 = eff_world.transform_point3(raw_pos[i2]);
            let flat_n = (p1 - p0).cross(p2 - p0).normalize_or_zero();
            positions.extend_from_slice(&[p0, p1, p2]);
            for &vi in &[i0, i1, i2] {
                let n = raw_norm
                    .as_ref()
                    .and_then(|ns| ns.get(vi).copied())
                    .map(|n| (normal_mat * n).normalize_or_zero())
                    .filter(|n| n.length_squared() > 1e-6)
                    .unwrap_or(flat_n);
                normals.push(n);
                // glTF TEXCOORD_0 already uses top-left (0, 0) origin with V
                // growing downwards, matching binary Roblox v2 mesh UVs.
                uvs.push(
                    raw_uv
                        .as_ref()
                        .and_then(|us| us.get(vi).copied())
                        .unwrap_or(Vec2::ZERO),
                );
                if let Some(cols) = &raw_col {
                    linear_vcols.push(cols.get(vi).copied().unwrap_or([1.0, 1.0, 1.0, 1.0]));
                }
                if is_skinned {
                    let j = raw_joints
                        .as_ref()
                        .and_then(|js| js.get(vi).copied())
                        .unwrap_or([0; 4]);
                    let w_raw = raw_weights
                        .as_ref()
                        .and_then(|ws| ws.get(vi).copied())
                        .unwrap_or([1.0, 0.0, 0.0, 0.0]);
                    let mut bs = [0u16; 4];
                    let mut ws = [0.0f32; 4];
                    let mut sum = 0.0f32;
                    for k in 0..4 {
                        if (j[k] as usize) < num_bones && w_raw[k].is_finite() && w_raw[k] > 0.0 {
                            bs[k] = j[k];
                            ws[k] = w_raw[k];
                            sum += w_raw[k];
                        }
                    }
                    if sum > 1e-6 {
                        for w in &mut ws {
                            *w /= sum;
                        }
                    } else {
                        bs = [0; 4];
                        ws = [1.0, 0.0, 0.0, 0.0];
                    }
                    corner_bones.push(bs);
                    corner_weights.push(ws);
                }
            }
        }
        if positions.is_empty() {
            continue;
        }

        let skin = if is_skinned {
            skin_bones.map(|bones| ImportedSkin {
                bones: bones.to_vec(),
                corner_bones,
                corner_weights,
            })
        } else {
            None
        };

        // Read material base colour factor (linear RGBA): pbrMetallicRoughness.baseColorFactor,
        // falling back to KHR_materials_pbrSpecularGlossiness.diffuseFactor.
        let factor_linear: Option<[f32; 4]> = mat.and_then(|m| {
            let arr = m
                .get("pbrMetallicRoughness")
                .and_then(|p| p.get("baseColorFactor"))
                .and_then(|c| c.as_array())
                .or_else(|| {
                    m.get("extensions")
                        .and_then(|e| e.get("KHR_materials_pbrSpecularGlossiness"))
                        .and_then(|sg| sg.get("diffuseFactor"))
                        .and_then(|c| c.as_array())
                })?;
            if arr.len() < 3 {
                return None;
            }
            Some([
                arr[0].as_f64().unwrap_or(1.0) as f32,
                arr[1].as_f64().unwrap_or(1.0) as f32,
                arr[2].as_f64().unwrap_or(1.0) as f32,
                arr.get(3).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
            ])
        });
        let double_sided = mat
            .and_then(|m| m.get("doubleSided"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let alpha_mode = mat
            .and_then(|m| m.get("alphaMode"))
            .and_then(|v| v.as_str())
            .unwrap_or("OPAQUE");
        let alpha = if alpha_mode == "BLEND" {
            let raw_a = factor_linear.map(|f| f[3]).unwrap_or(1.0);
            // Prevent broken exports with `baseColorFactor[3] == 0.0` from making
            // models silently invisible; preserve intentional translucent values.
            if !raw_a.is_finite() || raw_a <= 0.001 {
                1.0
            } else {
                raw_a.clamp(0.05, 1.0)
            }
        } else {
            1.0
        };

        let linear_to_u8 = |c: f32| -> u8 { (linear_to_srgb(c) * 255.0).round().clamp(0.0, 255.0) as u8 };

        let has_nonwhite_vcol = linear_vcols.iter().any(|c| {
            c[0] < 0.996 || c[1] < 0.996 || c[2] < 0.996 || c[3] < 0.996
        });
        let vcol_varies = if has_nonwhite_vcol && linear_vcols.len() > 1 {
            let first = linear_vcols[0];
            linear_vcols.iter().any(|c| {
                (c[0] - first[0]).abs() > 1e-3
                    || (c[1] - first[1]).abs() > 1e-3
                    || (c[2] - first[2]).abs() > 1e-3
            })
        } else {
            false
        };

        let mut colors: Vec<[u8; 4]> = Vec::new();
        let color: Option<[f32; 3]>;

        if texture.is_some() {
            // MeshPart TextureID renders with TexMode::Opaque (`t.rgb * vtint`),
            // which does not multiply by the part's Color3uint8. Keep the part
            // Color at baseColorFactor (default white) and bake any non-white
            // baseColorFactor or COLOR_0 tint into per-vertex mesh colours so
            // the viewport displays the exact glTF result.
            let f = factor_linear.unwrap_or([1.0, 1.0, 1.0, 1.0]);
            let factor_is_tinted = f[0] < 0.996 || f[1] < 0.996 || f[2] < 0.996;
            color = Some([linear_to_srgb(f[0]), linear_to_srgb(f[1]), linear_to_srgb(f[2])]);
            if has_nonwhite_vcol {
                colors = linear_vcols
                    .iter()
                    .map(|c| {
                        [
                            linear_to_u8(c[0] * f[0]),
                            linear_to_u8(c[1] * f[1]),
                            linear_to_u8(c[2] * f[2]),
                            (c[3].clamp(0.0, 1.0) * 255.0).round() as u8,
                        ]
                    })
                    .collect();
            } else if factor_is_tinted {
                let tint = [linear_to_u8(f[0]), linear_to_u8(f[1]), linear_to_u8(f[2]), 255];
                colors = vec![tint; positions.len()];
            }
        } else if has_nonwhite_vcol && vcol_varies {
            // Varying per-vertex COLOR_0: encode into 40-byte v2 mesh vertices
            // and keep baseColorFactor on the MeshPart's Color3uint8 so the
            // shader computes `Color * vtint = baseColorFactor * COLOR_0`.
            let f = factor_linear.unwrap_or([1.0, 1.0, 1.0, 1.0]);
            color = Some([linear_to_srgb(f[0]), linear_to_srgb(f[1]), linear_to_srgb(f[2])]);
            colors = linear_vcols
                .iter()
                .map(|c| {
                    [
                        linear_to_u8(c[0]),
                        linear_to_u8(c[1]),
                        linear_to_u8(c[2]),
                        (c[3].clamp(0.0, 1.0) * 255.0).round() as u8,
                    ]
                })
                .collect();
        } else if has_nonwhite_vcol {
            // Uniform non-white COLOR_0: fold into MeshPart Color3uint8 so it
            // is also editable cleanly in the Properties panel.
            let f = factor_linear.unwrap_or([1.0, 1.0, 1.0, 1.0]);
            let c = linear_vcols[0];
            color = Some([
                linear_to_srgb(f[0] * c[0]),
                linear_to_srgb(f[1] * c[1]),
                linear_to_srgb(f[2] * c[2]),
            ]);
        } else {
            color = factor_linear.map(|f| [linear_to_srgb(f[0]), linear_to_srgb(f[1]), linear_to_srgb(f[2])]);
        }

        let name = if prims.len() > 1 {
            format!("{base_name}_{pi}")
        } else {
            base_name.to_string()
        };
        let normal_texture = mat
            .and_then(|m| m.get("normalTexture"))
            .and_then(|ti| extract_gltf_texture_by_info(json, buffers, base_dir, ti))
            .map(|(b, _)| b);
        let metallic_roughness_texture = mat
            .and_then(|m| m.get("pbrMetallicRoughness"))
            .and_then(|p| p.get("metallicRoughnessTexture"))
            .and_then(|ti| extract_gltf_texture_by_info(json, buffers, base_dir, ti))
            .map(|(b, _)| b);
        out.push(ImportedMesh {
            name,
            positions,
            normals,
            uvs,
            colors,
            color,
            texture,
            normal_texture,
            metallic_roughness_texture,
            double_sided,
            alpha,
            skin,
        });
    }
    Ok(())
}

fn extract_material_texture_info(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    base_dir: &Path,
    mat: &serde_json::Value,
) -> Option<(Vec<u8>, usize)> {
    let tex_info = mat
        .get("pbrMetallicRoughness")
        .and_then(|p| p.get("baseColorTexture"))
        .or_else(|| {
            mat.get("extensions")
                .and_then(|e| e.get("KHR_materials_pbrSpecularGlossiness"))
                .and_then(|sg| sg.get("diffuseTexture"))
        })?;
    extract_gltf_texture_by_info(json, buffers, base_dir, tex_info)
}

fn extract_gltf_texture_by_info(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    base_dir: &Path,
    tex_info: &serde_json::Value,
) -> Option<(Vec<u8>, usize)> {
    let tex_idx = tex_info.get("index")?.as_u64()? as usize;
    let tex_coord = tex_info.get("texCoord").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let tex = json.get("textures")?.as_array()?.get(tex_idx)?;
    let img_idx = tex
        .get("source")
        .and_then(|v| v.as_u64())
        .or_else(|| {
            tex.get("extensions")
                .and_then(|e| e.get("EXT_texture_webp"))
                .and_then(|w| w.get("source"))
                .and_then(|v| v.as_u64())
        })? as usize;
    let img = json.get("images")?.as_array()?.get(img_idx)?;

    if let Some(bv_idx) = img.get("bufferView").and_then(|v| v.as_u64()) {
        let bv = json.get("bufferViews")?.as_array()?.get(bv_idx as usize)?;
        let buf_idx = bv.get("buffer").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let buf = buffers.get(buf_idx)?;
        let offset = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let len = bv.get("byteLength").and_then(|v| v.as_u64())? as usize;
        let end = offset.checked_add(len)?;
        if end <= buf.len() {
            return Some((buf[offset..end].to_vec(), tex_coord));
        }
    }
    if let Some(uri) = img.get("uri").and_then(|u| u.as_str()) {
        if let Some(rest) = uri.strip_prefix("data:") {
            let b64 = rest.split_once(',').map(|(_, d)| d)?;
            return decode_base64(b64).ok().map(|b| (b, tex_coord));
        } else {
            let img_path = safe_gltf_uri_path(base_dir, uri).ok()?;
            return std::fs::read(img_path).ok().map(|b| (b, tex_coord));
        }
    }
    None
}

fn safe_gltf_uri_path(base_dir: &Path, uri: &str) -> Result<std::path::PathBuf, String> {
    let rel = percent_decode(uri);
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') {
        return Err(format!("Unsafe glTF URI: {uri}"));
    }
    let rel_path = Path::new(&rel);
    if rel_path.is_absolute() {
        return Err(format!("Absolute glTF URI rejected: {uri}"));
    }
    for comp in rel_path.components() {
        match comp {
            std::path::Component::Normal(_) | std::path::Component::CurDir => {}
            std::path::Component::ParentDir
            | std::path::Component::RootDir
            | std::path::Component::Prefix(_) => {
                return Err(format!("Path traversal in glTF URI rejected: {uri}"));
            }
        }
    }
    let joined = base_dir.join(rel_path);
    if let (Ok(canon_base), Ok(canon_target)) = (base_dir.canonicalize(), joined.canonicalize()) {
        if !canon_target.starts_with(&canon_base) {
            return Err(format!("glTF URI escapes base directory: {uri}"));
        }
    }
    Ok(joined)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| -> Option<u8> {
                match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                }
            };
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn component_byte_size(comp: u64) -> Option<usize> {
    match comp {
        5120 | 5121 => Some(1),
        5122 | 5123 => Some(2),
        5125 | 5126 => Some(4),
        _ => None,
    }
}

fn read_component_f32(slice: &[u8], offset: usize, comp: u64, normalized: bool) -> f32 {
    match comp {
        5120 => {
            let v = slice[offset] as i8 as f32;
            if normalized {
                (v / 127.0).max(-1.0)
            } else {
                v
            }
        }
        5121 => {
            let v = slice[offset] as f32;
            if normalized {
                v / 255.0
            } else {
                v
            }
        }
        5122 => {
            let v = i16::from_le_bytes([slice[offset], slice[offset + 1]]) as f32;
            if normalized {
                (v / 32767.0).max(-1.0)
            } else {
                v
            }
        }
        5123 => {
            let v = u16::from_le_bytes([slice[offset], slice[offset + 1]]) as f32;
            if normalized {
                v / 65535.0
            } else {
                v
            }
        }
        5126 => f32::from_le_bytes([
            slice[offset],
            slice[offset + 1],
            slice[offset + 2],
            slice[offset + 3],
        ]),
        _ => 0.0,
    }
}

/// Reads a glTF accessor into a tightly-packed byte buffer (`count * elem_bytes`),
/// supporting omitted `bufferView` (zero-initialized per spec) and `accessor.sparse`
/// index/value overrides.
fn read_accessor_bytes(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    acc_idx: usize,
    elem_bytes: usize,
) -> Result<(Vec<u8>, usize, u64), String> {
    let acc = json
        .get("accessors")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(acc_idx))
        .ok_or_else(|| format!("glTF missing accessor {acc_idx}"))?;
    let count = acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let comp = acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(0);
    let total_bytes = count
        .checked_mul(elem_bytes)
        .ok_or("glTF accessor size overflow")?;
    let mut out = vec![0u8; total_bytes];

    if let Some(bv_idx) = acc.get("bufferView").and_then(|v| v.as_u64()).map(|v| v as usize) {
        let bv = json
            .get("bufferViews")
            .and_then(|v| v.as_array())
            .and_then(|a| a.get(bv_idx))
            .ok_or_else(|| format!("glTF missing bufferView {bv_idx}"))?;
        if bv
            .get("extensions")
            .and_then(|e| e.get("EXT_meshopt_compression"))
            .is_some()
        {
            return Err(
                "glTF uses EXT_meshopt_compression which is not supported yet; re-export without Meshopt compression (standard glTF/GLB or Draco)"
                    .into(),
            );
        }
        let buf_idx = bv.get("buffer").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let buf = buffers
            .get(buf_idx)
            .ok_or_else(|| format!("glTF missing buffer {buf_idx}"))?;
        let bv_offset = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let acc_offset = acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let stride = bv
            .get("byteStride")
            .and_then(|v| v.as_u64())
            .map(|s| s as usize)
            .unwrap_or(elem_bytes)
            .max(elem_bytes);
        let start = bv_offset.checked_add(acc_offset).ok_or("glTF offset overflow")?;
        if start > buf.len() {
            return Err("glTF accessor out of buffer bounds".into());
        }
        if count > 0 {
            let last_end = start
                .checked_add((count - 1).checked_mul(stride).ok_or("glTF buffer bounds overflow")?)
                .and_then(|v| v.checked_add(elem_bytes))
                .ok_or("glTF buffer bounds overflow")?;
            if last_end > buf.len() {
                return Err("glTF accessor out of buffer bounds".into());
            }
            if stride == elem_bytes {
                out.copy_from_slice(&buf[start..start + total_bytes]);
            } else {
                for i in 0..count {
                    let s = start + i * stride;
                    out[i * elem_bytes..(i + 1) * elem_bytes].copy_from_slice(&buf[s..s + elem_bytes]);
                }
            }
        }
    }

    // Apply glTF `accessor.sparse` overrides when present.
    if let Some(sparse) = acc.get("sparse") {
        let s_count = sparse.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        if s_count > 0 {
            let s_idx = sparse
                .get("indices")
                .ok_or("glTF sparse accessor missing indices")?;
            let s_val = sparse
                .get("values")
                .ok_or("glTF sparse accessor missing values")?;

            let idx_bv_i = s_idx
                .get("bufferView")
                .and_then(|v| v.as_u64())
                .ok_or("glTF sparse indices missing bufferView")? as usize;
            let idx_bv = json
                .get("bufferViews")
                .and_then(|v| v.as_array())
                .and_then(|a| a.get(idx_bv_i))
                .ok_or_else(|| format!("glTF missing sparse indices bufferView {idx_bv_i}"))?;
            let idx_buf = buffers
                .get(idx_bv.get("buffer").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
                .ok_or("glTF missing sparse indices buffer")?;
            let idx_off = (idx_bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
                .checked_add(s_idx.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
                .ok_or("glTF sparse indices offset overflow")?;
            let idx_comp = s_idx.get("componentType").and_then(|v| v.as_u64()).unwrap_or(0);
            let idx_size = match idx_comp {
                5121 => 1usize,
                5123 => 2usize,
                5125 => 4usize,
                _ => return Err(format!("Unsupported glTF sparse index componentType {idx_comp}")),
            };
            let idx_end = idx_off
                .checked_add(s_count.checked_mul(idx_size).ok_or("glTF sparse indices overflow")?)
                .filter(|&e| e <= idx_buf.len())
                .ok_or("glTF sparse indices out of bounds")?;
            let idx_slice = &idx_buf[idx_off..idx_end];

            let val_bv_i = s_val
                .get("bufferView")
                .and_then(|v| v.as_u64())
                .ok_or("glTF sparse values missing bufferView")? as usize;
            let val_bv = json
                .get("bufferViews")
                .and_then(|v| v.as_array())
                .and_then(|a| a.get(val_bv_i))
                .ok_or_else(|| format!("glTF missing sparse values bufferView {val_bv_i}"))?;
            let val_buf = buffers
                .get(val_bv.get("buffer").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
                .ok_or("glTF missing sparse values buffer")?;
            let val_off = (val_bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
                .checked_add(s_val.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize)
                .ok_or("glTF sparse values offset overflow")?;
            let val_end = val_off
                .checked_add(s_count.checked_mul(elem_bytes).ok_or("glTF sparse values overflow")?)
                .filter(|&e| e <= val_buf.len())
                .ok_or("glTF sparse values out of bounds")?;
            let val_slice = &val_buf[val_off..val_end];

            for i in 0..s_count {
                let target = match idx_comp {
                    5121 => idx_slice[i] as usize,
                    5123 => u16::from_le_bytes([idx_slice[i * 2], idx_slice[i * 2 + 1]]) as usize,
                    5125 => u32::from_le_bytes([
                        idx_slice[i * 4],
                        idx_slice[i * 4 + 1],
                        idx_slice[i * 4 + 2],
                        idx_slice[i * 4 + 3],
                    ]) as usize,
                    _ => unreachable!(),
                };
                if target < count {
                    let dst = target * elem_bytes;
                    let src = i * elem_bytes;
                    out[dst..dst + elem_bytes].copy_from_slice(&val_slice[src..src + elem_bytes]);
                }
            }
        }
    }

    Ok((out, count, comp))
}

fn read_vec3_accessor(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    acc_idx: usize,
) -> Result<Vec<Vec3>, String> {
    let acc = json
        .get("accessors")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(acc_idx))
        .ok_or_else(|| format!("glTF missing accessor {acc_idx}"))?;
    let comp = acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(0);
    let normalized = acc.get("normalized").and_then(|v| v.as_bool()).unwrap_or(false);
    if !matches!(comp, 5120 | 5121 | 5122 | 5123 | 5126) {
        return Err(format!("Unsupported glTF VEC3 componentType {comp}"));
    }
    let csize = component_byte_size(comp).unwrap();
    let elem = csize * 3;
    let (data, count, _) = read_accessor_bytes(json, buffers, acc_idx, elem)?;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * elem;
        let x = read_component_f32(&data, o, comp, normalized);
        let y = read_component_f32(&data, o + csize, comp, normalized);
        let z = read_component_f32(&data, o + csize * 2, comp, normalized);
        out.push(Vec3::new(x, y, z));
    }
    Ok(out)
}

fn read_vec2_accessor(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    acc_idx: usize,
) -> Result<Vec<Vec2>, String> {
    let acc = json
        .get("accessors")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(acc_idx))
        .ok_or_else(|| format!("glTF missing accessor {acc_idx}"))?;
    let comp = acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(0);
    let normalized = acc.get("normalized").and_then(|v| v.as_bool()).unwrap_or(matches!(comp, 5121 | 5123));
    if !matches!(comp, 5120 | 5121 | 5122 | 5123 | 5126) {
        return Err(format!("Unsupported glTF VEC2 componentType {comp}"));
    }
    let csize = component_byte_size(comp).unwrap();
    let elem = csize * 2;
    let (data, count, _) = read_accessor_bytes(json, buffers, acc_idx, elem)?;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * elem;
        let u = read_component_f32(&data, o, comp, normalized);
        let v = read_component_f32(&data, o + csize, comp, normalized);
        out.push(Vec2::new(u, v));
    }
    Ok(out)
}

fn read_color_accessor(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    acc_idx: usize,
) -> Result<Vec<[f32; 4]>, String> {
    let acc = json
        .get("accessors")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(acc_idx))
        .ok_or_else(|| format!("glTF missing COLOR_0 accessor {acc_idx}"))?;
    let ncomp = match acc.get("type").and_then(|v| v.as_str()) {
        Some("VEC3") => 3usize,
        Some("VEC4") => 4usize,
        other => return Err(format!("Unsupported glTF COLOR_0 type {other:?}")),
    };
    let comp = acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(0);
    if !matches!(comp, 5120 | 5121 | 5122 | 5123 | 5126) {
        return Err(format!("Unsupported glTF COLOR_0 componentType {comp}"));
    }
    // Per glTF 2.0 spec, integer COLOR_0 attributes are normalized.
    let normalized = acc
        .get("normalized")
        .and_then(|v| v.as_bool())
        .unwrap_or(matches!(comp, 5121 | 5123));
    let csize = component_byte_size(comp).unwrap();
    let elem = csize * ncomp;
    let (data, count, _) = read_accessor_bytes(json, buffers, acc_idx, elem)?;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * elem;
        let r = read_component_f32(&data, o, comp, normalized).clamp(0.0, 1.0);
        let g = read_component_f32(&data, o + csize, comp, normalized).clamp(0.0, 1.0);
        let b = read_component_f32(&data, o + csize * 2, comp, normalized).clamp(0.0, 1.0);
        let a = if ncomp == 4 {
            read_component_f32(&data, o + csize * 3, comp, normalized).clamp(0.0, 1.0)
        } else {
            1.0
        };
        out.push([r, g, b, a]);
    }
    Ok(out)
}

fn read_joints_accessor(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    acc_idx: usize,
) -> Result<Vec<[u16; 4]>, String> {
    let acc = json
        .get("accessors")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(acc_idx))
        .ok_or_else(|| format!("glTF missing JOINTS_0 accessor {acc_idx}"))?;
    let comp = acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(0);
    let csize = match comp {
        5121 => 1usize,
        5123 => 2usize,
        _ => return Err(format!("Unsupported glTF JOINTS_0 componentType {comp}")),
    };
    let elem = csize * 4;
    let (data, count, _) = read_accessor_bytes(json, buffers, acc_idx, elem)?;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * elem;
        let j = match comp {
            5121 => [
                data[o] as u16,
                data[o + 1] as u16,
                data[o + 2] as u16,
                data[o + 3] as u16,
            ],
            5123 => [
                u16::from_le_bytes([data[o], data[o + 1]]),
                u16::from_le_bytes([data[o + 2], data[o + 3]]),
                u16::from_le_bytes([data[o + 4], data[o + 5]]),
                u16::from_le_bytes([data[o + 6], data[o + 7]]),
            ],
            _ => unreachable!(),
        };
        out.push(j);
    }
    Ok(out)
}

fn read_weights_accessor(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    acc_idx: usize,
) -> Result<Vec<[f32; 4]>, String> {
    let acc = json
        .get("accessors")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(acc_idx))
        .ok_or_else(|| format!("glTF missing WEIGHTS_0 accessor {acc_idx}"))?;
    let comp = acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(0);
    if !matches!(comp, 5121 | 5123 | 5126) {
        return Err(format!("Unsupported glTF WEIGHTS_0 componentType {comp}"));
    }
    let normalized = acc
        .get("normalized")
        .and_then(|v| v.as_bool())
        .unwrap_or(matches!(comp, 5121 | 5123));
    let csize = component_byte_size(comp).unwrap();
    let elem = csize * 4;
    let (data, count, _) = read_accessor_bytes(json, buffers, acc_idx, elem)?;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * elem;
        out.push([
            read_component_f32(&data, o, comp, normalized).max(0.0),
            read_component_f32(&data, o + csize, comp, normalized).max(0.0),
            read_component_f32(&data, o + csize * 2, comp, normalized).max(0.0),
            read_component_f32(&data, o + csize * 3, comp, normalized).max(0.0),
        ]);
    }
    Ok(out)
}

fn read_mat4_accessor(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    acc_idx: usize,
) -> Result<Vec<Mat4>, String> {
    let acc = json
        .get("accessors")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(acc_idx))
        .ok_or_else(|| format!("glTF missing MAT4 accessor {acc_idx}"))?;
    let comp = acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(0);
    if comp != 5126 {
        return Err(format!("Unsupported glTF MAT4 componentType {comp}"));
    }
    let elem = 64usize;
    let (data, count, _) = read_accessor_bytes(json, buffers, acc_idx, elem)?;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * elem;
        let mut cols = [0.0f32; 16];
        for k in 0..16 {
            let b = o + k * 4;
            cols[k] = f32::from_le_bytes([data[b], data[b + 1], data[b + 2], data[b + 3]]);
        }
        out.push(Mat4::from_cols_array(&cols));
    }
    Ok(out)
}

fn read_indices_accessor(
    json: &serde_json::Value,
    buffers: &[Vec<u8>],
    acc_idx: usize,
) -> Result<Vec<u32>, String> {
    let acc = json
        .get("accessors")
        .and_then(|v| v.as_array())
        .and_then(|a| a.get(acc_idx))
        .ok_or_else(|| format!("glTF missing index accessor {acc_idx}"))?;
    let comp = acc.get("componentType").and_then(|v| v.as_u64()).unwrap_or(0);
    let elem_bytes = match comp {
        5121 => 1,
        5123 => 2,
        5125 => 4,
        _ => return Err(format!("Unsupported glTF index componentType {comp}")),
    };
    let (data, count, _) = read_accessor_bytes(json, buffers, acc_idx, elem_bytes)?;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * elem_bytes;
        let idx = match comp {
            5121 => data[o] as u32,
            5123 => u16::from_le_bytes([data[o], data[o + 1]]) as u32,
            5125 => u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]),
            _ => unreachable!(),
        };
        out.push(idx);
    }
    Ok(out)
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return Err("Invalid base64 character in glTF buffer".into()),
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod gltf_import_tests {
    use super::*;

    fn pack_glb(json: &serde_json::Value, bin: &[u8]) -> Vec<u8> {
        let mut jb = serde_json::to_vec(json).unwrap();
        while jb.len() % 4 != 0 {
            jb.push(b' ');
        }
        let mut bb = bin.to_vec();
        while bb.len() % 4 != 0 {
            bb.push(0);
        }
        let total = 12 + 8 + jb.len() + 8 + bb.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(jb.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        out.extend_from_slice(&jb);
        out.extend_from_slice(&(bb.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        out.extend_from_slice(&bb);
        out
    }

    #[test]
    fn zero_quat_and_zero_blend_alpha_are_guarded() {
        let mut bin = Vec::new();
        for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        let json = serde_json::json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{
                "name": "Tri",
                "mesh": 0,
                "rotation": [0.0, 0.0, 0.0, 0.0]
            }],
            "materials": [{
                "alphaMode": "BLEND",
                "pbrMetallicRoughness": { "baseColorFactor": [1.0, 0.5, 0.25, 0.0] }
            }],
            "meshes": [{
                "primitives": [{
                    "attributes": { "POSITION": 0 },
                    "material": 0
                }]
            }],
            "accessors": [{
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3"
            }],
            "bufferViews": [{
                "buffer": 0,
                "byteOffset": 0,
                "byteLength": bin.len()
            }],
            "buffers": [{ "byteLength": bin.len() }]
        });
        let glb = pack_glb(&json, &bin);
        let meshes = parse_gltf(Path::new("test.glb"), &glb).expect("parse guarded glb");
        assert_eq!(meshes.len(), 1);
        assert!(meshes[0].positions.iter().all(|p| p.is_finite()));
        assert!((meshes[0].alpha - 1.0).abs() < 1e-6);
    }

    #[test]
    fn meshopt_extension_returns_clear_error() {
        let json = serde_json::json!({
            "asset": { "version": "2.0" },
            "extensionsRequired": ["EXT_meshopt_compression"]
        });
        let glb = pack_glb(&json, &[]);
        let err = parse_gltf(Path::new("opt.glb"), &glb).err().expect("meshopt error");
        assert!(err.contains("EXT_meshopt_compression"), "{err}");
    }

    #[test]
    fn sparse_position_accessor_overrides_values() {
        // 3 zero-initialized vertices with sparse overrides on indices 1 and 2.
        let mut bin = Vec::new();
        // Sparse indices (u16): [1, 2]
        bin.extend_from_slice(&1u16.to_le_bytes());
        bin.extend_from_slice(&2u16.to_le_bytes());
        // Sparse values (2 * VEC3 f32): (2,0,0), (0,3,0)
        let val_off = bin.len();
        for f in [2.0f32, 0.0, 0.0, 0.0, 3.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        let json = serde_json::json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "name": "SparseTri", "mesh": 0 }],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
            "accessors": [{
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
                "sparse": {
                    "count": 2,
                    "indices": { "bufferView": 0, "byteOffset": 0, "componentType": 5123 },
                    "values": { "bufferView": 1, "byteOffset": 0 }
                }
            }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 4 },
                { "buffer": 0, "byteOffset": val_off, "byteLength": 24 }
            ],
            "buffers": [{ "byteLength": bin.len() }]
        });
        let glb = pack_glb(&json, &bin);
        let meshes = parse_gltf(Path::new("sparse.glb"), &glb).expect("parse sparse glb");
        assert_eq!(meshes[0].positions, vec![Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0), Vec3::new(0.0, 3.0, 0.0)]);
    }

    #[test]
    fn skinned_gltf_preserves_bind_space_and_encodes_v4() {
        let mut bin = Vec::new();
        // Positions (3 * VEC3)
        let pos_off = bin.len();
        for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        // JOINTS_0 (3 * VEC4 u8)
        let j_off = bin.len();
        bin.extend_from_slice(&[0u8, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0]);
        // WEIGHTS_0 (3 * VEC4 f32)
        let w_off = bin.len();
        for f in [1.0f32, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        // inverseBindMatrices (2 * MAT4)
        let ibm_off = bin.len();
        let ibm0 = Mat4::IDENTITY;
        let ibm1 = Mat4::from_translation(Vec3::new(0.0, -2.0, 0.0));
        for m in [ibm0, ibm1] {
            for f in m.to_cols_array() {
                bin.extend_from_slice(&f.to_le_bytes());
            }
        }
        let json = serde_json::json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0, 1] }],
            "nodes": [
                { "name": "SkinnedMesh", "mesh": 0, "skin": 0, "translation": [99.0, 99.0, 99.0] },
                { "name": "RootBone", "children": [2] },
                { "name": "ChildBone", "translation": [0.0, 2.0, 0.0] }
            ],
            "skins": [{
                "joints": [1, 2],
                "skeleton": 1,
                "inverseBindMatrices": 3
            }],
            "meshes": [{
                "primitives": [{
                    "attributes": {
                        "POSITION": 0,
                        "JOINTS_0": 1,
                        "WEIGHTS_0": 2
                    }
                }]
            }],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5121, "count": 3, "type": "VEC4" },
                { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC4" },
                { "bufferView": 3, "componentType": 5126, "count": 2, "type": "MAT4" }
            ],
            "bufferViews": [
                { "buffer": 0, "byteOffset": pos_off, "byteLength": 36 },
                { "buffer": 0, "byteOffset": j_off, "byteLength": 12 },
                { "buffer": 0, "byteOffset": w_off, "byteLength": 48 },
                { "buffer": 0, "byteOffset": ibm_off, "byteLength": 128 }
            ],
            "buffers": [{ "byteLength": bin.len() }]
        });
        let glb = pack_glb(&json, &bin);
        let meshes = parse_gltf(Path::new("rig.glb"), &glb).expect("parse skinned glb");
        assert_eq!(meshes.len(), 1);
        // Bind-space vertex positions preserved (NOT shifted by node translation [99,99,99]).
        assert!((meshes[0].positions[0] - Vec3::ZERO).length() < 1e-5);
        let skin = meshes[0].skin.as_ref().expect("skin decoded");
        assert_eq!(skin.bones.len(), 2);
        assert_eq!(skin.bones[0].name, "RootBone");
        assert_eq!(skin.bones[0].parent, None);
        assert_eq!(skin.bones[1].name, "ChildBone");
        assert_eq!(skin.bones[1].parent, Some(0));
        assert!((skin.bones[1].pos - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-5);

        // Round-trip through Roblox Mesh v4.00 skinned encoder.
        let v4 = mesh_data_to_v4_skinned(&meshes[0].positions, &meshes[0].normals, &meshes[0].uvs, &meshes[0].colors, skin);
        let parsed = rustudio_core::mesh::parse(&v4).expect("parse v4 from gltf skin");
        let ps = parsed.skin.expect("v4 skin present");
        assert_eq!(ps.bones.len(), 2);
        assert_eq!(ps.bones[1].name, "ChildBone");
    }
}
