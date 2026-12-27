//! recant-viz's tests: every view parsed back as well-formed XML, every
//! `data-source` checked bit for bit against the model that made it
//! (`recant-sim`, `recant-engine`, `recant-energy`, the committed
//! MODEL.md and the #40 scenario report, a fresh emulator run of each
//! charge-map program, the committed SPICE records), each set's calibration label,
//! determinism, and the CLI.

mod arch;
mod ballast;
mod charge;
mod cli;
mod clock;
mod clock_svg;
mod dvfs_svg;
mod energy;
mod expect;
mod guards;
mod multiarch;
mod optical_svg;
mod optical_svg_guards;
mod page;
mod pareto_svg;
mod signoff;
mod spatial;
mod spice;
mod spice_audit_svg;
mod sweep;
mod tank;
mod tid;
mod trace;
mod xml;
