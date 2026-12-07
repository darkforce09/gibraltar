#!/usr/bin/env python3
"""
Build the HD 24.58 km x 24.58 km (8192x8192 @ 3.0 m) Bay of Gibraltar scene in Blender 5.2.

Collections:
  - Terrain_Gibraltar_HD : 8 sub-tiles (1,536 m each) at FULL NATIVE 3.0 m (513x513 verts)
                           with 0.25 m/px (6144x6144, z=19) satellite PNGs and carved tunnel trenches
  - Terrain_Outer_Tiles  : 16 outer 6,144 m tiles (with clean cutouts where HD tiles sit -> zero overlap)
  - Tunnels_3D           : Hollow arched 3D tunnel bores (Kingsway, Dudley Ward, Keightley, Admiralty,
                           Great North Road, WWII Rock tunnels) — flyable inside with Eden Camera Nav
  - Tunnels_Arma_CutCap  : UV-mapped 3D terrain roof caps covering carved Arma 3 tunnel trenches
  - Water                : Translucent sea plane at Z = 0
  - OSM_Roads            : Surface-only flat terrain-conforming ribbon meshes with real lane widths
  - Buildings_Gibraltar  : Individual per-building named objects (with building:part & roofs)
  - Buildings_Spain      : Toggleable batched district meshes for all northern/western Spanish towns
"""

from __future__ import annotations

import json
import math
import re
import sys
from pathlib import Path
from typing import Any

import bmesh
import bpy
import numpy as np
from mathutils import Euler, Vector

_SCRIPT_DIR = str(Path(__file__).resolve().parent)
if _SCRIPT_DIR not in sys.path:
    sys.path.insert(0, _SCRIPT_DIR)
from _config import load_config

_CFG = load_config()
PROJECT_ROOT = _CFG["workspace_root"]
EXPORT_DIR = _CFG["export_24km_dir"]
BLEND_OUT = _CFG["output_blend"] or (_CFG["blend_dir"] / "gibraltar_24km.blend")

TILES_N = int(_CFG["tiles_n"])
SUB_PER_TILE = int(_CFG["sub_per_tile"])
SUB_N = TILES_N * SUB_PER_TILE


def get_or_create_collection(name: str, parent: bpy.types.Collection | None = None) -> bpy.types.Collection:
    if name in bpy.data.collections:
        return bpy.data.collections[name]
    col = bpy.data.collections.new(name)
    (parent or bpy.context.scene.collection).children.link(col)
    return col


def clear_scene() -> None:
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    for col in list(bpy.data.collections):
        bpy.data.collections.remove(col)
    for db in (bpy.data.meshes, bpy.data.curves, bpy.data.materials, bpy.data.images):
        for item in list(db):
            if item.users == 0:
                db.remove(item)


def sample_dem_bilinear(dem: np.ndarray, extent: float, xs: np.ndarray, ys: np.ndarray) -> np.ndarray:
    nrows, ncols = dem.shape
    u = np.clip(xs / extent, 0.0, 1.0)
    v = np.clip(ys / extent, 0.0, 1.0)
    cf = u * (ncols - 1)
    rf = (1.0 - v) * (nrows - 1)

    c0 = np.floor(cf).astype(np.int32)
    r0 = np.floor(rf).astype(np.int32)
    c1 = np.minimum(c0 + 1, ncols - 1)
    r1 = np.minimum(r0 + 1, nrows - 1)

    dc = cf - c0
    dr = rf - r0
    return (
        dem[r0, c0] * (1.0 - dc) * (1.0 - dr)
        + dem[r0, c1] * dc * (1.0 - dr)
        + dem[r1, c0] * (1.0 - dc) * dr
        + dem[r1, c1] * dc * dr
    )


def make_material(name: str, rgba: tuple[float, float, float, float], roughness: float = 0.85, alpha: float = 1.0) -> bpy.types.Material:
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Base Color"].default_value = rgba
    bsdf.inputs["Roughness"].default_value = roughness
    if alpha < 1.0 and "Alpha" in bsdf.inputs:
        bsdf.inputs["Alpha"].default_value = alpha
        if hasattr(mat, "blend_method"):
            try:
                mat.blend_method = "BLEND"
            except Exception:
                pass
    mat.diffuse_color = (rgba[0], rgba[1], rgba[2], alpha)
    return mat


def make_sat_material(name: str, png_path: Path) -> bpy.types.Material:
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Roughness"].default_value = 0.92
    if "Specular IOR Level" in bsdf.inputs:
        bsdf.inputs["Specular IOR Level"].default_value = 0.08
    tex = nt.nodes.new("ShaderNodeTexImage")
    tex.location = (-360, 260)
    img = bpy.data.images.load(str(png_path), check_existing=True)
    img.colorspace_settings.name = "sRGB"
    tex.image = img
    nt.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    nt.nodes.active = tex
    return mat


# ---------------------------------------------------------------------------
# Tunnel Chaining, 3D Portal-to-Portal Centerlines & Arma 3 Trench Carving
# ---------------------------------------------------------------------------
def classify_tunnel_group(t: dict[str, Any]) -> tuple[str, bool]:
    """Return (group_name, should_carve_arma_trench)."""
    nl = (t.get("name") or "").lower()
    hw = (t.get("highway") or "").lower()
    if "kingsway" in nl:
        return "Tunnel_Kingsway_Airport", True
    if "dudley ward" in nl or "brian navarro" in nl:
        return "Tunnel_Dudley_Ward_Way", True
    if "keightley" in nl:
        return "Tunnel_Keightley_Way", True
    if "admiralty" in nl:
        return "Tunnel_Admiralty", False
    if "great north" in nl:
        return "Tunnel_Great_North_Road", False
    if "ragged staff" in nl:
        return "Tunnel_Ragged_Staff_Magazine", False
    if hw in {"motorway", "trunk", "primary", "secondary"}:
        return "Tunnels_Other_Major_Roads", True
    return "Tunnels_Gibraltar_WWII_Other", False


def compute_tunnel_centerline_3d(
    pts: list[list[float]],
    group: str,
    dem_raw: np.ndarray,
    extent: float,
) -> list[tuple[float, float, float]]:
    """Compute realistic portal-to-portal 3D centerline (never draped over mountain peak!)."""
    arr = np.asarray(pts, dtype=np.float32)
    xs = np.clip(arr[:, 0], 0.0, extent)
    ys = np.clip(arr[:, 1], 0.0, extent)
    n = len(xs)

    # Cumulative arc-length fraction s in [0, 1]
    seg_lens = np.hypot(np.diff(xs), np.diff(ys))
    cum = np.concatenate(([0.0], np.cumsum(seg_lens)))
    total_len = float(cum[-1])
    s = (cum / total_len) if total_len > 1e-3 else np.linspace(0.0, 1.0, n)

    if group == "Tunnel_Kingsway_Airport":
        # Option A Locked: Runway deck is at +7.5 m; Kingsway dips smoothly from surface portals
        # down to Z = +0.8 m (bone-dry above Arma 3 Z=0 sea plane, 6.7 m vertical clearance!).
        z0 = float(sample_dem_bilinear(dem_raw, extent, xs[:1], ys[:1])[0])
        z1 = float(sample_dem_bilinear(dem_raw, extent, xs[-1:], ys[-1:])[0])
        # Under the runway deck (y in [9640, 9945]), hold steady floor at +0.8 m
        zs = np.empty(n, dtype=np.float32)
        for i in range(n):
            yi = float(ys[i])
            if 9650.0 <= yi <= 9935.0:
                zs[i] = 0.8
            else:
                # Smooth ramp toward portal surface
                d_edge = min(abs(yi - 9650.0), abs(yi - 9935.0))
                t_ramp = min(d_edge / 40.0, 1.0)
                z_surf = z0 if s[i] < 0.5 else z1
                zs[i] = 0.8 + (max(z_surf, 1.0) - 0.8) * t_ramp
        return [(float(xs[i]), float(ys[i]), float(zs[i])) for i in range(n)]

    # Standard Rock / Highway Tunnel: linearly interpolate between entrance & exit portal ground heights!
    z0 = max(1.5, float(sample_dem_bilinear(dem_raw, extent, xs[:1], ys[:1])[0]))
    z1 = max(1.5, float(sample_dem_bilinear(dem_raw, extent, xs[-1:], ys[-1:])[0]))
    zs = z0 * (1.0 - s) + z1 * s
    return [(float(xs[i]), float(ys[i]), float(zs[i])) for i in range(n)]


def carve_tunnels_in_dem(
    dem_raw: np.ndarray,
    extent: float,
    carve_bores: list[tuple[list[tuple[float, float, float]], float]],
) -> np.ndarray:
    """
    Carve Arma 3 tunnel trenches into a copy of the 8192x8192 DEM down to tunnel floor
    along major road tunnels so portals open cleanly and roof caps restore the surface overhead.
    """
    dem_carved = dem_raw.copy()
    nrows, ncols = dem_carved.shape
    scale = (ncols - 1) / extent
    cell_m = extent / (ncols - 1)

    for pts3d, width_m in carve_bores:
        half_w = max(4.5, width_m * 0.5 + 1.5)
        taper = 4.5  # smooth side-wall taper outside bore
        rad = half_w + taper
        rad_px = int(math.ceil(rad / cell_m)) + 1

        for i in range(len(pts3d) - 1):
            x0, y0, z0 = pts3d[i]
            x1, y1, z1 = pts3d[i + 1]
            dx, dy = x1 - x0, y1 - y0
            seg_len2 = dx * dx + dy * dy
            if seg_len2 < 1e-4:
                continue

            min_x, max_x = min(x0, x1) - rad, max(x0, x1) + rad
            min_y, max_y = min(y0, y1) - rad, max(y0, y1) + rad

            c0 = max(0, int(math.floor(min_x * scale)))
            c1 = min(ncols - 1, int(math.ceil(max_x * scale)))
            r0 = max(0, int(math.floor((extent - max_y) * scale)))
            r1 = min(nrows - 1, int(math.ceil((extent - min_y) * scale)))
            if c1 < c0 or r1 < r0:
                continue

            cs = np.arange(c0, c1 + 1, dtype=np.float32) / scale
            rs = extent - (np.arange(r0, r1 + 1, dtype=np.float32) / scale)
            gx, gy = np.meshgrid(cs, rs)

            t = np.clip(((gx - x0) * dx + (gy - y0) * dy) / seg_len2, 0.0, 1.0)
            px = x0 + t * dx
            py = y0 + t * dy
            pz = z0 + t * (z1 - z0) - 0.12  # slightly below tunnel road floor

            dist = np.hypot(gx - px, gy - py)
            w = np.clip(1.0 - (dist - half_w) / taper, 0.0, 1.0)
            mask = w > 0.0
            if not mask.any():
                continue

            patch = dem_carved[r0 : r1 + 1, c0 : c1 + 1]
            target = patch * (1.0 - w) + pz * w
            # Only carve DOWN (never lift terrain above existing surface)
            dem_carved[r0 : r1 + 1, c0 : c1 + 1] = np.where(mask, np.minimum(patch, target), patch)

    return dem_carved


def build_hollow_tunnel_tube(
    bm: bmesh.types.BMesh,
    pts3d: list[tuple[float, float, float]],
    width_m: float,
    height_m: float,
    floor_mat_idx: int = 0,
    wall_mat_idx: int = 1,
) -> int:
    """Create a hollow arched 3D tunnel tube (open portals, drivable floor, arched rock/concrete vault)."""
    if len(pts3d) < 2:
        return 0
    hw = max(2.2, width_m * 0.5)
    wall_h = height_m * 0.52
    arch_r = height_m - wall_h

    # Cross-section profile in local (right, up) coordinates, closed loop (floor -> right wall -> arch -> left wall)
    # Winding produces inward-facing normals (visible when flying inside) + outer shell thickness?
    # Let's build a thick double-shell (inner lining + 0.6 m outer shell) so it renders solid from BOTH outside & inside!
    inner_prof = [
        (-hw, 0.0),
        (hw, 0.0),
        (hw, wall_h),
    ]
    n_arch = 6
    for k in range(1, n_arch):
        ang = math.pi * (k / n_arch)
        inner_prof.append((hw * math.cos(ang), wall_h + arch_r * math.sin(ang)))
    inner_prof.append((-hw, wall_h))

    thick = 0.65
    outer_prof = [
        (-(hw + thick), -0.3),
        (hw + thick, -0.3),
        (hw + thick, wall_h),
    ]
    for k in range(1, n_arch):
        ang = math.pi * (k / n_arch)
        outer_prof.append(((hw + thick) * math.cos(ang), wall_h + (arch_r + thick) * math.sin(ang)))
    outer_prof.append((-(hw + thick), wall_h))

    n_pts = len(pts3d)
    arr = np.asarray(pts3d, dtype=np.float32)

    # Compute smooth horizontal right vectors along tunnel path
    rights = []
    for i in range(n_pts):
        if i == 0:
            d = arr[1, :2] - arr[0, :2]
        elif i == n_pts - 1:
            d = arr[-1, :2] - arr[-2, :2]
        else:
            d = arr[i + 1, :2] - arr[i - 1, :2]
        ln = math.hypot(float(d[0]), float(d[1]))
        if ln < 1e-4:
            rights.append((1.0, 0.0))
        else:
            # Right vector = (dy, -dx) / ln
            rights.append((float(d[1]) / ln, float(-d[0]) / ln))

    def ring_verts(prof: list[tuple[float, float]]) -> list[list[bmesh.types.BMVert]]:
        rings = []
        for i in range(n_pts):
            cx, cy, cz = pts3d[i]
            rx, ry = rights[i]
            ring = [bm.verts.new((cx + rx * u, cy + ry * u, cz + v)) for u, v in prof]
            rings.append(ring)
        return rings

    in_rings = ring_verts(inner_prof)
    out_rings = ring_verts(outer_prof)
    m = len(inner_prof)
    quads = 0

    for i in range(n_pts - 1):
        for j in range(m):
            jn = (j + 1) % m
            mat_i = floor_mat_idx if j == 0 else wall_mat_idx
            # Inner surface (facing inward into bore)
            try:
                f = bm.faces.new((in_rings[i][j], in_rings[i + 1][j], in_rings[i + 1][jn], in_rings[i][jn]))
                f.material_index = mat_i
                quads += 1
            except ValueError:
                pass
            # Outer surface (facing outward)
            try:
                f = bm.faces.new((out_rings[i][j], out_rings[i][jn], out_rings[i + 1][jn], out_rings[i + 1][j]))
                f.material_index = wall_mat_idx
                quads += 1
            except ValueError:
                pass

    # Cap portal ring frames (connecting inner ring to outer ring at start & end -> crisp open portal arch!)
    for end_idx, flip in ((0, False), (n_pts - 1, True)):
        for j in range(m):
            jn = (j + 1) % m
            verts = (
                (out_rings[end_idx][j], in_rings[end_idx][j], in_rings[end_idx][jn], out_rings[end_idx][jn])
                if not flip
                else (in_rings[end_idx][j], out_rings[end_idx][j], out_rings[end_idx][jn], in_rings[end_idx][jn])
            )
            try:
                f = bm.faces.new(verts)
                f.material_index = wall_mat_idx
                quads += 1
            except ValueError:
                pass
    return quads


def build_tunnels_and_carve(
    osm: dict[str, Any],
    dem_raw: np.ndarray,
    extent: float,
    col_tunnels: bpy.types.Collection,
) -> tuple[np.ndarray, dict[str, int]]:
    mat_floor = make_material("Tunnel_Road_Floor_Mat", (0.10, 0.10, 0.11, 1.0), roughness=0.85)
    mat_wall = make_material("Tunnel_Rock_Vault_Mat", (0.36, 0.35, 0.33, 1.0), roughness=0.92)

    grouped: dict[str, list[dict[str, Any]]] = {}
    for t in osm.get("tunnels", []):
        grp, _ = classify_tunnel_group(t)
        grouped.setdefault(grp, []).append(t)

    carve_bores: list[tuple[list[tuple[float, float, float]], float]] = []
    counts: dict[str, int] = {}

    for grp, items in grouped.items():
        bm = bmesh.new()
        n_segs = 0
        for item in items:
            pts = item.get("points", [])
            if len(pts) < 2:
                continue
            pts3d = compute_tunnel_centerline_3d(pts, grp, dem_raw, extent)
            w = float(item.get("width", 5.0))
            hw = (item.get("highway") or "").lower()
            is_major_road = grp in {"Tunnel_Kingsway_Airport", "Tunnel_Dudley_Ward_Way", "Tunnel_Keightley_Way"} or hw in {"motorway", "trunk", "primary", "secondary"}
            # Keep highway tunnels wide & tall (5.6 m tall), WWII/pedestrian tunnels compact (3.6 m tall)
            bore_w = max(w, 8.5) if (is_major_road and hw != "cycleway") else max(w, 3.6)
            bore_h = 5.6 if (is_major_road and hw != "cycleway") else 3.6
            if build_hollow_tunnel_tube(bm, pts3d, bore_w, bore_h) > 0:
                n_segs += 1
            _, should_carve = classify_tunnel_group(item)
            if should_carve and hw != "cycleway":
                carve_bores.append((pts3d, bore_w))

        if n_segs > 0:
            mesh = bpy.data.meshes.new(f"{grp}_Mesh")
            bm.to_mesh(mesh)
            bm.free()
            obj = bpy.data.objects.new(grp, mesh)
            obj.data.materials.append(mat_floor)
            obj.data.materials.append(mat_wall)
            col_tunnels.objects.link(obj)
            counts[grp] = n_segs
        else:
            bm.free()

    print(f"[BLENDER] Carving Arma 3 tunnel trenches for {len(carve_bores)} major road bores...")
    dem_carved = carve_tunnels_in_dem(dem_raw, extent, carve_bores)
    np.save(EXPORT_DIR / "gibraltar_24km_dem_tunnel_carved.npy", dem_carved)
    return dem_carved, counts


# ---------------------------------------------------------------------------
# Terrain Builders: Full Native 3.0 m HD Gibraltar + Cut-and-Cap + Outer Tiles
# ---------------------------------------------------------------------------
def build_hd_gibraltar_and_caps(
    dem_raw: np.ndarray,
    dem_carved: np.ndarray,
    extent: float,
    hd_sub_tiles: list[list[int]],
    hd_sat_dir: Path,
    col_hd: bpy.types.Collection,
    col_caps: bpy.types.Collection,
) -> tuple[int, int]:
    sub_m = extent / SUB_N  # 1,536.0 m
    res = 513  # 512 quads of exact 3.0 m x 3.0 m = 1:1 native 8192x8192 resolution!
    n_hd = 0
    n_caps = 0

    for sr, sc in hd_sub_tiles:
        x0, x1 = sc * sub_m, (sc + 1) * sub_m
        y0, y1 = sr * sub_m, (sr + 1) * sub_m

        xs = np.linspace(x0, x1, res, dtype=np.float32)
        ys = np.linspace(y0, y1, res, dtype=np.float32)
        gx, gy = np.meshgrid(xs, ys)
        gz_carved = sample_dem_bilinear(dem_carved, extent, gx, gy)
        gz_raw = sample_dem_bilinear(dem_raw, extent, gx, gy)

        gz_carved = np.where(gz_carved <= 0.05, -0.45, gz_carved).astype(np.float32)
        gz_raw_adj = np.where(gz_raw <= 0.05, -0.45, gz_raw).astype(np.float32)

        coords = np.empty((res * res, 3), dtype=np.float32)
        coords[:, 0] = gx.ravel()
        coords[:, 1] = gy.ravel()
        coords[:, 2] = gz_carved.ravel()

        r_idx = np.arange(res - 1, dtype=np.int32)[:, None]
        c_idx = np.arange(res - 1, dtype=np.int32)[None, :]
        v0 = (r_idx * res + c_idx).ravel()
        v1 = v0 + 1
        v2 = v0 + res + 1
        v3 = v0 + res
        n_quads = (res - 1) * (res - 1)

        loops = np.empty(n_quads * 4, dtype=np.int32)
        loops[0::4] = v0
        loops[1::4] = v1
        loops[2::4] = v2
        loops[3::4] = v3

        name = f"Gibraltar_HD_r{sr}_c{sc}"
        mesh = bpy.data.meshes.new(f"{name}_Mesh")
        mesh.vertices.add(res * res)
        mesh.vertices.foreach_set("co", coords.ravel())
        mesh.loops.add(n_quads * 4)
        mesh.loops.foreach_set("vertex_index", loops)
        mesh.polygons.add(n_quads)
        mesh.polygons.foreach_set("loop_start", np.arange(0, n_quads * 4, 4, dtype=np.int32))
        mesh.polygons.foreach_set("loop_total", np.full(n_quads, 4, dtype=np.int32))
        mesh.polygons.foreach_set("use_smooth", np.ones(n_quads, dtype=bool))

        uv_layer = mesh.uv_layers.new(name="UVMap")
        u_vert = ((coords[:, 0] - x0) / sub_m).astype(np.float32)
        v_vert = ((coords[:, 1] - y0) / sub_m).astype(np.float32)
        uvs = np.empty(n_quads * 4 * 2, dtype=np.float32)
        uvs[0::2] = u_vert[loops]
        uvs[1::2] = v_vert[loops]
        uv_layer.data.foreach_set("uv", uvs)
        mesh.update(calc_edges=True)

        mat = make_sat_material(f"Gibraltar_HD_Sat_r{sr}_c{sc}", hd_sat_dir / f"sat_hd_r{sr}_c{sc}.png")
        obj = bpy.data.objects.new(name, mesh)
        obj.data.materials.append(mat)
        col_hd.objects.link(obj)
        n_hd += 1

        # Generate Arma 3 Cut-and-Cap 3D roof cover mesh wherever this sub-tile was carved!
        carved_diff = (gz_raw_adj - gz_carved) > 0.35
        if carved_diff.any():
            # Include 2-cell overlap margin around carved trench so cap seals seamlessly over terrain edges
            q_mask = (
                carved_diff[:-1, :-1] | carved_diff[:-1, 1:] | carved_diff[1:, :-1] | carved_diff[1:, 1:]
            )
            # Dilate quad mask by 2 quads
            for _ in range(2):
                p = np.pad(q_mask, 1, mode="constant", constant_values=False)
                q_mask = p[:-2, 1:-1] | p[2:, 1:-1] | p[1:-1, :-2] | p[1:-1, 2:] | q_mask

            qr, qc = np.nonzero(q_mask)
            if len(qr) > 0:
                bm_cap = bmesh.new()
                uv_bm = bm_cap.loops.layers.uv.new("UVMap")
                vert_cache: dict[tuple[int, int], bmesh.types.BMVert] = {}

                def get_v(rr: int, cc: int) -> bmesh.types.BMVert:
                    key = (rr, cc)
                    if key not in vert_cache:
                        vert_cache[key] = bm_cap.verts.new(
                            (float(gx[rr, cc]), float(gy[rr, cc]), float(gz_raw_adj[rr, cc]) + 0.06)
                        )
                    return vert_cache[key]

                for rr, cc in zip(qr.tolist(), qc.tolist()):
                    v_a = get_v(rr, cc)
                    v_b = get_v(rr, cc + 1)
                    v_c = get_v(rr + 1, cc + 1)
                    v_d = get_v(rr + 1, cc)
                    try:
                        f = bm_cap.faces.new((v_a, v_b, v_c, v_d))
                        f.smooth = True
                        for lp in f.loops:
                            co = lp.vert.co
                            lp[uv_bm].uv = ((co.x - x0) / sub_m, (co.y - y0) / sub_m)
                    except ValueError:
                        pass

                cap_name = f"Tunnel_Cap_r{sr}_c{sc}"
                cap_mesh = bpy.data.meshes.new(f"{cap_name}_Mesh")
                bm_cap.to_mesh(cap_mesh)
                bm_cap.free()
                cap_obj = bpy.data.objects.new(cap_name, cap_mesh)
                cap_obj.data.materials.append(mat)
                col_caps.objects.link(cap_obj)
                n_caps += 1

    return n_hd, n_caps


def build_outer_terrain_tiles(
    dem_raw: np.ndarray,
    extent: float,
    hd_sub_tiles: list[list[int]],
    outer_sat_dir: Path,
    col_outer: bpy.types.Collection,
) -> int:
    """Build 16 outer 6,144 m tiles, omitting any quads covered by HD sub-tiles (zero overlap/Z-fighting!)."""
    tile_m = extent / TILES_N
    sub_m = extent / SUB_N
    hd_set = {(int(sr), int(sc)) for sr, sc in hd_sub_tiles}
    res = 257  # 256 quads of 24 m x 24 m per 6,144 m outer tile -> exact multiple of 4 (64 quads per sub-tile!)
    q_per_sub = (res - 1) // SUB_PER_TILE  # 64
    count = 0

    for r in range(TILES_N):
        for c in range(TILES_N):
            x0, x1 = c * tile_m, (c + 1) * tile_m
            y0, y1 = r * tile_m, (r + 1) * tile_m

            xs = np.linspace(x0, x1, res, dtype=np.float32)
            ys = np.linspace(y0, y1, res, dtype=np.float32)
            gx, gy = np.meshgrid(xs, ys)
            gz = sample_dem_bilinear(dem_raw, extent, gx, gy)
            gz = np.where(gz <= 0.05, -0.45, gz).astype(np.float32)

            coords = np.empty((res * res, 3), dtype=np.float32)
            coords[:, 0] = gx.ravel()
            coords[:, 1] = gy.ravel()
            coords[:, 2] = gz.ravel()

            # Mask out quads covered by HD Gibraltar sub-tiles!
            keep_q = np.ones((res - 1, res - 1), dtype=bool)
            for lsr in range(SUB_PER_TILE):
                for lsc in range(SUB_PER_TILE):
                    if (r * SUB_PER_TILE + lsr, c * SUB_PER_TILE + lsc) in hd_set:
                        keep_q[
                            lsr * q_per_sub : (lsr + 1) * q_per_sub,
                            lsc * q_per_sub : (lsc + 1) * q_per_sub,
                        ] = False

            qr, qc = np.nonzero(keep_q)
            n_quads = len(qr)
            if n_quads == 0:
                continue

            v0 = (qr * res + qc).astype(np.int32)
            v1 = v0 + 1
            v2 = v0 + res + 1
            v3 = v0 + res
            loops = np.empty(n_quads * 4, dtype=np.int32)
            loops[0::4] = v0
            loops[1::4] = v1
            loops[2::4] = v2
            loops[3::4] = v3

            name = f"Outer_Tile_r{r}_c{c}"
            mesh = bpy.data.meshes.new(f"{name}_Mesh")
            mesh.vertices.add(res * res)
            mesh.vertices.foreach_set("co", coords.ravel())
            mesh.loops.add(n_quads * 4)
            mesh.loops.foreach_set("vertex_index", loops)
            mesh.polygons.add(n_quads)
            mesh.polygons.foreach_set("loop_start", np.arange(0, n_quads * 4, 4, dtype=np.int32))
            mesh.polygons.foreach_set("loop_total", np.full(n_quads, 4, dtype=np.int32))
            mesh.polygons.foreach_set("use_smooth", np.ones(n_quads, dtype=bool))

            uv_layer = mesh.uv_layers.new(name="UVMap")
            u_vert = ((coords[:, 0] - x0) / tile_m).astype(np.float32)
            v_vert = ((coords[:, 1] - y0) / tile_m).astype(np.float32)
            uvs = np.empty(n_quads * 4 * 2, dtype=np.float32)
            uvs[0::2] = u_vert[loops]
            uvs[1::2] = v_vert[loops]
            uv_layer.data.foreach_set("uv", uvs)
            mesh.update(calc_edges=True)

            obj = bpy.data.objects.new(name, mesh)
            obj.data.materials.append(make_sat_material(f"Outer_Sat_r{r}_c{c}", outer_sat_dir / f"sat_r{r}_c{c}.png"))
            col_outer.objects.link(obj)
            count += 1
    return count


def build_water(extent: float, col: bpy.types.Collection) -> None:
    mesh = bpy.data.meshes.new("Gibraltar_Water_Mesh")
    mesh.from_pydata([(0.0, 0.0, 0.0), (extent, 0.0, 0.0), (extent, extent, 0.0), (0.0, extent, 0.0)], [], [(0, 1, 2, 3)])
    mesh.update()
    obj = bpy.data.objects.new("Gibraltar_Sea", mesh)
    col.objects.link(obj)
    obj.data.materials.append(make_material("Gibraltar_Sea_Mat", (0.015, 0.09, 0.19, 1.0), roughness=0.14, alpha=0.72))


def build_road_ribbon_mesh(
    name: str,
    features: list[dict],
    dem: np.ndarray,
    extent: float,
    z_offset: float,
    mat: bpy.types.Material,
    col: bpy.types.Collection,
) -> int:
    bm = bmesh.new()
    seg_count = 0
    for feat in features:
        pts = feat.get("points", [])
        if len(pts) < 2:
            continue
        half_w = float(feat.get("width", 5.0)) * 0.5
        arr = np.asarray(pts, dtype=np.float32)
        n_pts = len(arr)
        normals = np.zeros((n_pts, 2), dtype=np.float32)
        for i in range(n_pts):
            if i == 0:
                d = arr[1] - arr[0]
            elif i == n_pts - 1:
                d = arr[-1] - arr[-2]
            else:
                d = arr[i + 1] - arr[i - 1]
            ln = math.hypot(float(d[0]), float(d[1]))
            normals[i] = (-d[1] / ln, d[0] / ln) if ln >= 1e-4 else (0.0, 1.0)

        left_xy = np.clip(arr + normals * half_w, 0.0, extent)
        right_xy = np.clip(arr - normals * half_w, 0.0, extent)
        zl = sample_dem_bilinear(dem, extent, left_xy[:, 0], left_xy[:, 1]) + z_offset
        zr = sample_dem_bilinear(dem, extent, right_xy[:, 0], right_xy[:, 1]) + z_offset

        l_verts = [bm.verts.new((float(left_xy[i, 0]), float(left_xy[i, 1]), float(zl[i]))) for i in range(n_pts)]
        r_verts = [bm.verts.new((float(right_xy[i, 0]), float(right_xy[i, 1]), float(zr[i]))) for i in range(n_pts)]
        for i in range(n_pts - 1):
            try:
                bm.faces.new((l_verts[i], r_verts[i], r_verts[i + 1], l_verts[i + 1]))
                seg_count += 1
            except ValueError:
                pass

    if seg_count == 0:
        bm.free()
        return 0
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    mesh = bpy.data.meshes.new(f"{name}_Mesh")
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    obj.data.materials.append(mat)
    col.objects.link(obj)
    return seg_count


def build_roads(osm: dict, dem_raw: np.ndarray, extent: float, col: bpy.types.Collection) -> dict[str, int]:
    major_hw = {"motorway", "trunk", "primary", "secondary", "tertiary",
                "motorway_link", "trunk_link", "primary_link", "secondary_link", "tertiary_link"}
    major = [r for r in osm.get("roads", []) if r.get("highway") in major_hw]
    local_gib = []
    local_spain = []
    for r in osm.get("roads", []):
        if r.get("highway") in major_hw:
            continue
        p0 = r["points"][0]
        if p0[0] >= 16500.0 and p0[1] <= 10500.0:
            local_gib.append(r)
        else:
            local_spain.append(r)

    m_major = make_material("Road_Major_Asphalt", (0.14, 0.14, 0.15, 1.0), roughness=0.85)
    m_local = make_material("Road_Local_Asphalt", (0.24, 0.24, 0.25, 1.0), roughness=0.88)
    m_runway = make_material("Airport_Runway_Mat", (0.10, 0.11, 0.12, 1.0), roughness=0.80)
    m_pier = make_material("Harbour_Pier_Mat", (0.48, 0.47, 0.45, 1.0), roughness=0.85)

    return {
        "major_quads": build_road_ribbon_mesh("OSM_Roads_Major", major, dem_raw, extent, 0.40, m_major, col),
        "local_gib_quads": build_road_ribbon_mesh("OSM_Roads_Local_Gibraltar", local_gib, dem_raw, extent, 0.28, m_local, col),
        "local_spain_quads": build_road_ribbon_mesh("OSM_Roads_Local_Spain", local_spain, dem_raw, extent, 0.35, m_local, col),
        "runway_quads": build_road_ribbon_mesh("OSM_Airport_Runway", osm.get("runways", []), dem_raw, extent, 0.45, m_runway, col),
        "pier_quads": build_road_ribbon_mesh("OSM_Harbour_Piers", osm.get("piers", []), dem_raw, extent, 0.50, m_pier, col),
    }


def add_building_to_bmesh(
    bm: bmesh.types.BMesh,
    pts_2d: list[tuple[float, float]],
    z_base: float,
    z_top: float,
    roof_shape: str,
    roof_h: float,
    wall_mat_idx: int = 0,
    roof_mat_idx: int = 1,
) -> None:
    bot = [bm.verts.new((x, y, z_base)) for x, y in pts_2d]
    top = [bm.verts.new((x, y, z_top)) for x, y in pts_2d]
    n = len(pts_2d)
    for i in range(n):
        j = (i + 1) % n
        try:
            f = bm.faces.new((bot[i], bot[j], top[j], top[i]))
            f.material_index = wall_mat_idx
        except ValueError:
            pass

    if roof_shape in {"gabled", "hipped", "pyramidal", "pitched"} and n >= 3:
        rh = roof_h if roof_h > 0.5 else 2.2
        cx = sum(x for x, _ in pts_2d) / n
        cy = sum(y for _, y in pts_2d) / n
        apex = bm.verts.new((cx, cy, z_top + rh))
        for i in range(n):
            j = (i + 1) % n
            try:
                f = bm.faces.new((top[i], top[j], apex))
                f.material_index = roof_mat_idx
            except ValueError:
                pass
    else:
        try:
            f = bm.faces.new(top)
            f.material_index = roof_mat_idx
        except ValueError:
            pass


def clean_footprint(fp: list[list[float]], extent: float) -> tuple[list[tuple[float, float]], np.ndarray, np.ndarray] | None:
    if len(fp) < 3:
        return None
    arr = np.asarray(fp, dtype=np.float32)
    xs = np.clip(arr[:, 0], 0.0, extent)
    ys = np.clip(arr[:, 1], 0.0, extent)
    pts = []
    for x, y in zip(xs.tolist(), ys.tolist()):
        if not pts or abs(x - pts[-1][0]) > 0.1 or abs(y - pts[-1][1]) > 0.1:
            pts.append((x, y))
    if len(pts) >= 2 and abs(pts[0][0] - pts[-1][0]) <= 0.1 and abs(pts[0][1] - pts[-1][1]) <= 0.1:
        pts.pop()
    if len(pts) < 3:
        return None
    return pts, xs, ys


def safe_name(raw: str | None, btype: str, bid: int, is_part: bool) -> str:
    prefix = "Part_" if is_part else "Bldg_"
    if raw:
        clean = re.sub(r"[^A-Za-z0-9_]+", "_", raw).strip("_")[:36]
        if clean:
            return f"{prefix}{clean}_{bid}"
    return f"{prefix}{btype}_{bid}"


def build_buildings(osm: dict, dem_raw: np.ndarray, extent: float) -> dict[str, Any]:
    col_gib = get_or_create_collection("Buildings_Gibraltar")
    col_oldtown = get_or_create_collection("Gibraltar_OldTown_Castle", col_gib)
    col_harbour = get_or_create_collection("Gibraltar_Harbour_Runway", col_gib)
    col_south = get_or_create_collection("Gibraltar_South_Europa", col_gib)
    col_spain = get_or_create_collection("Buildings_Spain")

    mat_wall = make_material("Gibraltar_Wall_Mat", (0.86, 0.82, 0.75, 1.0), roughness=0.82)
    mat_roof = make_material("Gibraltar_Roof_Mat", (0.58, 0.34, 0.24, 1.0), roughness=0.85)
    mat_spain = make_material("Spain_Buildings_Mat", (0.80, 0.77, 0.72, 1.0), roughness=0.85)

    gib_count = 0
    for b in osm.get("buildings_gibraltar", []):
        res = clean_footprint(b.get("footprint", []), extent)
        if res is None:
            continue
        pts_world, xs, ys = res
        zs = sample_dem_bilinear(dem_raw, extent, xs, ys)
        min_h = float(b.get("min_height", 0.0))
        h = float(b.get("height", 8.5))

        cx = sum(x for x, _ in pts_world) / len(pts_world)
        cy = sum(y for _, y in pts_world) / len(pts_world)
        z_origin = float(zs.min())
        z_base_local = min_h if min_h > 0.0 else -2.0
        z_top_local = (float(zs.max()) - z_origin) + h

        pts_local = [(x - cx, y - cy) for x, y in pts_world]
        bm = bmesh.new()
        add_building_to_bmesh(
            bm, pts_local, z_base_local, z_top_local,
            b.get("roof_shape", "flat"), float(b.get("roof_height", 0.0)),
        )
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        name = safe_name(b.get("name"), b.get("type", "yes"), int(b["id"]), bool(b.get("is_part")))
        mesh = bpy.data.meshes.new(f"{name}_Mesh")
        bm.to_mesh(mesh)
        bm.free()

        obj = bpy.data.objects.new(name, mesh)
        obj.location = (cx, cy, z_origin)
        obj.data.materials.append(mat_wall)
        obj.data.materials.append(mat_roof)

        if cy > 9300.0 or cx < 18250.0:
            col_harbour.objects.link(obj)
        elif cy < 6600.0:
            col_south.objects.link(obj)
        else:
            col_oldtown.objects.link(obj)
        gib_count += 1

    # Batched Spanish town districts (toggleable per town for 60 FPS!)
    spain_counts = {}
    for district, bldgs in osm.get("buildings_spain_districts", {}).items():
        if not bldgs:
            continue
        bm_sp = bmesh.new()
        cnt = 0
        for b in bldgs:
            res = clean_footprint(b.get("footprint", []), extent)
            if res is None:
                continue
            pts_world, xs, ys = res
            zs = sample_dem_bilinear(dem_raw, extent, xs, ys)
            z_base = float(zs.min()) - 2.0
            z_top = float(zs.max()) + float(b.get("height", 8.5))
            add_building_to_bmesh(bm_sp, pts_world, z_base, z_top, "flat", 0.0, 0, 0)
            cnt += 1
        if cnt > 0:
            bmesh.ops.recalc_face_normals(bm_sp, faces=bm_sp.faces)
            mesh_sp = bpy.data.meshes.new(f"{district}_Buildings_Mesh")
            bm_sp.to_mesh(mesh_sp)
            bm_sp.free()
            obj_sp = bpy.data.objects.new(f"{district}_Buildings", mesh_sp)
            obj_sp.data.materials.append(mat_spain)
            col_spain.objects.link(obj_sp)
            spain_counts[district] = cnt
        else:
            bm_sp.free()

    return {"gibraltar_individual_objects": gib_count, "spain_districts": spain_counts}


def setup_camera_lighting_viewport() -> None:
    scene = bpy.context.scene
    scene.unit_settings.system = "METRIC"
    scene.unit_settings.scale_length = 1.0

    sun_data = bpy.data.lights.new("Gibraltar_Sun", type="SUN")
    sun_data.energy = 3.5
    sun_obj = bpy.data.objects.new("Gibraltar_Sun", sun_data)
    sun_obj.location = (12000.0, 8000.0, 5000.0)
    sun_obj.rotation_euler = Euler((math.radians(48.0), math.radians(12.0), math.radians(-130.0)), "XYZ")
    scene.collection.objects.link(sun_obj)

    cam_pos = Vector((14200.0, 5200.0, 1750.0))
    target = Vector((18700.0, 8400.0, 140.0))
    rot_quat = (target - cam_pos).normalized().to_track_quat("-Z", "Y")

    cam_data = bpy.data.cameras.new("Gibraltar_Overview_Cam")
    cam_data.lens = 32.0
    cam_data.clip_start = 1.0
    cam_data.clip_end = 100000.0
    cam_obj = bpy.data.objects.new("Gibraltar_Overview_Cam", cam_data)
    cam_obj.location = cam_pos
    cam_obj.rotation_euler = rot_quat.to_euler()
    scene.collection.objects.link(cam_obj)
    scene.camera = cam_obj

    for screen in bpy.data.screens:
        for area in screen.areas:
            if area.type == "VIEW_3D":
                for space in area.spaces:
                    if space.type == "VIEW_3D":
                        space.clip_start = 1.0
                        space.clip_end = 100000.0
                        space.shading.type = "MATERIAL"
                        space.shading.color_type = "TEXTURE"
                        r3d = space.region_3d
                        if r3d:
                            r3d.view_perspective = "PERSP"
                            r3d.view_location = target
                            r3d.view_distance = (target - cam_pos).length
                            r3d.view_rotation = rot_quat


def main() -> None:
    manifest = json.loads((EXPORT_DIR / "manifest.json").read_text(encoding="utf-8"))
    cf = manifest["coordinate_frame"]
    extent = float(cf["extent_m"])
    hd_sub_tiles = cf["hd_sub_tiles"]

    print("[BLENDER] Loading 8192x8192 DEM & full 24.58 km OSM...")
    dem_raw = np.load(EXPORT_DIR / "gibraltar_24km_dem.npy")
    osm = json.loads((EXPORT_DIR / "gibraltar_24km_osm.json").read_text(encoding="utf-8"))

    clear_scene()

    col_hd = get_or_create_collection("Terrain_Gibraltar_HD")
    col_outer = get_or_create_collection("Terrain_Outer_Tiles")
    col_tunnels = get_or_create_collection("Tunnels_3D")
    col_caps = get_or_create_collection("Tunnels_Arma_CutCap")
    col_water = get_or_create_collection("Water")
    col_roads = get_or_create_collection("OSM_Roads")

    print("[BLENDER] Building hollow 3D tunnels & carving Arma 3 heightmap trenches...")
    dem_carved, tunnel_stats = build_tunnels_and_carve(osm, dem_raw, extent, col_tunnels)

    print("[BLENDER] Building 8 HD Gibraltar sub-tiles (full 3.0 m mesh + 0.25 m/px sat) & tunnel roof caps...")
    n_hd, n_caps = build_hd_gibraltar_and_caps(
        dem_raw, dem_carved, extent, hd_sub_tiles, EXPORT_DIR / "sat_tiles_hd", col_hd, col_caps
    )

    print("[BLENDER] Building outer Bay/Spain terrain tiles (zero overlap cutout)...")
    n_outer = build_outer_terrain_tiles(dem_raw, extent, hd_sub_tiles, EXPORT_DIR / "sat_tiles", col_outer)

    print("[BLENDER] Building Water plane at Z=0...")
    build_water(extent, col_water)

    print("[BLENDER] Building surface-only width-accurate road ribbons...")
    road_stats = build_roads(osm, dem_raw, extent, col_roads)

    print("[BLENDER] Building per-building Gibraltar objects + all Spanish town districts...")
    bldg_stats = build_buildings(osm, dem_raw, extent)

    print("[BLENDER] Configuring lighting, camera, and viewport (clip_end=100000)...")
    setup_camera_lighting_viewport()

    BLEND_OUT.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_OUT))
    print(f"[BLENDER] Saved -> {BLEND_OUT}")
    print(f"[BLENDER] Done: hd_tiles={n_hd}, tunnel_caps={n_caps}, outer_tiles={n_outer}")
    print(f"[BLENDER] Tunnels: {tunnel_stats}")
    print(f"[BLENDER] Roads: {road_stats}")
    print(f"[BLENDER] Buildings: {bldg_stats}")


if __name__ == "__main__":
    main()
