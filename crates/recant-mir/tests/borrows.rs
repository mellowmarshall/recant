#![doc = "Charge checking of shared borrow slots in R-MIR."]

use recant_ast::diag::Code;
use recant_mir::{invert, lower, park, parse, print, wf};
use recant_syntax::contracts;

fn lower_source(source: &str) -> recant_mir::ir::Module {
    let program = contracts::parse(source).unwrap();
    let (m, _) = lower::lower_contracted(&program).unwrap();
    assert_eq!(parse::parse(&print::print(&m)).unwrap(), m);
    m
}

#[test]
fn both_directions_borrow_unused_live_words_and_restore_the_caller_state() {
    for (parked, wake) in [("park", "wake"), ("parkz", "wakez")] {
        for call in ["call", "uncall"] {
            let source = format!(
                "u32 x\nprocedure reader(&u32 a) skip\nprocedure main {parked} x; {call} reader(&x); {wake} x"
            );
            let m = lower_source(&source);
            assert_eq!(m.procs[0].borrowed, [0]);
            for m in [m.clone(), invert::module(&m)] {
                let faults = park::check(&wf::check(&m).unwrap()).unwrap_err();
                assert_eq!(faults.len(), 1, "{faults:#?}");
                assert_eq!(faults[0].code, Code::ParkedAccess);
            }
            let source = format!(
                "u32 x\nprocedure reader(&u32 a) skip\nprocedure main {call} reader(&x); {parked} x; {wake} x"
            );
            let m = lower_source(&source);
            park::check(&wf::check(&m).unwrap()).unwrap();
        }
    }
}

#[test]
fn checker_enforces_borrow_metadata_without_the_surface_checker() {
    let m = lower_source("u32 x\nprocedure writer(u32 a) a += 1\nprocedure main call writer(x)");
    let mut annotated = m.clone();
    annotated.procs[0].borrowed.push(0);
    for m in [annotated.clone(), invert::module(&annotated)] {
        let faults = park::check(&wf::check(&m).unwrap()).unwrap_err();
        assert!(faults.iter().any(|f| f.code == Code::BorrowMutation));
    }
}

#[test]
fn legacy_charge_diagnostics_are_unchanged_near_shared_calls() {
    for (body, code) in [
        (
            "call reader(&x); if c then park x else skip fi c; wake x",
            Code::JoinFlags,
        ),
        (
            "call reader(&x); from c do skip loop park x until c",
            Code::LoopFlags,
        ),
        ("call reader(&x); parkz x", Code::EndParked),
    ] {
        let m = lower_source(&format!(
            "u32 x\nbool c\nprocedure reader(&u32 a) skip\nprocedure main {body}"
        ));
        let faults = park::check(&wf::check(&m).unwrap()).unwrap_err();
        assert!(faults.iter().any(|f| f.code == code), "{faults:#?}");
    }
}

#[test]
fn callee_block_link_permutation_rejects_borrowed_slot_mutation() {
    let mir = r#"
vars x y

proc swap_by_link
begin(%0, %1)
  end(%1, %0)

proc bad_borrower borrows 0
begin(%0, %1)
  (%2, %3) := call swap_by_link(%0, %1)
  end(%2, %3)

proc main
begin(%0, %1)
  (%2, %3) := call bad_borrower(%0, %1)
  end(%2, %3)
"#;
    let m = parse::parse(mir).unwrap();
    for m in [m.clone(), invert::module(&m)] {
        let faults = park::check(&wf::check(&m).unwrap()).unwrap_err();
        assert!(
            faults.iter().any(|f| f.code == Code::BorrowMutation),
            "{faults:#?}"
        );
    }

    let transitive = r#"
vars x y

proc swap_by_link
begin(%0, %1)
  end(%1, %0)

proc mid
begin(%0, %1)
  (%2, %3) := call swap_by_link(%0, %1)
  end(%2, %3)

proc bad_borrower borrows 0
begin(%0, %1)
  (%2, %3) := call mid(%0, %1)
  end(%2, %3)

proc main
begin(%0, %1)
  (%2, %3) := call bad_borrower(%0, %1)
  end(%2, %3)
"#;
    let m = parse::parse(transitive).unwrap();
    for m in [m.clone(), invert::module(&m)] {
        let faults = park::check(&wf::check(&m).unwrap()).unwrap_err();
        assert!(
            faults.iter().any(|f| f.code == Code::BorrowMutation),
            "{faults:#?}"
        );
    }
}
