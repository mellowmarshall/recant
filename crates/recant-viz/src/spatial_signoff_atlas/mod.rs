#![doc = "Edition 2028 spatial signoff across independent analytical benchmark suites."]

mod bundle;
mod data;
mod reliability_svg;
mod schedule_svg;
mod svg;
mod thermal_svg;

pub use bundle::Bundle;
pub use data::{Aging, Cryo, Load, Schedule, Telemetry, Thermal};
use std::{fmt, fs, io, path::Path};

#[doc = "Maximum combined number of FIFO runs, aging cases, operating points and schedule pairs."]
pub const MAX_ROWS: usize = 256;
#[doc = "One standalone panel per signoff domain."]
pub const MAX_PANELS: usize = 3;
#[doc = "Paired process draws per aging scenario in the canonical screening run."]
pub const SAMPLES: usize = 16;

#[doc = "Capture, validation, geometry or output failure. No partial model is rendered."]
#[derive(Debug)]
pub enum SignoffAtlasError {
    #[doc = "A live model could not complete."]
    Model(String),
    #[doc = "A required data series is absent."]
    Empty(&'static str),
    #[doc = "The aggregate row budget was exceeded."]
    TooManyRows(usize),
    #[doc = "A label, key or physical constraint is invalid."]
    Invalid(&'static str),
    #[doc = "A supplied or derived metric is not finite."]
    NonFinite(&'static str),
    #[doc = "A plotted coordinate is outside the canvas or non-finite."]
    Coordinate,
    #[doc = "An output directory or file could not be written."]
    Io(io::Error),
}

impl fmt::Display for SignoffAtlasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Model(e) => write!(f, "model failure: {e}"),
            Self::Empty(field) => write!(f, "missing {field}"),
            Self::TooManyRows(n) => write!(f, "{n} rows exceed the limit of {MAX_ROWS}"),
            Self::Invalid(field) => write!(f, "invalid {field}"),
            Self::NonFinite(field) => write!(f, "non-finite {field}"),
            Self::Coordinate => f.write_str("invalid SVG coordinate"),
            Self::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SignoffAtlasError {}

#[doc = "Validated, ordered telemetry and its matched full-burst EDP ratios."]
#[derive(Debug)]
pub struct Atlas {
    data: Telemetry,
    ratios: Vec<f64>,
}

#[doc = "Run the three live suites in process, including structural deck checks."]
pub fn capture_canonical() -> Result<Telemetry, SignoffAtlasError> {
    data::capture()
}

#[doc = "Check all inputs and join each depth to its workload and fabric baseline."]
pub fn build_atlas(mut data: Telemetry) -> Result<Atlas, SignoffAtlasError> {
    let ratios = data.validate_and_order()?;
    Ok(Atlas { data, ratios })
}

#[doc = "Render all documents from the same checked snapshot."]
pub fn render_bundle(atlas: &Atlas) -> Result<Bundle, SignoffAtlasError> {
    bundle::render(atlas)
}

#[doc = "Render before writing any file. Only fixed asset names are used."]
pub fn export_dir(atlas: &Atlas, dir: impl AsRef<Path>) -> Result<(), SignoffAtlasError> {
    let bundle = render_bundle(atlas)?;
    let dir = dir.as_ref();
    fs::create_dir_all(dir).map_err(SignoffAtlasError::Io)?;
    for (name, contents) in bundle.svgs.into_iter().chain([
        ("index.html", bundle.html),
        ("manifest.json", bundle.json),
        ("summary.md", bundle.markdown),
    ]) {
        fs::write(dir.join(name), contents).map_err(SignoffAtlasError::Io)?;
    }
    Ok(())
}
