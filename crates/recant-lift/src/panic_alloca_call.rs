use crate::gate::{Cur, printed};
use crate::lex::{Tok, lex};
use crate::panic_alloca::Alloca;
use crate::target::Target;
use std::collections::{HashMap, HashSet};

/// A `ptr noalias nofree noundef ... readonly ...` panic-call argument:
/// either a global (`@alloc_...`) or a local pointer (`%p`) with its
/// optional `dereferenceable(N)` byte count.
enum ReadonlyArg<'a> {
    Global,
    Local { name: &'a str, deref: Option<u64> },
}

fn dummy_ptr_tokens(target: Target) -> [Tok; 10] {
    [
        Tok::Word("ptr".into()),
        Tok::Word("noundef".into()),
        Tok::Word("nonnull".into()),
        Tok::Word("inttoptr".into()),
        Tok::Punct('('),
        Tok::Word(target.index().into()),
        Tok::Int("1".into()),
        Tok::Word("to".into()),
        Tok::Word("ptr".into()),
        Tok::Punct(')'),
    ]
}

/// Match `ptr noalias nofree noundef [nonnull] readonly [align N]
/// captures(address, read_provenance) [dereferenceable(N)] (@g | %p)`.
fn parse_readonly_panic_arg<'a>(c: &mut Cur<'a>, toks: &'a [Tok]) -> Option<ReadonlyArg<'a>> {
    let saved = c.i;
    let ok = c.w("ptr noalias nofree noundef")
        && c.opt("nonnull")
        && c.w("readonly")
        && {
            c.attempt(|c| c.w("align") && c.pow2());
            true
        }
        && c.w("captures")
        && c.p('(')
        && c.w("address")
        && c.p(',')
        && c.w("read_provenance")
        && c.p(')');
    if !ok {
        c.i = saved;
        return None;
    }
    let mut deref = None;
    if c.attempt(|c| c.w("dereferenceable") && c.p('(')) {
        let n_i = c.i;
        if !(c.nat() && c.p(')')) {
            c.i = saved;
            return None;
        }
        let Tok::Int(s) = &toks[n_i] else {
            c.i = saved;
            return None;
        };
        let Ok(n) = s.parse::<u64>() else {
            c.i = saved;
            return None;
        };
        deref = Some(n);
    }
    if c.global() {
        return Some(ReadonlyArg::Global);
    }
    let loc_i = c.i;
    if c.local()
        && let Tok::Local(name) = &toks[loc_i]
    {
        return Some(ReadonlyArg::Local { name, deref });
    }
    c.i = saved;
    None
}

/// Verify the panic call line and rewrite any `ptr noundef nonnull %p` or
/// `ptr noalias ... readonly ... %p` (with `%p` derived from a panic alloca)
/// to `ptr noundef nonnull inttoptr (<index_ty> 1 to ptr)`, preserving
/// trailing metadata/comments.
#[allow(clippy::too_many_arguments)]
pub(super) fn verify_and_rewrite_call(
    raw: &str,
    cleaned: &str,
    entry_allocas: &[Alloca],
    ptrs: &HashMap<String, (usize, u64)>,
    ints: &HashMap<String, u32>,
    non_panic_defs: &HashSet<String>,
    noreturn: &[String],
    touched: &mut HashSet<usize>,
    target: Target,
) -> Option<String> {
    let (ind, toks) = lex(cleaned).ok()?;
    if !ind || cleaned != printed("  ", &toks, false) {
        return None;
    }
    let mut c = Cur {
        t: &toks,
        i: 0,
        target,
    };
    c.opt("tail");
    if !c.w("call void") {
        return None;
    }
    let callee = c.global_name()?;
    if callee.starts_with("llvm.")
        || callee == "rust_eh_personality"
        || !noreturn.iter().any(|n| n == &callee)
    {
        return None;
    }
    if !c.p('(') {
        return None;
    }
    let mut new_toks: Vec<Tok> = toks[..c.i].to_vec();
    if !c.p(')') {
        loop {
            let arg_start = c.i;
            if c.attempt(|c| {
                c.index() && c.w("noundef") && (c.local() || c.int_of(target.index_bits()))
            }) {
                if let Tok::Local(v) = &toks[c.i - 1]
                    && ints.get(v) != Some(&target.index_bits())
                    && !non_panic_defs.contains(v)
                {
                    return None;
                }
                new_toks.extend_from_slice(&toks[arg_start..c.i]);
            } else if c.attempt(|c| c.w("i8 noundef") && c.opt("zeroext") && c.int_of(8)) {
                new_toks.extend_from_slice(&toks[arg_start..c.i]);
            } else if c.attempt(|c| c.w("ptr noundef nonnull") && c.local()) {
                let Tok::Local(p) = &toks[c.i - 1] else {
                    return None;
                };
                let &(idx, _) = ptrs.get(p)?;
                touched.insert(idx);
                new_toks.extend(dummy_ptr_tokens(target));
            } else if c.attempt(|c| c.w("ptr noundef nonnull") && c.global())
                || c.attempt(|c| {
                    c.w("ptr")
                        && c.opt("noundef")
                        && c.w("nonnull inttoptr")
                        && c.p('(')
                        && c.index()
                        && c.nat()
                        && c.w("to ptr")
                        && c.p(')')
                })
            {
                new_toks.extend_from_slice(&toks[arg_start..c.i]);
            } else {
                match parse_readonly_panic_arg(&mut c, &toks)? {
                    ReadonlyArg::Global => new_toks.extend_from_slice(&toks[arg_start..c.i]),
                    ReadonlyArg::Local { name, deref } => {
                        let &(idx, off) = ptrs.get(name)?;
                        if let Some(n) = deref
                            && off
                                .checked_add(n)
                                .is_none_or(|end| end > entry_allocas[idx].bytes)
                        {
                            return None;
                        }
                        touched.insert(idx);
                        new_toks.extend(dummy_ptr_tokens(target));
                    }
                }
            }
            if c.p(',') {
                new_toks.push(Tok::Punct(','));
            } else {
                break;
            }
        }
        if !c.p(')') {
            return None;
        }
        new_toks.push(Tok::Punct(')'));
    } else {
        new_toks.push(Tok::Punct(')'));
    }
    let grp_i = c.i;
    if !c.next(|t| matches!(t, Tok::Group(_))) || !c.end() {
        return None;
    }
    new_toks.push(toks[grp_i].clone());
    let suffix = &raw[cleaned.len()..];
    Some(format!("{}{suffix}", printed("  ", &new_toks, false)))
}
