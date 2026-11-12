//! The lift-rule lemma of an instruction with a 64-bit value or operand:
//! each 64-bit value's word is stated by its fact (`crate::llvm_low64`):
//! the value itself below a bound (a slice's `i64` value, #471), or its low
//! 32 bits (a low-word `i64` value, #488). The LLVM side is the 64-bit
//! reading (`crate::llvm_bv`), poison included; the rule's word is its
//! expression, or a shift by a value's steps (`crate::lift_shift::word`).

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_rules::{Matched, Template, below, rename_operands, word};
use crate::llvm_bv::{self, V};
use crate::llvm_ir::{Arg as LArg, Ins};
use crate::llvm_low64::Fact;
use crate::smtlib::{Script, Sort, and, app, eq, extract, lit, not, zext};
use recant_mir::ir::Value;
use std::collections::HashMap;

/// The word a 64-bit value's fact claims for `x` (32 bits) and the bits `b`.
fn held(fact: Fact, x: &str, b: &str) -> String {
    match fact {
        Fact::Below(m) => and(&[
            eq(&zext(32, x), b),
            app("bvule", &[b, &lit(64, u64::from(m))]),
        ]),
        Fact::Low => eq(x, &extract(31, 0, b)),
    }
}

/// The lemma of `i` matched as `m` when `i` or one of its operands is 64
/// bits, each 64-bit value's fact in `facts` (`crate::llvm_slice::bounds`).
pub fn lemmas_64(
    i: &Ins,
    m: &Matched,
    facts: &HashMap<String, Fact>,
) -> Result<Vec<Certificate>, String> {
    let fact = |n: &str| {
        facts
            .get(n)
            .copied()
            .ok_or_else(|| format!("64-bit value `%{n}` has no fact"))
    };
    let wide = m.args.iter().filter_map(|(a, w)| match a {
        LArg::Local(n) if *w == 64 => Some(n.as_str()),
        _ => None,
    });
    let out = i.name.as_deref().filter(|_| i.width == 64);
    let low = wide.chain(out).any(|n| facts.get(n) == Some(&Fact::Low));
    let mut s = Script::new();
    // a lemma of bounded values alone keeps #471's text (and its cache key)
    let claim = match low {
        false => {
            "(64-bit bounded): {}\nclaim: under the 64-bit capacity bounds, the rule's R-MIR word equals the 64-bit LLVM reading's bits"
        }
        true => {
            "(64-bit): {}\nclaim: under each 64-bit value's fact (below its bound, or its low 32 bits), the rule's R-MIR word is the 64-bit LLVM reading's word"
        }
    };
    s.comment(&format!(
        "recant-smt lift-rule lemma {}",
        claim.replace("{}", m.rule.name)
    ));
    let mut renamed = i.clone();
    let mut env: HashMap<String, V> = HashMap::new();
    let mut words: HashMap<Value, String> = HashMap::new();
    let mut inputs = Vec::new();
    for (k, (a, w)) in m.args.iter().enumerate() {
        if let LArg::Local(n) = a {
            let b = s.declare(&format!("b{k}"), Sort::Bv(*w));
            let p = s.declare(&format!("p{k}"), Sort::Bool);
            let x = s.declare(&format!("x{k}"), Sort::Bv(32));
            let term = if *w == 64 {
                app("=>", &[&not(&p), &held(fact(n)?, &x, &b)])
            } else {
                let same = app("=>", &[&not(&p), &eq(&x, &zext(32 - w, &b))]);
                and(&[same, below(&x, *w)])
            };
            s.assert_named(&format!("operand_{k}"), &term);
            env.insert(format!("a{k}"), llvm_bv::value(&b, &p, *w));
            words.insert(Value(k as u32), x.clone());
            inputs.push(x);
        }
    }
    rename_operands(&mut renamed.kind);
    renamed.name = Some("r".into());
    let v = llvm_bv::inst(&mut s, &env, &renamed)?;
    let got = match &m.template {
        Template::Expr(e) => word(e, &words)?,
        Template::Shift(steps) => crate::lift_shift::word(&mut s, steps, &words)?,
        _ => {
            return Err(format!(
                "64-bit rule `{}` is not an expression or a shift",
                m.rule.name
            ));
        }
    };
    let premises = s.clone();
    let claim = if i.width == 64 {
        let out = i.name.as_deref().unwrap_or_default();
        app("=>", &[&not(&v.poison), &held(fact(out)?, &got, &v.bits)])
    } else {
        let exact = app(
            "=>",
            &[&not(&v.poison), &eq(&got, &zext(32 - i.width, &v.bits))],
        );
        and(&[exact, below(&got, i.width)])
    };
    s.assert_named("rule_differs", &not(&claim));
    Ok(vec![Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule {}", m.rule.name),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    }])
}
