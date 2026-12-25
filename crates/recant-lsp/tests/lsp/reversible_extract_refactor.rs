#![doc = "Extract-to-procedure and const-for unused-mut refactors over LSP stdio."]

use crate::protocol::*;
use crate::reversible_refactors::{
    EXTRACT, LOOPS, MODERN, UNUSED_MUT, actions, cursor, open, pick, refused, rewrite, run,
    selection,
};

#[test]
fn statements_extract_to_a_reversible_procedure_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    open(&mut c, MODERN);
    let head = "// Runs every reversible form once.\n#[budget(erased_bits <= 0)]\nfn work(";
    let body = "p += q\n  cant helper(&mut p, &q)";
    let range = selection(MODERN, body);
    for only in [
        None,
        Some(&["refactor"][..]),
        Some(&["refactor.extract"][..]),
    ] {
        let offered = actions(&mut c, MODERN, range, only);
        let action = pick(&offered, EXTRACT).unwrap_or_else(|| panic!("{offered:?}"));
        assert_eq!(field(&action, "kind").str(), Some("refactor.extract"));
        assert_eq!(
            rewrite(MODERN, &action),
            MODERN
                .replacen(
                    head,
                    &format!("fn extracted(p: &mut u32, q: &u32) {{\n  {body}\n}}\n\n{head}"),
                    1
                )
                .replacen(
                    &format!("  {body}\n  if"),
                    "  cant extracted(&mut p, &q)\n  if",
                    1
                )
        );
        if only == Some(&["refactor.extract"][..]) {
            assert_eq!(offered.array().unwrap().len(), 1, "{offered:?}");
        }
    }
    for only in [["quickfix"], ["refactor.rewrite"]] {
        refused(&mut c, MODERN, range, Some(&only), EXTRACT);
    }
    run(&mut c, MODERN, range, EXTRACT);

    let secret = "s ^= k\n  g += q";
    let next = run(&mut c, MODERN, selection(MODERN, secret), EXTRACT);
    assert!(
        next.contains(&format!(
            "fn extracted(secret s: &mut u32, q: &u32) {{\n  {secret}\n}}\n\n{head}"
        )),
        "{next}"
    );
    assert!(
        next.contains("  p ^= 1\n  cant extracted(&mut s, &q)\n}"),
        "{next}"
    );

    let taken = MODERN.replacen(
        "fn lossy()",
        "fn extracted() { g += 1 }\n\nfn extracted_1() { g += 1 }\n\nfn lossy()",
        1,
    );
    let next = run(&mut c, &taken, selection(&taken, secret), EXTRACT);
    assert!(
        next.contains("fn extracted_2(secret s: &mut u32, q: &u32) {"),
        "{next}"
    );
    assert!(next.contains("cant extracted_2(&mut s, &q)"), "{next}");

    let next = run(&mut c, MODERN, selection(MODERN, "t += 1; p += t"), EXTRACT);
    assert!(
        next.contains("fn extracted(t: &mut u32, p: &mut u32) {\n  t += 1; p += t\n}"),
        "{next}"
    );
    assert!(
        next.contains("{ cant extracted(&mut t, &mut p) }"),
        "{next}"
    );

    let next = run(&mut c, MODERN, selection(MODERN, "arr[i] += 1"), EXTRACT);
    assert!(
        next.contains("fn extracted(&i) {\n  arr[i] += 1\n}"),
        "{next}"
    );
    assert!(
        next.contains("for i in 0..4 { cant extracted(&i) }"),
        "{next}"
    );

    let untyped = MODERN
        .replacen("c: Counter\n", "c: Counter\nacc\n", 1)
        .replacen(
            "  p ^= 1\n",
            "  p ^= 1\n  local e = 1 { acc += e } delocal e = 1\n",
            1,
        );
    open(&mut c, &untyped);
    refused(
        &mut c,
        &untyped,
        selection(&untyped, "acc += e"),
        None,
        EXTRACT,
    );

    open(&mut c, MODERN);
    refused(
        &mut c,
        MODERN,
        selection(MODERN, "self.n += d"),
        None,
        EXTRACT,
    );
    refused(
        &mut c,
        MODERN,
        selection(MODERN, "let w: u32 = q"),
        None,
        EXTRACT,
    );
    refused(&mut c, MODERN, cursor(MODERN, "p += q"), None, EXTRACT);
    c.close();
}

#[test]
fn unused_mut_in_const_for_patterns_is_removed_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    for (from, to) in [
        ("for mut x in XS", "for x in XS"),
        ("for (mut a, b) in PAIRS", "for (a, b) in PAIRS"),
        (
            "for Point { x: mut px, y } in PTS",
            "for Point { x: px, y } in PTS",
        ),
    ] {
        let at = LOOPS.find(from).unwrap() + from.find("mut").unwrap();
        let next = run(&mut c, LOOPS, (at, at), UNUSED_MUT);
        assert_eq!(next, LOOPS.replacen(from, to, 1));
    }
    open(&mut c, LOOPS);
    let at = LOOPS.find("mut kept").unwrap();
    refused(&mut c, LOOPS, (at, at), None, UNUSED_MUT);
    c.close();
}
