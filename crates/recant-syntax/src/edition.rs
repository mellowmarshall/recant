#![doc = "The language edition registry and module header check."]

use recant_ast::diag::Code;

use crate::engine::Cst;
use crate::grammar::{INCLUSIVE_RANGE, KW_CANT, KW_EDITION, KW_FN, KW_IN, KW_RECANT, Rule};
use crate::lexer::{Kind, Token};
use crate::read_decl::header_kids;
use crate::render::string;
use recant_ast::diag::Diagnostic;

#[doc = "The edition used when a module has no edition declaration."]
pub const DEFAULT_EDITION: &str = "2026";

#[doc = "The edition with brace-delimited blocks."]
pub const MODERN_EDITION: &str = "2027";

/// The first edition with regions and reversible channels.
pub const SPATIAL_EDITION: &str = "2028";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc = "One edition in the Recant registry."]
pub struct Edition {
    #[doc = "The string used in an edition declaration."]
    pub name: &'static str,
    #[doc = "The support status of this edition."]
    pub status: &'static str,
    #[doc = "A short description of the edition."]
    pub summary: &'static str,
}

const SUPPORTED: &str = "supported";

#[doc = "The language edition registry, in order."]
pub const EDITIONS: &[Edition] = &[
    Edition {
        name: DEFAULT_EDITION,
        status: SUPPORTED,
        summary: "The first Recant edition.",
    },
    Edition {
        name: MODERN_EDITION,
        status: SUPPORTED,
        summary: "Brace-delimited syntax with fn, cant, recant, and optional semicolons.",
    },
    Edition {
        name: SPATIAL_EDITION,
        status: SUPPORTED,
        summary: "Spatial reversible systems edition extending 2027 with regions, bounded Kahn-reversible channels, and Law L13.",
    },
];

#[doc = "Whether the leading tokens declare the brace-delimited edition."]
pub fn is_modern(tokens: &[Token]) -> bool {
    matches!(leading(tokens), Some(MODERN_EDITION | SPATIAL_EDITION))
}

/// Whether spatial declarations and statements are enabled.
pub fn is_spatial(tokens: &[Token]) -> bool {
    leading(tokens) == Some(SPATIAL_EDITION)
}

fn leading(tokens: &[Token]) -> Option<&str> {
    match tokens {
        [first, literal, ..]
            if first.matches_terminal(KW_EDITION) && literal.kind == Kind::String =>
        {
            literal.text.strip_prefix('"')?.strip_suffix('"')
        }
        _ => None,
    }
}

/// Keywords reserved only by the spatial edition.
pub fn spatial_only(text: &str) -> bool {
    matches!(
        text,
        "region" | "channel" | "Stream" | "via" | "send" | "recv" | "commit"
    )
}

#[doc = "Whether this terminal is reserved from edition 2027 onward."]
pub fn modern_only(text: &str) -> bool {
    matches!(
        text,
        KW_FN
            | KW_CANT
            | KW_RECANT
            | KW_IN
            | INCLUSIVE_RANGE
            | "type"
            | "trait"
            | "impl"
            | "self"
            | "pub"
            | "needs"
            | "fails"
            | "rev"
            | "step_by"
            | "return"
            | "while"
            | "break"
            | "continue"
            | "retag"
            | "simd"
            | "q16"
            | "q32"
            | "qmul"
            | "splat"
            | "swap"
            | "rotl_lanes"
            | "rotr_lanes"
            | "swap_lanes"
            | "law"
            | "proof"
            | "->"
            | "*="
            | "/="
            | "%="
            | "&="
            | "|="
            | "<<="
            | ">>="
    )
}

#[doc = "Find an edition by name."]
pub fn lookup(name: &str) -> Option<&'static Edition> {
    EDITIONS.iter().find(|edition| edition.name == name)
}

#[doc = "Whether this compiler accepts an edition by name."]
pub fn is_supported(name: &str) -> bool {
    lookup(name).is_some_and(supported)
}

fn supported(edition: &Edition) -> bool {
    edition.status == SUPPORTED
}

fn validate(literal: &Token, name: &str) -> Result<&'static Edition, Diagnostic> {
    if let Some(edition) = lookup(name).filter(|edition| supported(edition)) {
        return Ok(edition);
    }
    let names: Vec<&str> = EDITIONS
        .iter()
        .filter(|edition| supported(edition))
        .map(|edition| edition.name)
        .collect();
    let mut diagnostic = Diagnostic::new(
        Code::UnknownEdition,
        literal.span,
        format!(
            "unknown edition {name:?}. Supported editions: {}",
            names.join(", ")
        ),
    );
    diagnostic.expected = names.into_iter().map(String::from).collect();
    Err(diagnostic)
}

#[doc = "Validate a leading edition header before full grammar parsing."]
pub fn check_leading(tokens: &[Token]) -> Result<Option<&'static Edition>, Diagnostic> {
    let [first, literal, ..] = tokens else {
        return Ok(None);
    };
    if !first.matches_terminal(KW_EDITION) || literal.kind != Kind::String {
        return Ok(None);
    }
    let Some(name) = literal
        .text
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
    else {
        return Ok(None);
    };
    validate(literal, name).map(Some)
}

#[doc = "Read and validate the edition declaration in a program or module-header tree."]
pub fn declared(tokens: &[Token], tree: &Cst) -> Result<Option<&'static Edition>, Diagnostic> {
    let Some(decl) = header_kids(tree, Rule::EditionDeclaration)
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    let reader = crate::read::Reader::new(tokens);
    let literal = tokens.get(decl.start + 1).ok_or_else(|| reader.odd(decl))?;
    let name = literal
        .text
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| reader.odd(decl))?;
    validate(literal, name).map(Some)
}

#[doc = "The edition registry and default as JSON."]
pub fn editions_json() -> String {
    let rows: Vec<String> = EDITIONS
        .iter()
        .map(|edition| {
            format!(
                "    {{\"name\":{},\"status\":{},\"summary\":{}}}",
                string(edition.name),
                string(edition.status),
                string(edition.summary),
            )
        })
        .collect();
    format!(
        "{{\n  \"default\": {},\n  \"editions\": [\n{}\n  ]\n}}\n",
        string(DEFAULT_EDITION),
        rows.join(",\n"),
    )
}

#[doc = "The edition registry and default for people."]
pub fn editions_table() -> String {
    let mut output = format!("Default edition: {DEFAULT_EDITION}\n");
    for edition in EDITIONS {
        output += &format!(
            "{}  {}\n     {}\n",
            edition.name, edition.status, edition.summary
        );
    }
    output
}

pub(crate) fn legacy_pub_modifier(src: &str, toks: &[Token]) -> Option<recant_ast::span::Span> {
    let same_line = |a: &Token, b: &Token| {
        src.get(a.span.end..b.span.start)
            .is_some_and(|gap| !gap.contains(['\r', '\n']))
    };
    for i in 0..toks.len().saturating_sub(1) {
        if toks[i].text != "pub" || !same_line(&toks[i], &toks[i + 1]) {
            continue;
        }
        let line_start = i == 0 || !same_line(&toks[i - 1], &toks[i]) || toks[i - 1].text == "]";
        if !line_start {
            continue;
        }
        let is_item = match toks[i + 1].text.as_str() {
            "procedure" | "struct" | "enum" | "const" | "trait" | "law" | "proof" => true,
            "fn" => toks
                .get(i + 3)
                .is_some_and(|t| matches!(t.text.as_str(), "(" | "<")),
            "type" => toks.get(i + 3).is_some_and(|t| t.text == "="),
            _ => false,
        };
        if is_item {
            return Some(toks[i].span);
        }
    }
    None
}

pub(crate) fn legacy_ed2027_feature(
    src: &str,
    toks: &[Token],
) -> Option<(recant_ast::span::Span, &'static str)> {
    let same_line = |a: &Token, b: &Token| {
        src.get(a.span.end..b.span.start)
            .is_some_and(|gap| !gap.contains(['\r', '\n']))
    };
    for i in 0..toks.len() {
        let line_start = i == 0 || !same_line(&toks[i - 1], &toks[i]) || toks[i - 1].text == "]";
        if line_start
            && toks[i].text == "law"
            && let (Some(name), Some(next)) = (toks.get(i + 1), toks.get(i + 2))
            && same_line(&toks[i], name)
            && name.kind == Kind::Identifier
            && matches!(next.text.as_str(), "(" | "<")
        {
            return Some((toks[i].span, "`law` declarations require edition 2027"));
        }
        if line_start
            && toks[i].text == "proof"
            && let (Some(name), Some(for_tok)) = (toks.get(i + 1), toks.get(i + 2))
            && same_line(&toks[i], name)
            && name.kind == Kind::Identifier
            && for_tok.text == "for"
        {
            return Some((toks[i].span, "`proof` declarations require edition 2027"));
        }
        if toks[i].text == "simd"
            && toks
                .get(i + 1)
                .is_some_and(|t| t.text == "<" && same_line(&toks[i], t))
        {
            return Some((toks[i].span, "`simd<T, N>` types require edition 2027"));
        }
        if matches!(toks[i].text.as_str(), "q16" | "q32") {
            let after_type_pos = i > 0
                && same_line(&toks[i - 1], &toks[i])
                && matches!(
                    toks[i - 1].text.as_str(),
                    ":" | "array" | "local" | "let" | "secret" | "as"
                );
            let fixed_member = toks.get(i + 1).is_some_and(|next| {
                same_line(&toks[i], next)
                    && next.text == "::"
                    && toks.get(i + 2).is_some_and(|member| {
                        matches!(
                            member.text.as_str(),
                            "from_raw"
                                | "to_raw"
                                | "from_int"
                                | "ONE"
                                | "FRAC_BITS"
                                | "MIN"
                                | "MAX"
                                | "BITS"
                                | "BYTES"
                        )
                    })
            });
            let decl_lead = line_start
                && toks
                    .get(i + 1)
                    .is_some_and(|next| same_line(&toks[i], next) && next.kind == Kind::Identifier);
            if after_type_pos || fixed_member || decl_lead {
                return Some((
                    toks[i].span,
                    "`q16`/`q32` fixed-point types require edition 2027",
                ));
            }
        }
        if matches!(
            toks[i].text.as_str(),
            "qmul" | "splat" | "rotl_lanes" | "rotr_lanes" | "swap_lanes" | "swap"
        ) && toks
            .get(i + 1)
            .is_some_and(|t| t.text == "(" && same_line(&toks[i], t))
        {
            return Some((
                toks[i].span,
                "SIMD and fixed-point built-ins require edition 2027",
            ));
        }
    }
    None
}

pub(crate) fn legacy_trait_or_generic(
    src: &str,
    toks: &[Token],
) -> Option<(recant_ast::span::Span, &'static str)> {
    let same_line = |a: &Token, b: &Token| {
        src.get(a.span.end..b.span.start)
            .is_some_and(|gap| !gap.contains(['\r', '\n']))
    };
    for i in 0..toks.len() {
        let line_start = i == 0 || !same_line(&toks[i - 1], &toks[i]) || toks[i - 1].text == "]";
        if line_start
            && toks[i].text == "trait"
            && let (Some(name), Some(next)) = (toks.get(i + 1), toks.get(i + 2))
            && same_line(&toks[i], name)
            && name.kind == Kind::Identifier
            && matches!(next.text.as_str(), "{" | "<")
        {
            return Some((toks[i].span, "`trait` declarations require edition 2027"));
        }
        if line_start
            && toks[i].text == "impl"
            && let Some(next) = toks.get(i + 1)
            && same_line(&toks[i], next)
            && (next.text == "<"
                || (next.kind == Kind::Identifier
                    && toks
                        .get(i + 2)
                        .is_some_and(|t| matches!(t.text.as_str(), "for" | "{" | "<"))))
        {
            return Some((toks[i].span, "`impl` blocks require edition 2027"));
        }
        if matches!(toks[i].text.as_str(), "struct" | "enum" | "procedure")
            && let (Some(name), Some(angle)) = (toks.get(i + 1), toks.get(i + 2))
            && same_line(&toks[i], name)
            && name.kind == Kind::Identifier
            && angle.text == "<"
        {
            return Some((angle.span, "generic parameters require edition 2027"));
        }
    }
    None
}
