//! What a profile's two runs show a watcher, step by step (issue #265,
//! `recant analyze`): each step with the class [`crate::profile`] gave
//! it, so a watcher sorts the same steps further and never runs the
//! program itself. `()` watches nothing (`recant profile`).

use crate::profile::Class;
use recant_backend::Compiled;
use recant_mir::interp::Seen;
use recant_mir::ir::Module;
use recant_syntax::ast::Program;

/// A watcher of a profile's runs.
pub trait Watch {
    /// The program both runs run: the module, and a lifted program's
    /// source (`--lift`).
    fn start(&mut self, m: &Module, lifted: Option<&Program>);
    /// One step of the R-MIR run, and its class.
    fn rmir(&mut self, s: &Seen<'_>, c: Class);
    /// The compiled program the PISA-T run runs, from module `m`.
    fn compiled(&mut self, m: &Module, b: &Compiled);
    /// One step of the PISA-T run at program index `pc`, its class, and
    /// the entries of the procedure targets the run is in, innermost last.
    fn pisa(&mut self, pc: u32, c: Class, calls: &[u32]);
}

impl Watch for () {
    fn start(&mut self, _: &Module, _: Option<&Program>) {}
    fn rmir(&mut self, _: &Seen<'_>, _: Class) {}
    fn compiled(&mut self, _: &Module, _: &Compiled) {}
    fn pisa(&mut self, _: u32, _: Class, _: &[u32]) {}
}
