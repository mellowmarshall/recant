#![doc = "Deterministic Clements MZI photonic mesh SVG and JSON geometry visualizer."]

mod cells;
mod json;
mod layout;
mod lower;
mod lower_expr;
mod parse;
mod render;
mod schedule;
mod validate;

pub use json::render_json_from_layout;
pub use layout::{
    AbsorberGeom, BadgeGeom, ColumnGeom, CrossingGeom, MziGeom, OpticalMeshLayout, WaveguideGeom,
    layout_mesh,
};
pub use lower::{mesh_from_rmir, mesh_from_source};
pub use render::{OPTICAL_SVG_CSS, render_svg_from_layout};

#[doc = "JSON schema identifier for Clements MZI mesh geometry output."]
pub const OPTICAL_SVG_JSON_SCHEMA: &str = "recant.viz.optical_mesh.v1";

#[doc = "Fail-closed limit on waveguides accepted by parser, lowerer, and renderer."]
pub const MAX_VIZ_WAVEGUIDES: usize = 65_536;

#[doc = "Fail-closed limit on 2x2 MZI blocks accepted by parser, lowerer, and renderer."]
pub const MAX_VIZ_MZIS: usize = 100_000;

#[doc = "Fail-closed limit on parallel optical columns accepted by parser and renderer."]
pub const MAX_VIZ_COLUMNS: usize = 100_000;

#[doc = "Fail-closed limit on explicit O-E-O absorbers accepted by parser and renderer."]
pub const MAX_VIZ_ABSORBERS: usize = 100_000;

#[doc = "Insertion loss per 2x2 silicon-photonics MZI switch in dB."]
pub const MZI_LOSS_DB: f64 = 0.2;

#[doc = "Insertion loss per planar silicon waveguide crossing in dB."]
pub const CROSSING_LOSS_DB: f64 = 0.04;

#[doc = "Silicon strip waveguide propagation loss in dB/cm at 1550 nm."]
pub const WAVEGUIDE_LOSS_DB_PER_CM: f64 = 1.5;

#[doc = "Longitudinal pitch per Clements MZI column in cm."]
pub const MZI_PITCH_CM: f64 = 0.02;

#[doc = "Role of a 2x2 Mach-Zehnder Interferometer cell in a Clements rectangular mesh."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpticalMziKind {
    #[doc = "Static theta=pi rail swap implementing NOT."]
    Not,
    #[doc = "Static theta=pi dual-rail cross switch implementing SWAP."]
    Swap,
    #[doc = "Electro-optic controlled theta=pi rail swap implementing CNOT."]
    Cnot,
    #[doc = "Electro-optic controlled theta=pi coupler implementing Fredkin (CSWAP)."]
    Fredkin,
    #[doc = "Controlled V (theta=pi/2) half-switch in Toffoli decomposition."]
    ToffoliV,
    #[doc = "Controlled V-dagger (theta=-pi/2) inverse half-switch in Toffoli decomposition."]
    ToffoliVdag,
    #[doc = "Controlled CNOT (theta=pi) step in Toffoli decomposition."]
    ToffoliCnot,
}

impl OpticalMziKind {
    #[doc = "Canonical snake_case identifier matching `recant-netlist` optical exports."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Not => "not",
            Self::Swap => "swap",
            Self::Cnot => "cnot",
            Self::Fredkin => "fredkin",
            Self::ToffoliV => "toffoli_v",
            Self::ToffoliVdag => "toffoli_vdag",
            Self::ToffoliCnot => "toffoli_cnot",
        }
    }

    #[doc = "Short diagram label printed inside the 2x2 MZI block."]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Not => "NOT",
            Self::Swap => "SWAP",
            Self::Cnot => "CNOT",
            Self::Fredkin => "CSWAP",
            Self::ToffoliV => "V",
            Self::ToffoliVdag => "V†",
            Self::ToffoliCnot => "TCNOT",
        }
    }

    #[doc = "CSS style class token for this MZI role."]
    pub const fn css_class(self) -> &'static str {
        match self {
            Self::Not => "mzi-not",
            Self::Swap => "mzi-swap",
            Self::Cnot => "mzi-cnot",
            Self::Fredkin => "mzi-fredkin",
            Self::ToffoliV | Self::ToffoliVdag | Self::ToffoliCnot => "mzi-toffoli",
        }
    }

    #[doc = "Parse a canonical `recant-netlist` MZI kind label."]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "not" => Some(Self::Not),
            "swap" => Some(Self::Swap),
            "cnot" => Some(Self::Cnot),
            "fredkin" => Some(Self::Fredkin),
            "toffoli_v" => Some(Self::ToffoliV),
            "toffoli_vdag" => Some(Self::ToffoliVdag),
            "toffoli_cnot" => Some(Self::ToffoliCnot),
            _ => None,
        }
    }
}

#[doc = "Visual classification of a dual-rail photonic waveguide track."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaveguideRole {
    #[doc = "Primary store data waveguide."]
    Data,
    #[doc = "Zero-initialized ancilla or internal scratch waveguide."]
    Ancilla,
}

impl WaveguideRole {
    #[doc = "Canonical string key for SVG attributes and JSON output."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Ancilla => "ancilla",
        }
    }
}

#[doc = "One horizontal photonic waveguide rail in the dual-rail mesh."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaveguideTrack {
    #[doc = "Zero-based physical waveguide rail index."]
    pub rail: usize,
    #[doc = "Zero-based logical bit index (`rail / 2`)."]
    pub bit: usize,
    #[doc = "Rail polarity within its dual-rail pair (`0` for `|0>`, `1` for `|1>`)."]
    pub rail_in_bit: u8,
    #[doc = "Whether this waveguide carries primary data or an ancilla bit."]
    pub role: WaveguideRole,
    #[doc = "Display label rendered on the left waveguide rail header."]
    pub label: String,
}

#[doc = "One 2x2 Clements MZI phase-shifter cell in a mesh column."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpticalMziCell {
    #[doc = "Zero-based column index."]
    pub column: usize,
    #[doc = "Upper coupled waveguide rail index."]
    pub rail_a: usize,
    #[doc = "Lower coupled waveguide rail index (`rail_b > rail_a`)."]
    pub rail_b: usize,
    #[doc = "Optional electro-optic control logical bit index."]
    pub control: Option<usize>,
    #[doc = "Internal phase-shifter angle theta in radians."]
    pub theta: f64,
    #[doc = "External input-arm phase-shifter angle phi in radians."]
    pub phi: f64,
    #[doc = "Primitive photonic gate role."]
    pub kind: OpticalMziKind,
}

#[doc = "One explicit O-E-O absorption sink resetting a dual-rail bit (`burn`)."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpticalAbsorber {
    #[doc = "Zero-based column index."]
    pub column: usize,
    #[doc = "Absorbed logical bit index."]
    pub bit: usize,
}

#[doc = "One parallel column of disjoint 2x2 MZIs and O-E-O absorbers."]
#[derive(Clone, Debug, PartialEq)]
pub struct OpticalColumn {
    #[doc = "Zero-based column index."]
    pub index: usize,
    #[doc = "2x2 MZI blocks active in this column."]
    pub mzis: Vec<OpticalMziCell>,
    #[doc = "O-E-O absorption sinks active in this column."]
    pub absorbers: Vec<OpticalAbsorber>,
    #[doc = "Maximum single-path planar swap crossings routed in this column."]
    pub crossings: usize,
}

#[doc = "Physical silicon-photonics summary metrics for a Clements MZI mesh."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpticalMeshSummary {
    #[doc = "Total optical waveguides (`data_waveguides + ancilla_waveguides`)."]
    pub waveguide_count: usize,
    #[doc = "Dual-rail data waveguides."]
    pub data_waveguides: usize,
    #[doc = "Dual-rail ancilla waveguides."]
    pub ancilla_waveguides: usize,
    #[doc = "Total 2x2 Mach-Zehnder Interferometers."]
    pub mzi_count: usize,
    #[doc = "Total thermo/electro-optic phase shifters (`2 * mzi_count`)."]
    pub phase_shifter_count: usize,
    #[doc = "Longest cascaded MZI column depth."]
    pub optical_depth: usize,
    #[doc = "Worst-case planar waveguide swap crossings."]
    pub crossing_count: usize,
    #[doc = "Waveguide propagation loss along critical path in dB."]
    pub waveguide_propagation_db: f64,
    #[doc = "Total worst-case optical insertion loss in dB."]
    pub insertion_loss_db: f64,
    #[doc = "Unrecovered garbage bits (`0` on clean reversible meshes)."]
    pub garbage_bits: usize,
    #[doc = "Explicit O-E-O absorption events (`0` on clean reversible meshes)."]
    pub oeo_absorptions: usize,
}

#[doc = "Self-contained Clements MZI mesh specification ready for SVG and JSON rendering."]
#[derive(Clone, Debug, PartialEq)]
pub struct OpticalMeshSpec {
    #[doc = "Top-level kernel or module name."]
    pub name: String,
    #[doc = "Logical word width in bits (`1..=32`)."]
    pub width: usize,
    #[doc = "Ordered dual-rail waveguide tracks (`0..summary.waveguide_count`)."]
    pub waveguides: Vec<WaveguideTrack>,
    #[doc = "Ordered Clements parallel columns."]
    pub columns: Vec<OpticalColumn>,
    #[doc = "Silicon-photonics summary metrics."]
    pub summary: OpticalMeshSummary,
}

#[doc = "Rendered deterministic photonic Clements MZI diagram bundle."]
#[derive(Clone, Debug, PartialEq)]
pub struct OpticalMeshDiagram {
    #[doc = "Resolved geometric layout shared by both SVG and JSON emitters."]
    pub layout: OpticalMeshLayout,
    #[doc = "Standalone well-formed XML SVG diagram."]
    pub svg: String,
    #[doc = "Structured deterministic RFC 8259 JSON geometry representation."]
    pub json: String,
}

impl OpticalMeshSpec {
    #[doc = "Return true when the mesh has zero garbage bits and zero O-E-O absorptions."]
    pub fn is_zero_garbage(&self) -> bool {
        self.summary.garbage_bits == 0 && self.summary.oeo_absorptions == 0
    }

    #[doc = "Validate all structural, indexing, hazard, resource-cap, and finite-float invariants fail-closed."]
    pub fn validate(&self) -> Result<(), String> {
        validate::validate_spec(self)
    }

    #[doc = "Parse a textual Clements MZI mesh exported by `recant-netlist`'s `ClementsMesh::render_mesh`."]
    pub fn parse_mesh_netlist(text: &str) -> Result<Self, String> {
        parse::parse_mesh_netlist(text)
    }
}

#[doc = "Render a validated Clements MZI mesh specification into a standalone deterministic SVG."]
pub fn render_svg(spec: &OpticalMeshSpec) -> Result<String, String> {
    let laid = layout_mesh(spec)?;
    Ok(render_svg_from_layout(&laid))
}

#[doc = "Render a validated Clements MZI mesh specification into deterministic RFC 8259 JSON geometry."]
pub fn render_json(spec: &OpticalMeshSpec) -> Result<String, String> {
    let laid = layout_mesh(spec)?;
    Ok(render_json_from_layout(&laid))
}

#[doc = "Compute layout, standalone SVG, and structured JSON geometry in one pass."]
pub fn render_diagram(spec: &OpticalMeshSpec) -> Result<OpticalMeshDiagram, String> {
    let layout = layout_mesh(spec)?;
    let svg = render_svg_from_layout(&layout);
    let json = render_json_from_layout(&layout);
    Ok(OpticalMeshDiagram { layout, svg, json })
}
