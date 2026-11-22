//! Shared blocks (issue #250): a candidate of either pass copies only the
//! block it changes and shares every other block with the module it
//! rewrites, which it leaves as it is (`recant_mir::ir::Proc`'s blocks are
//! copied on write).

use recant_mir::ir::{Instr, Module};
use recant_mir::lower::lower;
use recant_opt::extract::Choice;
use recant_opt::pass::{self, Place};
use recant_opt::updates;
use std::sync::Arc;

/// The linear pass's example: three procedures, regions in each.
const LINEAR: &str = include_str!("../../../../spec/lang/examples/linear_layer.rc");

/// Updates the e-graph pass rewrites (`^ 0`, `x ^ x`), in a module of
/// several blocks.
const UPDATES: &str = "x y z
procedure main
  x += y ^ 0;
  if x == 0 then
    y += (z ^ z) + (x & x)
  else
    z += y ^ 0
  fi x == 0;
  z += (x + 0) ^ y
";

/// A new lowering: no block shared with any other module.
fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

/// The blocks of `c` that are not shared with `base` (by pointer), as
/// (place, block index); `None` when a procedure's number of blocks
/// differs.
fn unshared(base: &Module, c: &Module) -> Option<Vec<(Place, usize)>> {
    let mut out = Vec::new();
    for place in Place::all(base) {
        let (a, b) = (&place.of(base).blocks, &place.of(c).blocks);
        if a.len() != b.len() {
            return None;
        }
        let own = a.iter().zip(b).enumerate();
        out.extend(
            own.filter(|(_, (x, y))| !Arc::ptr_eq(x, y))
                .map(|(k, _)| (place, k)),
        );
    }
    Some(out)
}

#[test]
fn each_e_graph_candidate_copies_one_block_and_leaves_its_base() {
    let m = module(UPDATES);
    let mut seen = 0;
    let (out, log) = updates::optimize_with(&m, &mut |base, c| {
        seen += 1;
        let own = unshared(base, c).expect("as many blocks");
        assert_eq!(own.len(), 1, "one block copied: {own:?}");
    });
    assert!(seen > 0 && log.iter().any(|s| s.accepted), "{log:?}");
    assert_ne!(out, m);
    assert_eq!(m, module(UPDATES), "the input is left as it is");
}

#[test]
fn each_linear_candidate_copies_one_block_and_leaves_its_base() {
    let m = module(LINEAR);
    let mut seen = 0;
    let (out, log) = pass::optimize_with(&m, &mut |base, c| {
        seen += 1;
        let own = unshared(base, &c.module).expect("as many blocks");
        assert_eq!(own.len(), 1, "one block copied: {own:?}");
    });
    assert!(seen > 0 && log.iter().any(|r| r.accepted), "{log:?}");
    assert_ne!(out, m);
    assert_eq!(m, module(LINEAR), "the input is left as it is");
}

/// A dropped update: the candidate's block is a copy without it, the
/// base's block keeps it.
#[test]
fn a_dropped_update_changes_the_candidates_copy_only() {
    let m = module(UPDATES);
    let k = m
        .main
        .blocks
        .iter()
        .position(|b| !b.body.is_empty())
        .expect("a body");
    assert!(matches!(m.main.blocks[k].body[0], Instr::Update { .. }));
    let c = updates::rewrite(&m, Place::Main, k, 0, &Choice::Drop).expect("an update");
    assert_eq!(unshared(&m, &c.module), Some(vec![(Place::Main, k)]));
    let (old, new) = (&m.main.blocks[k].body, &c.module.main.blocks[k].body);
    assert_eq!(new.len() + 1, old.len());
    assert_eq!(m, module(UPDATES), "the base is left as it is");
}
