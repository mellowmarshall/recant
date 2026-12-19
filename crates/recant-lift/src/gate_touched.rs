//! #503's narrower shapes, for a function the local arrays' pass rewrites
//! (`crate::local`) whose local arrays copies alone fill (no `llvm.memset`:
//! #722's arrays keep to `crate::local_word`'s rules): each line must ALSO
//! be one of these nine, the line
//! shapes of the real function that form lifts (`chacha20::initial_state`,
//! three copies). They are the rules of #503's fourth re-check, unchanged;
//! the gate of every function (`crate::gate`) comes first. recant-smt has
//! the same list, written apart (`llvm_gate_touched`).

use crate::gate::Cur;
use crate::lex::Tok;
use crate::target::Target;

/// One of rustc's three parameter shapes in such a function.
fn param(c: &mut Cur) -> bool {
    let sret = c.attempt(|c| {
        c.w("ptr dead_on_unwind noalias nofree noundef writable writeonly sret")
            && c.p('(')
            && c.p('[')
            && c.int()
            && c.w("x i8")
            && c.p(']')
            && c.p(')')
            && c.w("align")
            && c.int()
            && c.w("captures")
            && c.p('(')
            && c.w("none")
            && c.p(')')
            && c.w("dereferenceable")
            && c.p('(')
            && c.int()
            && c.p(')')
            && c.w("initializes")
            && c.p('(')
            && c.p('(')
            && c.int()
            && c.p(',')
            && c.int()
            && c.p(')')
            && c.p(')')
            && c.local()
    });
    sret || c.attempt(|c| {
        c.w("ptr noalias nofree noundef readonly captures")
            && c.p('(')
            && c.w("none")
            && c.p(')')
            && c.w("dereferenceable")
            && c.p('(')
            && c.int()
            && c.p(')')
            && c.local()
    }) || c.attempt(|c| c.w("i32 noundef") && c.local())
}

/// A copy's side: `ptr noundef nonnull align N dereferenceable(N) v`.
fn side(c: &mut Cur) -> bool {
    c.w("ptr noundef nonnull align")
        && c.int()
        && c.w("dereferenceable")
        && c.p('(')
        && c.int()
        && c.p(')')
        && (c.local() || c.global())
}

/// Is the gated line `p` (`toks`) of a module of `target` one of #503's
/// nine shapes (the copy's intrinsic and index type the target's, #511)?
pub(crate) fn touched(p: &str, toks: &[Tok], target: Target) -> bool {
    let mut c = Cur {
        t: toks,
        i: 0,
        target,
    };
    let c = &mut c;
    let shape = match p {
        "define" => {
            let unwinds = match target {
                Target::X86_64 | Target::Aarch64 => true,
                Target::Riscv32 | Target::Thumbv7em => false,
            };
            let head = if unwinds {
                "define void"
            } else {
                "define dso_local void"
            };
            let mut ok = c.w(head) && c.global() && c.p('(') && param(c);
            while ok && c.p(',') {
                ok = param(c);
            }
            ok && c.p(')')
                && c.w("unnamed_addr")
                && c.next(|t| matches!(t, Tok::Group(_)))
                && (!unwinds || (c.w("personality ptr") && c.global_is("rust_eh_personality")))
                && c.next(|t| *t == Tok::Meta("guid".into()))
                && c.next(|t| matches!(t, Tok::Meta(n) if n.chars().all(|d| d.is_ascii_digit())))
                && c.p('{')
        }
        "label" => c.next(|t| matches!(t, Tok::Label(_))),
        "end" => c.p('}'),
        "alloca" => {
            c.local()
                && c.p('=')
                && c.w("alloca")
                && c.p('[')
                && c.int()
                && c.w("x i8")
                && c.p(']')
                && c.p(',')
                && c.w("align")
                && c.int()
        }
        "lifetime" => {
            c.w("call void")
                && (c.global_is("llvm.lifetime.start.p0") || c.global_is("llvm.lifetime.end.p0"))
                && c.p('(')
                && c.w("ptr nonnull")
                && c.local()
                && c.p(')')
        }
        "memcpy" => {
            c.opt("tail");
            c.w("call void")
                && c.global_is(c.target.memcpy())
                && c.p('(')
                && side(c)
                && c.p(',')
                && side(c)
                && c.p(',')
                && c.index()
                && c.int()
                && c.p(',')
                && c.w("i1 false")
                && c.p(')')
        }
        "getelementptr" => {
            c.local()
                && c.p('=')
                && c.w("getelementptr inbounds nuw i8")
                && c.p(',')
                && c.w("ptr")
                && c.local()
                && c.p(',')
                && c.index()
                && c.int()
        }
        "store" => {
            c.w("store i32")
                && c.local()
                && c.p(',')
                && c.w("ptr")
                && c.local()
                && c.p(',')
                && c.w("align")
                && c.int()
        }
        "ret" => c.w("ret void"),
        _ => false,
    };
    shape && c.end()
}
