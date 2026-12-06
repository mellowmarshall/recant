//! Unit tests of the group plan (#1237): two-word groups planned beside
//! four-word ones, and its guards (a line wider than 32 bits, an output of
//! no input, a name of a function called through a callee).

use super::{parts, taken, total};
use crate::llvm_ir::{self, Func, Kind};

const DL: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128""#;

/// Two-word groups: a sum of constants (its lines read no input), the sum
/// of the parameters, and with `mul` the product of it and `%b` (else
/// their sum) plus the constants.
fn sums(op: &str) -> String {
    format!(
        "{DL}\ndefine noundef i32 @f(i64 noundef %a, i64 noundef %b) unnamed_addr {{\nstart:\n  %k = add i64 5, 7\n  %s = add i64 %a, %b\n  %p = {op} i64 %s, %b\n  %t = add i64 %p, %k\n  %s1 = lshr i64 %t, 16\n  %s2 = lshr i64 %s1, 16\n  %hi = trunc i64 %s2 to i32\n  %lo = trunc i64 %t to i32\n  %o = xor i32 %hi, %lo\n  ret i32 %o\n}}\n"
    )
}

fn read(ir: &str, sym: &str) -> Func {
    llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("{sym}: {e}"))
}

#[test]
fn two_word_groups_are_planned_with_their_own_names() {
    let f = read(&sums("mul"), "f");
    assert!(f.wide.is_empty(), "no four-word group");
    let ps = parts(&f);
    assert_eq!(ps.len(), f.groups.len(), "one entry per two-word group");
    let s = ps[1].as_ref().expect("`%s` is planned");
    let names: Vec<&str> = s.outs.iter().map(|o| o.uf.as_str()).collect();
    assert_eq!(names, ["two64.1.0", "two64.1.1"], "`%s.lo` and `%s.hi`");
    let ins: Vec<&str> = s.ins.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(ins, ["a.lo", "b.lo", "a.hi", "b.hi"]);
    let ufs: Vec<String> = ps
        .iter()
        .flatten()
        .flat_map(|p| &p.outs)
        .map(|o| crate::llvm_scall::uf(&o.uf))
        .collect();
    let mut once = ufs.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), ufs.len(), "no two outputs share a function");
}

#[test]
fn two_word_groups_are_planned_only_beside_a_product() {
    let f = read(&sums("add"), "f");
    assert_eq!(f.groups.len(), 8, "k, s, p, t, two shifts, two truncs");
    assert!(parts(&f).iter().all(Option::is_none), "no product");
    let f = read(&sums("mul"), "f");
    assert!(parts(&f)[2].is_some(), "the product `%p` is planned");
}

#[test]
fn an_output_of_no_input_is_not_planned() {
    let f = read(&sums("mul"), "f");
    let k = &f.groups[0];
    assert_eq!(k.wide.name.as_deref(), Some("k"));
    assert!(parts(&f)[0].is_none(), "`%k` reads only constants");
    for p in parts(&f).iter().flatten() {
        assert!(p.outs.iter().all(|o| !o.deps.is_empty()), "{p:?}");
    }
}

#[test]
fn a_line_wider_than_32_bits_is_not_total() {
    let ir = format!(
        "{DL}\ndefine noundef i32 @g(i64 noundef %a, i32 noundef %x) unnamed_addr {{\nstart:\n  %s = add i64 %a, %a\n  %t = trunc i64 %s to i32\n  %y = add i32 %x, %t\n  ret i32 %y\n}}\n"
    );
    let gated = llvm_ir::gate(&ir).expect("gates");
    let f = llvm_ir::read_at_gated(&gated, "g", &[], (true, false)).expect("read at 64 bits");
    let insts = &f.blocks[0].insts;
    let add = |w: u32| {
        insts
            .iter()
            .find(|i| i.width == w && matches!(i.kind, Kind::Bin { .. }))
    };
    assert!(!total(add(64).expect("the 64-bit add")));
    assert!(total(add(32).expect("the 32-bit add")));
}

#[test]
fn a_function_called_through_a_callee_is_taken() {
    let ir = format!(
        "{DL}\ndefine noundef i32 @f(i32 noundef %x) unnamed_addr {{\nstart:\n  %y = call noundef i32 @g(i32 noundef %x) #0\n  ret i32 %y\n}}\ndefine noundef i32 @g(i32 noundef %x) unnamed_addr {{\nstart:\n  %y = call noundef i32 @h(i32 noundef %x) #0\n  ret i32 %y\n}}\ndefine noundef i32 @h(i32 noundef %x) unnamed_addr {{\nstart:\n  %y = add i32 %x, 1\n  ret i32 %y\n}}\nattributes #0 = {{ nounwind }}\n"
    );
    let f = read(&ir, "f");
    let names: Vec<&str> = f.callees.iter().map(|c| c.name.as_str()).collect();
    assert!(names.contains(&"h"), "`@h` is a callee: {names:?}");
    let t = taken(&f);
    for g in ["g", "h"] {
        assert!(t.contains(&crate::llvm_scall::uf(g)), "`@{g}`: {t:?}");
    }
}
