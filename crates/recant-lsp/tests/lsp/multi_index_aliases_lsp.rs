#![doc = "Multi-index, tuple-index, sorted bool arrays, and type-alias receivers over stdio."]

use crate::json::Json;
use crate::overflowing_and_bytes_lsp::{
    ALIASED, ASCII, NONE, SOURCE, URI, accepted, array, bound, evaluated, has, hover, labels,
    lacks, named, probed, signed, unsigned,
};
use crate::protocol::*;

#[test]
fn multi_index_and_tuple_index_receivers_complete_and_hover() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "grid[0][1]",
        "GRID[1][0]",
        "p.items[0][1]",
        "pair.0[2]",
        "rows[1].0.first()",
        "PAIR.1",
        "p.n",
    ] {
        let got = labels(&mut c, expr);
        assert!(unsigned(&got), "{expr}: {got:?}");
        let call = format!("{expr}.count_ones()");
        assert!(accepted(&mut c, &call), "{call}");
        let text = probed(&format!("  let probe = {call}\n"));
        c.open(URI, &text);
        let method = text.find(&call).unwrap() + expr.len() + 1;
        let note = hover(&mut c, &text, method).unwrap();
        assert!(
            note.contains("fn count_ones(self) -> u32"),
            "{expr}: {note}"
        );
    }
    for expr in ["pair.1", "rows[0].1", "rows[1].1"] {
        let got = labels(&mut c, expr);
        assert!(signed(&got), "{expr}: {got:?}");
        assert!(accepted(&mut c, &format!("{expr}.abs()")), "{expr}");
        assert!(!accepted(&mut c, &format!("{expr}.len()")), "{expr}");
    }
    for expr in [
        "grid[0]",
        "p.items[0]",
        "p.items",
        "pair.0",
        "PAIR.0",
        "rows[0].0",
        "rows",
    ] {
        let got = labels(&mut c, expr);
        assert!(array(&got), "{expr}: {got:?}");
        let call = format!("{expr}.len()");
        assert!(accepted(&mut c, &call), "{call}");
        assert!(!accepted(&mut c, &format!("{expr}.count_ones()")), "{expr}");
        let text = probed(&format!("  let probe = {call}\n"));
        c.open(URI, &text);
        let method = text.find(&call).unwrap() + expr.len() + 1;
        let note = hover(&mut c, &text, method).unwrap();
        assert!(note.contains("fn len(self) -> u32"), "{expr}: {note}");
    }
    for expr in ["grid[0][1][0]", "pair.2", "pair.0.0", "rows[0]", "pair"] {
        let got = labels(&mut c, expr);
        assert!(lacks(&got, &["count_ones", "len"]), "{expr}: {got:?}");
    }
    assert!(has(&labels(&mut c, "pair.0"), &ASCII));
    evaluated(
        &mut c,
        &[
            ("let cell = grid[0][1].count_ones()", ": u32"),
            ("let size = pair.0.len()", ": u32"),
            ("let bits = pair.1.count_ones()", ": u32"),
            ("let width = rows[0].0.len()", ": u32"),
            ("let item = p.items[0][1].count_ones()", ": u32"),
            ("let mixed = rows[0].0[1].count_ones()", ": u32"),
            ("let head = grid[1].first()", ": u8"),
            ("let size2 = p.items[0].len()", ": u32"),
        ],
    );
    c.close();
}

#[test]
fn sorted_bool_arrays_offer_no_methods() {
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "[true, false].sort()",
        "[false; 3].sort()",
        "[flag, true].sort()",
        "[true, false].reverse().sort()",
    ] {
        assert_eq!(labels(&mut c, expr), NONE, "{expr}");
        assert!(!accepted(&mut c, expr), "{expr}");
    }
    for expr in ["[true, false]", "[true, false].reverse()", "[3, 1].sort()"] {
        let got = labels(&mut c, expr);
        assert!(array(&got), "{expr}: {got:?}");
        assert!(accepted(&mut c, &format!("{expr}.len()")), "{expr}");
    }
    assert_eq!(labels(&mut c, "[true, false].first()"), NONE);
    assert_eq!(labels(&mut c, "true"), NONE);
    c.close();
}

#[test]
fn type_aliases_expand_for_array_and_tuple_receivers() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut c = Client::start();
    c.initialize();
    for expr in [
        "gr",
        "gr[0]",
        "rs",
        "rs[1]",
        "dp",
        "dp[0]",
        "pa.0",
        "gr.first()",
    ] {
        let got = named(&mut c, "alias", expr);
        assert!(array(&got), "{expr}: {got:?}");
        assert!(has(&got, &ASCII) == expr.contains(['[', '.']), "{expr}");
        assert!(bound(&mut c, "alias", &format!("{expr}.len()")), "{expr}");
    }
    for expr in [
        "gr[0][1]",
        "rs[0][1]",
        "dp[1][0]",
        "pa.0[1]",
        "gr.first().first()",
    ] {
        let got = named(&mut c, "alias", expr);
        assert!(unsigned(&got), "{expr}: {got:?}");
        let call = format!("{expr}.count_ones()");
        assert!(bound(&mut c, "alias", &call), "{call}");
    }
    for (call, label) in [
        ("gr.len()", "fn len(self) -> u32"),
        ("gr[0].first()", "fn first(self) -> T"),
        ("dp[1][0].count_ones()", "fn count_ones(self) -> u32"),
        ("pa.0.len()", "fn len(self) -> u32"),
    ] {
        let text = probed(&format!("  let alias = {call}\n"));
        recant_syntax::parse_checked(&text).unwrap_or_else(|e| panic!("{call}: {e:?}"));
        c.open(URI, &text);
        let method = text.find(call).unwrap() + call.rfind('.').unwrap() + 1;
        let note = hover(&mut c, &text, method).unwrap();
        assert!(note.contains(label), "{call}: {note}");
    }
    assert!(signed(&named(&mut c, "alias", "pa.1")));
    assert!(bound(&mut c, "alias", "pa.1.abs()"));
    for expr in ["gr[0][1][0]", "pa", "pa.2"] {
        let got = named(&mut c, "alias", expr);
        assert!(lacks(&got, &["count_ones", "len"]), "{expr}: {got:?}");
    }
    let cyclic = SOURCE
        .replacen("type Deep = Rows", "type Deep = Loop\ntype Loop = Deep", 1)
        .replacen(
            ALIASED,
            "  let probe = dp.\n  let other = dp[0].\n  7\n}",
            1,
        );
    assert!(recant_syntax::parse_checked(&cyclic).is_err());
    c.open(URI, &cyclic);
    for line in ["  let probe = dp.", "  let other = dp[0]."] {
        let offset = cyclic.find(line).unwrap() + line.len();
        let items = c.result("textDocument/completion", at(URI, &cyclic, offset));
        assert_eq!(items, Json::Array(vec![]), "{line}");
    }
    evaluated(
        &mut c,
        &[
            ("let alias = gr[0]", ": [u8; 2]"),
            ("let cell = gr[0][1]", ": u8"),
            ("let line = rs[1]", ": [u8; 2]"),
            ("let deep = dp[0][1]", ": u8"),
            ("let left = pa.0", ": [u8; 2]"),
            ("let right = pa.1", ": i16"),
            ("let size = gr[0].len()", ": u32"),
            ("let ones = dp[1][0].count_ones()", ": u32"),
            ("let head = rs.first()", ": [u8; 2]"),
        ],
    );
    c.close();
}
