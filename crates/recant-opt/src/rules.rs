//! The rewrite rules of the e-graph (issue #152), each stated once, with
//! its side conditions, in the language of `crate::pattern`. The e-graph
//! (`crate::saturate`) reads [`rules`]; so does the solver test that
//! proves each one as a QF_BV identity under its conditions, and refutes
//! it without each condition (`recant_smt::rule_cert`, its tests).
//!
//! Constant folding is not a rule: a class whose word is known gets that
//! literal (`crate::egraph`), computed by `recant_mir::eval`.

use crate::pattern::Rule;
use std::sync::OnceLock;

/// The rules as text: name, left side, right side, conditions.
pub const TEXT: &[(&str, &str, &str, &[&str])] = &[
    // the commutative operators
    ("add-comm", "(?x + ?y)", "(?y + ?x)", &[]),
    ("mul-comm", "(?x * ?y)", "(?y * ?x)", &[]),
    ("xor-comm", "(?x ^ ?y)", "(?y ^ ?x)", &[]),
    ("and-comm", "(?x & ?y)", "(?y & ?x)", &[]),
    ("or-comm", "(?x | ?y)", "(?y | ?x)", &[]),
    ("eq-comm", "(?x == ?y)", "(?y == ?x)", &[]),
    // units and zeros
    ("add-0", "(?x + 0)", "?x", &[]),
    ("sub-0", "(?x - 0)", "?x", &[]),
    ("xor-0", "(?x ^ 0)", "?x", &[]),
    ("or-0", "(?x | 0)", "?x", &[]),
    ("and-ones", "(?x & 0xffffffff)", "?x", &[]),
    ("mul-1", "(?x * 1)", "?x", &[]),
    ("and-0", "(?x & 0)", "0", &[]),
    ("mul-0", "(?x * 0)", "0", &[]),
    ("or-ones", "(?x | 0xffffffff)", "0xffffffff", &[]),
    ("shl-0", "(?x << 0)", "?x", &[]),
    ("shr-0", "(?x >> 0)", "?x", &[]),
    ("shl-out", "(?x << $a)", "0", &["!($a < 32)"]),
    ("shr-out", "(?x >> $a)", "0", &["!($a < 32)"]),
    // one subexpression read twice
    ("xor-self", "(?x ^ ?x)", "0", &[]),
    ("sub-self", "(?x - ?x)", "0", &[]),
    ("and-self", "(?x & ?x)", "?x", &[]),
    ("or-self", "(?x | ?x)", "?x", &[]),
    ("eq-self", "(?x == ?x)", "1", &[]),
    ("lt-self", "(?x < ?x)", "0", &[]),
    ("add-self", "(?x + ?x)", "(?x << 1)", &[]),
    ("absorb-and", "(?x & (?x | ?y))", "?x", &[]),
    ("absorb-or", "(?x | (?x & ?y))", "?x", &[]),
    // products and shifts by constants
    (
        "mul-pow2",
        "(?x * $c)",
        "(?x << ctz($c))",
        &["(($c & ($c - 1)) == 0)"],
    ),
    ("shl-mul", "(?x << $a)", "(?x * (1 << $a))", &[]),
    ("mul-ones", "(?x * 0xffffffff)", "(0 - ?x)", &[]),
    (
        "shl-shl",
        "((?x << $a) << $b)",
        "(?x << ($a + $b))",
        &["($a < 32)", "($b < 32)"],
    ),
    (
        "shr-shr",
        "((?x >> $a) >> $b)",
        "(?x >> ($a + $b))",
        &["($a < 32)", "($b < 32)"],
    ),
    (
        "shl-shr",
        "((?x << $a) >> $a)",
        "(?x & (0xffffffff >> $a))",
        &[],
    ),
    (
        "shr-shl",
        "((?x >> $a) << $a)",
        "(?x & (0xffffffff << $a))",
        &[],
    ),
    (
        "shl-and",
        "((?x << $a) & $b)",
        "((?x & ($b >> $a)) << $a)",
        &[],
    ),
    (
        "shr-and",
        "((?x >> $a) & $b)",
        "((?x & ($b << $a)) >> $a)",
        &[],
    ),
    ("mul-shl", "((?x * ?y) << $a)", "(?x * (?y << $a))", &[]),
    // constants gathered
    ("sub-const", "(?x - $a)", "(?x + (0 - $a))", &[]),
    ("add-assoc-k", "((?x + $a) + $b)", "(?x + ($a + $b))", &[]),
    ("mul-assoc-k", "((?x * $a) * $b)", "(?x * ($a * $b))", &[]),
    ("xor-assoc-k", "((?x ^ $a) ^ $b)", "(?x ^ ($a ^ $b))", &[]),
    ("and-assoc-k", "((?x & $a) & $b)", "(?x & ($a & $b))", &[]),
    ("or-assoc-k", "((?x | $a) | $b)", "(?x | ($a | $b))", &[]),
    // distributing, and its converse (a shared operand read once)
    (
        "and-xor",
        "((?x ^ ?y) & ?z)",
        "((?x & ?z) ^ (?y & ?z))",
        &[],
    ),
    (
        "and-xor-f",
        "((?x & ?z) ^ (?y & ?z))",
        "((?x ^ ?y) & ?z)",
        &[],
    ),
    ("and-or", "((?x | ?y) & ?z)", "((?x & ?z) | (?y & ?z))", &[]),
    (
        "and-or-f",
        "((?x & ?z) | (?y & ?z))",
        "((?x | ?y) & ?z)",
        &[],
    ),
    (
        "mul-add",
        "((?x + ?y) * ?z)",
        "((?x * ?z) + (?y * ?z))",
        &[],
    ),
    (
        "mul-add-f",
        "((?x * ?z) + (?y * ?z))",
        "((?x + ?y) * ?z)",
        &[],
    ),
    (
        "mul-sub",
        "((?x - ?y) * ?z)",
        "((?x * ?z) - (?y * ?z))",
        &[],
    ),
    (
        "mul-sub-f",
        "((?x * ?z) - (?y * ?z))",
        "((?x - ?y) * ?z)",
        &[],
    ),
    (
        "shl-xor",
        "((?x ^ ?y) << $a)",
        "((?x << $a) ^ (?y << $a))",
        &[],
    ),
    (
        "shl-xor-f",
        "((?x << $a) ^ (?y << $a))",
        "((?x ^ ?y) << $a)",
        &[],
    ),
    (
        "shl-and2",
        "((?x & ?y) << $a)",
        "((?x << $a) & (?y << $a))",
        &[],
    ),
    (
        "shl-and2-f",
        "((?x << $a) & (?y << $a))",
        "((?x & ?y) << $a)",
        &[],
    ),
    (
        "shl-or",
        "((?x | ?y) << $a)",
        "((?x << $a) | (?y << $a))",
        &[],
    ),
    (
        "shl-or-f",
        "((?x << $a) | (?y << $a))",
        "((?x | ?y) << $a)",
        &[],
    ),
    (
        "shl-add",
        "((?x + ?y) << $a)",
        "((?x << $a) + (?y << $a))",
        &[],
    ),
    (
        "shl-add-f",
        "((?x << $a) + (?y << $a))",
        "((?x + ?y) << $a)",
        &[],
    ),
    (
        "shr-xor",
        "((?x ^ ?y) >> $a)",
        "((?x >> $a) ^ (?y >> $a))",
        &[],
    ),
    (
        "shr-xor-f",
        "((?x >> $a) ^ (?y >> $a))",
        "((?x ^ ?y) >> $a)",
        &[],
    ),
    (
        "shr-and2",
        "((?x & ?y) >> $a)",
        "((?x >> $a) & (?y >> $a))",
        &[],
    ),
    (
        "shr-and2-f",
        "((?x >> $a) & (?y >> $a))",
        "((?x & ?y) >> $a)",
        &[],
    ),
    (
        "shr-or",
        "((?x | ?y) >> $a)",
        "((?x >> $a) | (?y >> $a))",
        &[],
    ),
    (
        "shr-or-f",
        "((?x >> $a) | (?y >> $a))",
        "((?x | ?y) >> $a)",
        &[],
    ),
    // De Morgan, bitwise (not is `^ 0xffffffff`) and logical
    (
        "demorgan-and",
        "((?x ^ 0xffffffff) & (?y ^ 0xffffffff))",
        "((?x | ?y) ^ 0xffffffff)",
        &[],
    ),
    (
        "demorgan-or",
        "((?x ^ 0xffffffff) | (?y ^ 0xffffffff))",
        "((?x & ?y) ^ 0xffffffff)",
        &[],
    ),
    ("demorgan-not", "(!?x & !?y)", "!(?x | ?y)", &[]),
    // compares and logical not
    ("eq-0", "(?x == 0)", "!?x", &[]),
    ("not-xor", "!(?x ^ ?y)", "(?x == ?y)", &[]),
    ("not-sub", "!(?x - ?y)", "(?x == ?y)", &[]),
    ("not-3", "!!!?x", "!?x", &[]),
    ("lt-0", "(?x < 0)", "0", &[]),
    ("lt-1", "(?x < 1)", "!?x", &[]),
    ("gt-0", "(0 < ?x)", "!!?x", &[]),
    ("eq-add", "((?x + $a) == $b)", "(?x == ($b - $a))", &[]),
    ("eq-xor", "((?x ^ $a) == $b)", "(?x == ($a ^ $b))", &[]),
    (
        "eq-eq-mul",
        "((?x == $a) * (?x == $b))",
        "0",
        &["!($a == $b)"],
    ),
    // operands that never set the same bit
    ("or-xor", "(?x | ?y)", "(?x ^ ?y)", &["disjoint(?x, ?y)"]),
    ("xor-or", "(?x ^ ?y)", "(?x | ?y)", &["disjoint(?x, ?y)"]),
    ("add-xor", "(?x + ?y)", "(?x ^ ?y)", &["disjoint(?x, ?y)"]),
    ("xor-add", "(?x ^ ?y)", "(?x + ?y)", &["disjoint(?x, ?y)"]),
    ("and-disjoint", "(?x & ?y)", "0", &["disjoint(?x, ?y)"]),
];

/// The rules, read from [`TEXT`] once.
pub fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        TEXT.iter()
            .map(|(n, l, r, c)| Rule::parse(n, l, r, c).unwrap_or_else(|e| panic!("{e}")))
            .collect()
    })
}
