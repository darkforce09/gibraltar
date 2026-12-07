//! Arma 3 `8WVR` source world writer, streaming `f32` heightfield sampler, and `OPRW v25` peak capper.

pub mod oprw;
pub mod writer;

#[cfg(test)]
mod tests;

pub use oprw::{OprwPeakCapStats, cap_oprw_peaks};
pub use writer::{
    RawF32Heightfield, WrpHeaderSpec, WrpObjectPlacement, build_layer_material_indices,
    build_layer_material_names, write_8wvr_from_raw_file, write_8wvr_from_slice,
};
