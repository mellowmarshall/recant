//! The gate's `scall` production (#1026): a call of a pure scalar
//! function this module defines, which the inliner leaves in place and the
//! lifter lifts once as a procedure of its own (`crate::scall`).
//! recant-smt reads the same production apart (`llvm_gate_scall`).
//!
//! `%v = ` [`tail `] `call noundef ` [`zeroext `] `iW @f(` A (`, ` A)* `) #N`,
//! `W` one of `1 8 16 32` (`zeroext` only below 32), `@f` no intrinsic,
//! where each argument A is `iK noundef ` [`zeroext `] `V`, `K` one of
//! `1 8 16 32` (`zeroext` only below 32) and `V` a local or an `iK` as
//! LLVM prints it (`crate::gate::Cur::val`). `signext`, `range`, a
//! pointer, a wider integer, `musttail`, `notail`, an operand bundle and
//! no argument at all match no production. The module check
//! (`crate::gate_call::check`): `@f` is a `define` of the module and
//! group `#N` is `{ nounwind }` alone.

use crate::gate::Cur;
use crate::lex::Tok;

/// One of the widths a scalar call takes: its width.
fn width(c: &mut Cur) -> Option<u32> {
    let at = c.i;
    let w = c.ty_int().filter(|w| [1, 8, 16, 32].contains(w));
    if w.is_none() {
        c.i = at;
    }
    w
}

/// `iK noundef [zeroext] V`.
fn argument(c: &mut Cur) -> bool {
    c.attempt(|c| {
        let Some(k) = width(c) else {
            return false;
        };
        c.w("noundef") && (k == 32 || c.opt("zeroext")) && c.val(k)
    })
}

/// The `scall` line of the module doc.
pub(crate) fn scall(c: &mut Cur) -> bool {
    if !(c.def() && c.opt("tail") && c.w("call noundef")) {
        return false;
    }
    // `zeroext` before a narrow result only
    let ext = c.attempt(|c| c.w("zeroext"));
    let Some(w) = width(c) else {
        return false;
    };
    let callee = |t: &Tok| matches!(t, Tok::Global(n) if !n.starts_with("llvm.") && n != "rust_eh_personality");
    let mut more = (w < 32 || !ext) && c.next(callee) && c.p('(') && argument(c);
    while more && c.p(',') {
        more = argument(c);
    }
    more && c.p(')') && c.next(|t| matches!(t, Tok::Group(_)))
}

#[cfg(test)]
mod tests {
    use crate::gate::gate;
    use crate::target::Target;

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
