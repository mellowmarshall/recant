//! The lines of the function [`crate::llvm_ir`] reads, made before any
//! reading, written apart from the lifter's (`recant_lift::parse_body`).
//! Trusted code: panic-only setup dropped (`crate::llvm_panic_alloca`,
//! #631), every line through the gate (`crate::llvm_gate`, #509), loops
//! with a constant trip count folded on a 32-bit target
//! (`crate::llvm_trip_fold`, #540, #722), then the local arrays rewritten
//! (`crate::llvm_alloca`, #503) on the folded lines: the fold gives them
//! the constant offsets they read.

use crate::llvm_alloca::Lines;
use crate::llvm_target::Target;

/// The function's lines after the passes.
pub(crate) struct Body {
    /// The gated lines, the `define` line first.
    pub(crate) lines: Vec<String>,
    /// The text the memory reading reads: the folded function, or the
    /// gated lines when panic setup was dropped (`None`: rustc's own).
    pub(crate) text: Option<String>,
    /// Whether a loop was folded, or the fold's refusal.
    pub(crate) folded: Result<bool, String>,
    /// The lines to read after the local arrays' rewrite, or its refusal.
    pub(crate) alloca: Result<Lines, String>,
}

/// The passes on the function `fn_lines` (its `define` line at 0-based
/// line `at` of `ir`, to its `}`; `noreturn` the module's panic
/// functions); `Err` at the first line the gate
/// refuses. The fold's and the rewrite's refusals are kept, for the
/// reading to give where the rewrite's was.
pub(crate) fn read(
    ir: &str,
    (fn_lines, at): (&[&str], usize),
    noreturn: &[String],
    target: Target,
    allow_64: bool,
) -> Result<Body, String> {
    let clean = crate::llvm_panic_alloca::rewrite(fn_lines, noreturn, target);
    let lines: Vec<String> = match &clean {
        Some(ls) => ls.clone(),
        None => fn_lines.iter().map(|l| l.to_string()).collect(),
    };
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    crate::llvm_gate::function(ir, at + 1, &refs, target)?;
    let head = refs[0];
    let numbered: Vec<(usize, String)> = (at + 2..).zip(lines[1..].iter().cloned()).collect();
    let fold = match target.bits() {
        32 => crate::llvm_trip_fold::fold(head, &numbered, allow_64),
        _ => Ok(None),
    };
    let folded = fold.as_ref().ok().and_then(Option::as_ref);
    let alloca = crate::llvm_alloca::rewrite(head, folded.unwrap_or(&numbered), target);
    let text = match folded {
        Some(f) => {
            let body: Vec<&str> = f.iter().map(|(_, l)| l.as_str()).collect();
            Some(format!("{head}\n{}\n", body.join("\n")))
        }
        None => clean.map(|ls| ls.join("\n") + "\n"),
    };
    Ok(Body {
        lines,
        text,
        folded: fold.map(|f| f.is_some()),
        alloca,
    })
}
