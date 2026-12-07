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
import random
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
DEM_49KM_PATH = _CFG["dem_49km_raw_su"]
OUTER_BUILDINGS_PATH = _CFG["outer_buildings_cache_json"]
OUTER_ROADS_PATH = _CFG["outer_roads_cache_json"]
WORLD_LAYERS_DIR = _CFG["world_layers_dir"]
ASSETS_SRC_DIR = _CFG["assets_src_dir"]
PLACEMENTS_JSON = _CFG["placements_custom_json"]
BLEND_OUT = _CFG["output_blend"] or (_CFG["blend_dir"] / "gibraltar_24km.blend")

TILES_N = int(_CFG["tiles_n"])
SUB_PER_TILE = int(_CFG["sub_per_tile"])
SUB_N = TILES_N * SUB_PER_TILE
WORLD_SHIFT_E = float(_CFG["world_shift_easting_m"])
WORLD_SHIFT_N = float(_CFG["world_shift_northing_m"])
WORLD_GRID_N = int(_CFG["world_grid_size"])
WORLD_CELL_M = float(_CFG["world_cell_size_m"])
WORLD_EXTENT_M = WORLD_GRID_N * WORLD_CELL_M
WORLD_SAT_RES_M = float(_CFG["world_sat_res_m"])
WORLD_TILE_SIZE_PX = int(_CFG["world_tile_size_px"])
WORLD_STEP_PX = int(_CFG["world_step_px"])
WORLD_NUM_TILES = int(_CFG["world_num_tiles"])
WORLD_HDR_GAIN = float(_CFG["world_hdr_gain"])
WORLD_HDR_GAMMA = float(_CFG["world_hdr_gamma"])
P3D_HDR_GAIN = float(_CFG["p3d_hdr_gain"])
P3D_HDR_GAMMA = float(_CFG["p3d_hdr_gamma"])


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


def make_sat_material(
    name: str,
    png_path: Path,
    inv_hdr_gain: float | None = None,
    inv_hdr_gamma: float | None = None,
) -> bpy.types.Material:
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Roughness"].default_value = 0.92
    if "Specular IOR Level" in bsdf.inputs:
        bsdf.inputs["Specular IOR Level"].default_value = 0.08
    tex = nt.nodes.new("ShaderNodeTexImage")
    tex.location = (-560, 260)
    img = bpy.data.images.load(str(png_path), check_existing=True)
    img.colorspace_settings.name = "sRGB"
    tex.image = img
    if inv_hdr_gain is not None and inv_hdr_gamma is not None and inv_hdr_gain > 0.05 and inv_hdr_gamma > 0.05:
        scale_node = nt.nodes.new("ShaderNodeVectorMath")
        scale_node.operation = "SCALE"
        scale_node.location = (-320, 260)
        scale_node.inputs["Scale"].default_value = 1.0 / inv_hdr_gain
        gamma_node = nt.nodes.new("ShaderNodeGamma")
        gamma_node.location = (-140, 260)
        gamma_node.inputs["Gamma"].default_value = 1.0 / inv_hdr_gamma
        nt.links.new(tex.outputs["Color"], scale_node.inputs[0])
        nt.links.new(scale_node.outputs["Vector"], gamma_node.inputs["Color"])
        nt.links.new(gamma_node.outputs["Color"], bsdf.inputs["Base Color"])
    else:
        nt.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    nt.nodes.active = tex
    return mat


def sample_dem_49km_su_grid(dem_su: np.ndarray, wx: np.ndarray, wy: np.ndarray) -> np.ndarray:
    """Vectorized bilinear lookup on south-up 16384x16384 f32 49.15 km DEM."""
    col = np.clip(wx / WORLD_CELL_M, 0.0, WORLD_GRID_N - 1.0001)
    row = np.clip(wy / WORLD_CELL_M, 0.0, WORLD_GRID_N - 1.0001)
    c0 = np.floor(col).astype(np.int32)
    r0 = np.floor(row).astype(np.int32)
    fx = (col - c0).astype(np.float32)
    fy = (row - r0).astype(np.float32)
    z00 = dem_su[r0, c0]
    z10 = dem_su[r0, c0 + 1]
    z01 = dem_su[r0 + 1, c0]
    z11 = dem_su[r0 + 1, c0 + 1]
    return (
        z00 * (1.0 - fx) * (1.0 - fy)
        + z10 * fx * (1.0 - fy)
        + z01 * (1.0 - fx) * fy
        + z11 * fx * fy
    ).astype(np.float32)


def sample_dem_49km_su_scalar(dem_su: np.ndarray, wx: float, wy: float) -> float:
    col = wx / WORLD_CELL_M
    row = wy / WORLD_CELL_M
    c0 = max(0, min(WORLD_GRID_N - 2, int(math.floor(col))))
    r0 = max(0, min(WORLD_GRID_N - 2, int(math.floor(row))))
    fx = max(0.0, min(1.0, col - c0))
    fy = max(0.0, min(1.0, row - r0))
    z00 = float(dem_su[r0, c0])
    z10 = float(dem_su[r0, c0 + 1])
    z01 = float(dem_su[r0 + 1, c0])
    z11 = float(dem_su[r0 + 1, c0 + 1])
    return (
        z00 * (1.0 - fx) * (1.0 - fy)
        + z10 * fx * (1.0 - fy)
        + z01 * (1.0 - fx) * fy
        + z11 * fx * fy
    )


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


def build_strait_49km_ring(
    dem_su: np.ndarray,
    core_extent: float,
    layers_dir: Path,
    col_ring: bpy.types.Collection,
) -> int:
    """
    Build the outer 49.15 km Strait of Gibraltar terrain ring from the 13x13 PNOA/Esri layer tiles
    at exact 48.0 m quad spacing (exact integer divisor of both 3,840 m layer tiles and the
    [14496..39072] x [24576..49152] 24.58 km core cutout -> zero gap, zero overlap/Z-fighting!).
    Vertices are shifted into canonical 24.58 km core-local space (`core = world - (shift_e, shift_n)`).
    """
    if not layers_dir.is_dir():
        return 0
    step_m = WORLD_STEP_PX * WORLD_SAT_RES_M
    tile_span_m = WORLD_TILE_SIZE_PX * WORLD_SAT_RES_M
    half_ov_m = ((WORLD_TILE_SIZE_PX - WORLD_STEP_PX) // 2) * WORLD_SAT_RES_M
    quad_m = 48.0

    core_wx0 = WORLD_SHIFT_E
    core_wx1 = WORLD_SHIFT_E + core_extent
    core_wy0 = WORLD_SHIFT_N
    core_wy1 = WORLD_SHIFT_N + core_extent
    count = 0

    for tx in range(WORLD_NUM_TILES):
        wx0 = max(0.0, tx * step_m)
        wx1 = min(WORLD_EXTENT_M, (tx + 1) * step_m)
        nx = int(round((wx1 - wx0) / quad_m)) + 1
        if nx < 2:
            continue
        img_wx0 = tx * step_m - half_ov_m
        img_wx1 = img_wx0 + tile_span_m

        for ty in range(WORLD_NUM_TILES):
            wy_north = min(WORLD_EXTENT_M, WORLD_EXTENT_M - ty * step_m)
            wy_south = max(0.0, WORLD_EXTENT_M - (ty + 1) * step_m)
            ny = int(round((wy_north - wy_south) / quad_m)) + 1
            if ny < 2:
                continue

            # Skip tiles completely inside the 24.58 km core
            if wx0 >= core_wx0 and wx1 <= core_wx1 and wy_south >= core_wy0 and wy_north <= core_wy1:
                continue

            png_path = layers_dir / f"s_{tx:03d}_{ty:03d}_lco.png"
            if not png_path.is_file():
                continue

            xs_w = np.linspace(wx0, wx1, nx, dtype=np.float64)
            ys_w = np.linspace(wy_south, wy_north, ny, dtype=np.float64)
            gx_w, gy_w = np.meshgrid(xs_w, ys_w)

            # Quad centers in 49 km world space; mask out any quad inside the 24.58 km core
            qcx = 0.5 * (xs_w[:-1] + xs_w[1:])[None, :]
            qcy = 0.5 * (ys_w[:-1] + ys_w[1:])[:, None]
            in_core = (qcx > core_wx0) & (qcx < core_wx1) & (qcy > core_wy0) & (qcy < core_wy1)
            qr, qc = np.nonzero(~in_core)
            n_quads = len(qr)
            if n_quads == 0:
                continue

            gz = sample_dem_49km_su_grid(dem_su, gx_w, gy_w)
            gz = np.where(gz <= 0.05, -0.45, gz).astype(np.float32)

            coords = np.empty((ny * nx, 3), dtype=np.float32)
            coords[:, 0] = (gx_w - WORLD_SHIFT_E).ravel().astype(np.float32)
            coords[:, 1] = (gy_w - WORLD_SHIFT_N).ravel().astype(np.float32)
            coords[:, 2] = gz.ravel()

            v0 = (qr * nx + qc).astype(np.int32)
            v1 = v0 + 1
            v2 = v0 + nx + 1
            v3 = v0 + nx
            loops = np.empty(n_quads * 4, dtype=np.int32)
            loops[0::4] = v0
            loops[1::4] = v1
            loops[2::4] = v2
            loops[3::4] = v3

            name = f"Strait49_Tile_{tx:02d}_{ty:02d}"
            mesh = bpy.data.meshes.new(f"{name}_Mesh")
            mesh.vertices.add(ny * nx)
            mesh.vertices.foreach_set("co", coords.ravel())
            mesh.loops.add(n_quads * 4)
            mesh.loops.foreach_set("vertex_index", loops)
            mesh.polygons.add(n_quads)
            mesh.polygons.foreach_set("loop_start", np.arange(0, n_quads * 4, 4, dtype=np.int32))
            mesh.polygons.foreach_set("loop_total", np.full(n_quads, 4, dtype=np.int32))
            mesh.polygons.foreach_set("use_smooth", np.ones(n_quads, dtype=bool))

            img_wy_north = WORLD_EXTENT_M - (ty * step_m - half_ov_m)
            img_wy_south = img_wy_north - tile_span_m
            u_vert = ((gx_w.ravel() - img_wx0) / (img_wx1 - img_wx0)).astype(np.float32)
            v_vert = ((gy_w.ravel() - img_wy_south) / (img_wy_north - img_wy_south)).astype(np.float32)
            uvs = np.empty(n_quads * 4 * 2, dtype=np.float32)
            uvs[0::2] = u_vert[loops]
            uvs[1::2] = v_vert[loops]
            uv_layer = mesh.uv_layers.new(name="UVMap")
            uv_layer.data.foreach_set("uv", uvs)
            mesh.update(calc_edges=True)

            mat = make_sat_material(
                f"Strait49_Sat_{tx:02d}_{ty:02d}",
                png_path,
                inv_hdr_gain=WORLD_HDR_GAIN,
                inv_hdr_gamma=WORLD_HDR_GAMMA,
            )
            obj = bpy.data.objects.new(name, mesh)
            obj.data.materials.append(mat)
            col_ring.objects.link(obj)
            count += 1
    return count


def build_water(extent: float, col: bpy.types.Collection, full_49km: bool = False) -> None:
    mesh = bpy.data.meshes.new("Gibraltar_Water_Mesh")
    if full_49km:
        x0, x1 = -WORLD_SHIFT_E, WORLD_EXTENT_M - WORLD_SHIFT_E
        y0, y1 = -WORLD_SHIFT_N, WORLD_EXTENT_M - WORLD_SHIFT_N
    else:
        x0, x1, y0, y1 = 0.0, extent, 0.0, extent
    mesh.from_pydata([(x0, y0, 0.0), (x1, y0, 0.0), (x1, y1, 0.0), (x0, y1, 0.0)], [], [(0, 1, 2, 3)])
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


def build_outer_strait_roads(
    dem_su: np.ndarray,
    outer_roads_path: Path,
    col: bpy.types.Collection,
) -> int:
    """Build surface-conforming road ribbons for outer 49.15 km Strait highways (Tarifa, Ceuta, Morocco)."""
    if not outer_roads_path.is_file():
        return 0
    ways = json.loads(outer_roads_path.read_text(encoding="utf-8"))
    if not isinstance(ways, list) or not ways:
        return 0

    width_by_hw = {
        "motorway": 12.0,
        "motorway_link": 9.0,
        "trunk": 10.0,
        "trunk_link": 8.0,
        "primary": 9.0,
        "primary_link": 7.5,
        "secondary": 7.5,
        "secondary_link": 6.5,
        "tertiary": 6.5,
        "tertiary_link": 5.5,
    }
    bm = bmesh.new()
    seg_count = 0
    for way in ways:
        pts = way.get("pts", [])
        if len(pts) < 2:
            continue
        half_w = width_by_hw.get(str(way.get("hw", "")), 7.0) * 0.5
        arr = np.asarray(pts, dtype=np.float64)
        n_pts = len(arr)
        normals = np.zeros((n_pts, 2), dtype=np.float64)
        for i in range(n_pts):
            if i == 0:
                d = arr[1] - arr[0]
            elif i == n_pts - 1:
                d = arr[-1] - arr[-2]
            else:
                d = arr[i + 1] - arr[i - 1]
            ln = math.hypot(float(d[0]), float(d[1]))
            normals[i] = (-d[1] / ln, d[0] / ln) if ln >= 1e-4 else (0.0, 1.0)

        left_w = np.clip(arr + normals * half_w, 0.0, WORLD_EXTENT_M)
        right_w = np.clip(arr - normals * half_w, 0.0, WORLD_EXTENT_M)
        zl = sample_dem_49km_su_grid(dem_su, left_w[:, 0], left_w[:, 1]) + 0.55
        zr = sample_dem_49km_su_grid(dem_su, right_w[:, 0], right_w[:, 1]) + 0.55

        l_verts = [
            bm.verts.new((float(left_w[i, 0] - WORLD_SHIFT_E), float(left_w[i, 1] - WORLD_SHIFT_N), float(zl[i])))
            for i in range(n_pts)
        ]
        r_verts = [
            bm.verts.new((float(right_w[i, 0] - WORLD_SHIFT_E), float(right_w[i, 1] - WORLD_SHIFT_N), float(zr[i])))
            for i in range(n_pts)
        ]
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
    mesh = bpy.data.meshes.new("OSM_Roads_Strait_Outer_Mesh")
    bm.to_mesh(mesh)
    bm.free()
    mat = bpy.data.materials.get("Road_Major_Asphalt") or make_material(
        "Road_Major_Asphalt", (0.14, 0.14, 0.15, 1.0), roughness=0.85
    )
    obj = bpy.data.objects.new("OSM_Roads_Strait_Outer", mesh)
    obj.data.materials.append(mat)
    col.objects.link(obj)
    return seg_count


def _convex_hull_2d(pts: list[tuple[float, float]]) -> list[tuple[float, float]]:
    uniq = sorted(set(pts))
    if len(uniq) <= 2:
        return uniq

    def cross(o: tuple[float, float], a: tuple[float, float], b: tuple[float, float]) -> float:
        return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])

    lower: list[tuple[float, float]] = []
    for p in uniq:
        while len(lower) >= 2 and cross(lower[-2], lower[-1], p) <= 0.0:
            lower.pop()
        lower.append(p)
    upper: list[tuple[float, float]] = []
    for p in reversed(uniq):
        while len(upper) >= 2 and cross(upper[-2], upper[-1], p) <= 0.0:
            upper.pop()
        upper.append(p)
    return lower[:-1] + upper[:-1]


def _compute_min_obb_2d(
    pts: list[tuple[float, float]],
) -> tuple[float, float, float, float, float] | None:
    hull = _convex_hull_2d(pts)
    n = len(hull)
    if n < 3:
        return None
    best_area = float("inf")
    best: tuple[float, float, float, float, float] | None = None
    for i in range(n):
        x0, y0 = hull[i]
        x1, y1 = hull[(i + 1) % n]
        dx, dy = x1 - x0, y1 - y0
        elen = math.hypot(dx, dy)
        if elen < 1e-6:
            continue
        ux, uy = dx / elen, dy / elen
        vx, vy = -uy, ux
        min_u = min_v = float("inf")
        max_u = max_v = float("-inf")
        for px, py in hull:
            pu = px * ux + py * uy
            pv = px * vx + py * vy
            if pu < min_u:
                min_u = pu
            if pu > max_u:
                max_u = pu
            if pv < min_v:
                min_v = pv
            if pv > max_v:
                max_v = pv
        w = max_u - min_u
        l = max_v - min_v
        area = w * l
        if area < best_area:
            best_area = area
            cu = 0.5 * (min_u + max_u)
            cv = 0.5 * (min_v + max_v)
            cx = cu * ux + cv * vx
            cy = cu * uy + cv * vy
            yaw = math.atan2(uy, ux)
            best = (cx, cy, w, l, yaw)
    return best


def _find_layer_collection(lc: bpy.types.LayerCollection, name: str) -> bpy.types.LayerCollection | None:
    if lc.collection.name == name:
        return lc
    for child in lc.children:
        found = _find_layer_collection(child, name)
        if found is not None:
            return found
    return None


def _build_mockup_obb_mesh(
    name: str,
    records: list[dict[str, Any]],
    dem_su: np.ndarray,
    in_world_space: bool,
    exclusions_world: list[tuple[float, float, float]],
    mat: bpy.types.Material,
    col: bpy.types.Collection,
    rng: random.Random,
) -> int:
    """Vectorized NumPy OBB mockup cube mesh builder positioned in canonical core-local space."""
    grid_n = 8
    n_walls = 12
    shift_x = 0.0 if in_world_space else WORLD_SHIFT_E
    shift_y = 0.0 if in_world_space else WORLD_SHIFT_N

    def swatch_uvs(pidx: int) -> tuple[float, float, float, float]:
        r_i = pidx // grid_n
        c_i = pidx % grid_n
        u0 = (c_i + 0.15) / grid_n
        u1 = (c_i + 0.85) / grid_n
        v1 = 1.0 - (r_i + 0.15) / grid_n
        v0 = 1.0 - (r_i + 0.85) / grid_n
        return (u0, v0, u1, v1)

    cube_faces = np.array(
        [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ],
        dtype=np.int32,
    )
    verts_list: list[list[float]] = []
    uvs_list: list[float] = []
    placed = 0

    for b in records:
        ring = b.get("footprint") or b.get("ring") or b.get("pts") or b.get("coords")
        if not ring or len(ring) < 3:
            continue
        pts = [(float(p[0]) + shift_x, float(p[1]) + shift_y) for p in ring]
        if len(pts) >= 2 and abs(pts[0][0] - pts[-1][0]) < 1e-4 and abs(pts[0][1] - pts[-1][1]) < 1e-4:
            pts = pts[:-1]
        if len(pts) < 3:
            continue
        obb = _compute_min_obb_2d(pts)
        if obb is None:
            continue
        cx, cy, w, l, yaw = obb
        if w < 1.8 or l < 1.8 or (w * l) < 5.0:
            continue
        if not (40.0 <= cx <= WORLD_EXTENT_M - 40.0 and 40.0 <= cy <= WORLD_EXTENT_M - 40.0):
            continue
        if exclusions_world and any(
            (cx - hx) ** 2 + (cy - hy) ** 2 < hr * hr for hx, hy, hr in exclusions_world
        ):
            continue

        hw = 0.5 * w
        hl = 0.5 * l
        ca = math.cos(yaw)
        sa = math.sin(yaw)
        corners = [
            (cx + sx * hw * ca - sy * hl * sa, cy + sx * hw * sa + sy * hl * ca)
            for sx, sy in ((-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0))
        ]
        zs = [sample_dem_49km_su_scalar(dem_su, px, py) for px, py in corners]
        zs.append(sample_dem_49km_su_scalar(dem_su, cx, cy))
        z_ground_top = max(zs)
        if z_ground_top < 0.2:
            continue

        h = max(3.5, min(65.0, float(b.get("height") or b.get("height_m") or 8.0)))
        z_base = min(zs) - 2.5
        z_top = z_ground_top + h

        is_tall = h > 16.0 or (w * l) > 600.0
        wall_idx = rng.randrange(n_walls)
        roof_idx = n_walls + (rng.choice([2, 3, 5]) if is_tall else rng.choice([0, 1, 4]))
        wu0, wv0, wu1, wv1 = swatch_uvs(wall_idx)
        ru0, rv0, ru1, rv1 = swatch_uvs(roof_idx)

        for px, py in corners:
            verts_list.append([px - WORLD_SHIFT_E, py - WORLD_SHIFT_N, z_base])
        for px, py in corners:
            verts_list.append([px - WORLD_SHIFT_E, py - WORLD_SHIFT_N, z_top])

        w_quad = [wu0, wv0, wu1, wv0, wu1, wv1, wu0, wv1]
        r_quad = [ru0, rv0, ru1, rv0, ru1, rv1, ru0, rv1]
        uvs_list.extend(w_quad)
        uvs_list.extend(r_quad)
        uvs_list.extend(w_quad)
        uvs_list.extend(w_quad)
        uvs_list.extend(w_quad)
        uvs_list.extend(w_quad)
        placed += 1

    mesh = bpy.data.meshes.new(f"{name}_Mesh")
    if placed > 0:
        verts_arr = np.asarray(verts_list, dtype=np.float32)
        offsets = (np.arange(placed, dtype=np.int32) * 8)[:, None, None]
        faces_arr = (cube_faces[None, :, :] + offsets).reshape(-1, 4)
        n_polys = placed * 6

        mesh.vertices.add(len(verts_arr))
        mesh.vertices.foreach_set("co", verts_arr.ravel())
        mesh.loops.add(n_polys * 4)
        mesh.loops.foreach_set("vertex_index", faces_arr.ravel())
        mesh.polygons.add(n_polys)
        mesh.polygons.foreach_set("loop_start", np.arange(n_polys, dtype=np.int32) * 4)
        mesh.polygons.foreach_set("loop_total", np.full(n_polys, 4, dtype=np.int32))

        uv_layer = mesh.uv_layers.new(name="UVMap")
        uv_layer.data.foreach_set("uv", np.asarray(uvs_list, dtype=np.float32))
        mesh.update()

    mesh.materials.append(mat)
    obj = bpy.data.objects.new(name, mesh)
    col.objects.link(obj)
    return placed


def build_mockup_cubes_49km(osm: dict, dem_su: np.ndarray) -> dict[str, int]:
    """
    Build OBB building mockup cubes matching the published v0.1.0 Workshop mod:
      - Mockups_Outer_Strait (Ceuta, Tarifa, Morocco): visible by default
      - Mockups_Core_24km (Gibraltar + 6 Spanish districts): toggleable (excluded by default to avoid
        overlapping Buildings_Gibraltar and Buildings_Spain)
    """
    col_root = get_or_create_collection("Buildings_Mockup_Cubes_49km")
    col_outer = get_or_create_collection("Mockups_Outer_Strait", col_root)
    col_core = get_or_create_collection("Mockups_Core_24km", col_root)

    pal_png = ASSETS_SRC_DIR / "skyline" / "gibraltar_palette_co.png"
    if pal_png.is_file():
        mat = make_sat_material(
            "Mockup_Cubes_Palette_Mat",
            pal_png,
            inv_hdr_gain=P3D_HDR_GAIN,
            inv_hdr_gamma=P3D_HDR_GAMMA,
        )
    else:
        mat = make_material("Mockup_Cubes_Palette_Mat", (0.82, 0.78, 0.72, 1.0), roughness=0.85)

    exclusions_world: list[tuple[float, float, float]] = []
    if PLACEMENTS_JSON.is_file():
        manifest = json.loads(PLACEMENTS_JSON.read_text(encoding="utf-8"))
        for group in ("heroes", "authored"):
            for h in manifest.get(group, []):
                exclusions_world.append(
                    (
                        float(h["x"]) + WORLD_SHIFT_E,
                        float(h["z"]) + WORLD_SHIFT_N,
                        float(h.get("exclude_radius_m", 25.0)),
                    )
                )

    rng = random.Random(1704)
    counts = {"outer_strait": 0, "core_gibraltar": 0, "core_spain": 0}

    if OUTER_BUILDINGS_PATH.is_file():
        outer_bldgs = json.loads(OUTER_BUILDINGS_PATH.read_text(encoding="utf-8"))
        if isinstance(outer_bldgs, list) and outer_bldgs:
            counts["outer_strait"] = _build_mockup_obb_mesh(
                "Mockups_Outer_Strait_Ceuta_Tarifa_Morocco",
                outer_bldgs,
                dem_su,
                True,
                [],
                mat,
                col_outer,
                rng,
            )

    counts["core_gibraltar"] = _build_mockup_obb_mesh(
        "Mockups_Core_Gibraltar",
        osm.get("buildings_gibraltar", []),
        dem_su,
        False,
        exclusions_world,
        mat,
        col_core,
        rng,
    )

    for district, bldgs in sorted(osm.get("buildings_spain_districts", {}).items()):
        if isinstance(bldgs, list) and bldgs:
            counts["core_spain"] += _build_mockup_obb_mesh(
                f"Mockups_Core_Spain_{district}",
                bldgs,
                dem_su,
                False,
                [],
                mat,
                col_core,
                rng,
            )

    # Exclude Mockups_Core_24km by default so it doesn't overlap Buildings_Gibraltar / Buildings_Spain
    core_lc = _find_layer_collection(bpy.context.view_layer.layer_collection, "Mockups_Core_24km")
    if core_lc is not None:
        core_lc.exclude = True

    return counts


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
    col_ring_49 = get_or_create_collection("Terrain_Strait_49km_Ring")
    col_tunnels = get_or_create_collection("Tunnels_3D")
    col_caps = get_or_create_collection("Tunnels_Arma_CutCap")
    col_water = get_or_create_collection("Water")
    col_roads = get_or_create_collection("OSM_Roads")

    has_49km_dem = DEM_49KM_PATH.is_file()
    dem_49_su = (
        np.memmap(str(DEM_49KM_PATH), dtype="<f4", mode="r", shape=(WORLD_GRID_N, WORLD_GRID_N))
        if has_49km_dem
        else None
    )

    print("[BLENDER] Building hollow 3D tunnels & carving Arma 3 heightmap trenches...")
    dem_carved, tunnel_stats = build_tunnels_and_carve(osm, dem_raw, extent, col_tunnels)

    print("[BLENDER] Building 8 HD Gibraltar sub-tiles (full 3.0 m mesh + 0.25 m/px sat) & tunnel roof caps...")
    n_hd, n_caps = build_hd_gibraltar_and_caps(
        dem_raw, dem_carved, extent, hd_sub_tiles, EXPORT_DIR / "sat_tiles_hd", col_hd, col_caps
    )

    print("[BLENDER] Building outer Bay/Spain terrain tiles (zero overlap cutout)...")
    n_outer = build_outer_terrain_tiles(dem_raw, extent, hd_sub_tiles, EXPORT_DIR / "sat_tiles", col_outer)

    n_ring_49 = 0
    if dem_49_su is not None:
        print("[BLENDER] Building outer 49.15 km Strait satellite ring (zero 24 km core overlap)...")
        n_ring_49 = build_strait_49km_ring(dem_49_su, extent, WORLD_LAYERS_DIR, col_ring_49)

    print("[BLENDER] Building Water plane at Z=0...")
    build_water(extent, col_water, full_49km=has_49km_dem)

    print("[BLENDER] Building surface-only width-accurate road ribbons...")
    road_stats = build_roads(osm, dem_raw, extent, col_roads)
    if dem_49_su is not None:
        road_stats["strait_outer_quads"] = build_outer_strait_roads(dem_49_su, OUTER_ROADS_PATH, col_roads)

    print("[BLENDER] Building per-building Gibraltar objects + all Spanish town districts...")
    bldg_stats = build_buildings(osm, dem_raw, extent)

    mockup_stats: dict[str, int] = {}
    if dem_49_su is not None:
        print("[BLENDER] Building 49.15 km OBB building mockup cubes (outer Strait visible + core toggleable)...")
        mockup_stats = build_mockup_cubes_49km(osm, dem_49_su)

    print("[BLENDER] Configuring lighting, camera, and viewport (clip_end=100000)...")
    setup_camera_lighting_viewport()

    BLEND_OUT.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.wm.save_as_mainfile(filepath=str(BLEND_OUT), compress=True)
    print(f"[BLENDER] Saved -> {BLEND_OUT}")
    print(f"[BLENDER] Done: hd_tiles={n_hd}, tunnel_caps={n_caps}, outer_tiles={n_outer}, ring_49km_tiles={n_ring_49}")
    print(f"[BLENDER] Tunnels: {tunnel_stats}")
    print(f"[BLENDER] Roads: {road_stats}")
    print(f"[BLENDER] Buildings: {bldg_stats}")
    print(f"[BLENDER] Mockups 49km: {mockup_stats}")


if __name__ == "__main__":
    main()
