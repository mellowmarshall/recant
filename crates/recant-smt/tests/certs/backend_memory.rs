//! The backend certificates refuse a program that uses the data memory or
//! park flags (#329; the certificates with memory are the next slice of
//! #315), never proving a claim about words alone. No solver: each
//! refusal comes before a query is built.

use crate::support::memory_examples;
use recant_backend::{MEMORY_REFUSED, compile, compile_mem};
use recant_mir::wf;
use recant_smt::backend_cert::{BackendError, backend, backend_back};
use recant_smt::{backend_rules, backend_struct, sim_backend};

/// Every memory example, compiled with its run lines' memory size and
/// with none, is refused by each backend certificate and by the
/// structural check, with the one reason; so is each memory, park or burn
/// rule's lemma.
#[test]
fn every_backend_certificate_refuses_memory_and_flags() {
    let mut refused = 0;
    for ex in memory_examples() {
        let c = wf::check(&ex.module).expect("checked");
        let msize = (ex.runs[0].start.len() - ex.module.vars.len()) as u32;
        for p in [compile_mem(&c, msize), compile(&c)] {
            let p = p.unwrap_or_else(|e| panic!("{}: {e}", ex.file));
            if !p.uses_memory() {
                continue;
            }
            let why = BackendError::Mismatch(MEMORY_REFUSED.into());
            assert_eq!(backend(&c, &p, "m").err(), Some(why.clone()), "{}", ex.file);
            assert_eq!(
                backend_back(&p, "m").err(),
                Some(why.clone()),
                "{}",
                ex.file
            );
            let sim = sim_backend::backend(&c, &p, "m")
                .err()
                .map(|e| e.to_string());
            assert!(
                sim.is_some_and(|e| e.contains(MEMORY_REFUSED)),
                "{}",
                ex.file
            );
            let back = sim_backend::backend_back(&c, &p, "m")
                .err()
                .map(|e| e.to_string());
            assert!(
                back.is_some_and(|e| e.contains(MEMORY_REFUSED)),
                "{}",
                ex.file
            );
            let s = backend_struct::check(&c, &p).err();
            assert_eq!(s.as_deref(), Some(MEMORY_REFUSED), "{}", ex.file);
            for i in p.steps.iter().flat_map(|s| &s.insts) {
                let memory =
                    recant_backend::rules::rule(&i.rule).is_some_and(|r| r.meaning.is_memory());
                if memory {
                    let e = backend_rules::lemma(i).err().unwrap_or_default();
                    assert!(e.contains(MEMORY_REFUSED), "{}: {e}", i.rule);
                }
            }
            refused += 1;
        }
    }
    // every example uses memory or flags at its own memory size; with none,
    // the park and burn examples still do
    assert!(refused >= 15, "{refused}");
}
