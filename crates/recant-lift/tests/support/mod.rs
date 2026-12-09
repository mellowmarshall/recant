//! The fixture's IR (`ir`), and the runs of a lifted program on the R-MIR
//! interpreter.

pub mod ir;

use recant_lift::{FUEL, Lifted};
use recant_mir::interp::{Stop, run};
use recant_mir::ir::{Dir, FlagOp, Instr, Module};

/// True if any procedure (including `main`) contains a `Burn` or `Unburn` flag instruction.
#[allow(dead_code)]
pub fn has_burn(m: &Module) -> bool {
    m.procs.iter().chain([&m.main]).any(|p| {
        p.blocks.iter().any(|b| {
            b.body.iter().any(|i| {
                matches!(
                    i,
                    Instr::Flag {
                        op: FlagOp::Burn | FlagOp::Unburn,
                        ..
                    }
                )
            })
        })
    })
}

/// Lift `name` from the fixture's IR.
pub fn lifted(name: &str) -> Lifted {
    recant_lift::lift(ir::ir_host(), name).unwrap_or_else(|e| panic!("{name} does not lift: {e}"))
}

/// Lift `name` from the gated fixture IR.
pub fn lifted_gated(gated: &recant_lift::Gated<'_>, name: &str) -> Lifted {
    recant_lift::lift_gated(gated, name).unwrap_or_else(|e| panic!("{name} does not lift: {e}"))
}

/// Run `l` in direction `dir` from `store`, with iteration budget `budget`.
/// Every lifted program it runs passes the park-flag check
/// (`recant_mir::park`, #350): the lifter writes no park, wake or burn.
pub fn exec(l: &Lifted, dir: Dir, store: &[u32], budget: u32) -> Result<Vec<u32>, Stop> {
    let c = l.checked().expect("a checked module");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "the park-flag check");
    run(&c, dir, FUEL, budget, store)
}

/// Edge words: zero, one, the sign boundary, all ones and their
/// neighbours.
pub const EDGES: [u32; 9] = [
    0,
    1,
    2,
    0x7fff_ffff,
    0x8000_0000,
    0x8000_0001,
    0xffff_fffe,
    0xffff_ffff,
    0xdead_beef,
];

/// `n` deterministic words (splitmix64 from `seed`), after the edge words.
pub fn words(n: usize, seed: u64) -> Vec<u32> {
    let mut s = seed;
    let mut out = EDGES.to_vec();
    while out.len() < n {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out.push((z ^ (z >> 31)) as u32);
    }
    out
}

/// Check `l` on `args`: the forward run ends with the output `want`, the
/// inputs unchanged and every ancilla zero; the backward run from that end
/// gives the start back.
pub fn check(l: &Lifted, what: &str, args: &[u32], want: u32, budget: u32) {
    check_words(l, what, args, &[want], budget);
}

/// [`check`] for a function of several result words `want`, under `l`'s
/// contract: each word in its output variable, and every other variable
/// as it started (copy) or 0 (consume).
pub fn check_words(l: &Lifted, what: &str, args: &[u32], want: &[u32], budget: u32) {
    let start = l.store(args);
    let end = exec(l, Dir::Forward, &start, budget)
        .unwrap_or_else(|s| panic!("{what}{args:x?}: forward stopped with {s}"));
    let mut expect = match l.contract {
        recant_lift::Contract::Copy => start.clone(),
        recant_lift::Contract::Consume => vec![0; start.len()],
    };
    for (o, w) in l.outputs.iter().zip(want) {
        expect[*o] = *w;
    }
    assert_eq!(
        end, expect,
        "{what}{args:x?}: forward end (outputs at {:?})",
        l.outputs
    );
    let back = exec(l, Dir::Backward, &end, budget)
        .unwrap_or_else(|s| panic!("{what}{args:x?}: backward stopped with {s}"));
    assert_eq!(back, start, "{what}{args:x?}: backward end");
}

pub fn memory_ops(program: &recant_ast::ast::Program, op: recant_ast::ast::MemOp) -> usize {
    memory_addresses(program, op).len()
}

pub fn memory_addresses(
    program: &recant_ast::ast::Program,
    op: recant_ast::ast::MemOp,
) -> Vec<&recant_ast::ast::Expr> {
    use recant_ast::ast::{Expr, Stmt, StmtKind};
    fn collect<'a>(body: &'a [Stmt], op: recant_ast::ast::MemOp, out: &mut Vec<&'a Expr>) {
        for stmt in body {
            match &stmt.kind {
                StmtKind::Mem { op: found, e, .. } if *found == op => out.push(e),
                StmtKind::If { t, f, .. } => {
                    collect(t, op, out);
                    collect(f, op, out);
                }
                StmtKind::Loop { b, r, .. } => {
                    collect(b, op, out);
                    collect(r, op, out);
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for procedure in &program.procs {
        collect(&procedure.body, op, &mut out);
    }
    out
}
