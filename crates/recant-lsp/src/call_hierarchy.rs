use crate::analysis::{Analysis, Resolved};
use crate::json::{Json, number, object, string};
use crate::references::key;
use crate::symbols::{self, Class, Symbol};
use recant_ast::span::Span;
use recant_syntax::lexer::Token;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Identity {
    uri: String,
    start: usize,
    name: String,
    owner: Option<String>,
    constant: bool,
}

pub(crate) fn callable(symbol: &Symbol) -> bool {
    matches!(symbol.class, Class::Procedure | Class::ConstFunction)
}

pub(crate) fn identity(doc: &Analysis, file: usize, symbol: &Symbol) -> Identity {
    Identity {
        uri: doc.graph.files[file].canonical_uri.clone(),
        start: symbol.selection.start,
        name: symbol.name.clone(),
        owner: symbol.owner.clone(),
        constant: symbol.class == Class::ConstFunction,
    }
}

fn item(doc: &Analysis, file: usize, symbol: &Symbol) -> Json {
    let source = &doc.graph.files[file];
    let id = identity(doc, file, symbol);
    object([
        ("name", string(&symbol.name)),
        ("kind", number(if symbol.owner.is_some() { 6 } else { 12 })),
        ("uri", string(&source.uri)),
        ("range", doc.lines[file].range(&source.text, symbol.span)),
        (
            "selectionRange",
            doc.lines[file].range(&source.text, symbol.selection),
        ),
        (
            "detail",
            string(
                symbol
                    .owner
                    .as_deref()
                    .unwrap_or(if id.constant { "const fn" } else { "" }),
            ),
        ),
        (
            "data",
            object([
                ("uri", string(id.uri)),
                ("start", number(id.start)),
                ("name", string(id.name)),
                ("owner", id.owner.map_or(Json::Null, string)),
                ("isConstFn", Json::Bool(id.constant)),
            ]),
        ),
    ])
}

fn read(params: &Json) -> Option<Identity> {
    let data = params.get("item")?.get("data")?;
    Some(Identity {
        uri: key(data.get("uri")?.str()?),
        start: data.get("start")?.integer()?,
        name: data.get("name")?.str()?.into(),
        owner: match data.get("owner")? {
            Json::Null => None,
            Json::String(value) => Some(value.clone()),
            _ => return None,
        },
        constant: match data.get("isConstFn")? {
            Json::Bool(value) => *value,
            _ => return None,
        },
    })
}

pub(crate) fn prepare(doc: &Analysis, offset: usize) -> Json {
    let hit = symbols::token_at(&doc.graph.files[0].tokens, offset)
        .filter(|&index| symbols::contains(doc.graph.files[0].tokens[index].span, offset))
        .and_then(|index| doc.resolve(0, index))
        .filter(|hit| callable(hit.symbol));
    hit.map_or(Json::Null, |hit| {
        Json::Array(vec![item(doc, hit.file, hit.symbol)])
    })
}

pub(crate) struct Edge {
    from: Identity,
    to: Identity,
    caller: Json,
    callee: Json,
    span: Span,
    range: Json,
}

#[doc = "The index after the bracket that closes the one at `open`, when the group is balanced."]
fn brackets(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token.text.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
    }
    None
}

#[doc = "The index after the `>` that closes the turbofish `<` at `open`, when the arguments are balanced."]
fn angles(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut cursor = open + 1;
    while let Some(token) = tokens.get(cursor) {
        match token.text.as_str() {
            "(" | "[" | "{" => {
                cursor = brackets(tokens, cursor)?;
                continue;
            }
            ")" | "]" | "}" => return None,
            "<" if tokens[cursor - 1].text == "::" => depth += 1,
            ">" => depth -= 1,
            ">>" => depth = depth.saturating_sub(2),
            _ => {}
        }
        cursor += 1;
        if depth == 0 {
            return Some(cursor);
        }
    }
    None
}

#[doc = "The callee token of a call keyword whose operand starts at `start`: the last path or member segment, past receiver indexes such as `pts[i]` and turbofish arguments such as `Boxed::<4>`."]
fn call_target(tokens: &[Token], start: usize) -> Option<usize> {
    tokens.get(start)?;
    let text = |index: usize| tokens.get(index).map(|token| token.text.as_str());
    let mut end = start;
    let mut cursor = start + 1;
    loop {
        match (text(cursor), text(cursor + 1)) {
            (Some("["), _) => cursor = brackets(tokens, cursor)?,
            (Some("::"), Some("<")) => {
                let Some(after) = angles(tokens, cursor + 1) else {
                    break;
                };
                if !matches!(text(after), Some("::" | "."))
                    || text(after + 1).is_none_or(|next| next == "<")
                {
                    break;
                }
                end = after + 1;
                cursor = after + 2;
            }
            (Some("::" | "."), Some(next)) if next != "<" => {
                end = cursor + 1;
                cursor += 2;
            }
            _ => break,
        }
    }
    Some(end)
}

pub(crate) fn edges(analyses: &BTreeMap<String, Analysis>) -> Vec<Edge> {
    let mut edges = BTreeMap::new();
    let mut visited = BTreeSet::new();
    let sources = analyses.values().map(|doc| (doc, 0)).chain(
        analyses
            .values()
            .flat_map(|doc| (1..doc.graph.files.len()).map(move |file| (doc, file))),
    );
    for (doc, file) in sources {
        let source = &doc.graph.files[file];
        if !visited.insert(source.canonical_uri.as_str()) {
            continue;
        }
        let tokens = &source.tokens;
        let mut calls = BTreeSet::new();
        for (index, token) in tokens.iter().enumerate() {
            if token.text == "(" {
                calls.extend(crate::const_generics::callee(tokens, index));
            }
            if matches!(token.text.as_str(), "call" | "uncall" | "cant" | "recant") {
                calls.extend(call_target(tokens, index + 1));
            }
        }
        for index in calls {
            let span = tokens[index].span;
            let Some(caller) = doc.indexes[file]
                .iter()
                .filter(|s| {
                    callable(s)
                        && span.start >= s.signature.end
                        && symbols::contains(s.span, span.start)
                })
                .min_by_key(|s| s.span.end - s.span.start)
            else {
                continue;
            };
            let Some(Resolved {
                file: target_file,
                symbol: target,
                ..
            }) = doc.resolve(file, index).filter(|hit| callable(hit.symbol))
            else {
                continue;
            };
            let from = identity(doc, file, caller);
            let to = identity(doc, target_file, target);
            edges
                .entry((from.clone(), to.clone(), span))
                .or_insert_with(|| Edge {
                    from,
                    to,
                    caller: item(doc, file, caller),
                    callee: item(doc, target_file, target),
                    span,
                    range: doc.lines[file].range(&source.text, span),
                });
        }
    }
    edges.into_values().collect()
}

pub(crate) fn callers(edges: &[Edge], target: &Identity) -> usize {
    edges
        .iter()
        .filter(|edge| &edge.to == target)
        .map(|edge| &edge.from)
        .collect::<BTreeSet<_>>()
        .len()
}

pub(crate) fn calls(analyses: &BTreeMap<String, Analysis>, params: &Json, incoming: bool) -> Json {
    let Some(target) = read(params) else {
        return Json::Array(Vec::new());
    };
    let mut groups = BTreeMap::<Identity, (Json, BTreeMap<Span, Json>)>::new();
    for edge in edges(analyses) {
        let (matched, other, item) = if incoming {
            (edge.to, edge.from, edge.caller)
        } else {
            (edge.from, edge.to, edge.callee)
        };
        if matched == target {
            groups
                .entry(other)
                .or_insert_with(|| (item, BTreeMap::new()))
                .1
                .insert(edge.span, edge.range);
        }
    }
    Json::Array(
        groups
            .into_values()
            .map(|(item, ranges)| {
                object([
                    (if incoming { "from" } else { "to" }, item),
                    ("fromRanges", Json::Array(ranges.into_values().collect())),
                ])
            })
            .collect(),
    )
}
