//! A certificate by its claim's parts (#456, `cert_split::Parts`): introduced
//! when the backward form (`backend-sim backward`) of `count_lengths` was
//! undecided as one query (#449); since #490 it proves both directly as one
//! query (`backend_kernel`) and by every part of its claim here.
//!
//! - **The parts are the claim** (Tier 1, no solver): for the backward
//!   form of each of the 13 memory programs and of the kernel, the
//!   premises' check is the merged query's first check, each part runs on
//!   the merged query's own script with its lemmas, and the parts'
//!   conjunction is the claim. This test reads the conjunction with its own
//!   reader: each formula as its clauses (a conjunct under the set of its
//!   antecedents, `and` and `=>` of any arity read through), and the
//!   claim's clauses are the parts' clauses, as multisets.
//! - **The kernel proves by its parts.**
//! - **The reading** (on small programs): a backward form proves by its
//!   parts where its merged query proves; a near miss refuted as one query
//!   is refuted by its parts, with the same inputs, by name; a lemma that
//!   is not proved leaves the claim undecided; premises that are `unsat`
//!   make it vacuous; a part or premises that are undecided leave it
//!   undecided.

use crate::backend_backward_sim::backward_certificates;
use crate::backend_kernel::kernel;
use crate::backend_memory_near::{changed, module, outcome};
use crate::support::z3;
use recant_backend::{Compiled, compile, compile_mem};
use recant_mir::ir::Module;
use recant_mir::wf;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_split::{Parts, prove_by_parts, prove_by_parts_in};
use recant_smt::sim_backend::{backend_backward, backend_backward_words};
use recant_smt::solver;

/// The kernel's backward form.
fn kernel_backward() -> Certificate {
    let (m, p) = kernel();
    let c = wf::check(&m).expect("checked");
    backend_backward(&c, &p, "huffman::count_lengths").expect("built")
}

/// A formula of the claim's text: an atom or a list, each as its text.
enum Sx<'a> {
    Atom(&'a str),
    List(&'a str, Vec<Sx<'a>>),
}

/// The formula of `s` (one item) and the rest of the text after it.
fn read(s: &str) -> (Sx<'_>, &str) {
    let s = s.trim_start();
    if let Some(mut rest) = s.strip_prefix('(') {
        let mut items = Vec::new();
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix(')') {
                let text = &s[..s.len() - after.len()];
                return (Sx::List(text, items), after);
            }
            let (x, after) = read(rest);
            items.push(x);
            rest = after;
        }
    }
    let end = s
        .find(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .unwrap_or(s.len());
    (Sx::Atom(&s[..end]), &s[end..])
}

/// The text of a formula.
fn text<'a>(x: &Sx<'a>) -> &'a str {
    match x {
        Sx::Atom(a) | Sx::List(a, _) => a,
    }
}

/// The clauses of `x` under the antecedents `ants`: each a conjunct and the
/// sorted set of its antecedents, added to `out`.
fn clauses<'a>(x: &Sx<'a>, ants: &[&'a str], out: &mut Vec<(Vec<&'a str>, &'a str)>) {
    if let Sx::List(_, items) = x
        && let Some(Sx::Atom(op)) = items.first()
    {
        match *op {
            "and" => {
                for c in &items[1..] {
                    clauses(c, ants, out);
                }
                return;
            }
            "=>" if items.len() >= 3 => {
                let mut more = ants.to_vec();
                more.extend(items[1..items.len() - 1].iter().map(text));
                clauses(&items[items.len() - 1], &more, out);
                return;
            }
            _ => {}
        }
    }
    let mut set = ants.to_vec();
    set.sort_unstable();
    set.dedup();
    out.push((set, text(x)));
}

/// The negated claim of the merged query's second check, and that check's
/// script before it.
fn claim_of(q: &str) -> (&str, &str) {
    let second = q.split_once("(reset)\n").expect("two checks").1;
    let at = second.rfind("\n(assert ").expect("the claim") + 1;
    let (script, last) = second.split_at(at);
    let c = last
        .strip_prefix("(assert (! (not ")
        .and_then(|c| c.strip_suffix(") :named backend_differs))\n(check-sat)\n"))
        .expect("the named claim");
    (script, c)
}

/// What `cert`'s parts must be: the premises' check is the merged query's
/// first; each part is the second check's script with that part negated,
/// after an empty first check, and carries every lemma; the parts' clauses
/// are the claim's. Gives the number of parts.
fn parts_are_the_claim(cert: &Certificate) -> usize {
    let parts = Parts::of(cert).unwrap_or_else(|| panic!("{}: splits", cert.name));
    let first = cert.query.split_inclusive("(check-sat)\n").next();
    assert_eq!(
        Some(parts.premises().query.as_str()),
        first,
        "{}",
        cert.name
    );
    assert!(parts.premises().lemmas.is_empty(), "{}", cert.name);
    let (script, claim) = claim_of(&cert.query);
    let mut want = Vec::new();
    clauses(&read(claim).0, &[], &mut want);
    let lemmas: Vec<&str> = cert.lemmas.iter().map(|l| l.query.as_str()).collect();
    let mut got = Vec::new();
    for (i, c) in parts.claims().iter().enumerate() {
        let p = parts.part(i);
        let q = format!("(check-sat)\n(reset)\n{script}(assert (not {c}))\n(check-sat)\n");
        assert_eq!(p.query, q, "{}: part {i}", cert.name);
        let carried: Vec<&str> = p.lemmas.iter().map(|l| l.query.as_str()).collect();
        assert_eq!(carried, lemmas, "{}: part {i}'s lemmas", cert.name);
        let (x, rest) = read(c);
        assert!(
            rest.trim().is_empty(),
            "{}: part {i} is one formula",
            cert.name
        );
        clauses(&x, &[], &mut got);
    }
    want.sort_unstable();
    got.sort_unstable();
    assert_eq!(want.len(), got.len(), "{}: clauses", cert.name);
    assert!(want == got, "{}: the parts are not the claim", cert.name);
    parts.claims().len()
}

/// The parts of each backward form are its claim (module doc), for the 13
/// memory programs and the kernel (841 parts, 707 of them distinct: the
/// cache keeps one run of each). Light: 0.63 s (builds the 14 queries,
/// the kernel's 1.7 MB, and reads them; no solver).
#[test]
fn the_parts_of_each_backward_form_are_its_claim() {
    let certs = backward_certificates();
    assert_eq!(certs.len(), 13);
    for c in &certs {
        let n = parts_are_the_claim(c);
        println!("{}: {n} parts", c.name);
    }
    let kernel = kernel_backward();
    assert_eq!(parts_are_the_claim(&kernel), 841);
    let parts = Parts::of(&kernel).expect("splits");
    let distinct: std::collections::BTreeSet<&String> = parts.claims().iter().collect();
    assert_eq!(distinct.len(), 706);
}

/// The kernel's backward form proves by its parts (#456; since #490 it
/// also proves as one query in `backend_kernel::the_kernel_simulation_certificates_prove`),
/// with every lemma proved.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_kernel_backward_form_proves_by_its_parts() {
    let cert = kernel_backward();
    let (v, parts) = prove_by_parts(&z3(), &cert).expect("decided");
    assert_eq!(v.outcome, Outcome::Proved, "{}", cert.name);
    assert_eq!(parts.len(), 842, "the premises' check and every part's");
    let all: u64 = parts.iter().map(|p| p.rlimit).sum();
    let secs: f64 = parts.iter().map(|p| p.secs).sum();
    println!(
        "backend-sim backward by parts: {:<44} proved by {} parts in {secs:.3} s, rlimit {all} in all, {} the most",
        cert.name,
        parts.len() - 1,
        v.rlimit
    );
}

/// `parked_bounds.rc` at `msize` 4 without its access's backward stub
/// (`a_missing_backward_stub_is_refuted`).
fn no_stub() -> (Module, Compiled) {
    let m = module("parked_bounds.rc");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 4).expect("compiles");
    let near = changed(&p, &|a| without_stub(a, "MXOR r1, [r2]"));
    (m, near)
}

/// `asm` without the five words after its first `access` (its backward
/// stub, which ends with a `CBNZ`).
fn without_stub(asm: &str, access: &str) -> String {
    let ls: Vec<&str> = asm.lines().collect();
    let at = ls
        .iter()
        .position(|l| l.trim() == access)
        .expect("the access");
    assert_eq!(ls[at + 5].trim(), "CBNZ r5, 4", "the stub's last word");
    let mut out: Vec<&str> = ls[..=at].to_vec();
    out.extend(&ls[at + 6..]);
    out.join("\n") + "\n"
}

/// The verdict by parts of `cert`, and its merged query's: the same kind,
/// and for a refutation the same inputs, by name. The premises' check and
/// every part's are decided.
fn same_as_merged(cert: &Certificate) -> Outcome {
    let (split, checks) = prove_by_parts(&z3(), cert).expect("decided");
    let parts = Parts::of(cert).expect("splits").claims().len();
    assert_eq!(checks.len(), parts + 1, "{}: every part decided", cert.name);
    let merged = outcome(cert);
    let names = |o: &Outcome| match o {
        Outcome::Refuted(c) => Some(c.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()),
        _ => None,
    };
    assert_eq!(
        std::mem::discriminant(&split.outcome),
        std::mem::discriminant(&merged),
        "{}",
        cert.name
    );
    assert_eq!(names(&split.outcome), names(&merged), "{}", cert.name);
    split.outcome
}

/// The reading by parts on small programs: the 13 memory programs' backward
/// forms prove by their parts, as their merged queries do; two near misses
/// refuted as one query (`parked_bounds.rc` without its backward stub,
/// double fault (b) without its `BURN w`) are refuted by their parts.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_parts_decide_as_the_merged_query() {
    for c in backward_certificates() {
        assert_eq!(same_as_merged(&c), Outcome::Proved, "{}", c.name);
    }
    let (m, near) = no_stub();
    let c = wf::check(&m).expect("checked");
    let cert = backend_backward_words(&c, &near, "near: no backward stub").expect("built");
    assert!(matches!(same_as_merged(&cert), Outcome::Refuted(_)));
    let prog = recant_syntax::parse("a b\nprocedure main\n  burn a;\n  wake a").expect("parses");
    let m = recant_mir::lower::lower(&prog).expect("lowers");
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let near = changed(&p, &|a| a.replace("    BURN r4\n", ""));
    let cert = backend_backward_words(&c, &near, "near: double fault (b), no BURN w");
    let cert = cert.expect("built");
    assert!(matches!(same_as_merged(&cert), Outcome::Refuted(_)));
}

/// A lemma that is not proved leaves the claim undecided by its parts,
/// though each part proves (`array_reverse.rc`'s backward form with one
/// more lemma: the backward form of `parked_bounds.rc` without its
/// backward stub, which is refuted). And premises that are
/// `unsat` (one more assertion, `false`, before the first check) make it
/// vacuous.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_parts_rest_on_every_lemma_and_on_the_premises() {
    let mut cert = backward_certificates()
        .into_iter()
        .find(|c| c.name.starts_with("array_reverse.rc"))
        .expect("array_reverse.rc");
    let (v, _) = prove_by_parts(&z3(), &cert).expect("decided");
    assert_eq!(v.outcome, Outcome::Proved);
    let (m, near) = no_stub();
    let c = wf::check(&m).expect("checked");
    let wrong = backend_backward_words(&c, &near, "near: a lemma refuted").expect("built");
    assert!(matches!(outcome(&wrong), Outcome::Refuted(_)));
    let mut with = cert.clone();
    with.lemmas.push(wrong);
    let (v, checks) = prove_by_parts(&z3(), &with).expect("decided");
    assert!(
        matches!(&v.outcome, Outcome::Unknown(why) if why.starts_with("lemma near: a lemma refuted")),
        "{:?}",
        v.outcome
    );
    assert!(checks.is_empty(), "no part runs");
    let first = cert
        .query
        .find("(check-sat)\n")
        .expect("the premises' check");
    cert.query.insert_str(first, "(assert false)\n");
    let (v, _) = prove_by_parts(&z3(), &cert).expect("decided");
    assert_eq!(v.outcome, Outcome::Vacuous);
}

/// [`prove_by_parts_in`] of `cert` at `rlimit`, with a cache of its own
/// that is removed after (a run at a low limit keeps nothing in the shared
/// cache).
fn by_parts_at(cert: &Certificate, rlimit: u64, what: &str) -> Outcome {
    let dir = std::env::temp_dir().join(format!("recant-split-{what}-{}", std::process::id()));
    let cache = Cache::at(&dir, &solver::pin());
    let got = prove_by_parts_in(&z3(), &cache, cert, rlimit);
    std::fs::remove_dir_all(&dir).expect("the cache removed");
    let (v, checks) = got.expect("decided");
    let parts = Parts::of(cert).expect("splits").claims().len();
    assert_eq!(checks.len(), parts + 1, "{what}: every check decided");
    v.outcome
}

/// A part that is undecided leaves the claim undecided (#456 review,
/// #490): the words form of `a ^= (b + c) * d` against the code of
/// `a ^= b * d + c * d` (no lemmas) at rlimit 40, where its premises need
/// 1 and its first part needs 89. Light: no entry kept.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_undecided_part_leaves_the_claim_undecided() {
    let lowered = |s| {
        let prog = recant_syntax::parse(s).expect("parses");
        recant_mir::lower::lower(&prog).expect("lowers")
    };
    let m1 = lowered("a b c d\nprocedure main\n  a ^= (b + c) * d");
    let m2 = lowered("a b c d\nprocedure main\n  a ^= b * d + c * d");
    let c = wf::check(&m1).expect("checked");
    let p = compile(&wf::check(&m2).expect("checked")).expect("compiles");
    let cert = backend_backward_words(&c, &p, "distributed mac").expect("built");
    assert!(cert.lemmas.is_empty());
    let (v, _) = prove_by_parts(&z3(), &cert).expect("decided");
    assert_eq!(v.outcome, Outcome::Proved);
    let o = by_parts_at(&cert, 40, "part");
    assert!(
        matches!(&o, Outcome::Unknown(why) if why.starts_with("part ")),
        "{o:?}"
    );
}

/// Premises that are undecided leave the claim undecided (#456 review):
/// the words form of `parked_bounds.rc` without its backward stub (no
/// lemmas) at rlimit 500, where its premises need 968. Light: no entry
/// kept.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn undecided_premises_leave_the_claim_undecided() {
    let (m, near) = no_stub();
    let c = wf::check(&m).expect("checked");
    let cert = backend_backward_words(&c, &near, "near: no backward stub").expect("built");
    assert!(cert.lemmas.is_empty());
    let o = by_parts_at(&cert, 500, "premises");
    assert!(
        matches!(&o, Outcome::Unknown(why) if why.starts_with("premises: ")),
        "{o:?}"
    );
}
