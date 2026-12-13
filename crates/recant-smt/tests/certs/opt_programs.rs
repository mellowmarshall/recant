//! The real programs of the optimisation passes (`recant-opt`: the
//! linear-region pass and the e-graph pass), and what the passes find and
//! keep in them.

use super::{demangled, examples, lifted, lifted_starts, words};
use recant_mir::ir::Module;

/// A real program for the linear-region pass (`recant-opt`): an example's
/// module (its `main` and table), or a lifted function; with start
/// stores (the run lines', then deterministic words, then for a lifted
/// function two of small words, so a loop counted by an input runs).
#[derive(Clone)]
pub struct Real {
    /// What it is.
    pub name: String,
    /// The module.
    pub module: Module,
    /// The start stores.
    pub starts: Vec<Vec<u32>>,
}

/// Every real program: the examples, then the lifted functions.
pub fn real_programs() -> Vec<Real> {
    static OUT: recant_meter::Once<Vec<Real>> = recant_meter::Once::new();
    OUT.get_or_init(|| {
        let mut out = Vec::new();
        for ex in examples() {
            let n = ex.module.vars.len();
            let mut starts: Vec<Vec<u32>> = ex.runs.iter().map(|r| r.start.clone()).collect();
            starts.extend(
                words(8 * n + 1, 31)
                    .chunks_exact(n)
                    .take(8)
                    .map(<[u32]>::to_vec),
            );
            out.push(Real {
                name: ex.file,
                module: ex.module,
                starts,
            });
        }
        for (sym, l) in lifted() {
            let n = l.inputs.len() as u32;
            let mut starts = lifted_starts(&l);
            starts.push(l.store(&vec![1; n as usize]));
            starts.push(l.store(&(2..n + 2).collect::<Vec<u32>>()));
            out.push(Real {
                name: format!("lifted {}", demangled(&sym)),
                module: l.module.clone(),
                starts,
            });
        }
        out
    })
    .clone()
}

/// The linear regions the pass finds in the real programs.
pub const LINEAR_REGIONS: usize = 532;
/// The candidate rewrites it makes of them (by slots, and PMH for the
/// word-aligned ones).
pub const CANDIDATES: usize = 705;
/// The rewrites it keeps (the module's cost drops).
pub const KEPT: usize = 10;
/// The real programs it changes.
pub const CHANGED_PROGRAMS: usize = 8;

/// The rewrite rules of the e-graph (`recant_opt::rules`).
pub const RULES: usize = 84;
/// Their side conditions, each with a near miss.
pub const CONDITIONS: usize = 13;
/// The update operands of the real programs that the e-graph pass
/// saturates (every update whose operand is not a value alone).
pub const OPERANDS: usize = 1456;
/// The well-formed candidates it makes of them.
pub const EGRAPH_CANDIDATES: usize = 213;
/// The rewrites it keeps (the module's cost drops).
pub const EGRAPH_KEPT: usize = 207;
/// The real programs it changes.
pub const EGRAPH_CHANGED: usize = 6;
/// How often saturation stops on the real programs' operands: saturated,
/// at `MAX_ITERS`, at `MAX_NODES`, at `MAX_MATCHES`.
pub const STOPS: [usize; 4] = [1448, 6, 0, 2];
/// The real programs both passes of `--opt` change.
pub const PIPELINE_CHANGED: usize = 13;
/// Summed over the real programs: R-MIR word operations before and after
/// the e-graph pass, then PISA-T instructions before and after (15,150
/// and 14,198 before #770 defers `until a == b` return parts; 15,249 and
/// 14,297 before #769 branches on `a ^ b`).
pub const EGRAPH_COUNTS: [usize; 4] = [1885, 1882, 14_758, 13_856];
/// Summed over the real programs after all `--opt` passes: R-MIR word
/// operations, PISA-T instructions (1870, 13,945 before #1076 direct 32-bit
/// self-rotate lifting; 1874, 13,995 before #1075; 14,190 before #770;
/// 14,289 before #769).
pub const PIPELINE_COUNTS: [usize; 2] = [1864, 13_848];
