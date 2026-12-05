use recant_syntax::grammar::TERMINALS;

pub(crate) fn keywords(modern: bool) -> impl Iterator<Item = &'static str> {
    TERMINALS
        .into_iter()
        .filter(|word| word.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .filter(move |word| {
            if modern {
                !matches!(
                    *word,
                    "procedure" | "call" | "uncall" | "then" | "to" | "rof" | "end"
                )
            } else {
                !recant_syntax::edition::modern_only(word)
            }
        })
}

pub(crate) fn keyword_detail(word: &str) -> &'static str {
    match word {
        "as" => {
            "Converts a scalar value explicitly in edition 2027. Preserves secret data and the source value. Also names an import alias."
        }
        "bool" => "Boolean scalar type with values 0 and 1.",
        "u8" | "u16" | "u32" | "u64" => "Unsigned integer scalar type.",
        "i8" | "i16" | "i32" | "i64" => "Signed integer scalar type.",
        "secret" => {
            "Marks data as secret. Secret data cannot control branches or memory addresses (L8)."
        }
        "declassify" => "Explicitly releases a secret expression as public data (L8).",
        "with" | "end" => "Delimits reversible setup and automatic uncomputation (L6).",
        "let" => "Declares a temporary in the setup of a with block (L6).",
        "local" | "delocal" => "Declares or clears a local variable with a scoped lifetime.",
        "procedure" | "call" | "uncall" => {
            "Declares or invokes a reversible procedure. The uncall form runs it backward."
        }
        "fn" => "Declares a reversible procedure.",
        "impl" => "Defines inherent methods on a struct or enum in this module.",
        "self" => "The receiver of an inherent method.",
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
        "out_commit" => "Commits a public word to the output stream.",
        "skip" => "Leaves the store unchanged.",
        "m" => "Accesses a word in data memory.",
        _ => "Recant keyword.",
    }
}

pub(crate) fn retag(tokens: &[recant_syntax::lexer::Token], index: usize) -> bool {
    recant_syntax::edition::is_modern(tokens)
        && tokens
            .get(index)
            .is_some_and(|token| token.matches_terminal("retag"))
        && tokens
            .get(index + 1)
            .is_some_and(|next| next.kind == recant_syntax::lexer::Kind::Identifier)
}
