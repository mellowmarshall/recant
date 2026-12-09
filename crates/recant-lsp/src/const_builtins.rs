use crate::analysis::Analysis;
use crate::const_ascii_catalog::ASCII;
use crate::const_builtins_catalog::{Kind, METHODS, Method};
use crate::const_int_catalog::SIGNED;
use crate::const_pow_div_catalog::{POW_DIV, listed};
use crate::const_receiver::{Receiver, receiver, sequence};
use crate::const_shift_catalog::SHIFTS;
use crate::json::{Json, number, object, string};

fn methods() -> impl Iterator<Item = Method> {
    METHODS
        .into_iter()
        .chain(SIGNED)
        .chain(SHIFTS)
        .chain(POW_DIV)
        .chain(ASCII)
}

fn applies(kind: Kind, receiver: Receiver) -> bool {
    match (kind, receiver.general()) {
        (Kind::Ascii, _) => receiver.ascii(),
        (Kind::Grid, r) => r == Receiver::Grid,
        (Kind::Array, r) => r.sequence(),
        (Kind::ArrayOnly, r) => matches!(r, Receiver::Array | Receiver::Grid),
        (_, Receiver::Array | Receiver::Grid | Receiver::Bytes) => false,
        (Kind::Int, _) => true,
        (Kind::Signed, r) => r == Receiver::Signed,
        (Kind::Unsigned, r) => r == Receiver::Unsigned,
        (Kind::UnsignedOrWord, r) => matches!(r, Receiver::Unsigned | Receiver::Word),
    }
}

pub(crate) fn complete(
    doc: &Analysis,
    base: usize,
    offset: usize,
    prefix: &str,
    items: &mut Vec<Json>,
) {
    let Some(receiver) = receiver(doc, base, offset) else {
        return;
    };
    for (name, label, _, kind) in methods() {
        if applies(kind, receiver) && name.starts_with(prefix) {
            items.push(object([
                ("label", string(name)),
                ("kind", number(2)),
                ("detail", string(label)),
            ]));
        }
    }
}

fn method(doc: &Analysis, index: usize) -> Option<Method> {
    let tokens = &doc.graph.files[0].tokens;
    let name = &tokens.get(index)?.text;
    if index == 0 || tokens[index - 1].text != "." {
        return None;
    }
    if index >= 2
        && let Some(hit) = doc.resolve(0, index - 2)
        && sequence(doc, hit.file, hit.symbol, index).is_none()
        && hit.symbol.struct_type.is_some()
    {
        return None;
    }
    let shape = index
        .checked_sub(2)
        .and_then(|base| receiver(doc, base, tokens[index].span.start));
    let mut found = methods().filter(|(m, ..)| m == name);
    let first = found.next()?;
    let fits = |kind: Kind| shape.is_some_and(|r| applies(kind, r));
    Some(if fits(first.3) {
        first
    } else {
        found
            .find(|m| fits(m.3))
            .or_else(|| (shape.is_none() || !listed(name)).then_some(first))?
    })
}

pub(crate) fn hover(doc: &Analysis, index: usize) -> Option<String> {
    if !matches!(
        doc.graph.files[0].tokens.get(index + 1)?.text.as_str(),
        "(" | "::"
    ) {
        return None;
    }
    let (_, label, doc, _) = method(doc, index)?;
    Some(format!(
        "**built-in const method**\n\n```recant\n{label}\n```\n\n{doc}"
    ))
}

pub(crate) fn signature(doc: &Analysis, callee: usize, active: usize) -> Option<Json> {
    let (_, label, ..) = method(doc, callee)?;
    let params = label
        .split_once('(')?
        .1
        .split_once(')')?
        .0
        .split(", ")
        .skip(1)
        .map(str::to_owned)
        .collect();
    let label = label.replacen("self, ", "", 1).replacen("self", "", 1);
    Some(help(label, params, active))
}

pub(crate) fn turbofish(doc: &Analysis, callee: usize, active: usize) -> Option<Json> {
    let (_, label, ..) = method(doc, callee)?;
    let (head, rest) = label.split_once("::<")?;
    let (generics, tail) = rest.split_once('>')?;
    let params: Vec<String> = generics.split(", ").map(|n| format!("{n}: u32")).collect();
    let label = format!("{head}::<{}>{tail}", params.join(", "));
    let active = active.min(params.len().saturating_sub(1));
    Some(help(label, params, active))
}

fn help(label: String, params: Vec<String>, active: usize) -> Json {
    object([
        (
            "signatures",
            Json::Array(vec![object([
                ("label", string(label)),
                (
                    "parameters",
                    Json::Array(
                        params
                            .into_iter()
                            .map(|p| object([("label", string(p))]))
                            .collect(),
                    ),
                ),
            ])]),
        ),
        ("activeSignature", number(0)),
        ("activeParameter", number(active)),
    ])
}
