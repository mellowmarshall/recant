#![doc = "Checked Edition 2028 GDSII, DEF and SPEF packages for two-tier spatial dies."]

mod assemble;
mod def_emit;
mod def_verify;
mod digest;
mod gds_emit;
mod gds_verify;
mod geometry;
mod report;
mod spef_emit;
mod spef_verify;

pub use assemble::{Tapeout, assemble, assemble_routed};
pub use gds_verify::GdsStats;
pub use report::package;
pub use spef_verify::NetTotals;

use crate::spatial_links::SpatialLinkError::{self, Invalid};
use geometry::{Bounds, Mask, Point, Trace};

type Result<T> = std::result::Result<T, SpatialLinkError>;

fn require(ok: bool, message: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Invalid(message.into()))
    }
}
