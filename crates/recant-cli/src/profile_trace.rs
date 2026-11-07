//! The class of each PISA-T step of a profile's run, in order (issue #18,
//! slice 3: the recorded instruction-mix trace of the power clock's load,
//! `recant_spice::bank_trace`). The emulator's own run, through
//! [`crate::profile::watched`]; nothing steps the program here.

use crate::args::RunOpts;
use crate::exit::Exit;
use crate::profile::{CLASSES, Class, watched};
use crate::profile_watch::Watch;
use recant_backend::Compiled;
use recant_mir::interp::Seen;
use recant_mir::ir::Module;
use recant_syntax::ast::Program;

/// The iteration budget of a lifted run (the suite's, as
/// crates/recant-lift/tests/suite.rs runs it).
pub const LIFT_BUDGET: u32 = 1 << 12;

/// The class names of the PISA-T steps.
struct Steps(Vec<&'static str>);

impl Watch for Steps {
    fn start(&mut self, _: &Module, _: Option<&Program>) {}
    fn rmir(&mut self, _: &Seen<'_>, _: Class) {}
    fn compiled(&mut self, _: &Module, _: &Compiled) {}
    fn pisa(&mut self, _: u32, c: Class, _: &[u32]) {
        let name = CLASSES
            .iter()
            .find(|(k, _)| *k == c)
            .map_or("?", |(_, n)| n);
        self.0.push(name);
    }
}

/// The class name of every PISA-T step of `file` (or its lifted function
/// `lift`) run as `o` says. Fails unless both runs end cleanly.
pub fn record(file: &str, lift: Option<&str>, o: &RunOpts) -> Result<Vec<&'static str>, Exit> {
    let mut s = Steps(Vec::new());
    let (p, exit) = watched(file, lift, o, false, &mut s)?;
    if exit != Exit::Ok {
        return Err(exit);
    }
    debug_assert_eq!(s.0.len() as u64, p.pisa.steps);
    Ok(s.0)
}
