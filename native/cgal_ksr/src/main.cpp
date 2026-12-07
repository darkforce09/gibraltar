#include <CGAL/Exact_predicates_inexact_constructions_kernel.h>
#include <CGAL/Kinetic_surface_reconstruction_3.h>
#include <CGAL/Point_set_3.h>
#include <CGAL/Point_set_3/IO.h>
#include <CGAL/Polygon_mesh_processing/connected_components.h>
#include <CGAL/Polygon_mesh_processing/orientation.h>
#include <CGAL/Polygon_mesh_processing/polygon_soup_to_polygon_mesh.h>
#include <CGAL/Polygon_mesh_processing/repair_polygon_soup.h>
#include <CGAL/Polygon_mesh_processing/stitch_borders.h>
#include <CGAL/Surface_mesh.h>
#include <CGAL/boost/graph/Euler_operations.h>

#include <boost/program_options.hpp>
#include <nlohmann/json.hpp>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <map>
#include <set>
#include <string>
#include <unordered_map>
#include <vector>

namespace po = boost::program_options;
namespace PMP = CGAL::Polygon_mesh_processing;
using json = nlohmann::json;

using Kernel = CGAL::Exact_predicates_inexact_constructions_kernel;
using FT = typename Kernel::FT;
using Point_3 = typename Kernel::Point_3;
using Vector_3 = typename Kernel::Vector_3;
using Plane_3 = typename Kernel::Plane_3;
using Point_set = CGAL::Point_set_3<Point_3>;
using Point_map = typename Point_set::Point_map;
using Normal_map = typename Point_set::Vector_map;
using KSR = CGAL::Kinetic_surface_reconstruction_3<Kernel, Point_set, Point_map, Normal_map>;
using KSP = CGAL::Kinetic_space_partition_3<Kernel>;
using Surface_mesh = CGAL::Surface_mesh<Point_3>;

struct Vec3 {
    double x, y, z;
};

static Vec3 sub(const Vec3& a, const Vec3& b) { return {a.x - b.x, a.y - b.y, a.z - b.z}; }
static double dot(const Vec3& a, const Vec3& b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
static Vec3 cross(const Vec3& a, const Vec3& b) {
    return {a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x};
}
static double norm(const Vec3& a) { return std::sqrt(dot(a, a)); }
static Vec3 normalize(const Vec3& a) {
    double n = norm(a);
    if (n < 1e-12) return {0.0, 0.0, 1.0};
    return {a.x / n, a.y / n, a.z / n};
}
static Vec3 to_vec3(const Point_3& p) {
    return {CGAL::to_double(p.x()), CGAL::to_double(p.y()), CGAL::to_double(p.z())};
}

struct FaceGeomInfo {
    Vec3 normal;
    Vec3 centroid;
    double area;
    Vec3 origin;
    Vec3 u_axis;
    Vec3 v_axis;
    double width_m;
    double height_m;
};

// Computes Newell polygon normal, area, centroid, and a canonical architectural 2D basis
// (origin, u_axis, v_axis, width_m, height_m) ready for orthographic facade projection.
static FaceGeomInfo compute_face_geom(const std::vector<Vec3>& pts) {
    FaceGeomInfo info{};
    if (pts.size() < 3) {
        info.normal = {0, 0, 1};
        info.u_axis = {1, 0, 0};
        info.v_axis = {0, 1, 0};
        return info;
    }

    // Newell normal
    Vec3 n_acc{0, 0, 0};
    Vec3 c_acc{0, 0, 0};
    for (std::size_t i = 0; i < pts.size(); ++i) {
        const Vec3& a = pts[i];
        const Vec3& b = pts[(i + 1) % pts.size()];
        n_acc.x += (a.y - b.y) * (a.z + b.z);
        n_acc.y += (a.z - b.z) * (a.x + b.x);
        n_acc.z += (a.x - b.x) * (a.y + b.y);
        c_acc.x += a.x;
        c_acc.y += a.y;
        c_acc.z += a.z;
    }
    info.area = 0.5 * norm(n_acc);
    info.normal = normalize(n_acc);
    info.centroid = {
        c_acc.x / static_cast<double>(pts.size()),
        c_acc.y / static_cast<double>(pts.size()),
        c_acc.z / static_cast<double>(pts.size()),
    };

    // Canonical architectural 2D frame:
    // - Near-vertical walls (|nz| < 0.34): v_axis strictly +Z up, u_axis horizontal (right-handed).
    // - Sloped roofs (0.34 <= |nz| < 0.96): u_axis horizontal along eaves, v_axis up-slope.
    // - Horizontal roofs/terraces (|nz| >= 0.96): u_axis along +X, v_axis orthogonal in plane.
    Vec3 world_z{0.0, 0.0, 1.0};
    if (std::abs(info.normal.z) < 0.96) {
        Vec3 u = normalize(cross(world_z, info.normal));
        Vec3 v = normalize(cross(info.normal, u));
        if (v.z < 0.0) {
            u = {-u.x, -u.y, -u.z};
            v = {-v.x, -v.y, -v.z};
        }
        info.u_axis = u;
        info.v_axis = v;
    } else {
        Vec3 ref_x{1.0, 0.0, 0.0};
        Vec3 v = normalize(cross(info.normal, ref_x));
        Vec3 u = normalize(cross(v, info.normal));
        info.u_axis = u;
        info.v_axis = v;
    }

    double min_u = 1e30, max_u = -1e30;
    double min_v = 1e30, max_v = -1e30;
    for (const auto& p : pts) {
        Vec3 rel = sub(p, info.centroid);
        double u = dot(rel, info.u_axis);
        double v = dot(rel, info.v_axis);
        min_u = std::min(min_u, u);
        max_u = std::max(max_u, u);
        min_v = std::min(min_v, v);
        max_v = std::max(max_v, v);
    }
    info.origin = {
        info.centroid.x + min_u * info.u_axis.x + min_v * info.v_axis.x,
        info.centroid.y + min_u * info.u_axis.y + min_v * info.v_axis.y,
        info.centroid.z + min_u * info.u_axis.z + min_v * info.v_axis.z,
    };
    info.width_m = std::max(0.0, max_u - min_u);
    info.height_m = std::max(0.0, max_v - min_v);
    return info;
}

struct PlaneInfo {
    int id;
    Vec3 normal;
    double d; // nx*x + ny*y + nz*z + d = 0
};

static int match_or_mint_plane(
    const FaceGeomInfo& fg,
    std::vector<PlaneInfo>& planes,
    double angle_cos_thresh = 0.9945, // ~6 deg
    double dist_thresh = 0.12
) {
    int best_id = -1;
    double best_score = 1e30;
    for (const auto& pl : planes) {
        double c = std::abs(dot(fg.normal, pl.normal));
        if (c < angle_cos_thresh) continue;
        double dist = std::abs(dot(fg.centroid, pl.normal) + pl.d);
        if (dist <= dist_thresh && dist < best_score) {
            best_score = dist;
            best_id = pl.id;
        }
    }
    if (best_id >= 0) return best_id;

    int new_id = static_cast<int>(planes.size());
    double d = -dot(fg.normal, fg.centroid);
    planes.push_back(PlaneInfo{new_id, fg.normal, d});
    return new_id;
}

// Safely merges adjacent coplanar faces that share the same plane_id without ever creating
// interior holes or non-manifold pinch vertices.
static std::size_t merge_coplanar_faces(
    Surface_mesh& mesh,
    Surface_mesh::Property_map<Surface_mesh::Face_index, int>& plane_map
) {
    std::size_t merges = 0;
    bool changed = true;
    int max_passes = 32;

    while (changed && max_passes-- > 0) {
        changed = false;
        std::vector<Surface_mesh::Edge_index> edges(mesh.edges_begin(), mesh.edges_end());
        for (auto e : edges) {
            if (mesh.is_removed(e) || mesh.is_border(e)) continue;
            auto h = mesh.halfedge(e);
            auto ho = mesh.opposite(h);
            auto f1 = mesh.face(h);
            auto f2 = mesh.face(ho);
            if (f1 == Surface_mesh::null_face() || f2 == Surface_mesh::null_face() || f1 == f2) {
                continue;
            }
            if (plane_map[f1] != plane_map[f2]) continue;

            // Require f1 and f2 to share ONLY this single edge and NO additional vertices beyond
            // source(h) and target(h), guaranteeing the merged face remains a simple polygon.
            auto va = mesh.source(h);
            auto vb = mesh.target(h);
            int shared_edges = 0;
            std::set<Surface_mesh::Vertex_index> f1_verts;
            for (auto hf : CGAL::halfedges_around_face(h, mesh)) {
                if (mesh.face(mesh.opposite(hf)) == f2) {
                    shared_edges++;
                }
                f1_verts.insert(mesh.target(hf));
            }
            if (shared_edges != 1) continue;

            int shared_verts = 0;
            for (auto hf : CGAL::halfedges_around_face(ho, mesh)) {
                if (f1_verts.count(mesh.target(hf))) {
                    shared_verts++;
                }
            }
            if (shared_verts != 2) continue;

            // Ensure neither va nor vb becomes an isolated degree-1 spur after joining.
            if (mesh.degree(va) < 3 || mesh.degree(vb) < 3) continue;

            int pid = plane_map[f1];
            auto kept_h = CGAL::Euler::join_face(h, mesh);
            plane_map[mesh.face(kept_h)] = pid;
            merges++;
            changed = true;
        }
    }
    mesh.collect_garbage();
    return merges;
}

// Removes redundant collinear vertices strictly inside a polygon boundary ring,
// never dropping a vertex shared by >= 3 mesh edges (which would create T-junctions).
static std::vector<std::size_t> simplify_collinear_ring(
    const std::vector<std::size_t>& ring,
    const std::vector<Vec3>& verts,
    const std::vector<std::size_t>* vtx_degrees = nullptr
) {
    if (ring.size() <= 3) return ring;
    std::vector<std::size_t> out;
    out.reserve(ring.size());
    const std::size_t n = ring.size();
    for (std::size_t i = 0; i < n; ++i) {
        if (vtx_degrees && (*vtx_degrees)[ring[i]] > 2) {
            out.push_back(ring[i]);
            continue;
        }
        const Vec3& prev = verts[ring[(i + n - 1) % n]];
        const Vec3& curr = verts[ring[i]];
        const Vec3& next = verts[ring[(i + 1) % n]];
        Vec3 e1 = sub(curr, prev);
        Vec3 e2 = sub(next, curr);
        double l1 = norm(e1);
        double l2 = norm(e2);
        if (l1 < 1e-6 || l2 < 1e-6) continue;
        double c = dot(e1, e2) / (l1 * l2);
        if (c > 0.9998) continue; // Collinear within ~1 deg
        out.push_back(ring[i]);
    }
    return out.size() >= 3 ? out : ring;
}

int main(int argc, char** argv) {
    std::string input_path;
    std::string output_obj;
    std::string output_meta;
    double max_distance = 0.25;
    double max_angle = 18.0;
    std::size_t min_region_size = 40;
    double angle_tolerance = 8.0;
    double max_offset = 0.15;
    std::size_t k_intersections = 2;
    double lambda = 0.72;
    std::string mode = "ground";
    bool reorient_bbox = false;
    bool regularize_symmetry = true;
    bool no_merge = false;

    po::options_description desc("CGAL 6.2 Kinetic Surface Reconstruction worker");
    desc.add_options()
        ("help,h", "show help")
        ("input", po::value<std::string>(&input_path)->required(), "input oriented point cloud (.ply/.xyz)")
        ("output-obj", po::value<std::string>(&output_obj)->required(), "output reconstructed polygon mesh (.obj)")
        ("output-meta", po::value<std::string>(&output_meta)->required(), "output planes & semantic frame metadata (.json)")
        ("max-distance", po::value<double>(&max_distance)->default_value(0.25), "region growing max point-to-plane distance (m)")
        ("max-angle", po::value<double>(&max_angle)->default_value(18.0), "region growing max normal angle (deg)")
        ("min-region-size", po::value<std::size_t>(&min_region_size)->default_value(40), "minimum points per detected plane")
        ("angle-tolerance", po::value<double>(&angle_tolerance)->default_value(8.0), "regularization angle tolerance (deg)")
        ("max-offset", po::value<double>(&max_offset)->default_value(0.15), "coplanarity max offset (m)")
        ("k-intersections", po::value<std::size_t>(&k_intersections)->default_value(2), "kinetic partition max intersections k")
        ("lambda", po::value<double>(&lambda)->default_value(0.72), "min-cut data vs simplicity weight in [0, 1)")
        ("mode", po::value<std::string>(&mode)->default_value("ground"), "reconstruction mode: ground | closed")
        ("reorient-bbox", po::bool_switch(&reorient_bbox), "reorient KSR bounding box instead of keeping OBB axes")
        ("no-axis-symmetry", po::bool_switch()->default_value(false), "disable Z-axis symmetry regularization")
        ("no-merge", po::bool_switch(&no_merge), "skip post-KSR coplanar face merging");

    po::variables_map vm;
    try {
        po::store(po::parse_command_line(argc, argv, desc), vm);
        if (vm.count("help")) {
            std::cout << desc << "\n";
            return 0;
        }
        po::notify(vm);
        if (vm["no-axis-symmetry"].as<bool>()) {
            regularize_symmetry = false;
        }
    } catch (const std::exception& ex) {
        std::cerr << "argument error: " << ex.what() << "\n";
        return 2;
    }

    const auto t0 = std::chrono::steady_clock::now();

    Point_set point_set;
    if (!CGAL::IO::read_point_set(input_path, point_set)) {
        std::cerr << "error: failed to read point set from " << input_path << "\n";
        return 1;
    }
    if (point_set.empty() || !point_set.has_normal_map()) {
        std::cerr << "error: input point set must be non-empty and contain oriented normals\n";
        return 1;
    }

    auto param = CGAL::parameters::maximum_distance(max_distance)
                     .maximum_angle(max_angle)
                     .minimum_region_size(min_region_size)
                     .reorient_bbox(reorient_bbox)
                     .regularize_parallelism(true)
                     .regularize_orthogonality(true)
                     .regularize_coplanarity(true)
                     .regularize_axis_symmetry(regularize_symmetry)
                     .symmetry_direction(Vector_3(0.0, 0.0, 1.0))
                     .angle_tolerance(angle_tolerance)
                     .maximum_offset(max_offset);

    KSR ksr(point_set, param);
    ksr.detection_and_partition(k_intersections, param);

    const auto& detected = ksr.detected_planar_shapes();
    std::vector<PlaneInfo> planes;
    planes.reserve(detected.size() + 8);
    for (std::size_t i = 0; i < detected.size(); ++i) {
        const Plane_3& p = detected[i];
        Vec3 n{CGAL::to_double(p.a()), CGAL::to_double(p.b()), CGAL::to_double(p.c())};
        double len = norm(n);
        if (len < 1e-12) continue;
        planes.push_back(PlaneInfo{
            static_cast<int>(planes.size()),
            {n.x / len, n.y / len, n.z / len},
            CGAL::to_double(p.d()) / len,
        });
    }

    std::vector<Point_3> soup_vtx;
    std::vector<std::vector<std::size_t>> soup_polys;

    if (mode == "closed") {
        // Force all 6 bounding-box faces to outside (false) so min-cut produces a strictly
        // closed, watertight architectural solid (required for Arma 3 ShadowVolume & Geometry LODs).
        std::map<KSP::Face_support, bool> external_nodes = {
            {KSP::ZMIN, false},
            {KSP::ZMAX, false},
            {KSP::XMIN, false},
            {KSP::XMAX, false},
            {KSP::YMIN, false},
            {KSP::YMAX, false},
        };
        ksr.reconstruct(lambda, external_nodes, std::back_inserter(soup_vtx), std::back_inserter(soup_polys));
    } else if (mode == "ground") {
        ksr.reconstruct_with_ground(lambda, std::back_inserter(soup_vtx), std::back_inserter(soup_polys));
    } else {
        std::cerr << "error: invalid --mode `" << mode << "`; expected `ground` or `closed`\n";
        return 2;
    }

    if (soup_polys.empty()) {
        std::cerr << "error: CGAL KSR produced 0 polygons (detected_planes=" << detected.size() << ")\n";
        return 3;
    }

    // Repair and build a manifold Surface_mesh when possible so we can merge coplanar faces cleanly.
    PMP::repair_polygon_soup(soup_vtx, soup_polys);
    bool is_manifold = PMP::is_polygon_soup_a_polygon_mesh(soup_polys);
    if (!is_manifold) {
        PMP::orient_polygon_soup(soup_vtx, soup_polys);
        is_manifold = PMP::is_polygon_soup_a_polygon_mesh(soup_polys);
    }

    std::vector<Vec3> out_verts;
    struct OutFace {
        int plane_id;
        std::vector<std::size_t> indices;
        FaceGeomInfo geom;
    };
    std::vector<OutFace> out_faces;
    bool is_closed = false;
    std::size_t merged_edges = 0;

    if (is_manifold) {
        Surface_mesh mesh;
        PMP::polygon_soup_to_polygon_mesh(soup_vtx, soup_polys, mesh);
        PMP::stitch_borders(mesh);
        is_closed = CGAL::is_closed(mesh);

        // Enforce exact outward face orientation per connected component using the Gauss
        // Divergence Theorem on exact Newell oriented polygon areas (valid for arbitrary concave
        // n-gon faces, unlike PMP::is_outward_oriented which assumes triangulated faces).
        auto fcc_map = mesh.add_property_map<Surface_mesh::Face_index, std::size_t>("f:cc", 0).first;
        std::size_t num_cc = PMP::connected_components(mesh, fcc_map);
        std::vector<double> cc_signed_vol(num_cc, 0.0);
        for (auto f : mesh.faces()) {
            std::vector<Vec3> fpts;
            for (auto v : CGAL::vertices_around_face(mesh.halfedge(f), mesh)) {
                fpts.push_back(to_vec3(mesh.point(v)));
            }
            if (fpts.size() < 3) continue;
            Vec3 n_acc{0, 0, 0};
            for (std::size_t i = 0; i < fpts.size(); ++i) {
                const Vec3& a = fpts[i];
                const Vec3& b = fpts[(i + 1) % fpts.size()];
                n_acc.x += (a.y - b.y) * (a.z + b.z);
                n_acc.y += (a.z - b.z) * (a.x + b.x);
                n_acc.z += (a.x - b.x) * (a.y + b.y);
            }
            // Exact signed volume contribution = dot(p0, Newell_2A) / 6.0
            cc_signed_vol[fcc_map[f]] += dot(fpts[0], n_acc) / 6.0;
        }
        for (std::size_t cc = 0; cc < num_cc; ++cc) {
            if (cc_signed_vol[cc] < 0.0) {
                std::vector<Surface_mesh::Face_index> flip_faces;
                for (auto f : mesh.faces()) {
                    if (fcc_map[f] == cc) flip_faces.push_back(f);
                }
                PMP::reverse_face_orientations(flip_faces, mesh);
            }
        }
        mesh.remove_property_map(fcc_map);

        auto plane_prop = mesh.add_property_map<Surface_mesh::Face_index, int>("f:plane_id", -1).first;
        for (auto f : mesh.faces()) {
            std::vector<Vec3> fpts;
            for (auto v : CGAL::vertices_around_face(mesh.halfedge(f), mesh)) {
                fpts.push_back(to_vec3(mesh.point(v)));
            }
            FaceGeomInfo fg = compute_face_geom(fpts);
            plane_prop[f] = match_or_mint_plane(fg, planes);
        }

        if (!no_merge) {
            merged_edges = merge_coplanar_faces(mesh, plane_prop);
        }

        // Compact vertices and export clean faces (preserving vertex degrees to avoid T-junctions).
        std::unordered_map<std::size_t, std::size_t> v_remap;
        std::vector<std::size_t> vtx_degrees;
        out_verts.reserve(mesh.number_of_vertices());
        vtx_degrees.reserve(mesh.number_of_vertices());
        for (auto v : mesh.vertices()) {
            v_remap[v.idx()] = out_verts.size();
            out_verts.push_back(to_vec3(mesh.point(v)));
            vtx_degrees.push_back(mesh.degree(v));
        }

        out_faces.reserve(mesh.number_of_faces());
        for (auto f : mesh.faces()) {
            std::vector<std::size_t> ring;
            for (auto v : CGAL::vertices_around_face(mesh.halfedge(f), mesh)) {
                ring.push_back(v_remap[v.idx()]);
            }
            ring = simplify_collinear_ring(ring, out_verts, &vtx_degrees);
            if (ring.size() < 3) continue;
            std::vector<Vec3> fpts;
            fpts.reserve(ring.size());
            for (auto idx : ring) fpts.push_back(out_verts[idx]);
            FaceGeomInfo fg = compute_face_geom(fpts);
            if (fg.area < 1e-6) continue;
            out_faces.push_back(OutFace{plane_prop[f], std::move(ring), fg});
        }
    } else {
        out_verts.reserve(soup_vtx.size());
        for (const auto& p : soup_vtx) out_verts.push_back(to_vec3(p));
        out_faces.reserve(soup_polys.size());
        for (const auto& poly : soup_polys) {
            auto ring = simplify_collinear_ring(poly, out_verts);
            if (ring.size() < 3) continue;
            std::vector<Vec3> fpts;
            fpts.reserve(ring.size());
            for (auto idx : ring) fpts.push_back(out_verts[idx]);
            FaceGeomInfo fg = compute_face_geom(fpts);
            if (fg.area < 1e-6) continue;
            int pid = match_or_mint_plane(fg, planes);
            out_faces.push_back(OutFace{pid, std::move(ring), fg});
        }
    }

    // Write clean Wavefront OBJ grouped by plane_id.
    {
        std::ofstream obj(output_obj);
        if (!obj) {
            std::cerr << "error: cannot write " << output_obj << "\n";
            return 1;
        }
        obj << std::fixed << std::setprecision(6);
        obj << "# CGAL 6.2 Kinetic Surface Reconstruction output\n";
        for (const auto& v : out_verts) {
            obj << "v " << v.x << " " << v.y << " " << v.z << "\n";
        }
        int last_pid = -999999;
        for (const auto& f : out_faces) {
            if (f.plane_id != last_pid) {
                obj << "g plane_" << f.plane_id << "\n";
                last_pid = f.plane_id;
            }
            obj << "f";
            for (auto idx : f.indices) {
                obj << " " << (idx + 1);
            }
            obj << "\n";
        }
    }

    std::size_t output_triangles = 0;
    json faces_json = json::array();
    for (std::size_t fi = 0; fi < out_faces.size(); ++fi) {
        const auto& f = out_faces[fi];
        output_triangles += (f.indices.size() >= 3) ? (f.indices.size() - 2) : 0;
        faces_json.push_back({
            {"face_id", fi},
            {"plane_id", f.plane_id},
            {"vertex_indices", f.indices},
            {"normal", {f.geom.normal.x, f.geom.normal.y, f.geom.normal.z}},
            {"area_m2", f.geom.area},
            {"centroid", {f.geom.centroid.x, f.geom.centroid.y, f.geom.centroid.z}},
            {"origin", {f.geom.origin.x, f.geom.origin.y, f.geom.origin.z}},
            {"u_axis", {f.geom.u_axis.x, f.geom.u_axis.y, f.geom.u_axis.z}},
            {"v_axis", {f.geom.v_axis.x, f.geom.v_axis.y, f.geom.v_axis.z}},
            {"width_m", f.geom.width_m},
            {"height_m", f.geom.height_m},
        });
    }

    json planes_json = json::array();
    for (const auto& pl : planes) {
        planes_json.push_back({
            {"plane_id", pl.id},
            {"normal", {pl.normal.x, pl.normal.y, pl.normal.z}},
            {"d", pl.d},
        });
    }

    const auto t1 = std::chrono::steady_clock::now();
    const auto elapsed_ms = std::chrono::duration_cast<std::chrono::milliseconds>(t1 - t0).count();

    json meta = {
        {"input_points", point_set.size()},
        {"detected_planes", detected.size()},
        {"total_planes", planes.size()},
        {"merged_coplanar_edges", merged_edges},
        {"output_vertices", out_verts.size()},
        {"output_polygons", out_faces.size()},
        {"output_triangles", output_triangles},
        {"is_manifold", is_manifold},
        {"is_closed", is_closed},
        {"elapsed_ms", elapsed_ms},
        {"parameters", {
            {"max_distance", max_distance},
            {"max_angle", max_angle},
            {"min_region_size", min_region_size},
            {"angle_tolerance", angle_tolerance},
            {"max_offset", max_offset},
            {"k_intersections", k_intersections},
            {"lambda", lambda},
            {"mode", mode},
            {"reorient_bbox", reorient_bbox},
            {"regularize_symmetry", regularize_symmetry},
        }},
        {"planes", planes_json},
        {"faces", faces_json},
    };

    {
        std::ofstream mf(output_meta);
        if (!mf) {
            std::cerr << "error: cannot write " << output_meta << "\n";
            return 1;
        }
        mf << meta.dump(2) << "\n";
    }

    std::cout << "cgal_ksr ok: pts=" << point_set.size()
              << " planes=" << detected.size()
              << " polys=" << out_faces.size()
              << " tris=" << output_triangles
              << " closed=" << (is_closed ? "true" : "false")
              << " ms=" << elapsed_ms << "\n";
    return 0;
}
