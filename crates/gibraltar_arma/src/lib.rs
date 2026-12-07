//! Arma 3 terrain, satellite layer, road shapefile, WRP binary (`8WVR`/`OPRW v25`),
//! config generation, and external toolchain (`hemtt`, `rubin`, `armake2`) adapters.

#![forbid(unsafe_code)]

pub mod configs;
pub mod error;
pub mod imagery;
pub mod roads;
pub mod toolchain;
pub mod wrp;

pub use error::{ArmaError, ArmaResult};
