//! Unit tests of the groups run as their effect (#1237): two-word groups
//! of a real lift are kept, and a code is kept for one group only, with
//! one set of wraps.

use super::{Groups, Lowered, distinct, fresh, lowered};
use crate::lift_struct::{Found, check};
use crate::llvm_ir::{self, Func};
use recant_lift::Lifted;

const DL: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128""#;

/// The checker's reading, the lift and the structural check of a function
/// of a two-word sum and product.
fn sums() -> (Func, Lifted, Found) {
    let ir = format!(
        "{DL}\ndefine noundef i32 @f(i64 noundef %a, i64 noundef %b, i64 noundef %c) unnamed_addr {{\nstart:\n  %s = add i64 %a, %b\n  %t = mul i64 %s, %c\n  %s1 = lshr i64 %t, 16\n  %s2 = lshr i64 %s1, 16\n  %hi = trunc i64 %s2 to i32\n  %lo = trunc i64 %t to i32\n  %o = xor i32 %hi, %lo\n  ret i32 %o\n}}\n"
    );
    let f = llvm_ir::read(&ir, "f").unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(&ir, "f").unwrap_or_else(|e| panic!("lifter: {e}"));
    let found = check(&f, &l).unwrap_or_else(|e| panic!("lift-struct: {e}"));
    (f, l, found)
}

#[test]
fn two_word_groups_of_a_real_lift_are_kept() {
    let (f, l, found) = sums();
    let g = Groups::of(&f, &l, &found).expect("two-word groups kept");
    assert!(g.len() >= 2, "a walk of `%s` and of `%t`: {}", g.len());
    assert!(g.outputs() >= 2, "{}", g.outputs());
    let reading = g.reading(&f);
    let calls = crate::llvm_scall::called(&reading);
    assert!(calls.iter().all(|c| c.starts_with("two64.")), "{calls:?}");
    assert!(!g.used(), "no encoder ran one yet");
}

#[test]
fn a_code_names_one_group_with_one_set_of_wraps() {
    let (f, l, found) = sums();
    let (parts, sites) = &found.wide;
    let site = &sites[0];
    let part = parts[site.group].as_ref().expect("planned");
    let walk = || lowered(&l.program, part, site).expect("lowers");
    let outs: Vec<usize> = (0..part.outs.len()).collect();
    let once = distinct(vec![walk(), walk()], &outs).expect("the same wraps");
    assert_eq!(once.len(), 1, "the same code once");
    let mut moved = walk();
    let first = moved.outs[0].expect("held");
    moved.outs[0] = Some(first + 1);
    assert!(
        distinct(vec![walk(), moved], &outs).is_none(),
        "the same code with other wraps"
    );
    let w = walk();
    let other = Lowered {
        group: site.group + 1,
        code: w.code,
        ins: w.ins,
        zero: w.zero,
        wraps: Vec::new(),
        inverse: w.inverse,
        written: w.written,
        touched: w.touched,
        fast: false,
    };
    assert!(!fresh(&[other], &once), "another group's code");
    assert!(fresh(&[], &once));
    // a walk of another group with this group's code drops one of them
    let all = Groups::of(&f, &l, &found).expect("kept");
    let mut dup = found.clone();
    let b = (sites.iter().map(|s| s.group))
        .find(|g| *g != site.group)
        .expect("a second group");
    dup.wide.1.push(super::Site {
        group: b,
        ..site.clone()
    });
    let fewer = Groups::of(&f, &l, &dup).expect("one group kept");
    assert!(fewer.outputs() < all.outputs(), "a group dropped");
    assert!(fewer.len() < all.len());
}
