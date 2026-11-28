//! Zero-dependency SVG and HTML views of real engine and analytic-model
//! output (#55, slice 1).
//!
//! Three views, each a standalone SVG and together one self-contained
//! HTML page ([`page::html`], the `recant-viz` binary):
//!
//! 1. [`clock_view`]: the 8 power-clock phases, the flat-top wave of
//!    `recant_sim::waveform`;
//! 2. [`tank_view`]: a kernel's per-cycle, per-phase tank load,
//!    `recant_engine::tank_trace`;
//! 3. [`energy_view`]: the engine's energy ledger against Baseline A,
//!    labelled **UNCALIBRATED** while the stage-2 sets are.
//!
//! Every plotted datum carries `data-series`, `data-index` and
//! `data-source`, the exact source value ([`markup::exact`]), so a reader
//! can check each point against the model that made it. The output is
//! the same bytes for the same inputs: no clock, no randomness, no hash
//! order, and no external URL, script or font.
//!
//! [`report`] gathers the inputs; [`markup`], [`scale`], [`chart`] and
//! [`palette`] are the drawing layers under the views.

pub mod chart;
pub mod clock_view;
pub mod energy_view;
pub mod markup;
pub mod page;
pub mod palette;
pub mod report;
pub mod scale;
pub mod tank_view;
