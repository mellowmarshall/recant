//! recant-viz's tests: every view parsed back as well-formed XML, every
//! `data-source` checked bit for bit against the model that made it
//! (`recant-sim`, `recant-engine`, and the committed MODEL.md), the
//! UNCALIBRATED label, determinism, and the CLI.

mod cli;
mod clock;
mod energy;
mod expect;
mod guards;
mod page;
mod tank;
mod xml;
