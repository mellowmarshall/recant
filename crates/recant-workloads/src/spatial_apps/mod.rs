#![doc = "Edition 2028 application pipelines with bounded reversible SPSC links."]

mod aead_island;
mod auv_ekf_island;
mod hetero_dsp_island;
mod qconv_tile_island;
mod report;
pub mod run;

pub use crate::spatial_pipelines::{Policy, Schedule};
pub use aead_island::{SealedPacket, aead_island};
pub use auv_ekf_island::{Fix, Navigation, auv_ekf_island, navigation_run};
pub use hetero_dsp_island::{SCALE, hetero_dsp_island};
pub use qconv_tile_island::qconv_tile_island;
pub use report::{Report, verify};
pub use run::{Error, Link, Run};
