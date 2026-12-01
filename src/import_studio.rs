//! Roblox Studio–parity unified asset import system (pure Rust, zero C/C++ crates):
//! - Phase 1: Animation import (FBX / glTF / GLB / RBXM / RBXMX) with Mixamo & Blender -> R15/R6 bone remapper
//! - Phase 2: Local Image (PNG/JPG/WEBP/BMP/TGA), Audio (MP3/OGG/WAV/FLAC), and Script (.lua/.luau/.txt) import
//! - Phase 3: PBR `SurfaceAppearance` extraction & mobile-clamped 3D Import Settings modal
//! - Phase 4: Unified Ribbon / File menu dialogs + Android SAF compatibility

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use egui::RichText;
use glam::{Mat3, Quat, Vec3};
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
    let m = Mat3::from_quat(if q.length_squared() > 1e-12 { q.normalize() } else { Quat::IDENTITY });
    let cols = m.to_cols_array();
    // glam Mat3 is column-major: [x0, x1, x2, y0, y1, y2, z0, z1, z2]
    let rot = Matrix3::new(
        Vector3::new(cols[0], cols[3], cols[6]),
        Vector3::new(cols[1], cols[4], cols[7]),
        Vector3::new(cols[2], cols[5], cols[8]),
    );
    CFrame::new(Vector3::new(pos.x, pos.y, pos.z), rot)
}

struct GltfBone {
    name: String,
    parent: Option<usize>,
}

struct SimpleKeyframe {
    time: f32,
    poses: HashMap<usize, CFrame>,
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

/// Minimal pure-Rust glTF/GLB animation parser extracting translation/rotation tracks.
fn parse_gltf_animation(
    bytes: &[u8],
    base_dir: Option<&Path>,
    rig: RigKind,
) -> Result<(String, Vec<GltfBone>, Vec<SimpleKeyframe>), String> {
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
    let anim = &anims[0];
    let anim_name = anim
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("ImportedAnimation")
        .to_string();

    let accessors = json.get("accessors").and_then(|v| v.as_array()).ok_or("glTF missing accessors")?;
    let buffer_views = json.get("bufferViews").and_then(|v| v.as_array()).ok_or("glTF missing bufferViews")?;
    let nodes = json.get("nodes").and_then(|v| v.as_array()).ok_or("glTF missing nodes")?;

    let read_f32s = |acc_idx: usize| -> Option<Vec<f32>> {
        let acc = accessors.get(acc_idx)?;
        if acc.get("componentType")?.as_u64()? != 5126 {
            return None; // FLOAT only
        }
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
        let elem_bytes = comps.checked_mul(4)?;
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
                let b = c.checked_mul(4).and_then(|o| start.checked_add(o))?;
                let b_end = b.checked_add(4)?;
                out.push(f32::from_le_bytes(bin.get(b..b_end)?.try_into().ok()?));
            }
        }
        Some(out)
    };

    // Build parent map across glTF nodes to preserve bone hierarchy.
    let mut node_parent: Vec<Option<usize>> = vec![None; nodes.len()];
    for (pi, node) in nodes.iter().enumerate() {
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
        remap_bone_name(raw_bone, rig)
            .map(|s| s.to_string())
            .unwrap_or_else(|| if raw_bone.is_empty() { format!("Joint{node_idx}") } else { raw_bone.to_string() })
    };

    let samplers = anim.get("samplers").and_then(|v| v.as_array()).ok_or("glTF animation missing samplers")?;
    let channels = anim.get("channels").and_then(|v| v.as_array()).ok_or("glTF animation missing channels")?;

    // Collect per-time-bucket (quantized to 1ms) joint poses and track animated bones.
    let mut bone_name_to_raw: HashMap<String, usize> = HashMap::new();
    let mut raw_bones: Vec<(String, usize)> = Vec::new(); // (bone_name, representative glTF node_idx)
    let mut buckets: std::collections::BTreeMap<i64, HashMap<usize, (Vec3, Quat)>> = std::collections::BTreeMap::new();

    for ch in channels {
        let Some(sampler_idx) = ch.get("sampler").and_then(|v| v.as_u64()).map(|v| v as usize) else { continue };
        let Some(target) = ch.get("target") else { continue };
        let Some(node_idx) = target.get("node").and_then(|v| v.as_u64()).map(|v| v as usize) else { continue };
        let Some(path) = target.get("path").and_then(|v| v.as_str()) else { continue };
        if path != "translation" && path != "rotation" {
            continue;
        }
        let bone_name = node_bone_name(node_idx);
        let raw_bone_idx = *bone_name_to_raw.entry(bone_name.clone()).or_insert_with(|| {
            let idx = raw_bones.len();
            raw_bones.push((bone_name.clone(), node_idx));
            idx
        });

        let Some(sampler) = samplers.get(sampler_idx) else { continue };
        let is_cubic = sampler.get("interpolation").and_then(|v| v.as_str()) == Some("CUBICSPLINE");
        let Some(in_idx) = sampler.get("input").and_then(|v| v.as_u64()).map(|v| v as usize) else { continue };
        let Some(out_idx) = sampler.get("output").and_then(|v| v.as_u64()).map(|v| v as usize) else { continue };
        let (Some(times), Some(vals)) = (read_f32s(in_idx), read_f32s(out_idx)) else { continue };

        for (i, &t) in times.iter().enumerate() {
            if !t.is_finite() || t < 0.0 {
                continue;
            }
            let key = (t * 1000.0).round() as i64;
            let entry = buckets
                .entry(key)
                .or_default()
                .entry(raw_bone_idx)
                .or_insert((Vec3::ZERO, Quat::IDENTITY));
            if path == "translation" {
                let comps = 3usize;
                let base_idx = if is_cubic {
                    i.checked_mul(3).and_then(|x| x.checked_add(1)).and_then(|x| x.checked_mul(comps))
                } else {
                    i.checked_mul(comps)
                };
                if let Some(idx) = base_idx {
                    if idx.checked_add(2).is_some_and(|last| last < vals.len()) {
                        entry.0 = Vec3::new(vals[idx], vals[idx + 1], vals[idx + 2]);
                    }
                }
            } else if path == "rotation" {
                let comps = 4usize;
                let base_idx = if is_cubic {
                    i.checked_mul(3).and_then(|x| x.checked_add(1)).and_then(|x| x.checked_mul(comps))
                } else {
                    i.checked_mul(comps)
                };
                if let Some(idx) = base_idx {
                    if idx.checked_add(3).is_some_and(|last| last < vals.len()) {
                        entry.1 = Quat::from_xyzw(vals[idx], vals[idx + 1], vals[idx + 2], vals[idx + 3]).normalize();
                    }
                }
            }
        }
    }

    if buckets.is_empty() {
        return Err("No keyframe tracks found in glTF animation".to_string());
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
    let mut state: Vec<u8> = vec![0; raw_bones.len()]; // 0 = unvisited, 1 = visiting, 2 = done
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

    let frames = buckets
        .into_iter()
        .map(|(ms, map)| SimpleKeyframe {
            time: ms as f32 / 1000.0,
            poses: map
                .into_iter()
                .map(|(old_bi, (p, q))| (old_to_new[old_bi], cframe_from_pos_quat(p, q)))
                .collect(),
        })
        .collect();
    Ok((anim_name, bones, frames))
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
    /// a Roblox `KeyframeSequence` inside the selected rig's `AnimSaves` or `ReplicatedStorage`.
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

        // Target parent: if a Model with a Humanoid is selected, put into its AnimSaves; else ReplicatedStorage.
        let root = self.game.doc.dom.root_ref();
        let selected_rig = self.game.doc.selection.first().copied().filter(|&r| {
            self.game.doc.dom.get_by_ref(r).is_some_and(|i| i.class == "Model")
        });
        let parent = if let Some(rig_ref) = selected_rig {
            if let Some(existing) = self.game.doc.find_child(rig_ref, "AnimSaves") {
                existing
            } else {
                self.game.doc.insert(rig_ref, InstanceBuilder::new("Model").with_name("AnimSaves"))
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
                self.select(refs);
                self.info(format!("Imported animation from {}", path.display()));
            }
            return;
        }

        let rig = self.import_3d_settings.target_rig;
        let r15 = rig == RigKind::R15;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("ImportedAnimation")
            .to_string();

        if ext == "fbx" || rustudio_core::fbx::is_fbx(&bytes) {
            match rustudio_core::fbx_anim::read(&bytes, r15) {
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
                            let mapped = remap_bone_name(&bone.name, rig).unwrap_or(&bone.name);
                            let cf = bone.poses.get(fi).map_or_else(
                                || CFrame::new(Vector3::new(0.0, 0.0, 0.0), Matrix3::identity()),
                                |xf| {
                                    rustudio_core::math::Xform {
                                        pos: xf.pos.as_vec3(),
                                        rot: xf.rot.as_mat3(),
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
            match parse_gltf_animation(&bytes, path.parent(), rig) {
                Ok((name, bones, frames)) => {
                    let kfs = self.game.doc.insert(
                        parent,
                        InstanceBuilder::new("KeyframeSequence")
                            .with_name(if name.is_empty() { stem } else { name })
                            .with_property("Loop", true)
                            .with_property("Priority", Variant::Enum(Enum::from_u32(2))),
                    );
                    let has_root_bone = bones
                        .iter()
                        .any(|b| b.parent.is_none() && b.name == "HumanoidRootPart");
                    for kf in &frames {
                        let kf_ref = self.game.doc.insert(
                            kfs,
                            InstanceBuilder::new("Keyframe")
                                .with_name("Keyframe")
                                .with_property("Time", kf.time),
                        );
                        let default_parent = if has_root_bone {
                            kf_ref
                        } else {
                            self.game.doc.insert(
                                kf_ref,
                                InstanceBuilder::new("Pose")
                                    .with_name("HumanoidRootPart")
                                    .with_property("Weight", 1.0f32),
                            )
                        };
                        let mut made_poses: Vec<Ref> = Vec::with_capacity(bones.len());
                        for (bi, bone) in bones.iter().enumerate() {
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
                    self.explorer.expanded.insert(parent);
                    self.explorer.expanded.insert(kfs);
                    self.select(vec![kfs]);
                    self.info(format!(
                        "Imported glTF animation ({} keyframes) from {}",
                        frames.len(),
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
