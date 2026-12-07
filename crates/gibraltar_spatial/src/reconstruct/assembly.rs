//! Stage 2 semantic face classification and multi-material glTF `.glb` assembly from CGAL KSR output.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use gibraltar_core::coords::LocalBounds;
use glam::DVec3;
use serde_json::{Value, json};

use crate::clip::BuildingSidecarMeta;
use crate::error::{SpatialError, SpatialResult};
use crate::glb::encode_glb_chunks;
use crate::reconstruct::color_transfer::{match_face_median_color, triangulate_face_2d};
use crate::reconstruct::sampler::estimate_local_dem_z;
use crate::reconstruct::{
    CgalKsrOutputMeta, ColoredOrientedSample, ReconstructedBuildingMeta,
    ReconstructedBuildingOutput, ReconstructedFaceMeta, SemanticFaceClass,
};

/// Stage 2: Transfers exact real-world median colors and semantic classes from oriented input
/// samples onto CGAL KSR planar faces, then packs a clean flat-normal, 1 m planar-UV `.glb` and
/// Stage 3-ready `.recon.json` metadata.
pub fn build_reconstructed_building_glb(
    obj_path: &Path,
    cgal_meta_path: &Path,
    samples: &[ColoredOrientedSample],
    input_triangles: u64,
    sidecar: &BuildingSidecarMeta,
) -> SpatialResult<ReconstructedBuildingOutput> {
    let verts = parse_obj_vertices(obj_path)?;
    let meta_bytes = std::fs::read(cgal_meta_path).map_err(|source| SpatialError::Io {
        path: cgal_meta_path.to_path_buf(),
        source,
    })?;
    let cgal_meta: CgalKsrOutputMeta =
        serde_json::from_slice(&meta_bytes).map_err(|source| SpatialError::ManifestJson {
            path: cgal_meta_path.to_path_buf(),
            source,
        })?;

    build_reconstructed_from_parsed(&verts, &cgal_meta, samples, input_triangles, sidecar)
}

/// In-memory core of Stage 2 (shared by production pipeline and deterministic unit tests).
pub fn build_reconstructed_from_parsed(
    verts: &[[f64; 3]],
    cgal_meta: &CgalKsrOutputMeta,
    samples: &[ColoredOrientedSample],
    input_triangles: u64,
    sidecar: &BuildingSidecarMeta,
) -> SpatialResult<ReconstructedBuildingOutput> {
    const CELL_INV: f64 = 2.0;
    let mut grid: HashMap<[i32; 3], Vec<usize>> = HashMap::with_capacity(samples.len() / 4 + 16);
    for (idx, s) in samples.iter().enumerate() {
        let key = [
            (f64::from(s.pos[0]) * CELL_INV).floor() as i32,
            (f64::from(s.pos[1]) * CELL_INV).floor() as i32,
            (f64::from(s.pos[2]) * CELL_INV).floor() as i32,
        ];
        grid.entry(key).or_default().push(idx);
    }

    let ground_z = sidecar.world_transform.ground_z_m;
    let dem_min_local = sidecar.heights.dem_min_z_m - ground_z;
    let eave_h_local = sidecar
        .heights
        .photo_eave_height_m
        .or(sidecar.heights.photo_roof_height_m)
        .unwrap_or(6.0);
    let roof_h_local = sidecar.heights.photo_roof_height_m.unwrap_or(eave_h_local);

    struct PrimGeom {
        positions_yup: Vec<[f32; 3]>,
        normals_yup: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>,
        colors_lin: Vec<[f32; 4]>,
        indices: Vec<u32>,
    }
    impl PrimGeom {
        fn new() -> Self {
            Self {
                positions_yup: Vec::new(),
                normals_yup: Vec::new(),
                uvs: Vec::new(),
                colors_lin: Vec::new(),
                indices: Vec::new(),
            }
        }
    }

    let mut by_class: BTreeMap<SemanticFaceClass, PrimGeom> = BTreeMap::new();
    let mut recon_faces: Vec<ReconstructedFaceMeta> = Vec::with_capacity(cgal_meta.faces.len());
    let mut semantic_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut wall_count = 0u32;
    let mut roof_count = 0u32;
    let mut overhang_count = 0u32;
    let mut stair_ramp_count = 0u32;

    let mut lmin = DVec3::splat(f64::INFINITY);
    let mut lmax = DVec3::splat(f64::NEG_INFINITY);

    for face in &cgal_meta.faces {
        if face.vertex_indices.len() < 3 {
            continue;
        }
        let mut ring_3d: Vec<DVec3> = Vec::with_capacity(face.vertex_indices.len());
        let mut valid = true;
        for &vi in &face.vertex_indices {
            let Some(&p) = verts.get(vi) else {
                valid = false;
                break;
            };
            ring_3d.push(DVec3::new(p[0], p[1], p[2]));
        }
        if !valid || ring_3d.len() < 3 {
            continue;
        }

        let f_origin = DVec3::from_array(face.origin);
        let f_u = DVec3::from_array(face.u_axis);
        let f_v = DVec3::from_array(face.v_axis);
        let f_n = DVec3::from_array(face.normal).normalize_or_zero();
        let f_c = DVec3::from_array(face.centroid);

        let poly_2d: Vec<[f64; 2]> = ring_3d
            .iter()
            .map(|&p| {
                let rel = p - f_origin;
                [rel.dot(f_u), rel.dot(f_v)]
            })
            .collect();

        let local_dem = estimate_local_dem_z(&sidecar.dem_perimeter_local_z, f_c.x, f_c.y);
        let sem = classify_face(
            f_n,
            f_c.z,
            face.area_m2,
            local_dem,
            dem_min_local,
            eave_h_local,
        );
        match sem {
            SemanticFaceClass::Wall => wall_count += 1,
            SemanticFaceClass::RoofPitched | SemanticFaceClass::RoofFlat => roof_count += 1,
            SemanticFaceClass::OverhangSoffit => overhang_count += 1,
            SemanticFaceClass::StairRamp => stair_ramp_count += 1,
            _ => {}
        }
        *semantic_counts.entry(format!("{sem:?}")).or_insert(0) += 1;

        let (median_rgb, support_count) = match_face_median_color(
            &ring_3d,
            &poly_2d,
            f_origin,
            f_u,
            f_v,
            f_n,
            f_c,
            face.width_m,
            face.height_m,
            samples,
            &grid,
            sem.fallback_rgb(),
        );

        let color_lin = [
            srgb_u8_to_linear(median_rgb[0]),
            srgb_u8_to_linear(median_rgb[1]),
            srgb_u8_to_linear(median_rgb[2]),
            1.0_f32,
        ];

        let tri_indices = triangulate_face_2d(&poly_2d);
        if tri_indices.is_empty() {
            continue;
        }

        let pg = by_class.entry(sem).or_insert_with(PrimGeom::new);
        let base_v = pg.positions_yup.len() as u32;
        let n_yup = [f_n.x as f32, f_n.z as f32, -f_n.y as f32];

        for (p, uv) in ring_3d.iter().zip(poly_2d.iter()) {
            lmin = lmin.min(*p);
            lmax = lmax.max(*p);
            pg.positions_yup.push([p.x as f32, p.z as f32, -p.y as f32]);
            pg.normals_yup.push(n_yup);
            pg.uvs.push([uv[0] as f32, uv[1] as f32]);
            pg.colors_lin.push(color_lin);
        }

        for [a, b, c] in tri_indices {
            if a >= ring_3d.len() || b >= ring_3d.len() || c >= ring_3d.len() {
                continue;
            }
            let tri_n = (ring_3d[b] - ring_3d[a]).cross(ring_3d[c] - ring_3d[a]);
            if tri_n.dot(f_n) >= 0.0 {
                pg.indices.extend_from_slice(&[
                    base_v + a as u32,
                    base_v + b as u32,
                    base_v + c as u32,
                ]);
            } else {
                pg.indices.extend_from_slice(&[
                    base_v + a as u32,
                    base_v + c as u32,
                    base_v + b as u32,
                ]);
            }
        }

        recon_faces.push(ReconstructedFaceMeta {
            face_id: face.face_id,
            plane_id: face.plane_id,
            semantic_class: sem,
            median_rgb_srgb: median_rgb,
            support_sample_count: support_count,
            area_m2: face.area_m2,
            normal: [f_n.x, f_n.y, f_n.z],
            centroid: face.centroid,
            origin: face.origin,
            u_axis: face.u_axis,
            v_axis: face.v_axis,
            width_m: face.width_m,
            height_m: face.height_m,
            polygon_2d: poly_2d,
        });
    }

    let mut out_bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut primitives: Vec<Value> = Vec::new();
    let mut total_verts = 0u64;
    let mut total_tris = 0u64;

    for (sem, pg) in by_class {
        if pg.indices.is_empty() || pg.positions_yup.is_empty() {
            continue;
        }
        total_verts += pg.positions_yup.len() as u64;
        total_tris += (pg.indices.len() / 3) as u64;

        let mut pmin = [f32::INFINITY; 3];
        let mut pmax = [f32::NEG_INFINITY; 3];
        let mut pos_bytes = Vec::with_capacity(pg.positions_yup.len() * 12);
        for p in &pg.positions_yup {
            for k in 0..3 {
                pmin[k] = pmin[k].min(p[k]);
                pmax[k] = pmax[k].max(p[k]);
                pos_bytes.extend_from_slice(&p[k].to_le_bytes());
            }
        }
        let mut nrm_bytes = Vec::with_capacity(pg.normals_yup.len() * 12);
        for n in &pg.normals_yup {
            for &v in n {
                nrm_bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        let mut uv_bytes = Vec::with_capacity(pg.uvs.len() * 8);
        for uv in &pg.uvs {
            uv_bytes.extend_from_slice(&uv[0].to_le_bytes());
            uv_bytes.extend_from_slice(&uv[1].to_le_bytes());
        }
        let mut col_bytes = Vec::with_capacity(pg.colors_lin.len() * 16);
        for c in &pg.colors_lin {
            for &v in c {
                col_bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        let mut idx_bytes = Vec::with_capacity(pg.indices.len() * 4);
        for &i in &pg.indices {
            idx_bytes.extend_from_slice(&i.to_le_bytes());
        }

        let bv_idx = push_bv(&mut out_bin, &mut buffer_views, &idx_bytes, Some(34963));
        let bv_pos = push_bv(&mut out_bin, &mut buffer_views, &pos_bytes, Some(34962));
        let bv_nrm = push_bv(&mut out_bin, &mut buffer_views, &nrm_bytes, Some(34962));
        let bv_uv = push_bv(&mut out_bin, &mut buffer_views, &uv_bytes, Some(34962));
        let bv_col = push_bv(&mut out_bin, &mut buffer_views, &col_bytes, Some(34962));

        let acc_idx = accessors.len();
        accessors.push(json!({
            "bufferView": bv_idx, "componentType": 5125, "count": pg.indices.len(), "type": "SCALAR"
        }));
        let acc_pos = accessors.len();
        accessors.push(json!({
            "bufferView": bv_pos, "componentType": 5126, "count": pg.positions_yup.len(), "type": "VEC3",
            "min": pmin, "max": pmax
        }));
        let acc_nrm = accessors.len();
        accessors.push(json!({
            "bufferView": bv_nrm, "componentType": 5126, "count": pg.normals_yup.len(), "type": "VEC3"
        }));
        let acc_uv = accessors.len();
        accessors.push(json!({
            "bufferView": bv_uv, "componentType": 5126, "count": pg.uvs.len(), "type": "VEC2"
        }));
        let acc_col = accessors.len();
        accessors.push(json!({
            "bufferView": bv_col, "componentType": 5126, "count": pg.colors_lin.len(), "type": "VEC4"
        }));

        let mat_idx = materials.len();
        materials.push(json!({
            "name": sem.material_name(),
            "pbrMetallicRoughness": {
                "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                "metallicFactor": 0.0,
                "roughnessFactor": sem.roughness()
            }
        }));

        primitives.push(json!({
            "attributes": {
                "POSITION": acc_pos,
                "NORMAL": acc_nrm,
                "TEXCOORD_0": acc_uv,
                "COLOR_0": acc_col
            },
            "indices": acc_idx,
            "material": mat_idx,
            "mode": 4
        }));
    }

    let mesh_name = format!("bldg_{}_ksr", sidecar.gers_id);
    let root = json!({
        "asset": {
            "version": "2.0",
            "generator": "gibraltar_spatial::cgal_ksr_reconstruct"
        },
        "scene": 0,
        "scenes": [{ "name": mesh_name, "nodes": [0] }],
        "nodes": [{ "name": mesh_name, "mesh": 0 }],
        "meshes": [{ "name": mesh_name, "primitives": primitives }],
        "buffers": [{ "byteLength": out_bin.len() }],
        "bufferViews": buffer_views,
        "accessors": accessors,
        "materials": materials
    });

    let glb_bytes = encode_glb_chunks(&root, Some(&out_bin))?;

    let usable_h = (roof_h_local - dem_min_local.min(0.0)).max(2.8);
    let estimated_floors = ((usable_h / 3.1).round() as u32).clamp(1, 30);
    let floor_step = usable_h / f64::from(estimated_floors);
    let estimated_floor_zs: Vec<f64> = (0..estimated_floors)
        .map(|i| ((dem_min_local.min(0.0) + f64::from(i) * floor_step) * 100.0).round() / 100.0)
        .collect();

    let local_bounds = if lmin.x.is_finite() {
        LocalBounds {
            min_x: lmin.x,
            min_y: lmin.y,
            min_z: lmin.z,
            max_x: lmax.x,
            max_y: lmax.y,
            max_z: lmax.z,
        }
    } else {
        sidecar.local_mesh_bounds
    };

    let meta = ReconstructedBuildingMeta {
        gers_id: sidecar.gers_id.clone(),
        name: sidecar.name.clone(),
        world_transform: sidecar.world_transform,
        input_triangles,
        sampled_points: samples.len(),
        detected_planes: cgal_meta.detected_planes,
        output_polygons: recon_faces.len(),
        output_triangles: total_tris,
        output_vertices: total_verts,
        is_manifold: cgal_meta.is_manifold,
        is_closed: cgal_meta.is_closed,
        cgal_elapsed_ms: cgal_meta.elapsed_ms,
        estimated_floors,
        estimated_floor_zs,
        semantic_counts,
        local_bounds,
        faces: recon_faces,
    };

    Ok(ReconstructedBuildingOutput {
        glb_bytes,
        meta,
        wall_count,
        roof_count,
        overhang_count,
        stair_ramp_count,
    })
}

fn classify_face(
    n: DVec3,
    cz: f64,
    area_m2: f64,
    local_dem: f64,
    dem_min_local: f64,
    eave_h_local: f64,
) -> SemanticFaceClass {
    if n.z < -0.80 && cz <= dem_min_local - 0.25 {
        return SemanticFaceClass::FoundationBottom;
    }
    if n.z < -0.45 && cz > dem_min_local + 1.4 {
        return SemanticFaceClass::OverhangSoffit;
    }
    if n.z.abs() < 0.34 {
        return SemanticFaceClass::Wall;
    }
    if (0.34..0.96).contains(&n.z) {
        if (1.0..=45.0).contains(&area_m2) && cz <= local_dem + 3.2 {
            return SemanticFaceClass::StairRamp;
        }
        return SemanticFaceClass::RoofPitched;
    }
    if n.z >= 0.96 {
        let roof_thresh = (eave_h_local - 1.5).max(local_dem + 2.5);
        if cz >= roof_thresh {
            return SemanticFaceClass::RoofFlat;
        }
        return SemanticFaceClass::GroundTerrace;
    }
    SemanticFaceClass::FoundationBottom
}

fn parse_obj_vertices(path: &Path) -> SpatialResult<Vec<[f64; 3]>> {
    let text = std::fs::read_to_string(path).map_err(|source| SpatialError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut verts = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("v ") {
            let mut it = rest.split_whitespace();
            if let (Some(xs), Some(ys), Some(zs)) = (it.next(), it.next(), it.next())
                && let (Ok(x), Ok(y), Ok(z)) =
                    (xs.parse::<f64>(), ys.parse::<f64>(), zs.parse::<f64>())
            {
                verts.push([x, y, z]);
            }
        }
    }
    Ok(verts)
}

#[inline]
fn srgb_u8_to_linear(v: u8) -> f32 {
    let s = f32::from(v) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn push_bv(out_bin: &mut Vec<u8>, bvs: &mut Vec<Value>, data: &[u8], target: Option<u32>) -> usize {
    while !out_bin.len().is_multiple_of(4) {
        out_bin.push(0);
    }
    let byte_offset = out_bin.len();
    out_bin.extend_from_slice(data);
    let idx = bvs.len();
    let mut bv = serde_json::Map::new();
    bv.insert("buffer".to_owned(), json!(0));
    bv.insert("byteOffset".to_owned(), json!(byte_offset));
    bv.insert("byteLength".to_owned(), json!(data.len()));
    if let Some(t) = target {
        bv.insert("target".to_owned(), json!(t));
    }
    bvs.push(Value::Object(bv));
    idx
}
