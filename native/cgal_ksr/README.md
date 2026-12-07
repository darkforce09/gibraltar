# `cgal_ksr` (CGAL 6.2 Kinetic Surface Reconstruction Worker)

Standalone C++20 CLI executable implementing CGAL 6.2 `Kinetic_surface_reconstruction_3` over oriented point clouds (`.ply`) to emit watertight low-poly architectural meshes (`.obj`) and plane-semantics metadata (`.json`).

## Build

```bash
cmake -S native/cgal_ksr -B native/cgal_ksr/build -G Ninja
cmake --build native/cgal_ksr/build -j4
./native/cgal_ksr/build/cgal_ksr --help
```

Invoked automatically by `gibraltar buildings reconstruct` (override binary path with `GIBRALTAR_CGAL_KSR_BIN` in `.env` if needed).
