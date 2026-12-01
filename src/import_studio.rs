//! Roblox Studio–parity unified asset import system (pure Rust, zero C/C++ crates):
//! - Phase 1: Animation import (FBX / glTF / GLB / RBXM / RBXMX) with Mixamo & Blender -> R15/R6 bone remapper
//! - Phase 2: Local Image (PNG/JPG/WEBP/BMP/TGA), Audio (MP3/OGG/WAV/FLAC), and Script (.lua/.luau/.txt) import
//! - Phase 3: PBR `SurfaceAppearance` extraction & mobile-clamped 3D Import Settings modal
//! - Phase 4: Unified Ribbon / File menu dialogs + Android SAF compatibility

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use egui::RichText;
use glam::{Mat3, Mat4, Quat, Vec3};
use rbx_dom_weak::types::{CFrame, Content, Enum, Matrix3, Ref, UDim2, Variant, Vector3};
use rbx_dom_weak::InstanceBuilder;

use crate::app::Editor;
use crate::file_dialog::{Kind, Purpose, Request};

static ASSET_IMPORT_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_seq() -> u64 {
    ASSET_IMPORT_SEQ.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RigKind {
    R15,
    R6,
}

#[derive(Clone, Debug)]
pub struct Import3DSettings {
    pub scale: f32,
    pub anchored: bool,
    pub import_pbr: bool,
    pub insert_at_camera: bool,
    pub target_rig: RigKind,
    /// When `Some`, the 3D Import Settings modal is open for this file.
    pub pending_path: Option<PathBuf>,
}

impl Default for Import3DSettings {
    fn default() -> Self {
        Self {
            scale: 1.0,
            anchored: true,
            import_pbr: true,
            insert_at_camera: true,
            target_rig: RigKind::R15,
            pending_path: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Phase 1: Mixamo / Blender -> Roblox R15 / R6 Bone Remapper & Animation Import
// ---------------------------------------------------------------------------

/// Maps Mixamo (`mixamorig:Hips`, `mixamorig:LeftArm`, ...), Blender Rigify
/// (`DEF-hips`, `thigh.L`, `upper_arm.R`, ...), and standard Roblox bone names
/// to canonical Roblox R15 or R6 joint names.
pub fn remap_bone_name(raw: &str, rig: RigKind) -> Option<&'static str> {
    let mut s = raw.trim();
    if let Some((_, tail)) = s.rsplit_once(':') {
        s = tail;
    }
    for prefix in ["DEF-", "ORG-", "MCH-", "mixamorig_", "mixamorig", "ValveBiped.Bip01_", "Bip01_"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
            break;
        }
    }
    let norm: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
        .collect::<String>()
        .to_ascii_lowercase();

    let r15_name: &'static str = match norm.as_str() {
        // Root / Pelvis / Hips
        "humanoidrootpart" | "root" | "rootpart" => "HumanoidRootPart",
        "lowertorso" | "hips" | "pelvis" | "spine" => "LowerTorso",
        "uppertorso" | "spine1" | "spine2" | "spine.002" | "spine.003" | "chest" | "torso" => "UpperTorso",
        "head" | "neck" | "spine.006" => "Head",

        // Left Arm
        "leftupperarm" | "leftarm" | "left_arm" | "upper_arm.l" | "upperarm.l" | "arm_l" | "l_upperarm" => "LeftUpperArm",
        "leftlowerarm" | "leftforearm" | "left_forearm" | "forearm.l" | "lowerarm.l" | "l_forearm" => "LeftLowerArm",
        "lefthand" | "left_hand" | "hand.l" | "l_hand" => "LeftHand",

        // Right Arm
        "rightupperarm" | "rightarm" | "right_arm" | "upper_arm.r" | "upperarm.r" | "arm_r" | "r_upperarm" => "RightUpperArm",
        "rightlowerarm" | "rightforearm" | "right_forearm" | "forearm.r" | "lowerarm.r" | "r_forearm" => "RightLowerArm",
        "righthand" | "right_hand" | "hand.r" | "r_hand" => "RightHand",

        // Left Leg
        "leftupperleg" | "leftupleg" | "left_upleg" | "thigh.l" | "upperleg.l" | "l_thigh" => "LeftUpperLeg",
        "leftlowerleg" | "leftleg" | "left_leg" | "shin.l" | "calf.l" | "lowerleg.l" | "l_calf" => "LeftLowerLeg",
        "leftfoot" | "left_foot" | "foot.l" | "l_foot" => "LeftFoot",

        // Right Leg
        "rightupperleg" | "rightupleg" | "right_upleg" | "thigh.r" | "upperleg.r" | "r_thigh" => "RightUpperLeg",
        "rightlowerleg" | "rightleg" | "right_leg" | "shin.r" | "calf.r" | "lowerleg.r" | "r_calf" => "RightLowerLeg",
        "rightfoot" | "right_foot" | "foot.r" | "r_foot" => "RightFoot",

        _ => return None,
    };

    match rig {
        RigKind::R15 => Some(r15_name),
        RigKind::R6 => Some(match r15_name {
            "HumanoidRootPart" => "HumanoidRootPart",
            "LowerTorso" | "UpperTorso" => "Torso",
            "Head" => "Head",
            "LeftUpperArm" | "LeftLowerArm" | "LeftHand" => "Left Arm",
            "RightUpperArm" | "RightLowerArm" | "RightHand" => "Right Arm",
            "LeftUpperLeg" | "LeftLowerLeg" | "LeftFoot" => "Left Leg",
            "RightUpperLeg" | "RightLowerLeg" | "RightFoot" => "Right Leg",
            _ => "Torso",
        }),
    }
}

fn cframe_from_pos_quat(pos: Vec3, q: Quat) -> CFrame {
    let safe_pos = if pos.is_finite() { pos } else { Vec3::ZERO };
    let safe_q = if q.is_finite() && q.length_squared() > 1e-12 {
        q.normalize()
    } else {
        Quat::IDENTITY
    };
    let m = Mat3::from_quat(safe_q);
    let cols = m.to_cols_array();
    // glam Mat3 is column-major: [x0, x1, x2, y0, y1, y2, z0, z1, z2]
    let rot = Matrix3::new(
        Vector3::new(cols[0], cols[3], cols[6]),
        Vector3::new(cols[1], cols[4], cols[7]),
        Vector3::new(cols[2], cols[5], cols[8]),
    );
    CFrame::new(Vector3::new(safe_pos.x, safe_pos.y, safe_pos.z), rot)
}

pub(crate) struct GltfBone {
    pub(crate) name: String,
    pub(crate) parent: Option<usize>,
}

pub(crate) struct SimpleKeyframe {
    pub(crate) time: f32,
    pub(crate) poses: HashMap<usize, CFrame>,
}

pub(crate) struct ParsedGltfAnim {
    pub(crate) name: String,
    pub(crate) bones: Vec<GltfBone>,
    pub(crate) frames: Vec<SimpleKeyframe>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GltfInterp {
    Linear,
    Step,
    CubicSpline,
}

struct Vec3Track {
    interp: GltfInterp,
    times: Vec<f32>,
    /// For Linear/Step: 1 Vec3 per key. For CubicSpline: 3 Vec3s per key (in_tan, val, out_tan).
    values: Vec<Vec3>,
}

struct QuatTrack {
    interp: GltfInterp,
    times: Vec<f32>,
    /// For Linear/Step: 1 Vec4 (x,y,z,w) per key. For CubicSpline: 3 Vec4s per key (in_tan, val, out_tan).
    values: Vec<[f32; 4]>,
}

impl Vec3Track {
    fn key_val(&self, idx: usize) -> Vec3 {
        let vi = if self.interp == GltfInterp::CubicSpline { idx * 3 + 1 } else { idx };
        self.values.get(vi).copied().unwrap_or(Vec3::ZERO)
    }

    fn eval(&self, t: f32) -> Option<Vec3> {
        let n = self.times.len();
        if n == 0 {
            return None;
        }
        if n == 1 || t <= self.times[0] {
            return Some(self.key_val(0));
        }
        if t >= self.times[n - 1] {
            return Some(self.key_val(n - 1));
        }
        let next = self.times.partition_point(|&kt| kt <= t).min(n - 1);
        let prev = next.saturating_sub(1);
        let t0 = self.times[prev];
        let t1 = self.times[next];
        let dt = t1 - t0;
        if dt <= 1e-6 || self.interp == GltfInterp::Step {
            return Some(self.key_val(prev));
        }
        let u = ((t - t0) / dt).clamp(0.0, 1.0);
        match self.interp {
            GltfInterp::Step => Some(self.key_val(prev)),
            GltfInterp::Linear => Some(self.key_val(prev).lerp(self.key_val(next), u)),
            GltfInterp::CubicSpline => {
                let v0 = self.values.get(prev * 3 + 1).copied().unwrap_or(Vec3::ZERO);
                let b0 = self.values.get(prev * 3 + 2).copied().unwrap_or(Vec3::ZERO);
                let a1 = self.values.get(next * 3).copied().unwrap_or(Vec3::ZERO);
                let v1 = self.values.get(next * 3 + 1).copied().unwrap_or(Vec3::ZERO);
                let u2 = u * u;
                let u3 = u2 * u;
                let p = (2.0 * u3 - 3.0 * u2 + 1.0) * v0
                    + dt * (u3 - 2.0 * u2 + u) * b0
                    + (-2.0 * u3 + 3.0 * u2) * v1
                    + dt * (u3 - u2) * a1;
                Some(if p.is_finite() { p } else { v0.lerp(v1, u) })
            }
        }
    }
}

fn quat_from_arr(a: [f32; 4]) -> Quat {
    let q = Quat::from_xyzw(a[0], a[1], a[2], a[3]);
    if q.is_finite() && q.length_squared() > 1e-12 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

impl QuatTrack {
    fn key_val(&self, idx: usize) -> Quat {
        let vi = if self.interp == GltfInterp::CubicSpline { idx * 3 + 1 } else { idx };
        self.values.get(vi).copied().map(quat_from_arr).unwrap_or(Quat::IDENTITY)
    }

    fn eval(&self, t: f32) -> Option<Quat> {
        let n = self.times.len();
        if n == 0 {
            return None;
        }
        if n == 1 || t <= self.times[0] {
            return Some(self.key_val(0));
        }
        if t >= self.times[n - 1] {
            return Some(self.key_val(n - 1));
        }
        let next = self.times.partition_point(|&kt| kt <= t).min(n - 1);
        let prev = next.saturating_sub(1);
        let t0 = self.times[prev];
        let t1 = self.times[next];
        let dt = t1 - t0;
        if dt <= 1e-6 || self.interp == GltfInterp::Step {
            return Some(self.key_val(prev));
        }
        let u = ((t - t0) / dt).clamp(0.0, 1.0);
        match self.interp {
            GltfInterp::Step => Some(self.key_val(prev)),
            GltfInterp::Linear => {
                let qa = self.key_val(prev);
                let mut qb = self.key_val(next);
                if qa.dot(qb) < 0.0 {
                    qb = -qb;
                }
                Some(qa.slerp(qb, u).normalize())
            }
            GltfInterp::CubicSpline => {
                let v0 = self.values.get(prev * 3 + 1).copied().unwrap_or([0.0, 0.0, 0.0, 1.0]);
                let b0 = self.values.get(prev * 3 + 2).copied().unwrap_or([0.0; 4]);
                let a1 = self.values.get(next * 3).copied().unwrap_or([0.0; 4]);
                let v1 = self.values.get(next * 3 + 1).copied().unwrap_or([0.0, 0.0, 0.0, 1.0]);
                let u2 = u * u;
                let u3 = u2 * u;
                let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
                let h10 = dt * (u3 - 2.0 * u2 + u);
                let h01 = -2.0 * u3 + 3.0 * u2;
                let h11 = dt * (u3 - u2);
                let out = [
                    h00 * v0[0] + h10 * b0[0] + h01 * v1[0] + h11 * a1[0],
                    h00 * v0[1] + h10 * b0[1] + h01 * v1[1] + h11 * a1[1],
                    h00 * v0[2] + h10 * b0[2] + h01 * v1[2] + h11 * a1[2],
                    h00 * v0[3] + h10 * b0[3] + h01 * v1[3] + h11 * a1[3],
                ];
                Some(quat_from_arr(out))
            }
        }
    }
}

fn gltf_node_rest_tr(node: &serde_json::Value) -> (Vec3, Quat) {
    if let Some(m) = node.get("matrix").and_then(|v| v.as_array()) {
        if m.len() == 16 {
            let mut arr = [0.0f32; 16];
            let mut ok = true;
            for (i, v) in m.iter().enumerate() {
                if let Some(f) = v.as_f64() {
                    arr[i] = f as f32;
                } else {
                    ok = false;
                    break;
                }
            }
            if ok {
                let mat = Mat4::from_cols_array(&arr);
                let (_, r, t) = mat.to_scale_rotation_translation();
                let t = if t.is_finite() { t } else { Vec3::ZERO };
                let r = if r.is_finite() && r.length_squared() > 1e-12 {
                    r.normalize()
                } else {
                    Quat::IDENTITY
                };
                return (t, r);
            }
        }
    }
    let t = node
        .get("translation")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() >= 3)
        .and_then(|a| Some(Vec3::new(a[0].as_f64()? as f32, a[1].as_f64()? as f32, a[2].as_f64()? as f32)))
        .filter(|v| v.is_finite())
        .unwrap_or(Vec3::ZERO);
    let q = node
        .get("rotation")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() >= 4)
        .and_then(|a| {
            Some(Quat::from_xyzw(
                a[0].as_f64()? as f32,
                a[1].as_f64()? as f32,
                a[2].as_f64()? as f32,
                a[3].as_f64()? as f32,
            ))
        })
        .filter(|q| q.is_finite() && q.length_squared() > 1e-12)
        .map(|q| q.normalize())
        .unwrap_or(Quat::IDENTITY);
    (t, q)
}

fn percent_decode_gltf(input: &str) -> String {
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

fn decode_base64_gltf(input: &str) -> Result<Vec<u8>, String> {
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

fn safe_gltf_uri_path(base_dir: &Path, uri: &str) -> Result<PathBuf, String> {
    let rel = percent_decode_gltf(uri);
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') {
        return Err(format!("Unsafe glTF buffer URI: {uri}"));
    }
    let rel_path = Path::new(&rel);
    if rel_path.is_absolute() {
        return Err(format!("Absolute glTF buffer URI rejected: {uri}"));
    }
    for comp in rel_path.components() {
        match comp {
            std::path::Component::Normal(_) | std::path::Component::CurDir => {}
            std::path::Component::ParentDir
            | std::path::Component::RootDir
            | std::path::Component::Prefix(_) => {
                return Err(format!("Path traversal in glTF buffer URI rejected: {uri}"));
            }
        }
    }
    let joined = base_dir.join(rel_path);
    if let (Ok(canon_base), Ok(canon_target)) = (base_dir.canonicalize(), joined.canonicalize()) {
        if !canon_target.starts_with(&canon_base) {
            return Err(format!("glTF buffer URI escapes parent directory: {uri}"));
        }
    }
    Ok(joined)
}

/// Pure-Rust glTF/GLB animation parser extracting all animation clips with:
/// - Exact rest-pose deltas (`rest_inv * animated_local`) for Roblox `Pose.CFrame` / `Bone.Transform`
/// - Multi-channel timestamp union + `STEP`, `LINEAR`, and `CUBICSPLINE` interpolation
/// - Float and normalized integer (`BYTE`/`UBYTE`/`SHORT`/`USHORT`) accessors
/// - Optional Mixamo/Blender -> R15/R6 remapping (`remap_rig = None` preserves raw bone names for skinned `Bone` rigs)
pub(crate) fn parse_gltf_animations(
    bytes: &[u8],
    base_dir: Option<&Path>,
    remap_rig: Option<RigKind>,
) -> Result<Vec<ParsedGltfAnim>, String> {
    let (json, bin_chunk): (serde_json::Value, Option<&[u8]>) = if bytes.len() >= 20 && &bytes[0..4] == b"glTF" {
        let mut off = 12usize;
        let mut json_slice: Option<&[u8]> = None;
        let mut bin_slice: Option<&[u8]> = None;
        while let Some(header_end) = off.checked_add(8) {
            if header_end > bytes.len() {
                break;
            }
            let chunk_len = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
            let chunk_type = &bytes[off + 4..header_end];
            off = header_end;
            let Some(chunk_end) = off.checked_add(chunk_len) else {
                break;
            };
            if chunk_end > bytes.len() {
                break;
            }
            if chunk_type == b"JSON" {
                json_slice = Some(&bytes[off..chunk_end]);
            } else if chunk_type == b"BIN\0" {
                bin_slice = Some(&bytes[off..chunk_end]);
            }
            off = chunk_end;
        }
        let js = json_slice.ok_or_else(|| "GLB missing JSON chunk".to_string())?;
        let val: serde_json::Value = serde_json::from_slice(js).map_err(|e| format!("GLB JSON: {e}"))?;
        (val, bin_slice)
    } else {
        let val: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| format!("glTF JSON: {e}"))?;
        (val, None)
    };

    // Resolve external/embedded buffers (data: base64 URIs, relative .bin files, or GLB BIN chunk).
    let mut buffers: Vec<Vec<u8>> = Vec::new();
    if let Some(arr) = json.get("buffers").and_then(|v| v.as_array()) {
        for (i, buf) in arr.iter().enumerate() {
            if let Some(uri) = buf.get("uri").and_then(|u| u.as_str()) {
                if let Some(rest) = uri.strip_prefix("data:") {
                    let b64 = rest
                        .split_once(',')
                        .map(|(_, d)| d)
                        .ok_or_else(|| "Invalid data URI in glTF buffer".to_string())?;
                    buffers.push(decode_base64_gltf(b64)?);
                } else {
                    let dir = base_dir.ok_or_else(|| format!("External glTF buffer {uri} requires a parent directory"))?;
                    let buf_path = safe_gltf_uri_path(dir, uri)?;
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

    let anims = json
        .get("animations")
        .and_then(|v| v.as_array())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| "glTF file contains no animations".to_string())?;

    let accessors = json.get("accessors").and_then(|v| v.as_array()).ok_or("glTF missing accessors")?;
    let buffer_views = json.get("bufferViews").and_then(|v| v.as_array()).ok_or("glTF missing bufferViews")?;
    let nodes = json.get("nodes").and_then(|v| v.as_array()).ok_or("glTF missing nodes")?;

    let read_f32s = |acc_idx: usize| -> Option<Vec<f32>> {
        let acc = accessors.get(acc_idx)?;
        let comp_type = acc.get("componentType")?.as_u64()?;
        let comp_bytes = match comp_type {
            5120 | 5121 => 1usize, // BYTE / UNSIGNED_BYTE
            5122 | 5123 => 2usize, // SHORT / UNSIGNED_SHORT
            5126 => 4usize,        // FLOAT
            _ => return None,
        };
        let normalized = acc.get("normalized").and_then(|v| v.as_bool()).unwrap_or(false);
        let count = acc.get("count")?.as_u64()? as usize;
        let comps = match acc.get("type")?.as_str()? {
            "SCALAR" => 1usize,
            "VEC3" => 3usize,
            "VEC4" => 4usize,
            _ => return None,
        };
        let bv_idx = acc.get("bufferView")?.as_u64()? as usize;
        let bv = buffer_views.get(bv_idx)?;
        let buf_idx = bv.get("buffer").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let bin = buffers.get(buf_idx)?;
        let bv_off = bv.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let acc_off = acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let base = bv_off.checked_add(acc_off)?;
        if base > bin.len() {
            return None;
        }
        let elem_bytes = comps.checked_mul(comp_bytes)?;
        let stride = bv
            .get("byteStride")
            .and_then(|v| v.as_u64())
            .map(|s| s as usize)
            .unwrap_or(elem_bytes)
            .max(elem_bytes);
        let max_items = bin.len().saturating_sub(base) / elem_bytes.max(1);
        let mut out = Vec::with_capacity(count.min(max_items).saturating_mul(comps));
        for i in 0..count {
            let start = i.checked_mul(stride).and_then(|o| base.checked_add(o))?;
            let end = start.checked_add(elem_bytes)?;
            if end > bin.len() {
                break;
            }
            for c in 0..comps {
                let b = c.checked_mul(comp_bytes).and_then(|o| start.checked_add(o))?;
                let val = match comp_type {
                    5126 => f32::from_le_bytes(bin.get(b..b + 4)?.try_into().ok()?),
                    5120 => {
                        let v = bin[b] as i8 as f32;
                        if normalized { (v / 127.0).max(-1.0) } else { v }
                    }
                    5121 => {
                        let v = bin[b] as f32;
                        if normalized { v / 255.0 } else { v }
                    }
                    5122 => {
                        let v = i16::from_le_bytes(bin.get(b..b + 2)?.try_into().ok()?) as f32;
                        if normalized { (v / 32767.0).max(-1.0) } else { v }
                    }
                    5123 => {
                        let v = u16::from_le_bytes(bin.get(b..b + 2)?.try_into().ok()?) as f32;
                        if normalized { v / 65535.0 } else { v }
                    }
                    _ => return None,
                };
                out.push(val);
            }
        }
        Some(out)
    };

    // Build parent map & rest local transforms across glTF nodes to preserve bone hierarchy
    // and compute exact Roblox rest-pose deltas (rest_inv * animated_local).
    let mut node_parent: Vec<Option<usize>> = vec![None; nodes.len()];
    let mut node_rest: Vec<(Vec3, Quat)> = Vec::with_capacity(nodes.len());
    for (pi, node) in nodes.iter().enumerate() {
        node_rest.push(gltf_node_rest_tr(node));
        if let Some(kids) = node.get("children").and_then(|c| c.as_array()) {
            for k in kids {
                if let Some(ci) = k.as_u64().map(|v| v as usize) {
                    if ci < node_parent.len() && ci != pi && node_parent[ci].is_none() {
                        node_parent[ci] = Some(pi);
                    }
                }
            }
        }
    }

    let node_bone_name = |node_idx: usize| -> String {
        let raw_bone = nodes
            .get(node_idx)
            .and_then(|n| n.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if let Some(rig) = remap_rig {
            if let Some(mapped) = remap_bone_name(raw_bone, rig) {
                return mapped.to_string();
            }
        }
        if raw_bone.is_empty() {
            format!("Bone_{node_idx}")
        } else {
            raw_bone.to_string()
        }
    };

    let mut parsed_clips = Vec::new();
    for (anim_idx, anim) in anims.iter().enumerate() {
        let anim_name = anim
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                if anims.len() == 1 {
                    "ImportedAnimation".to_string()
                } else {
                    format!("Animation_{}", anim_idx + 1)
                }
            });

        let Some(samplers) = anim.get("samplers").and_then(|v| v.as_array()) else { continue };
        let Some(channels) = anim.get("channels").and_then(|v| v.as_array()) else { continue };

        let mut bone_name_to_raw: HashMap<String, usize> = HashMap::new();
        let mut raw_bones: Vec<(String, usize)> = Vec::new(); // (bone_name, glTF node_idx)
        let mut trans_tracks: HashMap<usize, Vec3Track> = HashMap::new();
        let mut rot_tracks: HashMap<usize, QuatTrack> = HashMap::new();
        let mut time_buckets: std::collections::BTreeMap<i64, f32> = std::collections::BTreeMap::new();

        for ch in channels {
            let Some(sampler_idx) = ch.get("sampler").and_then(|v| v.as_u64()).map(|v| v as usize) else { continue };
            let Some(target) = ch.get("target") else { continue };
            let Some(node_idx) = target.get("node").and_then(|v| v.as_u64()).map(|v| v as usize) else { continue };
            if node_idx >= nodes.len() {
                continue;
            }
            let Some(path) = target.get("path").and_then(|v| v.as_str()) else { continue };
            if path != "translation" && path != "rotation" {
                continue;
            }
            let Some(sampler) = samplers.get(sampler_idx) else { continue };
            let interp = match sampler.get("interpolation").and_then(|v| v.as_str()) {
                Some("STEP") => GltfInterp::Step,
                Some("CUBICSPLINE") => GltfInterp::CubicSpline,
                _ => GltfInterp::Linear,
            };
            let Some(in_idx) = sampler.get("input").and_then(|v| v.as_u64()).map(|v| v as usize) else { continue };
            let Some(out_idx) = sampler.get("output").and_then(|v| v.as_u64()).map(|v| v as usize) else { continue };
            let (Some(times), Some(vals)) = (read_f32s(in_idx), read_f32s(out_idx)) else { continue };
            if times.is_empty() {
                continue;
            }

            let bone_name = node_bone_name(node_idx);
            let raw_bone_idx = *bone_name_to_raw.entry(bone_name.clone()).or_insert_with(|| {
                let idx = raw_bones.len();
                raw_bones.push((bone_name.clone(), node_idx));
                idx
            });

            let tuple_mult = if interp == GltfInterp::CubicSpline { 3usize } else { 1usize };
            if path == "translation" {
                let mut track_times = Vec::with_capacity(times.len());
                let mut track_vals = Vec::with_capacity(times.len() * tuple_mult);
                for (i, &t) in times.iter().enumerate() {
                    if !t.is_finite() || t < 0.0 {
                        continue;
                    }
                    let base = i.saturating_mul(tuple_mult).saturating_mul(3);
                    let needed = tuple_mult * 3;
                    if base.checked_add(needed).is_none_or(|end| end > vals.len()) {
                        break;
                    }
                    time_buckets.entry((t * 1000.0).round() as i64).or_insert(t);
                    track_times.push(t);
                    for k in 0..tuple_mult {
                        let o = base + k * 3;
                        track_vals.push(Vec3::new(vals[o], vals[o + 1], vals[o + 2]));
                    }
                }
                if !track_times.is_empty() {
                    trans_tracks.insert(
                        raw_bone_idx,
                        Vec3Track { interp, times: track_times, values: track_vals },
                    );
                }
            } else if path == "rotation" {
                let mut track_times = Vec::with_capacity(times.len());
                let mut track_vals = Vec::with_capacity(times.len() * tuple_mult);
                for (i, &t) in times.iter().enumerate() {
                    if !t.is_finite() || t < 0.0 {
                        continue;
                    }
                    let base = i.saturating_mul(tuple_mult).saturating_mul(4);
                    let needed = tuple_mult * 4;
                    if base.checked_add(needed).is_none_or(|end| end > vals.len()) {
                        break;
                    }
                    time_buckets.entry((t * 1000.0).round() as i64).or_insert(t);
                    track_times.push(t);
                    for k in 0..tuple_mult {
                        let o = base + k * 4;
                        track_vals.push([vals[o], vals[o + 1], vals[o + 2], vals[o + 3]]);
                    }
                }
                if !track_times.is_empty() {
                    rot_tracks.insert(
                        raw_bone_idx,
                        QuatTrack { interp, times: track_times, values: track_vals },
                    );
                }
            }
        }

        if time_buckets.is_empty() || raw_bones.is_empty() {
            continue;
        }

        // Resolve nearest animated ancestor for each animated bone.
        let mut raw_parent: Vec<Option<usize>> = vec![None; raw_bones.len()];
        for (bi, (bname, node_idx)) in raw_bones.iter().enumerate() {
            let mut cur = node_parent.get(*node_idx).copied().flatten();
            let mut steps = 0usize;
            while let Some(p_node) = cur {
                if steps >= nodes.len() {
                    break;
                }
                steps += 1;
                let p_name = node_bone_name(p_node);
                if &p_name != bname {
                    if let Some(&p_bi) = bone_name_to_raw.get(&p_name) {
                        raw_parent[bi] = Some(p_bi);
                        break;
                    }
                }
                cur = node_parent.get(p_node).copied().flatten();
            }
        }

        // Topologically order bones (parents before children) with cycle protection.
        let mut state: Vec<u8> = vec![0; raw_bones.len()];
        let mut order: Vec<usize> = Vec::with_capacity(raw_bones.len());
        fn topo_visit(
            bi: usize,
            raw_parent: &[Option<usize>],
            state: &mut [u8],
            order: &mut Vec<usize>,
        ) {
            if state[bi] != 0 {
                return;
            }
            state[bi] = 1;
            if let Some(pi) = raw_parent[bi] {
                if state[pi] == 0 {
                    topo_visit(pi, raw_parent, state, order);
                }
            }
            state[bi] = 2;
            order.push(bi);
        }
        for bi in 0..raw_bones.len() {
            topo_visit(bi, &raw_parent, &mut state, &mut order);
        }

        let mut old_to_new: Vec<usize> = vec![0; raw_bones.len()];
        for (new_idx, &old_idx) in order.iter().enumerate() {
            old_to_new[old_idx] = new_idx;
        }
        let bones: Vec<GltfBone> = order
            .iter()
            .map(|&old_idx| {
                let parent = raw_parent[old_idx]
                    .map(|p| old_to_new[p])
                    .filter(|&p_new| p_new < old_to_new[old_idx]);
                GltfBone {
                    name: raw_bones[old_idx].0.clone(),
                    parent,
                }
            })
            .collect();

        // Sample every animated bone at the union of all keyframe timestamps, converting
        // absolute glTF local TRS into Roblox rest-pose deltas: delta = rest_inv * anim.
        let mut frames = Vec::with_capacity(time_buckets.len());
        for (_, t) in time_buckets {
            let mut poses = HashMap::with_capacity(raw_bones.len());
            for (old_bi, &(_, node_idx)) in raw_bones.iter().enumerate() {
                let (t_rest, q_rest) = node_rest.get(node_idx).copied().unwrap_or((Vec3::ZERO, Quat::IDENTITY));
                let t_anim = trans_tracks
                    .get(&old_bi)
                    .and_then(|tr| tr.eval(t))
                    .unwrap_or(t_rest);
                let q_anim = rot_tracks
                    .get(&old_bi)
                    .and_then(|tr| tr.eval(t))
                    .unwrap_or(q_rest);
                let inv_rest_q = q_rest.conjugate();
                let delta_pos = inv_rest_q * (t_anim - t_rest);
                let delta_rot = (inv_rest_q * q_anim).normalize();
                poses.insert(old_to_new[old_bi], cframe_from_pos_quat(delta_pos, delta_rot));
            }
            frames.push(SimpleKeyframe { time: t, poses });
        }

        parsed_clips.push(ParsedGltfAnim {
            name: anim_name,
            bones,
            frames,
        });
    }

    if parsed_clips.is_empty() {
        return Err("No keyframe tracks found in glTF animation".to_string());
    }
    Ok(parsed_clips)
}

// ---------------------------------------------------------------------------
// Phase 3: PBR Roughness/Metalness Channel Splitter (glTF G=Rough, B=Metal)
// ---------------------------------------------------------------------------

/// Splits a glTF `metallicRoughnessTexture` (G = roughness, B = metalness) into
/// separate 1-channel grayscale PNG buffers for Roblox `SurfaceAppearance.RoughnessMap`
/// and `SurfaceAppearance.MetalnessMap`.
pub fn split_gltf_metallic_roughness(bytes: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    split_gltf_metallic_roughness_with_factors(bytes, 1.0, 1.0)
}

/// Splits a glTF `metallicRoughnessTexture` (G = roughness, B = metalness) into
/// separate 1-channel `GrayImage` PNG buffers, scaling by `metallic_factor` and
/// `roughness_factor` per the glTF 2.0 PBR specification.
pub fn split_gltf_metallic_roughness_with_factors(
    bytes: &[u8],
    metallic_factor: f32,
    roughness_factor: f32,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let mf = if metallic_factor.is_finite() {
        metallic_factor.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let rf = if roughness_factor.is_finite() {
        roughness_factor.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut rough = image::GrayImage::new(w, h);
    let mut metal = image::GrayImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels() {
        let g = ((px[1] as f32) * rf).round().clamp(0.0, 255.0) as u8;
        let b = ((px[2] as f32) * mf).round().clamp(0.0, 255.0) as u8;
        rough.put_pixel(x, y, image::Luma([g]));
        metal.put_pixel(x, y, image::Luma([b]));
    }
    let mut rough_png = Vec::new();
    let mut metal_png = Vec::new();
    image::DynamicImage::ImageLuma8(rough)
        .write_to(&mut std::io::Cursor::new(&mut rough_png), image::ImageFormat::Png)
        .ok()?;
    image::DynamicImage::ImageLuma8(metal)
        .write_to(&mut std::io::Cursor::new(&mut metal_png), image::ImageFormat::Png)
        .ok()?;
    Some((rough_png, metal_png))
}

/// Ensures image bytes (including WebP / BMP / TGA) are stored as PNG if needed
/// so Roblox's texture pipeline decodes every format reliably. Inspects actual
/// PNG/JPEG magic bytes rather than trusting the file extension.
pub fn normalize_image_bytes(path: &Path, bytes: Vec<u8>) -> Result<((u32, u32), Vec<u8>), String> {
    let img = image::load_from_memory(&bytes)
        .map_err(|e| format!("Could not decode image {}: {e}", path.display()))?;
    let dims = (img.width(), img.height());
    let is_png = bytes.starts_with(b"\x89PNG\r\n\x1a\n");
    let is_jpeg = bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF;
    if is_png || is_jpeg {
        return Ok((dims, bytes));
    }
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| format!("PNG conversion failed: {e}"))?;
    Ok((dims, png))
}

/// Validates that `bytes` has a supported audio container header (WAV/OGG/FLAC/MP3)
/// and can be decoded by `rodio`.
pub fn validate_audio_bytes(bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() {
        return Err("Audio file is empty".into());
    }
    let known_header = (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE")
        || bytes.starts_with(b"OggS")
        || bytes.starts_with(b"fLaC")
        || bytes.starts_with(b"ID3")
        || (bytes.len() >= 2 && bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0);
    let dec = rodio::Decoder::builder()
        .with_data(std::io::Cursor::new(bytes.to_vec()))
        .with_byte_len(bytes.len() as u64)
        .build();
    match dec {
        Ok(_) => Ok(()),
        Err(e) if !known_header => Err(format!(
            "Unrecognised or unsupported audio format (expected MP3, OGG, WAV, or FLAC): {e}"
        )),
        Err(e) => Err(format!("Could not decode audio data: {e}")),
    }
}

// ---------------------------------------------------------------------------
// Editor Methods (Dialogs, Importers, 3D Import Settings Modal)
// ---------------------------------------------------------------------------

impl Editor {
    pub fn import_animation_dialog(&mut self) {
        let d = Request::new()
            .set_title("Import Animation")
            .add_filter("Animations", &["fbx", "glb", "gltf", "rbxm", "rbxmx"]);
        self.dialogs.start(Purpose::ImportAnimation, d, Kind::PickFile);
    }

    pub fn import_image_dialog(&mut self) {
        let d = Request::new()
            .set_title("Import Image / Decal")
            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "tga"]);
        self.dialogs.start(Purpose::ImportImage, d, Kind::PickFile);
    }

    pub fn import_audio_dialog(&mut self) {
        let d = Request::new()
            .set_title("Import Audio")
            .add_filter("Audio", &["mp3", "ogg", "wav", "flac"]);
        self.dialogs.start(Purpose::ImportAudio, d, Kind::PickFile);
    }

    pub fn import_script_dialog(&mut self) {
        let d = Request::new()
            .set_title("Import Script")
            .add_filter("Luau Scripts", &["luau", "lua", "txt"]);
        self.dialogs.start(Purpose::ImportScript, d, Kind::PickFile);
    }

    /// Phase 1: Imports an animation file (FBX / glTF / GLB / RBXM / RBXMX) into
    /// Roblox `KeyframeSequence`(s) inside the selected rig's `AnimSaves` or `ReplicatedStorage`,
    /// preserving raw bone names for skinned `Bone` rigs (e.g., Granny GLB) and remapping for R15/R6.
    pub fn import_animation_file(&mut self, path: PathBuf) {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                self.error(format!("Could not read {}: {e}", path.display()));
                return;
            }
        };
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        // Target parent: walk up from selection to find an enclosing rig Model; else ReplicatedStorage.
        let root = self.game.doc.dom.root_ref();
        let selected_rig = self.game.doc.selection.first().copied().and_then(|start| {
            let mut cur = start;
            while cur.is_some() {
                if crate::studio_panels::anim_editor::is_rig_model_ref(&self.game.doc, cur) {
                    return Some(cur);
                }
                cur = self.game.doc.dom.get_by_ref(cur).map(|i| i.parent()).unwrap_or(Ref::none());
            }
            // Fallback to a directly selected Model even without joints yet.
            self.game
                .doc
                .dom
                .get_by_ref(start)
                .filter(|i| i.class == "Model")
                .map(|_| start)
        });
        let parent = if let Some(rig_ref) = selected_rig {
            if let Some(existing) = self.game.doc.find_child(rig_ref, "AnimSaves") {
                existing
            } else {
                self.game.doc.insert(rig_ref, InstanceBuilder::new("Folder").with_name("AnimSaves"))
            }
        } else {
            self.game
                .doc
                .find_child(root, "ReplicatedStorage")
                .unwrap_or_else(|| self.game.doc.default_parent())
        };

        if matches!(ext.as_str(), "rbxm" | "rbxmx") {
            let refs = self.game.doc.paste(&bytes, parent, "Import Animation");
            if refs.is_empty() {
                self.error(format!("Could not decode animation model {}", path.display()));
            } else {
                self.explorer.expanded.insert(parent);
                self.select(refs.clone());
                let clip_r = refs.iter().find_map(|&r| {
                    self.game.doc.dom.descendants_of(r).find_map(|d| {
                        matches!(d.class.as_str(), "KeyframeSequence" | "CurveAnimation")
                            .then_some(d.referent())
                    })
                });
                if let Some(cr) = clip_r {
                    self.select_imported_clip(cr);
                }
                self.info(format!("Imported animation from {}", path.display()));
            }
            return;
        }

        // Detect whether the target rig is a skinned Bone rig (preserve raw bone names)
        // vs a standard R15/R6 Motor6D rig (remap Mixamo/Blender names).
        let remap_rig: Option<RigKind> = if let Some(rig_ref) = selected_rig {
            let has_motor = self.game.doc.dom.descendants_of(rig_ref).any(|d| {
                matches!(d.class.as_str(), "Motor6D" | "AnimationConstraint")
            });
            let has_bone = self.game.doc.dom.descendants_of(rig_ref).any(|d| d.class == "Bone");
            if has_bone && !has_motor {
                None
            } else if self.game.doc.find_named(rig_ref, "UpperTorso").is_some() {
                Some(RigKind::R15)
            } else if self.game.doc.find_named(rig_ref, "Torso").is_some() {
                Some(RigKind::R6)
            } else {
                Some(self.import_3d_settings.target_rig)
            }
        } else {
            Some(self.import_3d_settings.target_rig)
        };
        let r15 = remap_rig != Some(RigKind::R6);
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("ImportedAnimation")
            .to_string();

        if ext == "fbx" || rustudio_core::fbx::is_fbx(&bytes) {
            let fbx_res = rustudio_core::fbx_anim::read(&bytes, r15).and_then(|clip| {
                if clip.bones.is_empty() && r15 {
                    rustudio_core::fbx_anim::read(&bytes, false).or(Ok(clip))
                } else {
                    Ok(clip)
                }
            });
            match fbx_res {
                Ok(clip) => {
                    let kfs = self.game.doc.insert(
                        parent,
                        InstanceBuilder::new("KeyframeSequence")
                            .with_name(if clip.name.is_empty() { stem } else { clip.name.clone() })
                            .with_property("Loop", true)
                            .with_property("Priority", Variant::Enum(Enum::from_u32(2))),
                    );
                    for (fi, &time) in clip.times.iter().enumerate() {
                        let kf_ref = self.game.doc.insert(
                            kfs,
                            InstanceBuilder::new("Keyframe")
                                .with_name(if fi + 1 == clip.times.len() { "End" } else { "Keyframe" })
                                .with_property("Time", time as f32),
                        );
                        let mut made_poses: Vec<Ref> = Vec::with_capacity(clip.bones.len());
                        for bone in &clip.bones {
                            let parent_ref = bone
                                .parent
                                .and_then(|pi| made_poses.get(pi).copied())
                                .unwrap_or(kf_ref);
                            let mapped = remap_rig
                                .and_then(|rk| remap_bone_name(&bone.name, rk))
                                .unwrap_or(&bone.name);
                            let cf = bone.poses.get(fi).map_or_else(
                                || CFrame::new(Vector3::new(0.0, 0.0, 0.0), Matrix3::identity()),
                                |xf| {
                                    let pos = xf.pos.as_vec3();
                                    let rot = xf.rot.as_mat3();
                                    let safe_pos = if pos.is_finite() { pos } else { Vec3::ZERO };
                                    let safe_rot = if rot.is_finite() { rot } else { Mat3::IDENTITY };
                                    rustudio_core::math::Xform {
                                        pos: safe_pos,
                                        rot: safe_rot,
                                    }
                                    .to_cframe()
                                },
                            );
                            let pose_ref = self.game.doc.insert(
                                parent_ref,
                                InstanceBuilder::new("Pose")
                                    .with_name(mapped)
                                    .with_property("CFrame", cf)
                                    .with_property("Weight", 1.0f32),
                            );
                            made_poses.push(pose_ref);
                        }
                    }
                    self.explorer.expanded.insert(parent);
                    self.explorer.expanded.insert(kfs);
                    self.select(vec![kfs]);
                    self.select_imported_clip(kfs);
                    self.info(format!(
                        "Imported FBX animation ({} keyframes) from {}",
                        clip.times.len(),
                        path.display()
                    ));
                }
                Err(e) => self.error(format!("Could not import FBX animation {}: {e}", path.display())),
            }
            return;
        }

        if matches!(ext.as_str(), "glb" | "gltf") {
            match parse_gltf_animations(&bytes, path.parent(), remap_rig) {
                Ok(clips) => {
                    let mut created_kfs = Vec::with_capacity(clips.len());
                    let mut total_kfs = 0usize;
                    for clip in clips {
                        total_kfs += clip.frames.len();
                        let clip_name = if clip.name.is_empty() { stem.clone() } else { clip.name };
                        let kfs = self.game.doc.insert(
                            parent,
                            InstanceBuilder::new("KeyframeSequence")
                                .with_name(clip_name)
                                .with_property("Loop", true)
                                .with_property("Priority", Variant::Enum(Enum::from_u32(2))),
                        );
                        let has_root_bone = clip
                            .bones
                            .iter()
                            .any(|b| b.parent.is_none() && b.name == "HumanoidRootPart");
                        let wrap_with_hrp = remap_rig.is_some() && !has_root_bone;
                        for (fi, kf) in clip.frames.iter().enumerate() {
                            let kf_ref = self.game.doc.insert(
                                kfs,
                                InstanceBuilder::new("Keyframe")
                                    .with_name(if fi + 1 == clip.frames.len() { "End" } else { "Keyframe" })
                                    .with_property("Time", kf.time),
                            );
                            let default_parent = if wrap_with_hrp {
                                self.game.doc.insert(
                                    kf_ref,
                                    InstanceBuilder::new("Pose")
                                        .with_name("HumanoidRootPart")
                                        .with_property("Weight", 0.0f32),
                                )
                            } else {
                                kf_ref
                            };
                            let mut made_poses: Vec<Ref> = Vec::with_capacity(clip.bones.len());
                            for (bi, bone) in clip.bones.iter().enumerate() {
                                let parent_ref = bone
                                    .parent
                                    .and_then(|pi| made_poses.get(pi).copied())
                                    .unwrap_or(default_parent);
                                let cf = kf.poses.get(&bi).copied().unwrap_or_else(|| {
                                    CFrame::new(Vector3::new(0.0, 0.0, 0.0), Matrix3::identity())
                                });
                                let pose_ref = self.game.doc.insert(
                                    parent_ref,
                                    InstanceBuilder::new("Pose")
                                        .with_name(bone.name.clone())
                                        .with_property("CFrame", cf)
                                        .with_property("Weight", 1.0f32),
                                );
                                made_poses.push(pose_ref);
                            }
                        }
                        self.explorer.expanded.insert(kfs);
                        created_kfs.push(kfs);
                    }
                    self.explorer.expanded.insert(parent);
                    if let Some(&first_kfs) = created_kfs.first() {
                        self.select(created_kfs.clone());
                        self.select_imported_clip(first_kfs);
                    }
                    self.info(format!(
                        "Imported {} glTF animation(s) ({total_kfs} keyframes) from {}",
                        created_kfs.len(),
                        path.display()
                    ));
                }
                Err(e) => self.error(format!("Could not import glTF animation {}: {e}", path.display())),
            }
            return;
        }

        self.error(format!("Unsupported animation format: {}", path.display()));
    }

    /// Phase 2A: Imports a local image (PNG/JPG/WEBP/BMP/TGA) as an `ImageLabel`
    /// (if a GUI container is selected), a `Decal` on a selected `BasePart`, or
    /// a new sized `Part` + `Decal` in front of the camera.
    pub fn import_image_file(&mut self, path: PathBuf) {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                self.error(format!("Could not read {}: {e}", path.display()));
                return;
            }
        };
        let ((w, h), normalized) = match normalize_image_bytes(&path, bytes) {
            Ok(v) => v,
            Err(e) => {
                self.error(e);
                return;
            }
        };
        let seq = next_seq();
        let tex_id = format!("rbxtemp://rustudio/import/image/{seq}");
        rustudio_core::assets::register_generated(&tex_id, normalized);
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("ImportedImage")
            .to_string();

        let sel = self.game.doc.selection.first().copied();
        let sel_class = sel
            .and_then(|r| self.game.doc.dom.get_by_ref(r))
            .map(|i| i.class.as_str())
            .unwrap_or("");

        if matches!(
            sel_class,
            "ScreenGui" | "SurfaceGui" | "BillboardGui" | "Frame" | "ScrollingFrame" | "CanvasGroup"
        ) {
            let parent = sel.unwrap();
            let r = self.game.doc.insert(
                parent,
                InstanceBuilder::new("ImageLabel")
                    .with_name(stem)
                    .with_property("Image", Variant::ContentId(tex_id.clone().into()))
                    .with_property("ImageContent", Variant::Content(Content::from_uri(tex_id)))
                    .with_property("Size", Variant::UDim2(UDim2::new(
                        rbx_dom_weak::types::UDim::new(0.0, w.min(512) as i32),
                        rbx_dom_weak::types::UDim::new(0.0, h.min(512) as i32),
                    ))),
            );
            self.explorer.expanded.insert(parent);
            self.select(vec![r]);
            self.info(format!("Imported image ({w}×{h}) as ImageLabel from {}", path.display()));
            return;
        }

        if let Some(part_ref) = sel.filter(|_| rustudio_core::doc::is_a(sel_class, "BasePart")) {
            let r = self.game.doc.insert(
                part_ref,
                InstanceBuilder::new("Decal")
                    .with_name(stem)
                    .with_property("Texture", Variant::ContentId(tex_id.clone().into()))
                    .with_property("TextureContent", Variant::Content(Content::from_uri(tex_id))),
            );
            self.explorer.expanded.insert(part_ref);
            self.select(vec![r]);
            self.info(format!("Applied image ({w}×{h}) as Decal from {}", path.display()));
            return;
        }

        let aspect = (w.max(1) as f32) / (h.max(1) as f32);
        let part_h = 6.0f32;
        let part_w = (part_h * aspect).clamp(1.0, 24.0);
        let pos = self.game.cam.pos + self.game.cam.forward() * 14.0;
        let pos = Vec3::new(pos.x, pos.y.max(part_h * 0.5 + 0.5), pos.z);
        let parent = self.game.doc.default_parent();
        let part = self.game.doc.insert(
            parent,
            InstanceBuilder::new("Part")
                .with_name(stem.clone())
                .with_property("Size", Vector3::new(part_w, part_h, 0.2))
                .with_property("CFrame", CFrame::new(Vector3::new(pos.x, pos.y, pos.z), Matrix3::identity()))
                .with_property("Anchored", true),
        );
        let _ = self.game.doc.insert(
            part,
            InstanceBuilder::new("Decal")
                .with_name(stem)
                .with_property("Texture", Variant::ContentId(tex_id.clone().into()))
                .with_property("TextureContent", Variant::Content(Content::from_uri(tex_id))),
        );
        self.explorer.expanded.insert(parent);
        self.explorer.expanded.insert(part);
        self.select(vec![part]);
        self.info(format!("Imported image ({w}×{h}) from {}", path.display()));
    }

    /// Phase 2B: Imports a local audio file (MP3/OGG/WAV/FLAC) as a `Sound` instance.
    pub fn import_audio_file(&mut self, path: PathBuf) {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                self.error(format!("Could not read {}: {e}", path.display()));
                return;
            }
        };
        if let Err(e) = validate_audio_bytes(&bytes) {
            self.error(format!("Invalid audio file {}: {e}", path.display()));
            return;
        }
        let seq = next_seq();
        let sound_id = format!("rbxtemp://rustudio/import/audio/{seq}");
        rustudio_core::assets::register_generated(&sound_id, bytes);
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("ImportedSound")
            .to_string();
        let root = self.game.doc.dom.root_ref();
        let parent = self
            .game
            .doc
            .selection
            .first()
            .copied()
            .filter(|&r| self.game.doc.exists(r) && r != root)
            .or_else(|| self.game.doc.find_child(root, "SoundService"))
            .unwrap_or_else(|| self.game.doc.default_parent());
        let r = self.game.doc.insert(
            parent,
            InstanceBuilder::new("Sound")
                .with_name(stem)
                .with_property("SoundId", Variant::ContentId(sound_id.clone().into()))
                .with_property("AudioContent", Variant::Content(Content::from_uri(sound_id)))
                .with_property("Volume", 0.5f32),
        );
        self.explorer.expanded.insert(parent);
        self.select(vec![r]);
        self.info(format!("Imported audio from {}", path.display()));
    }

    /// Phase 2C: Imports a local `.lua` / `.luau` / `.txt` file as a `Script`,
    /// `LocalScript` (`.client.luau`), or `ModuleScript` (`.module.luau`).
    pub fn import_script_file(&mut self, path: PathBuf) {
        let source = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                self.error(format!("Could not read {}: {e}", path.display()));
                return;
            }
        };
        let fname = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("ImportedScript.luau");
        let lower = fname.to_ascii_lowercase();
        let (class, default_service, strip_suffix) = if lower.ends_with(".client.luau") || lower.ends_with(".client.lua") {
            ("LocalScript", "StarterPlayer", ".client")
        } else if lower.ends_with(".module.luau") || lower.ends_with(".module.lua") {
            ("ModuleScript", "ReplicatedStorage", ".module")
        } else {
            ("Script", "ServerScriptService", ".server")
        };
        let mut name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("ImportedScript")
            .to_string();
        if let Some(stripped) = name.strip_suffix(strip_suffix) {
            if !stripped.is_empty() {
                name = stripped.to_string();
            }
        }
        let root = self.game.doc.dom.root_ref();
        let parent = self
            .game
            .doc
            .selection
            .first()
            .copied()
            .filter(|&r| self.game.doc.exists(r) && r != root)
            .or_else(|| self.game.doc.find_child(root, default_service))
            .unwrap_or_else(|| self.game.doc.default_parent());
        let r = self.game.doc.insert(
            parent,
            InstanceBuilder::new(class)
                .with_name(name)
                .with_property("Source", source),
        );
        self.explorer.expanded.insert(parent);
        self.select(vec![r]);
        self.info(format!("Imported {class} from {}", path.display()));
    }

    /// Phase 3: Mobile-clamped 3D Import Settings modal (scale, anchored, PBR SurfaceAppearance, placement).
    pub fn import_3d_settings_modal(&mut self, ctx: &egui::Context) {
        let Some(path) = self.import_3d_settings.pending_path.clone() else {
            return;
        };
        let mut confirm = false;
        let mut cancel = false;
        let screen = ctx.content_rect();
        let max_w = (screen.width() - 32.0).clamp(260.0, 440.0);
        let max_h = (screen.height() - 110.0).max(160.0);

        egui::Modal::new(egui::Id::new("import_3d_settings_modal")).show(ctx, |ui| {
            ui.set_max_width(max_w);
            egui::ScrollArea::vertical()
                .id_salt("import_3d_settings_scroll")
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.label(RichText::new("Import 3D Settings").strong().size(15.0));
                    ui.add_space(4.0);
                    let fname = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    ui.label(RichText::new(fname).color(rustudio_engine::theme::TEXT_DIM));
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label("Scale:");
                        ui.add(
                            egui::DragValue::new(&mut self.import_3d_settings.scale)
                                .speed(0.05)
                                .range(0.001..=100.0)
                                .suffix("×"),
                        );
                        if ui.small_button("1×").clicked() {
                            self.import_3d_settings.scale = 1.0;
                        }
                        if ui.small_button("0.01×").on_hover_text("cm → studs").clicked() {
                            self.import_3d_settings.scale = 0.01;
                        }
                        if ui.small_button("3.57×").on_hover_text("meters → studs").clicked() {
                            self.import_3d_settings.scale = 3.5714;
                        }
                    });
                    ui.add_space(4.0);
                    ui.checkbox(&mut self.import_3d_settings.anchored, "Anchored");
                    ui.checkbox(
                        &mut self.import_3d_settings.import_pbr,
                        "Import PBR Materials (SurfaceAppearance)",
                    );
                    ui.checkbox(
                        &mut self.import_3d_settings.insert_at_camera,
                        "Place in front of camera",
                    );
                });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Import").clicked() {
                    confirm = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });

        if confirm {
            self.import_3d_settings.pending_path = None;
            self.import_3d_file(path);
        } else if cancel {
            self.import_3d_settings.pending_path = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remaps_mixamo_and_blender_bones_to_r15_and_r6() {
        assert_eq!(remap_bone_name("mixamorig:Hips", RigKind::R15), Some("LowerTorso"));
        assert_eq!(remap_bone_name("mixamorig:LeftArm", RigKind::R15), Some("LeftUpperArm"));
        assert_eq!(remap_bone_name("mixamorig:RightForeArm", RigKind::R15), Some("RightLowerArm"));
        assert_eq!(remap_bone_name("DEF-thigh.L", RigKind::R15), Some("LeftUpperLeg"));
        assert_eq!(remap_bone_name("upper_arm.R", RigKind::R6), Some("Right Arm"));
        assert_eq!(remap_bone_name("mixamorig:Hips", RigKind::R6), Some("Torso"));
    }

    #[test]
    fn normalize_image_bytes_checks_magic_not_extension() {
        let mut img = image::RgbaImage::new(2, 2);
        for p in img.pixels_mut() {
            *p = image::Rgba([10, 20, 30, 255]);
        }
        let mut webp = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut webp), image::ImageFormat::WebP)
            .unwrap();
        // WebP bytes misnamed as .png must be converted to real PNG.
        let ((w, h), out) = normalize_image_bytes(Path::new("fake.png"), webp).unwrap();
        assert_eq!((w, h), (2, 2));
        assert!(out.starts_with(b"\x89PNG\r\n\x1a\n"));

        // Real PNG bytes with an unknown extension pass through untouched.
        let (_, passthrough) = normalize_image_bytes(Path::new("blob.bin"), out.clone()).unwrap();
        assert_eq!(passthrough, out);
    }

    #[test]
    fn split_metallic_roughness_emits_luma8_with_factors() {
        let mut img = image::RgbaImage::new(2, 1);
        img.put_pixel(0, 0, image::Rgba([0, 200, 100, 255]));
        img.put_pixel(1, 0, image::Rgba([0, 100, 200, 255]));
        let mut mr_png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut mr_png), image::ImageFormat::Png)
            .unwrap();

        let (rough_png, metal_png) =
            split_gltf_metallic_roughness_with_factors(&mr_png, 0.5, 0.25).unwrap();
        let rough = image::load_from_memory(&rough_png).unwrap();
        let metal = image::load_from_memory(&metal_png).unwrap();
        assert_eq!(rough.color(), image::ColorType::L8);
        assert_eq!(metal.color(), image::ColorType::L8);
        assert_eq!(rough.to_luma8().get_pixel(0, 0)[0], 50);
        assert_eq!(metal.to_luma8().get_pixel(1, 0)[0], 100);
    }


    fn build_test_glb(json_val: &serde_json::Value, bin: &[u8]) -> Vec<u8> {
        let mut json_bytes = serde_json::to_vec(json_val).unwrap();
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let mut bin_bytes = bin.to_vec();
        while bin_bytes.len() % 4 != 0 {
            bin_bytes.push(0);
        }
        let total_len = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
        let mut out = Vec::with_capacity(total_len);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total_len as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin_bytes);
        out
    }

    #[test]
    fn gltf_skinned_bone_anim_rest_delta_multichannel_union_and_cubicspline() {
        // Build binary buffer:
        // 0: times_trans = [0.0, 1.0] (2 floats = 8 bytes)
        // 1: vals_trans (CUBICSPLINE, 2 keys * 3 vec3s = 18 floats = 72 bytes):
        //    key0: in=(0,0,0), val=(1,2,3) [rest], out=(0,0,0)
        //    key1: in=(0,0,0), val=(1,4,3) [+2 on Y], out=(0,0,0)
        // 2: times_rot = [0.0, 0.5, 1.0] (3 floats = 12 bytes)
        // 3: vals_rot (LINEAR, normalized SHORT 5122, 3 * 4 i16 = 24 bytes):
        //    rest rot is +90° about Y; anim rotates from +90° to +180° (delta = +90° Y at t=1.0, +45° at t=0.5)
        let mut bin = Vec::new();
        let push_f32s = |bin: &mut Vec<u8>, xs: &[f32]| -> (usize, usize) {
            let off = bin.len();
            for &x in xs {
                bin.extend_from_slice(&x.to_le_bytes());
            }
            (off, bin.len() - off)
        };
        let (off_tt, len_tt) = push_f32s(&mut bin, &[0.0, 1.0]);
        let (off_vt, len_vt) = push_f32s(
            &mut bin,
            &[
                0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 0.0, 0.0, 0.0, // key 0 (in, val, out)
                0.0, 0.0, 0.0, 1.0, 4.0, 3.0, 0.0, 0.0, 0.0, // key 1 (in, val, out)
            ],
        );
        let (off_tr, len_tr) = push_f32s(&mut bin, &[0.0, 0.5, 1.0]);
        let q0 = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let q1 = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_4);
        let q2 = Quat::from_rotation_y(std::f32::consts::PI);
        let off_vr = bin.len();
        for q in [q0, q1, q2] {
            for c in [q.x, q.y, q.z, q.w] {
                let s = (c * 32767.0).round().clamp(-32767.0, 32767.0) as i16;
                bin.extend_from_slice(&s.to_le_bytes());
            }
        }
        let len_vr = bin.len() - off_vr;

        let json = serde_json::json!({
            "asset": { "version": "2.0" },
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": off_tt, "byteLength": len_tt },
                { "buffer": 0, "byteOffset": off_vt, "byteLength": len_vt },
                { "buffer": 0, "byteOffset": off_tr, "byteLength": len_tr },
                { "buffer": 0, "byteOffset": off_vr, "byteLength": len_vr }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR" },
                { "bufferView": 1, "componentType": 5126, "count": 6, "type": "VEC3" },
                { "bufferView": 2, "componentType": 5126, "count": 3, "type": "SCALAR" },
                { "bufferView": 3, "componentType": 5122, "normalized": true, "count": 3, "type": "VEC4" }
            ],
            "nodes": [
                {
                    "name": "Granny_Hips",
                    "translation": [1.0, 2.0, 3.0],
                    "rotation": [q0.x, q0.y, q0.z, q0.w],
                    "children": [1]
                },
                {
                    "name": "Granny_Head",
                    "translation": [0.0, 1.5, 0.0]
                }
            ],
            "animations": [
                {
                    "name": "GrannyWalk",
                    "samplers": [
                        { "input": 0, "output": 1, "interpolation": "CUBICSPLINE" },
                        { "input": 2, "output": 3, "interpolation": "LINEAR" }
                    ],
                    "channels": [
                        { "sampler": 0, "target": { "node": 0, "path": "translation" } },
                        { "sampler": 1, "target": { "node": 0, "path": "rotation" } }
                    ]
                },
                {
                    "name": "GrannyAttack",
                    "samplers": [
                        { "input": 2, "output": 3, "interpolation": "STEP" }
                    ],
                    "channels": [
                        { "sampler": 0, "target": { "node": 1, "path": "rotation" } }
                    ]
                }
            ]
        });

        let glb = build_test_glb(&json, &bin);
        let clips = parse_gltf_animations(&glb, None, None).expect("parse glb anims");
        assert_eq!(clips.len(), 2, "must import all animations from GLB");
        assert_eq!(clips[0].name, "GrannyWalk");
        assert_eq!(clips[1].name, "GrannyAttack");
        assert_eq!(clips[0].bones[0].name, "Granny_Hips");

        // Union of timestamps [0.0, 0.5, 1.0] => 3 frames
        assert_eq!(clips[0].frames.len(), 3);
        assert!((clips[0].frames[1].time - 0.5).abs() < 1e-4);

        // At t=0.0: anim == rest => delta pos == (0,0,0) and delta rot == identity!
        let p0 = clips[0].frames[0].poses[&0];
        assert!(Vec3::new(p0.position.x, p0.position.y, p0.position.z).length() < 1e-4);
        let xf0 = rustudio_core::math::Xform::from_cframe(&p0);
        assert!(Quat::from_mat3(&xf0.rot).angle_between(Quat::IDENTITY) < 1e-3);

        // At t=0.5 (missing from translation channel, present in rotation channel):
        // translation must be smoothly Hermite-interpolated to +1.0 on Y (NOT dropped to 0 or -t_rest!)
        let p_mid = clips[0].frames[1].poses[&0];
        assert!((p_mid.position.y - 1.0).abs() < 1e-3, "expected delta_pos.y=1.0 at t=0.5, got {}", p_mid.position.y);
        assert!(p_mid.position.x.abs() < 1e-3 && p_mid.position.z.abs() < 1e-3);
        let xf_mid = rustudio_core::math::Xform::from_cframe(&p_mid);
        let expected_mid_q = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4);
        assert!(Quat::from_mat3(&xf_mid.rot).angle_between(expected_mid_q) < 1e-2);

        // At t=1.0: delta pos == (0, 2, 0) and delta rot == +90° Y
        let p1 = clips[0].frames[2].poses[&0];
        assert!((p1.position.y - 2.0).abs() < 1e-3);
        let xf1 = rustudio_core::math::Xform::from_cframe(&p1);
        let expected_end_q = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        assert!(Quat::from_mat3(&xf1.rot).angle_between(expected_end_q) < 1e-2);
    }

    #[test]
    fn validate_audio_bytes_rejects_garbage_and_accepts_wav() {
        assert!(validate_audio_bytes(b"").is_err());
        assert!(validate_audio_bytes(b"not valid audio data at all").is_err());
        // Minimal 1-channel 16-bit PCM WAV with 4 samples.
        let mut wav = Vec::new();
        let data_len = 8u32;
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&44100u32.to_le_bytes());
        wav.extend_from_slice(&88200u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.extend_from_slice(&[0u8; 8]);
        assert!(validate_audio_bytes(&wav).is_ok());
    }
}
