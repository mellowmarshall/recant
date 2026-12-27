use recant_syntax::grammar::{KW_LEN, TERMINALS};
use recant_syntax::lexer::{Kind, Token};

pub(crate) fn keywords(tokens: &[Token]) -> impl Iterator<Item = &'static str> {
    let modern = recant_syntax::edition::is_modern(tokens);
    let spatial = recant_syntax::edition::is_spatial(tokens);
    TERMINALS
        .into_iter()
        .filter(|word| {
            word.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
        .filter(move |word| {
            if recant_syntax::edition::spatial_only(word) || matches!(*word, "at" | "2lal") {
                return spatial;
            }
            if modern {
                !matches!(
                    *word,
                    "procedure" | "call" | "uncall" | "then" | "to" | "rof" | "end"
                )
            } else {
                !recant_syntax::edition::modern_only(word)
            }
        })
        .chain(["true", "false"].into_iter().filter(move |_| modern))
}

pub(crate) fn keyword_detail(word: &str) -> &'static str {
    match word {
        "region" => "Declares a region with its own state and procedures.",
        "at" => "Selects the target architecture for a region.",
        "2lal" => "Selects the two-level adiabatic logic architecture.",
        "channel" => "Connects a producer region to a consumer region.",
        "Stream" => "Specifies the element type and capacity of a channel.",
        "via" => "Selects a channel link.",
        "send" => "Moves a value to the tail of a channel.",
        "recv" => "Moves the head of a channel into a zeroed destination.",
        "commit" => "Consumes the head of a channel at an output horizon.",
        "as" => {
            "Converts a scalar value explicitly in edition 2027. Preserves secret data and the source value. Also names an import alias."
        }
        "bool" => "Boolean scalar type with values 0 and 1.",
        "u8" | "u16" | "u32" | "u64" => "Unsigned integer scalar type.",
        "i8" | "i16" | "i32" | "i64" => "Signed integer scalar type.",
        "q16" => {
            "Signed Q16.16 fixed-point scalar type backed by i32 (16 fractional bits; 1.0 = 65536)."
        }
        "q32" => {
            "Signed Q32.32 fixed-point scalar type backed by i64 (32 fractional bits; 1.0 = 2^32)."
        }
        "simd" => {
            "Portable reversible fixed-width SIMD lane vector type `simd<T, N>` (N in {2, 4, 8, 16}) in edition 2027."
        }
        "qmul" => {
            "Exact round-to-nearest ties-toward-+infinity fixed-point multiply for `q16` or `q32` values."
        }
        "splat" => {
            "Broadcasts a scalar expression across all lanes of a `simd<T, N>` in-place update."
        }
        "swap" => "Reversibly exchanges two places or SIMD/array lanes in edition 2027.",
        "rotl_lanes" => {
            "Reversibly rotates the lanes of a `simd<T, N>` vector left with zero erasure."
        }
        "rotr_lanes" => {
            "Reversibly rotates the lanes of a `simd<T, N>` vector right with zero erasure."
        }
        "swap_lanes" => "Reversibly swaps two lanes of a `simd<T, N>` vector with zero erasure.",
        "law" => {
            "Declares an executable zero-burn reversible algebraic or invariant law in edition 2027."
        }
        "proof" => {
            "Declares a zero-burn reversible proof block targeting a procedure in edition 2027."
        }
        "secret" => {
            "Marks data as secret. Secret data cannot control branches or memory addresses (L8)."
        }
        "declassify" => "Explicitly releases a secret expression as public data (L8).",
        "udiv64" | "urem64" | "sdiv64" | "srem64" | "umulhi64" | "smulhi64" => {
            "One 32-bit lane (lo or hi) of a 64-bit quotient, remainder or high product on two lane pairs. A zero divisor stops with SAssert."
        }
        "with" | "end" => "Delimits reversible setup and automatic uncomputation (L6).",
        "let" => "Declares a temporary in the setup of a with block (L6).",
        "local" | "delocal" => "Declares or clears a local variable with a scoped lifetime.",
        "procedure" | "call" | "uncall" => {
            "Declares or invokes a reversible procedure. The uncall form runs it backward."
        }
        "fn" => "Declares a reversible procedure.",
        "pub" => "Marks an edition 2027 item visible to importing modules.",
        "needs" => "Declares capabilities required by a procedure (Burn, Horizon, Memory, Park).",
        "fails" => {
            "Declares trap domains a procedure may trigger (Bounds, DivZero, Assert, Horizon, Frame)."
        }
        "impl" => "Defines inherent or trait methods on a type in edition 2027.",
        "trait" => "Declares a static compile-time trait interface in edition 2027.",
        "self" => "The receiver of an inherent or trait method.",
        "cant" => "Runs a reversible procedure forward.",
        "recant" => "Runs a reversible procedure backward.",
        "in" => "Introduces the constant range of a counted loop.",
        "park" | "parkz" | "wake" | "wakez" => "Changes the charge state of a word (L7).",
        "requires" | "ensures" | "old" => "Describes a procedure's entry or exit contract.",
        "from" | "loop" | "until" | "invariant" | "decreases" => {
            "Describes a reversible loop or its contract."
        }
        "for" | "to" | "rof" => "Delimits a counting loop with constant bounds.",
        "if" | "then" | "else" | "fi" => {
            "Delimits a reversible conditional with entry and exit conditions."
        }
        "import" => "Makes exported declarations from a relative Recant file available here.",
        "edition" => "Declares the language edition for this module (L12).",
        "enum" => "Defines a tagged enumeration or declares a value of that type.",
        "retag" => {
            "Changes an enum variant with zero erasure. Checks the source tag and every payload word before the change; all payload words must be zero. Reversing the statement restores the source variant."
        }
        "match" => "Selects an exhaustive branch by the enum tag.",
        "len" => "Returns the length of a fixed array, const array, or byte string.",
        "struct" => "Defines a record type or declares a value of that type.",
        "array" => "Declares a fixed-size array.",
        "const" => "Declares a compile-time scalar, byte string, or typed array constant.",
        "do" => "Starts the body of a scoped statement.",
        "assert" => "Checks a condition during execution.",
        "burn" => "Erases a public word.",
        "in_exch" => "Exchanges a zeroed public word with the next input stream word.",
        "in_end" => "XORs 1 into a word when no input stream word is left, else 0.",
        "out_commit" => "Commits a public word to the output stream.",
        "skip" => "Leaves the store unchanged.",
        "m" => "Accesses a word in data memory.",
        "type" => "Defines a type alias in edition 2027.",
        "mut" => "Marks a borrow (&mut) or compile-time binding (let mut) as mutable.",
        "rev" => "Reverses the iteration order of a range or const array loop.",
        "step_by" => "Steps a range or const array loop by a positive constant stride.",
        "return" => "Returns a value from a compile-time const fn.",
        "while" => "Repeats a compile-time const fn loop while a condition or pattern holds.",
        "break" => "Exits the enclosing compile-time const fn loop.",
        "continue" => "Skips to the next iteration of the enclosing compile-time const fn loop.",
        "true" => "Boolean literal with value 1.",
        "false" => "Boolean literal with value 0.",
        _ => "Recant keyword.",
    }
}

pub(crate) fn retag(tokens: &[Token], index: usize) -> bool {
    recant_syntax::edition::is_modern(tokens)
        && tokens
            .get(index)
            .is_some_and(|token| token.matches_terminal("retag"))
        && tokens
            .get(index + 1)
            .is_some_and(|next| next.kind == Kind::Identifier)
}

pub(crate) fn ed2027_contextual(tokens: &[Token], index: usize) -> bool {
    if !recant_syntax::edition::is_modern(tokens) {
        return false;
    }
    let Some(token) = tokens.get(index) else {
        return false;
    };
    let after_member = index > 0 && matches!(tokens[index - 1].text.as_str(), "." | "::");
    if after_member {
        return false;
    }
    match token.text.as_str() {
        "q16" | "q32" => true,
        "qmul" | "splat" | "swap" | "rotl_lanes" | "rotr_lanes" | "swap_lanes" => {
            tokens.get(index + 1).is_some_and(|next| next.text == "(")
        }
        _ => false,
    }
}

pub(crate) fn len_call(tokens: &[Token], index: usize) -> bool {
    tokens
        .get(index)
        .is_some_and(|token| token.matches_terminal(KW_LEN))
        && tokens.get(index + 1).is_some_and(|next| next.text == "(")
        && (index == 0
            || !matches!(
                tokens[index - 1].text.as_str(),
                "." | "::" | "fn" | "procedure" | "call" | "uncall" | "cant" | "recant"
            ))
}

pub(crate) fn impl_header(tokens: &[Token], index: usize) -> bool {
    if !(tokens
        .get(index)
        .is_some_and(|token| token.matches_terminal("impl"))
        && recant_syntax::edition::is_modern(tokens))
    {
        return false;
    }
    if index > 0
        && matches!(
            tokens[index - 1].text.as_str(),
            "if" | "while"
                | "until"
                | "from"
                | "assert"
                | "return"
                | "("
                | "["
                | ","
                | "="
                | "+="
                | "-="
                | "^="
                | "=="
                | "!="
                | "<"
                | ">"
                | "<="
                | ">="
                | "&&"
                | "||"
                | "+"
                | "-"
                | "*"
                | "/"
                | "%"
                | "&"
                | "|"
                | "^"
                | "<<"
                | ">>"
                | "!"
                | "~"
                | "."
                | "::"
        )
    {
        return false;
    }
    let text = |at: usize| tokens.get(at).map(|token| token.text.as_str());
    let name = |at: usize| tokens.get(at).is_some_and(|t| t.kind == Kind::Identifier);
    let mut at = index + 1;
    if text(at) == Some("<") {
        let Some(after) = skip_param_angles(tokens, at) else {
            return false;
        };
        at = after;
    }
    if !name(at) {
        return false;
    }
    at += 1;
    while text(at) == Some("::") && name(at + 1) {
        at += 2;
    }
    if text(at) == Some("<") {
        let Some(after) = skip_angles(tokens, at) else {
            return false;
        };
        at = after;
    }
    if text(at) == Some("for") {
        return true;
    }
    text(at) == Some("{")
}

fn skip_param_angles(tokens: &[Token], open: usize) -> Option<usize> {
    let mut at = open + 1;
    let mut saw = false;
    while at < tokens.len() {
        match tokens[at].text.as_str() {
            ">" => return saw.then_some(at + 1),
            "const" => {
                saw = true;
                at += 1;
                if !tokens.get(at).is_some_and(|t| t.kind == Kind::Identifier) {
                    return None;
                }
                at += 1;
                if tokens.get(at).map(|t| t.text.as_str()) != Some(":") {
                    return None;
                }
                at += 1;
                if !tokens
                    .get(at)
                    .is_some_and(|t| t.text == "u32" || t.text == "usize")
                {
                    return None;
                }
                at += 1;
            }
            _ if tokens[at].kind == Kind::Identifier => {
                saw = true;
                at += 1;
                if tokens.get(at).map(|t| t.text.as_str()) == Some(":") {
                    at += 1;
                    loop {
                        if !tokens.get(at).is_some_and(|t| t.kind == Kind::Identifier) {
                            return None;
                        }
                        at += 1;
                        while tokens.get(at).map(|t| t.text.as_str()) == Some("::")
                            && tokens
                                .get(at + 1)
                                .is_some_and(|t| t.kind == Kind::Identifier)
                        {
                            at += 2;
                        }
                        if tokens.get(at).map(|t| t.text.as_str()) == Some("<") {
                            at = skip_angles(tokens, at)?;
                        }
                        if tokens.get(at).map(|t| t.text.as_str()) == Some("+") {
                            at += 1;
                        } else {
                            break;
                        }
                    }
                }
            }
            _ => return None,
        }
        if tokens.get(at).map(|t| t.text.as_str()) == Some(",") {
            at += 1;
        } else if tokens.get(at).map(|t| t.text.as_str()) != Some(">") {
            return None;
        }
    }
    None
}

fn skip_angles(tokens: &[Token], open: usize) -> Option<usize> {
    let mut angles = 0usize;
    let mut nested = 0usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match token.text.as_str() {
            "{" | "}" => return None,
            ";" if nested == 0 => return None,
            "(" | "[" => nested += 1,
            ")" | "]" => nested = nested.checked_sub(1)?,
            "<" if nested == 0 => angles += 1,
            ">" if nested == 0 => angles = angles.checked_sub(1)?,
            ">>" if nested == 0 => angles = angles.checked_sub(2)?,
            _ => {}
        }
        if angles == 0 && nested == 0 {
            return Some(at + 1);
        }
    }
    None
}
