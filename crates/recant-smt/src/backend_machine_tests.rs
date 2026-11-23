//! Unit tests for injective pool-cache matching in [`super::at_stop`] (#676).

use super::at_stop;
use crate::machine;
use crate::pisa::{Mach, Stop, Why};
use crate::pisa_decode::Decoded;
use crate::pisa_word::Val;
use crate::rmir_block::Snap;
use crate::smtlib::{Script, Sort, lit};
use recant_backend::regs::Home;
use recant_emu::isa::Reg;
use std::collections::HashMap;

/// Parse and evaluate a quantifier-free boolean SMT-LIB2 formula built out of
/// `true`, `false`, `(and ...)`, `(or ...)`, `(= a b)`, `(_ bvN 32)`, and
/// zero-argument `(define-fun name () Bool body)` definitions against concrete
/// 32-bit values in `env`.
fn eval_smt_bool(script: &str, expr: &str, env: &HashMap<&str, u32>) -> bool {
    let mut defs: HashMap<String, String> = HashMap::new();
    for line in script.lines() {
        if let Some(rest) = line.strip_prefix("(define-fun ") {
            let mut parts = rest.splitn(4, ' ');
            let name = parts.next().expect("define-fun name");
            let params = parts.next().expect("define-fun params");
            let sort = parts.next().expect("define-fun sort");
            let body = parts.next().expect("define-fun body");
            if params == "()" && sort == "Bool" {
                let body = body.strip_suffix(')').expect("closing paren");
                defs.insert(name.to_string(), body.to_string());
            }
        }
    }
    let mut memo: HashMap<String, bool> = HashMap::new();
    eval_bool(expr.trim(), &defs, env, &mut memo)
}

fn split_sexp(inner: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = inner.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        if bytes[i] == b'(' {
            let mut depth = 0usize;
            while i < bytes.len() {
                if bytes[i] == b'(' {
                    depth += 1;
                } else if bytes[i] == b')' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
        } else {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b')' {
                i += 1;
            }
        }
        out.push(&inner[start..i]);
    }
    out
}

/// A bit-vector term: a literal, a name in `env`, or (for the count form)
/// `ite`, `bvadd` over Bool conditions.
fn eval_bv(tok: &str, env: &HashMap<&str, u32>) -> u32 {
    eval_bv_in(tok, &HashMap::new(), env, &mut HashMap::new()).0
}

/// A bit-vector term's value and declared width: a literal `(_ bvN W)` has
/// width `W`, a name in `env` 32 bits, an `ite` its branches' width, and a
/// `bvadd` its operands' width, its sum cut to that width as SMT-LIB2 wraps
/// it, so a count form too narrow for its count reads wrong here as in Z3.
fn eval_bv_in(
    tok: &str,
    defs: &HashMap<String, String>,
    env: &HashMap<&str, u32>,
    memo: &mut HashMap<String, bool>,
) -> (u32, u32) {
    if let Some(rest) = tok.strip_prefix("(_ bv") {
        let mut it = rest.trim_end_matches(')').split_whitespace();
        let num = it.next().expect("bv literal value");
        let width = it.next().expect("bv literal width");
        return (
            num.parse().expect("u32 literal"),
            width.parse().expect("bv literal width"),
        );
    }
    if let Some(inner) = tok.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        let parts = split_sexp(inner);
        return match parts[0] {
            "ite" => match eval_bool(parts[1], defs, env, memo) {
                true => eval_bv_in(parts[2], defs, env, memo),
                false => eval_bv_in(parts[3], defs, env, memo),
            },
            "bvadd" => {
                let terms: Vec<(u32, u32)> = parts[1..]
                    .iter()
                    .map(|p| eval_bv_in(p, defs, env, memo))
                    .collect();
                let width = terms[0].1;
                assert!(
                    terms.iter().all(|t| t.1 == width),
                    "bvadd operands of one width in `{tok}`"
                );
                let sum: u64 = terms.iter().map(|t| u64::from(t.0)).sum();
                let mask = u64::MAX >> (64 - width);
                ((sum & mask) as u32, width)
            }
            other => panic!("unexpected bv op `{other}` in `{tok}`"),
        };
    }
    let v = *env
        .get(tok)
        .unwrap_or_else(|| panic!("missing bv binding for `{tok}`"));
    (v, 32)
}

fn eval_bool(
    expr: &str,
    defs: &HashMap<String, String>,
    env: &HashMap<&str, u32>,
    memo: &mut HashMap<String, bool>,
) -> bool {
    if expr == "true" {
        return true;
    }
    if expr == "false" {
        return false;
    }
    if let Some(&v) = memo.get(expr) {
        return v;
    }
    if let Some(body) = defs.get(expr) {
        let v = eval_bool(body, defs, env, memo);
        memo.insert(expr.to_string(), v);
        return v;
    }
    let inner = expr
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or_else(|| panic!("unexpected bool atom `{expr}`"));
    let parts = split_sexp(inner);
    match parts[0] {
        "and" => parts[1..].iter().all(|p| eval_bool(p, defs, env, memo)),
        "or" => parts[1..].iter().any(|p| eval_bool(p, defs, env, memo)),
        "=" => {
            assert_eq!(parts.len(), 3, "unexpected eq arity: {expr}");
            eval_bv(parts[1], env) == eval_bv(parts[2], env)
        }
        "bvule" => {
            eval_bv_in(parts[1], defs, env, memo).0 <= eval_bv_in(parts[2], defs, env, memo).0
        }
        other => panic!("unexpected op `{other}` in `{expr}`"),
    }
}

/// Brute-force reference oracle for injective matching of `vars = [(at_i, w_i)]`
/// against `pool = [reg_p]`: each variable matches either `at_i == w_i` or
/// (`at_i == 0 && reg_p == w_i`) for pairwise-distinct indices `p`.
fn oracle_injective(vars: &[(u32, u32)], pool: &[u32]) -> bool {
    fn go(idx: usize, used: u32, vars: &[(u32, u32)], pool: &[u32]) -> bool {
        if idx == vars.len() {
            return true;
        }
        let (at, w) = vars[idx];
        if at == w && go(idx + 1, used, vars, pool) {
            return true;
        }
        if at == 0 {
            for (p, &reg) in pool.iter().enumerate() {
                if (used & (1 << p)) == 0 && reg == w && go(idx + 1, used | (1 << p), vars, pool) {
                    return true;
                }
            }
        }
        false
    }
    go(0, 0, vars, pool)
}

fn dummy_stop(m: Mach) -> Stop {
    Stop {
        guard: "true".to_string(),
        why: Why::TPark,
        instr: Decoded {
            name: "IAddi",
            fields: Vec::new(),
        },
        m,
    }
}

fn blank_mach() -> Mach {
    Mach::new(0, vec![Val::C(0); 32])
}

#[test]
fn injective_matching_rejects_two_vars_sharing_one_pool_reg_and_emits_no_let() {
    let mut s = Script::new();
    for name in ["p1", "w1", "w2"] {
        s.declare(name, Sort::Bv(32));
    }
    let homes = [Home::Word(1), Home::Word(2)];
    let mut m = blank_mach();
    m.regs[23] = Val::T("p1".to_string());
    let stop = dummy_stop(m);
    let snap = Snap {
        words: vec!["w1".to_string(), "w2".to_string()],
        parks: vec![machine::live(); 2],
        mem: None,
    };
    let form = at_stop(&mut s, &homes, 22, &stop, &snap).expect("at_stop succeeds");
    assert!(
        !s.text().contains("(let") && !form.contains("(let"),
        "must never emit SMT-LIB2 let:\n{}\n{form}",
        s.text()
    );
    // Two variables with identical nonzero value CANNOT alias one pool register.
    for w1 in 0..=2u32 {
        for w2 in 0..=2u32 {
            for p1 in 0..=2u32 {
                let env = HashMap::from([("w1", w1), ("w2", w2), ("p1", p1)]);
                let got = eval_smt_bool(s.text(), &form, &env);
                let want = oracle_injective(&[(0, w1), (0, w2)], &[p1]);
                assert_eq!(
                    got,
                    want,
                    "w1={w1}, w2={w2}, p1={p1}:\n{}\n{form}",
                    s.text()
                );
            }
        }
    }
    assert!(!eval_smt_bool(
        s.text(),
        &form,
        &HashMap::from([("w1", 7), ("w2", 7), ("p1", 7)])
    ));
}

#[test]
fn pass2_greedy_pool_claim_is_injective() {
    let mut s = Script::new();
    s.declare("x", Sort::Bv(32));
    let homes = [Home::Word(1), Home::Word(2)];
    let mut m = blank_mach();
    m.regs[23] = Val::T("x".to_string());
    let stop = dummy_stop(m);
    let snap = Snap {
        words: vec!["x".to_string(), "x".to_string()],
        parks: vec![machine::live(); 2],
        mem: None,
    };
    let form = at_stop(&mut s, &homes, 22, &stop, &snap).expect("at_stop succeeds");
    // Only x == 0 satisfies both frame vars when only one pool reg holds x.
    assert!(eval_smt_bool(s.text(), &form, &HashMap::from([("x", 0)])));
    assert!(!eval_smt_bool(s.text(), &form, &HashMap::from([("x", 1)])));
    assert!(!eval_smt_bool(s.text(), &form, &HashMap::from([("x", 42)])));
}

#[test]
fn cond_register_is_never_a_pool_register() {
    let mut s = Script::new();
    s.declare("x", Sort::Bv(32));
    let homes = [Home::Word(1)];
    let mut m = blank_mach();
    m.regs[22] = Val::T("x".to_string());
    let stop = dummy_stop(m);
    let snap = Snap {
        words: vec!["x".to_string()],
        parks: vec![machine::live()],
        mem: None,
    };
    let form = at_stop(&mut s, &homes, 22, &stop, &snap).expect("at_stop succeeds");
    assert!(eval_smt_bool(s.text(), &form, &HashMap::from([("x", 0)])));
    assert!(!eval_smt_bool(s.text(), &form, &HashMap::from([("x", 5)])));
}

#[test]
fn nonzero_frame_literal_and_zero_pool_pruning_match_oracle() {
    let mut s = Script::new();
    for name in ["p2", "w1", "w2"] {
        s.declare(name, Sort::Bv(32));
    }
    let homes = [Home::Word(1), Home::Word(2)];
    let mut m = blank_mach();
    m.mem.insert(1, Val::C(7));
    m.mem.insert(2, Val::T(lit(32, 0)));
    m.regs[23] = Val::T(lit(32, 0));
    m.regs[24] = Val::T("p2".to_string());
    let stop = dummy_stop(m);
    let snap = Snap {
        words: vec!["w1".to_string(), "w2".to_string()],
        parks: vec![machine::live(); 2],
        mem: None,
    };
    let form = at_stop(&mut s, &homes, 22, &stop, &snap).expect("at_stop succeeds");
    // Only 1 remaining var (`k == 1`), so no count-form `define-fun`s.
    assert!(!s.text().contains("(define-fun sp"), "{}", s.text());
    for w1 in [0, 7, 9] {
        for w2 in [0, 5, 7] {
            for p2 in [0, 5, 7] {
                let env = HashMap::from([("w1", w1), ("w2", w2), ("p2", p2)]);
                let got = eval_smt_bool(s.text(), &form, &env);
                let want = oracle_injective(&[(7, w1), (0, w2)], &[0, p2]);
                assert_eq!(got, want, "w1={w1}, w2={w2}, p2={p2}");
            }
        }
    }
}

#[test]
fn exact_matching_agrees_with_oracle_for_three_vars_and_two_pool_regs() {
    let mut s = Script::new();
    for name in ["a3", "w1", "w2", "w3", "p1", "p2"] {
        s.declare(name, Sort::Bv(32));
    }
    // Two zero-frame vars (candidates for pool registers r23, r24) plus one
    // non-zero symbolic frame var (must match its own frame word directly).
    let homes = [Home::Word(1), Home::Word(2), Home::Word(3)];
    let mut m = blank_mach();
    m.mem.insert(3, Val::T("a3".to_string()));
    m.regs[23] = Val::T("p1".to_string());
    m.regs[24] = Val::T("p2".to_string());
    let stop = dummy_stop(m);
    let snap = Snap {
        words: vec!["w1".to_string(), "w2".to_string(), "w3".to_string()],
        parks: vec![machine::live(); 3],
        mem: None,
    };
    let form = at_stop(&mut s, &homes, 22, &stop, &snap).expect("at_stop succeeds");
    assert!(!s.text().contains("(let"), "{}", s.text());
    let vals = [0u32, 1, 2, 3];
    for &a3 in &vals {
        for &w1 in &vals {
            for &w2 in &vals {
                for &w3 in &vals {
                    for &p1 in &vals {
                        for &p2 in &vals {
                            let env = HashMap::from([
                                ("a3", a3),
                                ("w1", w1),
                                ("w2", w2),
                                ("w3", w3),
                                ("p1", p1),
                                ("p2", p2),
                            ]);
                            let got = eval_smt_bool(s.text(), &form, &env);
                            let want = a3 == w3 && oracle_injective(&[(0, w1), (0, w2)], &[p1, p2]);
                            assert_eq!(
                                got, want,
                                "mismatch for a3={a3} w=({w1},{w2},{w3}) p=({p1},{p2})"
                            );
                        }
                    }
                }
            }
        }
    }

    // Three zero-frame vars against two pool regs: full 3x2 truth table.
    let mut s2 = Script::new();
    for name in ["w1", "w2", "w3", "p1", "p2"] {
        s2.declare(name, Sort::Bv(32));
    }
    let mut m2 = blank_mach();
    m2.regs[23] = Val::T("p1".to_string());
    m2.regs[24] = Val::T("p2".to_string());
    let stop2 = dummy_stop(m2);
    let form2 = at_stop(&mut s2, &homes, 22, &stop2, &snap).expect("at_stop succeeds");
    for &w1 in &vals {
        for &w2 in &vals {
            for &w3 in &vals {
                for &p1 in &vals {
                    for &p2 in &vals {
                        let env = HashMap::from([
                            ("w1", w1),
                            ("w2", w2),
                            ("w3", w3),
                            ("p1", p1),
                            ("p2", p2),
                        ]);
                        let got = eval_smt_bool(s2.text(), &form2, &env);
                        let want = oracle_injective(&[(0, w1), (0, w2), (0, w3)], &[p1, p2]);
                        assert_eq!(
                            got, want,
                            "3x2 mismatch for w=({w1},{w2},{w3}) p=({p1},{p2})"
                        );
                    }
                }
            }
        }
    }
}

/// A tiny deterministic generator (xorshift) for the wide-pool truth tables.
fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

#[test]
fn wide_pool_count_form_agrees_with_oracle_and_has_no_cap() {
    // A pool wider than the old 2^m DP's cap (#731): the count form is
    // polynomial, uncapped, and exactly the injective matching.
    let (k, m) = (5usize, 14);
    let mut s = Script::new();
    let homes: Vec<Home> = (1..=k as u32).map(Home::Word).collect();
    let mut mach = blank_mach();
    let words: Vec<String> = (0..k).map(|i| format!("w{i}")).collect();
    let pool: Vec<String> = (0..m).map(|p| format!("p{p}")).collect();
    for (p, name) in pool.iter().enumerate() {
        mach.regs[1 + p] = Val::T(name.clone());
    }
    let stop = dummy_stop(mach);
    let snap = Snap {
        words: words.clone(),
        parks: vec![machine::live(); k],
        mem: None,
    };
    let form = at_stop(&mut s, &homes, 22, &stop, &snap).expect("no cap on a wide pool");
    assert!(!s.text().contains("(let") && !form.contains("(let"));
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut agree = [0usize; 2];
    for case in 0..4000 {
        // small value ranges so that classes collide often
        let span = 2 + (case % 3) as u64;
        let ws: Vec<u32> = (0..k).map(|_| (next(&mut seed) % span) as u32).collect();
        let ps: Vec<u32> = (0..m).map(|_| (next(&mut seed) % span) as u32).collect();
        let mut env: HashMap<&str, u32> = HashMap::new();
        for (n, v) in words.iter().zip(&ws).chain(pool.iter().zip(&ps)) {
            env.insert(n.as_str(), *v);
        }
        let got = eval_smt_bool(s.text(), &form, &env);
        let vars: Vec<(u32, u32)> = ws.iter().map(|w| (0, *w)).collect();
        let want = oracle_injective(&vars, &ps);
        assert_eq!(got, want, "w={ws:?} p={ps:?}");
        agree[usize::from(want)] += 1;
    }
    assert!(
        agree[0] > 100 && agree[1] > 100,
        "both outcomes covered: {agree:?}"
    );
}

#[test]
fn syntactic_home_and_pool_matches_stay_in_real_layout_bounds() {
    // Realistic spilled layout: 21 resident homes (r1..=r21), cond r22, pool r23..=r28.
    let mut s = Script::new();
    let mut homes: Vec<Home> = (1..=21).map(|r| Home::Reg(Reg::from_bits(r))).collect();
    homes.extend((1..=6).map(Home::Word));
    let mut m = blank_mach();
    let mut words = Vec::new();
    for (r, slot) in m.regs.iter_mut().enumerate().skip(1).take(21) {
        let name = format!("v{}", r - 1);
        *slot = Val::T(name.clone());
        words.push(name);
    }
    // 4 uncached frame vars (syntactic home match) + 2 cached frame vars (syntactic pool match).
    for k in 0..4 {
        let name = format!("f{k}");
        m.mem.insert((k + 1) as u32, Val::T(name.clone()));
        words.push(name);
    }
    m.regs[23] = Val::T("f4".to_string());
    m.regs[24] = Val::T("f5".to_string());
    words.push("f4".to_string());
    words.push("f5".to_string());
    let stop = dummy_stop(m);
    let snap = Snap {
        words,
        parks: vec![machine::live(); homes.len()],
        mem: None,
    };
    let _form = at_stop(&mut s, &homes, 22, &stop, &snap).expect("at_stop succeeds");
    // Common case (Pass 1 + Pass 2) emits zero count-form definitions.
    assert!(!s.text().contains("(define-fun s"), "{}", s.text());
}
