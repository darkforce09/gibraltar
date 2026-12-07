# `gibraltar_arma` (`arma`)

Arma 3 terrain, imagery, road, WRP binary, config, and external toolchain domain crate.

## Contents

- `src/imagery/` — Arma 3 HDR calibration, ocean feathering, parallel Lanczos-3 Web Mercator-to-UTM reprojection, 4-material surface masks, Bohemia `ImageryTiler` 13×13 grid specs, PNOA/HD compositing, and `.rvmat` rendering.
- `src/roads/` — Iterative Ramer-Douglas-Peucker simplification, binary Esri Shapefile (`.shp`/`.shx`/`.dbf`) writer with `+200 km` false easting, and declarative `roadslib.cfg` renderer.
- `src/wrp/` — Streaming `8WVR` writer and paged `f32` heightfield reader (zero `memmap2`), plus `OPRW v25` `ABPacket` peak capping.
- `src/configs/` — `gibraltar_assets/config.cpp`, `gibraltar/config.cpp`, `names.hpp`, and `@gibraltar/mod.cpp` renderers.
- `src/toolchain/` — Typed wrappers around `hemtt`, `rubin`, `armake2`, and optional Wine `binarize_x64.exe`.
