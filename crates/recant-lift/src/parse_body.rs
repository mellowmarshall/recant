//! The lines of the function the reader reads ([`crate::parse`]), made
//! before any reading, in five stages: (1) panic-only setup dropped
//! (`crate::panic_alloca`, #631) and every line through the gate
//! (`crate::gate`, #509), a call of a function of the module taken
//! (`crate::gate_call`); (2) and (3) each such call inlined
//! (`crate::inline`, #766: each callee gated whole there), the inlined
//! text numbered from the body's first line; (4) the gate again on the
//! inlined text, in the module with the function's lines replaced by it,
//! with no call taken, each `i128` line then as its four words in the
//! four-word reading (`crate::wide128`, #964); (5) a function of fixed
//! arrays walked on its constants (`crate::fixed`, #1031), else a tagged
//! return slot's arms joined (`crate::tag_join`, #1211), then loops with a constant trip count folded
//! (`crate::trip_fold`, #540, #722), then the local arrays and copies
//! rewritten (`crate::local`, #503) on the folded lines, then in the
//! four-word reading the `i128` arithmetic as its words
//! (`crate::wide128_arith`, #1017) on the forwarded loads. The order is
//! the passes' contract: the fold gives the local arrays' pass the
//! constant offsets it reads, and that pass gives a `zext` the stored
//! value it reads.

use crate::error::Error;
use crate::llvm::{Operand, Term};
use crate::parse::{Open, Reader, group, last_two, parts};

/// The function's lines after the passes.
pub(crate) struct Prepared {
    /// Its text lines, the `define` line first: the folded text when a
    /// loop was folded, else the gated (or inlined) lines.
    pub(crate) text: Vec<String>,
    /// Whether a loop was folded (`crate::memory`'s reload rule reads it).
    pub(crate) folded: bool,
    /// Whether `crate::local` expanded an `llvm.memcpy` into load/store words.
    pub(crate) copied: bool,
    /// The lines to read, after the local arrays' pass.
    pub(crate) local: crate::local::Rewritten,
    /// The fold's refusal (its line and why), given after the local
    /// arrays' pass's own.
    pub(crate) fold_refusal: Option<(usize, String)>,
    /// Whether a tagged return slot's arms were joined (`crate::tag_join`).
    pub(crate) joined: bool,
}

pub(crate) struct PreWide {
    pub(crate) guard_stack_panics: bool,
    pub(crate) head: String,
    pub(crate) numbered: Vec<(usize, String)>,
    pub(crate) joined: bool,
}

pub(crate) fn pre_wide(
    gated: &crate::Gated<'_>,
    name: &str,
    start: usize,
    body: &[&str],
) -> Result<PreWide, Error> {
    let (ir, target, index) = (gated.ir(), gated.target(), gated.index());
    let refuse = |(line, construct): (usize, String)| Error::Unsupported {
        func: name.to_string(),
        line,
        construct,
    };
    let stages =
        crate::inline::stages_info(index, start, body, target, index.noreturn()).map_err(refuse)?;
    let mut iter = stages.lines.into_iter();
    let head = iter.next().unwrap_or_default();
    let mut numbered: Vec<(usize, String)> = (start + 2..).zip(iter).collect();
    if let Some(sw) = crate::switch_lower::rewrite(&head, &numbered).map_err(refuse)? {
        numbered = sw;
    }
    let check_stack = |lines: &[(usize, String)]| {
        crate::ptr_use::check_stack(lines.iter().map(|(n, raw)| (*n, raw.as_str())))
    };
    let mut joined = false;
    if let Some(walked) = crate::fixed::rewrite(ir, &head, &numbered, target, stages.inlined)
        .map_err(|(line, mut why)| {
            if let Err((_, escape)) = check_stack(&numbered) {
                why.push_str(&format!(" ({escape})"));
            }
            refuse((line, why))
        })?
    {
        numbered = walked;
    } else if let Some(j) = crate::tag_join::rewrite(&head, &numbered, target).map_err(refuse)? {
        numbered = j;
        joined = true;
    }
    let accesses_stack = check_stack(&numbered).map_err(refuse)?;
    if let Some(tp) = crate::table_ptr::rewrite(ir, &head, &numbered, target).map_err(refuse)? {
        numbered = tp;
    }
    Ok(PreWide {
        guard_stack_panics: stages.panic_setup && accesses_stack,
        head,
        numbered,
        joined,
    })
}

/// The lines of function `pre` after mode-dependent passes (`wide128`,
/// `trip_fold`, `local`, `wide128_arith`).
pub(crate) fn prepare(r: &Reader<'_>, pre: &PreWide) -> Result<Prepared, Error> {
    let target = r.target;
    let head = pre.head.as_str();
    let refuse = |(n, e): (usize, String)| r.unsupported(n, e);
    let wide = if r.wide128 {
        Some(crate::wide128::lanes(&pre.numbered, target).map_err(refuse)?)
    } else {
        None
    };
    let numbered = wide.as_deref().unwrap_or(&pre.numbered);
    let folding = crate::trip_fold::of(numbered, head, target);
    let (folded, fold_refusal) = match folding {
        Ok(f) => (f, None),
        Err(refused) => (None, Some(refused)),
    };
    let before_local = folded.as_deref().unwrap_or(numbered);
    let had_memcpy = before_local
        .iter()
        .any(|(_, l)| l.contains("@llvm.memcpy."));
    let mut local = crate::local::rewrite(head, before_local, target);
    let copied = had_memcpy && local.lines.iter().any(|(_, l)| l.contains("%\"memcpy."));
    if r.wide128 && local.refused.is_none() {
        match crate::wide128_arith::lanes(&local.lines) {
            Ok(lines) => local.lines = lines,
            Err(refused) => local.refused = Some(refused),
        }
    }
    let text = std::iter::once(head.to_string())
        .chain(before_local.iter().map(|(_, l)| l.clone()))
        .collect();
    Ok(Prepared {
        text,
        folded: folded.is_some(),
        copied,
        local,
        fold_refusal,
        joined: pre.joined,
    })
}

pub(crate) fn implicit_entry(def: &str, sym: &str) -> String {
    let args = def
        .find(&format!("@{sym}("))
        .and_then(|i| group(def, i + sym.len() + 1))
        .map_or("", |(a, _)| a);
    parts(args)
        .iter()
        .filter_map(|p| last_two(p).1?.strip_prefix('%'))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|n| n.parse::<u32>().ok().map(|v| u64::from(v) + 1))
        .max()
        .unwrap_or(0)
        .to_string()
}

pub(crate) type Ended = (Term, Option<Vec<u32>>);

impl Reader<'_> {
    pub(crate) fn signature(
        &mut self,
        line: usize,
        def: &str,
        mem: &mut crate::memory::Reading,
    ) -> Result<Vec<(String, u32)>, Error> {
        let at = def
            .find(&format!("@{}(", self.sym))
            .ok_or_else(|| self.syntax(line, "expected `@name(`"))?;
        let open = at + self.sym.len() + 1;
        let (args, _) = group(def, open).ok_or_else(|| self.syntax(line, "unclosed `(`"))?;
        let args: Vec<&str> = parts(args).into_iter().filter(|p| !p.is_empty()).collect();
        self.ret = self.shape(line, &def[..at], args.first().copied())?;
        let slot = matches!(self.ret, crate::parse_ret::Shape::Slot(..));
        let mut params = Vec::new();
        let args = &args[usize::from(slot)..];
        for (k, p) in args.iter().copied().enumerate() {
            if mem.param(self, line, p, args.get(k + 1).copied())? {
                continue;
            }
            if self.two64
                && let Some(words) = self.two_param(line, p)?
            {
                params.extend(words);
                continue;
            }
            if self.wide128
                && !self.two64
                && let Some(words) = crate::wide128_two::param(p)
            {
                params.extend(words);
                continue;
            }
            let (w, op) = self.typed_val(line, p)?;
            let Operand::Local(n) = op else {
                return Err(self.syntax(line, "expected a named parameter"));
            };
            params.push((n, w));
        }
        Ok(params)
    }

    pub(crate) fn term(&self, line: usize, s: &str, b: &Open) -> Result<Option<Ended>, Error> {
        let (op, rest) = s.split_once(' ').unwrap_or((s, ""));
        let label = |p: &str| {
            p.strip_prefix("label %")
                .map(|l| l.trim_matches('"').to_string())
                .ok_or_else(|| self.syntax(line, "expected `label %name`"))
        };
        if op == "ret" {
            let (t, ws) = self.ret(line, rest, b)?;
            return Ok(Some((t, Some(ws))));
        }
        Ok(Some((
            match op {
                "br" => match parts(rest).as_slice() {
                    [l] => Term::Br(label(l)?),
                    [c, t, f] => {
                        let (w, c) = self.typed(line, c)?;
                        if w != 1 {
                            return Err(self.syntax(line, "a branch condition is not `i1`"));
                        }
                        Term::CondBr(c, label(t)?, label(f)?)
                    }
                    _ => return Err(self.syntax(line, "malformed `br`")),
                },
                "switch" | "indirectbr" | "invoke" | "resume" | "unreachable" | "callbr" => {
                    return Err(self.unsupported(line, format!("instruction `{op}`")));
                }
                _ => return Ok(None),
            },
            None,
        )))
    }
}
