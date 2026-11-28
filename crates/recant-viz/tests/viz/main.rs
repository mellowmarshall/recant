//! recant-viz's tests: every view parsed back as well-formed XML, every
//! `data-source` checked bit for bit against the model that made it
//! (`recant-sim`, `recant-engine`, `recant-energy`, the committed
//! MODEL.md and the #40 scenario report), the UNCALIBRATED label,
//! determinism, and the CLI.

mod ballast;
mod cli;
mod clock;
mod energy;
mod expect;
mod guards;
mod page;
mod sweep;
mod tank;
mod tid;
mod xml;
