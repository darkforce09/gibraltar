//! Stage 3 orthographic facade projection, opening detection, 3D architectural stamping,
//! exterior stair stepping, and optional enterable interior shell construction.

pub mod detect;
pub mod ortho;
pub mod pipeline;
pub mod stamp;

pub use detect::detect_facade_openings;
pub use ortho::{OrthoFacade, project_facade_ortho};
pub use pipeline::{
    AnalyzedFacadeSummary, DetectedOpening, FacadeBuildingMeta, FacadeBuildingOutput, FacadeConfig,
    InteriorFloorSlabMeta, InteriorMode, OpeningKind, SteppedStairMeta,
    build_facade_detailed_building,
};
