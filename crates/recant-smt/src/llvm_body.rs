//! The lines of the function [`crate::llvm_ir`] reads, made before any
//! reading, written apart from the lifter's (`recant_lift::parse_body`).
//! Trusted code, five stages in order: (1) panic-only setup dropped
//! (`crate::llvm_panic_alloca`, #631) and every line through the gate
//! (`crate::llvm_gate`, #509), a call of a function of the module taken
//! (`crate::llvm_gate_call`); (2) and (3) every such call inlined
//! (`crate::llvm_inline`, #766, each callee gated whole), the text
//! numbered from the body's first line; (4) the gate again on the inlined
//! text with no call taken, each `i128` line then as its four words in
//! the four-word reading (`crate::llvm_wide128`, #964), its `i128`
//! parameters as four words in the `define` line (#1011); (5) a function
//! of fixed arrays walked on its constants (`crate::llvm_fixed`, #1031),
//! else a tagged return slot's arms joined (`crate::llvm_tag_join`,
//! #1211), then loops with a constant trip count folded on
//! a 32-bit target (`crate::llvm_trip_fold`, #540, #722), then the local
//! arrays rewritten (`crate::llvm_alloca`, #503) on the folded lines: the
//! fold gives them the constant offsets they read; (6) in the four-word
//! reading, the `i128` arithmetic as its groups' words
//! (`crate::llvm_wide128_arith`, #1017) on the forwarded loads.

use crate::llvm_alloca::Lines;
use crate::llvm_target::Target;

/// The function's lines after the passes.
pub(crate) struct Body {
    /// The gated (or inlined) lines, the `define` line first.
    pub(crate) lines: Vec<String>,
    /// The text the memory reading reads: the folded function, or the
    /// gated lines when panic setup was dropped or a call inlined (`None`:
    /// rustc's own).
    pub(crate) text: Option<String>,
    /// Whether a loop was folded, or the fold's refusal.
    pub(crate) folded: Result<bool, String>,
    /// Whether `crate::llvm_alloca` expanded an `llvm.memcpy` into word loads/stores.
    pub(crate) copied: bool,
    /// The lines to read after the local arrays' rewrite, or its refusal.
    pub(crate) alloca: Result<Lines, String>,
    /// The groups of a four-word `i128` reading (`crate::llvm_wide128`).
    pub(crate) wide: Vec<crate::llvm_wide128::Group>,
    /// Whether a tagged return slot's arms were joined
    /// (`crate::llvm_tag_join`, #1211).
    pub(crate) joined: bool,
}

/// The passes on the function `fn_lines` (its `define` line at 0-based
/// line `at` of `ir`, to its `}`; `noreturn` the module's panic
/// functions); `Err` at the first line the gate or the inliner refuses.
/// The fold's and the rewrite's refusals are kept, for the reading to give
/// where the rewrite's was.
pub(crate) fn read(
    ir: &str,
    (fn_lines, at): (&[&str], usize),
    noreturn: &[String],
    target: Target,
    (allow_64, wide): (bool, bool),
) -> Result<Body, String> {
    let mut lines = crate::llvm_inline::read(ir, fn_lines, at, noreturn, target)?;
    let mut numbered: Vec<(usize, String)> = (at + 2..).zip(lines[1..].iter().cloned()).collect();
    if let Some(sw) = crate::llvm_switch::rewrite(&lines[0], &numbered)? {
        lines.truncate(1);
        lines.extend(sw.iter().map(|(_, l)| l.clone()));
        numbered = sw;
    }
    // fixed arrays walked on their constants (`crate::llvm_fixed`, #1031)
    let mut joined = false;
    if let Some(walked) = crate::llvm_fixed::rewrite(ir, &lines[0], &numbered, target)? {
        lines.truncate(1);
        lines.extend(walked.iter().map(|(_, l)| l.clone()));
        numbered = walked;
    } else if let Some(j) = crate::llvm_tag_join::rewrite(&lines[0], &numbered, target)? {
        // a tagged return slot written by its arms (`crate::llvm_tag_join`)
        lines.truncate(1);
        lines.extend(j.iter().map(|(_, l)| l.clone()));
        numbered = j;
        joined = true;
    }
    if let Some(tp) = crate::llvm_table_ptr::rewrite(ir, &lines[0], &numbered, target)? {
        lines.truncate(1);
        lines.extend(tp.iter().map(|(_, l)| l.clone()));
        numbered = tp;
    }
    let wide = match wide {
        true => {
            let (out, mut groups) = crate::llvm_wide128::lanes(&numbered, target)?;
            numbered = out;
            lines.truncate(1);
            if let Some((head, params)) = crate::llvm_wide128_two::head(&lines[0]) {
                lines[0] = head;
                groups.splice(0..0, params);
            }
            lines.extend(numbered.iter().map(|(_, l)| l.clone()));
            groups
        }
        false => Vec::new(),
    };
    let changed = lines.len() != fn_lines.len() || lines.iter().zip(fn_lines).any(|(a, b)| a != b);
    let head = lines[0].as_str();
    let fold = match target.bits() {
        32 => crate::llvm_trip_fold::fold(head, &numbered, allow_64),
        _ => Ok(None),
    };
    let folded = fold.as_ref().ok().and_then(Option::as_ref);
    let before_alloca = folded.unwrap_or(&numbered);
    let had_memcpy = before_alloca
        .iter()
        .any(|(_, l)| l.contains("@llvm.memcpy."));
    let mut alloca = crate::llvm_alloca::rewrite(head, before_alloca, target);
    let copied = had_memcpy
        && alloca
            .as_ref()
            .is_ok_and(|(ls, _)| ls.iter().any(|(_, l)| l.contains("%\"memcpy.")));
    let mut wide = wide;
    // the `i128` arithmetic on the forwarded words (`crate::llvm_wide128_arith`)
    let arith = match (&alloca, wide.is_empty()) {
        (Ok((lines, _)), false) => Some(crate::llvm_wide128_arith::lanes(lines)),
        _ => None,
    };
    match (arith, &mut alloca) {
        (Some(Ok((out, groups))), Ok((lines, _))) => {
            *lines = out;
            wide.extend(groups);
        }
        (Some(Err(e)), _) => alloca = Err(e),
        _ => {}
    }
    let text = match folded {
        Some(f) => {
            let body: Vec<&str> = f.iter().map(|(_, l)| l.as_str()).collect();
            Some(format!("{head}\n{}\n", body.join("\n")))
        }
        None => changed.then(|| lines.join("\n") + "\n"),
    };
    Ok(Body {
        lines,
        text,
        folded: fold.map(|f| f.is_some()),
        copied,
        alloca,
        wide,
        joined,
    })
}
