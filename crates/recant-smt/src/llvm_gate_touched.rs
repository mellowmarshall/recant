//! #503's narrower shapes, for a function `crate::llvm_alloca` rewrites
//! whose local arrays copies alone fill (no `llvm.memset`: #722's arrays
//! keep to `crate::llvm_alloca_word`'s rules), written apart from the lifter's (`recant_lift::gate_touched`). Trusted
//! code. Each line of such a function must ALSO be one of these nine
//! shapes (the lines of `chacha20::initial_state`, three copies), as in
//! #503's fourth re-check, unchanged; the gate of every function
//! (`crate::llvm_gate`) comes first. A shape is a line's tokens in their
//! shape form (`crate::llvm_lex`), one space apart.

use crate::llvm_target::Target;

const SIDE_L: &str = "ptr noundef nonnull align N dereferenceable ( N ) %";
const SIDE_G: &str = "ptr noundef nonnull align N dereferenceable ( N ) @";

/// rustc's three parameter shapes.
const PARAMS: [&str; 3] = [
    "ptr dead_on_unwind noalias nofree noundef writable writeonly sret ( [ N x i8 ] ) align N captures ( none ) dereferenceable ( N ) initializes ( ( N , N ) ) %",
    "ptr noalias nofree noundef readonly captures ( none ) dereferenceable ( N ) %",
    "i32 noundef %",
];

/// The allowed shapes of an indented line: (production, shape).
const SHAPES: [(&str, &str); 7] = [
    ("alloca", "% = alloca [ N x i8 ] , align N"),
    (
        "lifetime",
        "call void @llvm.lifetime.start.p0 ( ptr nonnull % )",
    ),
    (
        "lifetime",
        "call void @llvm.lifetime.end.p0 ( ptr nonnull % )",
    ),
    (
        "getelementptr",
        "% = getelementptr inbounds nuw i8 , ptr % , i64 N",
    ),
    ("store", "store i32 % , ptr % , align N"),
    ("ret", "ret void"),
    ("memcpy", "MEMCPY"),
];

/// Does the define line's shape `s` hold rustc's parameters and frame? On
/// RV32IM and Thumbv7em (#511, #2249) the line is `define dso_local void` and
/// has no personality: its panics abort.
fn define(s: &str, target: Target) -> bool {
    let (head, frame) = match target {
        Target::X86_64 | Target::Aarch64 => (
            "define void @ ( ",
            " ) unnamed_addr # personality ptr @rust_eh_personality !guid !N {",
        ),
        Target::Riscv32 | Target::Thumbv7em => {
            ("define dso_local void @ ( ", " ) unnamed_addr # !guid !N {")
        }
    };
    let Some(mid) = s.strip_prefix(head).and_then(|m| m.strip_suffix(frame)) else {
        return false;
    };
    let mut left = mid;
    loop {
        let Some(after) = PARAMS.iter().find_map(|p| left.strip_prefix(p)) else {
            return false;
        };
        match after.strip_prefix(" , ") {
            Some(more) => left = more,
            None => return after.is_empty(),
        }
    }
}

/// Is `s` a copy's shape (`[tail] call ... memcpy (SIDE , SIDE , i64 N , i1 false )`)?
fn memcpy(s: &str, target: Target) -> bool {
    let s = s.strip_prefix("tail ").unwrap_or(s);
    let (call, len) = (
        format!("call void @{} ( ", target.memcpy()),
        format!(" , {} N , i1 false )", target.usize_type()),
    );
    let Some(mid) = s
        .strip_prefix(call.as_str())
        .and_then(|m| m.strip_suffix(len.as_str()))
    else {
        return false;
    };
    [SIDE_L, SIDE_G].iter().any(|d| {
        mid.strip_prefix(d)
            .and_then(|r| r.strip_prefix(" , "))
            .is_some_and(|r| r == SIDE_L || r == SIDE_G)
    })
}

/// Is the gated line of production `p`, of shape `shape`, one of #503's
/// nine shapes?
pub(crate) fn touched(p: &str, shape: &str, target: Target) -> bool {
    match p {
        "label" => shape == "L:",
        "end" => shape == "}",
        "define" => define(shape, target),
        _ => SHAPES.iter().any(|(q, s)| {
            *q == p
                && match *s {
                    "MEMCPY" => memcpy(shape, target),
                    // the step's index type is the target's `usize` (#511)
                    _ => shape == s.replace(" i64 N", &format!(" {} N", target.usize_type())),
                }
        }),
    }
}
