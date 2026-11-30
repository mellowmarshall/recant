//! The checker's `scall` production (#1026), written apart from the
//! lifter's (`recant_lift::gate_scall`): a call of a pure scalar function
//! the module defines, which the inliner leaves in place and the reading
//! takes as [`crate::llvm_ir::Kind::Call`] (`crate::llvm_scall`).
//! Trusted code.
//!
//! `%v = [tail] call noundef [zeroext] iW @f(A, ...) #N`: `W` is `1`, `8`,
//! `16` or `32`, `zeroext` only before a narrower result, `@f` no
//! intrinsic and not the personality; one argument or more, each
//! `iK noundef [zeroext] V` with `K` of the same four (`zeroext` only below
//! 32) and `V` a local or an `iK` as LLVM prints it
//! (`crate::llvm_gate::value`). No `musttail` or `notail`, no `signext`
//! or `range`, no pointer or wider integer, no operand bundle. The module
//! rule (`crate::llvm_gate_call::check`): `@f` is a `define` of the
//! module; the group `#N` is `{ nounwind }` alone
//! (`crate::llvm_gate_decl`'s `GroupRule::Call`).

use crate::llvm_gate::{def, group, lit, one, opt, value, whole};
use crate::llvm_target::Target;

/// The width of a scalar call's type word `s`.
fn narrow(s: &str) -> Option<u32> {
    match s {
        "i1" => Some(1),
        "i8" => Some(8),
        "i16" => Some(16),
        "i32" => Some(32),
        _ => None,
    }
}

/// `iK noundef [zeroext] V`, and the rest.
fn argument<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    let (h, t) = t.split_first()?;
    let k = narrow(h)?;
    let t = lit(t, "noundef")?;
    let t = if k < 32 { opt(t, "zeroext") } else { t };
    value(t, k)
}

/// The `scall` line of the module doc.
pub(crate) fn scall(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(opt(def(t)?, "tail"), "call noundef")?;
        let ext = lit(t, "zeroext");
        let t = ext.unwrap_or(t);
        let (h, t) = t.split_first()?;
        let w = narrow(h)?;
        (ext.is_none() || w < 32).then_some(())?;
        let callee = |s: &str| {
            s.strip_prefix('@')
                .is_some_and(|n| !n.starts_with("llvm.") && n != "rust_eh_personality")
        };
        let mut t = argument(lit(one(t, callee)?, "(")?)?;
        while let Some(rest) = lit(t, ",") {
            t = argument(rest)?;
        }
        one(lit(t, ")")?, group)
    };
    whole(read())
}

#[cfg(test)]
mod tests {
    use crate::llvm_gate::gate;
    use crate::llvm_target::Target;

    const CALL: &str = "  %_6 = tail call noundef i8 @_RNvNtCs_8aes_call6aes1284sbox(i8 noundef zeroext %.sroa.4.0.extract.trunc) #13";

    #[test]
    fn the_real_calls_and_their_near_misses() {
        let r = Target::Riscv32;
        assert_eq!(gate(CALL, r).map(|g| g.0), Ok("scall"));
        for (from, to) in [
            ("tail call", "call"),
            ("%.sroa.4.0.extract.trunc)", "%a, i8 noundef zeroext 2)"),
            ("%.sroa.4.0.extract.trunc)", "%a, i32 noundef -7)"),
            ("noundef i8 @", "noundef zeroext i1 @"),
            ("i8 noundef zeroext %.sroa", "i16 noundef zeroext %.sroa"),
            ("i8 noundef zeroext %.sroa", "i32 noundef %.sroa"),
        ] {
            let line = CALL.replacen(from, to, 1);
            assert_eq!(gate(&line, r).map(|g| g.0), Ok("scall"), "{line}");
        }
        for (from, to) in [
            ("tail call", "musttail call"),
            ("tail call", "notail call"),
            ("noundef i8 @", "i8 @"),
            ("noundef i8 @", "noundef i64 @"),
            ("noundef i8 @", "noundef zeroext i32 @"),
            ("noundef i8 @", "noundef range(i8 0, 9) i8 @"),
            ("noundef i8 @", "noundef signext i8 @"),
            ("i8 noundef zeroext %.sroa", "i8 noundef signext %.sroa"),
            ("i8 noundef zeroext %.sroa", "i8 zeroext %.sroa"),
            ("i8 noundef zeroext %.sroa", "i32 noundef zeroext %.sroa"),
            ("i8 noundef zeroext %.sroa", "i64 noundef %.sroa"),
            ("i8 noundef zeroext %.sroa", "ptr noundef %.sroa"),
            ("%.sroa.4.0.extract.trunc)", "poison)"),
            ("%.sroa.4.0.extract.trunc)", "256)"),
            ("i8 noundef zeroext %.sroa.4.0.extract.trunc", ""),
            ("@_RNvNtCs_8aes_call6aes1284sbox", "@llvm.ctpop.i8"),
            (" #13", ""),
            ("#13", "#13 [ \"x\"() ]"),
        ] {
            let line = CALL.replacen(from, to, 1);
            assert_ne!(gate(&line, r).map(|g| g.0), Ok("scall"), "{line}");
        }
    }
}
