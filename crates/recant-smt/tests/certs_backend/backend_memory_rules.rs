//! The memory and flag rules' lemmas (#334): every canonical instance the
//! structural check finds in the memory programs, and the unguarded `exch`
//! on the program's memory (which no example uses: a literal address
//! below `msize`), proved in both directions with every path of the bounds
//! guard ([`recant_smt::backend_rules_mem`]).

use crate::backend_memory::memory_programs;
use crate::proof_helpers::prove_all;
use recant_backend::rules::Inst;
use recant_emu::isa::Reg;
use recant_mir::wf;
use recant_smt::backend_rules_mem::lemma;
use recant_smt::backend_struct;
use recant_smt::cert::Certificate;
use std::collections::BTreeSet;

/// The canonical memory and flag instances of every memory program, and
/// `exch` at `msize` 4.
pub fn memory_instances() -> BTreeSet<Inst> {
    let mut out = BTreeSet::new();
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        out.extend(r.memory);
    }
    out.insert(Inst {
        rule: "exch".into(),
        regs: vec![Reg::from_bits(1), Reg::from_bits(2)],
        k: 4,
    });
    out
}

fn lemmas() -> Vec<Certificate> {
    memory_instances()
        .iter()
        .map(|i| lemma(i).unwrap_or_else(|e| panic!("{i:?}: {e}")))
        .collect()
}

/// Every memory and flag rule has a lemma, built twice to the same text.
#[test]
fn every_memory_rule_has_its_lemma() {
    let (a, b) = (lemmas(), lemmas());
    let names: BTreeSet<String> = memory_instances().iter().map(|i| i.rule.clone()).collect();
    let all = [
        "burn",
        "exch",
        "exch-guarded",
        "exch-pow2-guarded",
        "mxor",
        "mxor-guarded",
        "mxor-pow2-guarded",
        "park",
        "parkz",
        "wake",
        "wakez",
    ];
    assert_eq!(names, all.iter().map(|s| s.to_string()).collect());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{}", x.name);
    }
}

/// Every lemma proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_memory_rule_lemma_proves() {
    let certs = lemmas();
    assert_eq!(
        prove_all("memory rules", &certs, &|_, _| String::new()),
        certs.len()
    );
}
