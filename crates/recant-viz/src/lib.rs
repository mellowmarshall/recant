//! Zero-dependency SVG and HTML views of real engine and analytic-model
//! output (#55, slices 1 to 3).
//!
//! Eight views, each a standalone SVG and together one self-contained
//! HTML page ([`page::html`], the `recant-viz` binary):
//!
//! 1. [`clock_view`]: the 8 power-clock phases, the flat-top wave of
//!    `recant_sim::waveform`;
//! 2. [`tank_view`]: a kernel's per-cycle, per-phase tank load,
//!    `recant_engine::tank_trace`;
//! 3. [`energy_view`]: the engine's energy ledger against Baseline A,
//!    each figure labelled with its own set's word (CALIBRATED at a pick
//!    whose gate is closed, UNCALIBRATED at one whose gate is open);
//! 4. [`sweep_view`]: that ledger at every stage-2 pick on a clock axis,
//!    against Baseline A at its own clock, labelled the same way;
//! 5. [`tid_view`]: the ASAP7 TID threshold-shift sweep against the
//!    conduction rule `V_dd ≥ 2·max|V_t|`, from the committed #16 data;
//! 6. [`ballast_view`]: `recant_sim::ballast::ballast_trace` overlaid on
//!    a kernel's tank-load trace, with the flat total load;
//! 7. [`charge_view`]: the register charge-state map (word 0, live,
//!    parked at peak, parked NullZero) of real compiled `.rc` programs on
//!    the PISA-T emulator, forward and back ([`charge_run`]);
//! 8. [`spice_view`]: committed SPICE verification records, Criterion
//!    4's restart break-even per corner and Gate 3c Law (b) `c1536`'s η
//!    against its bars ([`spice_records`]).
//!
//! Every plotted datum carries `data-series`, `data-index` and
//! `data-source`, the exact source value ([`markup::exact`]), so a reader
//! can check each point against the model that made it. The output is
//! the same bytes for the same inputs: no clock, no randomness, no hash
//! order, and no external URL, script or font.
//!
//! [`report`] gathers the inputs; [`markup`], [`scale`], [`chart`] and
//! [`palette`] are the drawing layers under the views.
//!
//! Architecture DAG mode (`recant-viz --arch`): [`arch_scan`],
//! [`arch_layout`], [`arch_view`] and [`arch_page`] scan the Cargo
//! workspace directly and render the workspace crate DAG plus per-crate
//! internal module sub-DAGs.
//!
//! Time-travel debugger mode (`recant-viz --trace FILE.rc`): [`trace_run`]
//! and [`trace_page`] compile a `.rc` program through the real pipeline,
//! capture forward and backward PISA-T emulator steps, and emit a
//! self-contained interactive debugger page.
//!
//! [`multiarch_dashboard`] combines verified GALS timelines, resonant tank
//! samples, MZI yield and hybrid stage placement with an exact JSON summary.

mod arch_assets;
pub mod arch_layout;
pub mod arch_lex;
pub mod arch_page;
pub mod arch_rust;
pub mod arch_scan;
pub mod arch_view;
pub mod ballast_view;
pub mod charge_run;
pub mod charge_view;
pub mod chart;
pub mod clock_svg;
pub mod clock_view;
pub mod dvfs_svg;
pub mod energy_view;
pub mod gals_wdm_svg;
pub mod markup;
pub mod multiarch_dashboard;
pub mod optical_svg;
pub mod page;
pub mod palette;
mod panel;
pub mod pareto_svg;
pub mod report;

pub use pareto_svg::{ProvenanceTag, VizError};
pub mod scale;
pub mod signoff_dashboard;
pub mod sobol_tornado_svg;
pub mod spatial_dashboard;
pub mod spatial_live;
pub mod spatial_signoff_atlas;
pub mod spatial_timeline_svg;
pub mod spatial_topo_svg;
pub mod spatial_transient_atlas;
pub mod spice_audit_svg;
pub mod spice_records;
pub mod spice_view;
pub mod sweep_view;
pub mod tank_transient_svg;
pub mod tank_view;
pub mod thermal_bifurcation_svg;
pub mod tid_view;
mod trace_assets;
mod trace_capture;
pub mod trace_page;
pub mod trace_run;
pub mod yield_hybrid_svg;
