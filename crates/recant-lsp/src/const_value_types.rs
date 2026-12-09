use crate::analysis::Analysis;
use crate::const_array_shape::member;
use crate::const_receiver::opener;
use crate::let_annotation::spaced;
use crate::symbols::{Class, Symbol};
use recant_syntax::lexer::{Kind, Token};
use std::cell::Cell;

const DEPTH: usize = 16;
const FUEL: usize = 512;

type Place = (usize, usize, usize);

struct Walk<'a> {
    doc: &'a Analysis,
    fuel: Cell<usize>,
}

pub(crate) fn constant(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<String> {
    let (start, end) = unannotated(doc, file, symbol)?;
    Walk::new(doc).typed((file, start, end), DEPTH, false)
}

pub(crate) fn shape(doc: &Analysis, file: usize, start: usize, end: usize) -> Option<String> {
    let walk = Walk::new(doc);
    let place = walk.source((file, start, end), DEPTH);
    walk.tuple(place, DEPTH)
}

pub(crate) fn compound(doc: &Analysis, start: usize, end: usize) -> bool {
    Walk::new(doc)
        .typed((0, start, end), DEPTH, false)
        .is_some_and(|ty| crate::const_pattern_shape::scalar(&ty).is_none())
}

fn unannotated(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<(usize, usize)> {
    let tokens = &doc.graph.files[file].tokens;
    let after = tokens.partition_point(|t| t.span.start < symbol.selection.end);
    let assigned = tokens.get(after).is_some_and(|t| t.text == "=");
    let value = symbol.initializer.as_ref()?;
    (symbol.class == Class::Const && assigned && value.end > value.start)
        .then_some((value.start, value.end))
}

fn annotation(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<String> {
    if symbol.class != Class::Const || unannotated(doc, file, symbol).is_some() {
        return None;
    }
    let named = symbol.struct_type.as_deref();
    if let Some(ty) = named.filter(|ty| !ty.starts_with('$')) {
        let ty = ty.strip_prefix("type ").unwrap_or(ty);
        return Some(ty.strip_prefix("enum ").unwrap_or(ty).to_owned());
    }
    let ty = symbol.scalar.as_deref().filter(|ty| *ty != "word")?;
    Some(spaced(&ty.replace("; ", ";").replace(", ", ",")))
}

impl<'a> Walk<'a> {
    fn new(doc: &'a Analysis) -> Self {
        Self {
            doc,
            fuel: Cell::new(FUEL),
        }
    }

    fn tokens(&self, file: usize) -> &'a [Token] {
        &self.doc.graph.files[file].tokens
    }

    fn step(&self, depth: usize) -> Option<usize> {
        self.fuel.set(self.fuel.get().checked_sub(1)?);
        depth.checked_sub(1)
    }

    fn typed(&self, place: Place, depth: usize, field: bool) -> Option<String> {
        let (file, start, end) = self.source(place, depth);
        self.literal((file, start, end), depth)
            .or_else(|| match (file, field) {
                (0, true) => crate::const_let_types::field(self.doc, start, end, 32),
                (0, false) => crate::const_let_types::element(self.doc, start, end, 32),
                _ => self.foreign((file, start, end), field),
            })
            .or_else(|| self.declared((file, start, end), depth))
            .filter(|ty| !ty.contains('{'))
    }

    fn literal(&self, (file, start, end): Place, depth: usize) -> Option<String> {
        bytes(self.tokens(file), start, end)
            .or_else(|| self.variant(file, start, end))
            .or_else(|| self.tuple((file, start, end), depth))
    }

    fn tuple(&self, (file, start, end): Place, depth: usize) -> Option<String> {
        let depth = self.step(depth)?;
        let fields = parts(self.tokens(file), start, end)?
            .into_iter()
            .map(|(from, to)| self.typed((file, from, to), depth, true))
            .collect::<Option<Vec<_>>>()?;
        Some(format!("({})", fields.join(", ")))
    }

    fn foreign(&self, (file, start, end): Place, field: bool) -> Option<String> {
        let tokens = self.tokens(file);
        match tokens.get(start..end)? {
            [word] if matches!(word.text.as_str(), "true" | "false") => Some("bool".into()),
            [number] if field && matches!(number.kind, Kind::Number(_)) => Some("u32".into()),
            [value @ .., cast, ty] if cast.matches_terminal("as") => {
                let plain = value
                    .iter()
                    .all(|t| !crate::const_let_types::PREDICATES.contains(&t.text.as_str()));
                (plain && crate::const_let_methods::typed(&ty.text)).then(|| ty.text.clone())
            }
            _ => self.record(file, start, end),
        }
    }

    fn record(&self, file: usize, start: usize, end: usize) -> Option<String> {
        let tokens = self.tokens(file);
        let name = path(tokens, start, end);
        let known = tokens[name].kind == Kind::Identifier
            && braced(tokens, name, end, &["{"])
            && self
                .doc
                .resolve(file, name)
                .is_some_and(|hit| matches!(hit.symbol.class, Class::Struct | Class::TypeAlias));
        known.then(|| words(&tokens[start..=name]))
    }

    fn variant(&self, file: usize, start: usize, end: usize) -> Option<String> {
        let tokens = self.tokens(file);
        let name = path(tokens, start, end);
        let owner = name.checked_sub(2).filter(|owner| *owner >= start)?;
        if name + 1 != end && !braced(tokens, name, end, &["(", "{"]) {
            return None;
        }
        let is = |index: usize, class: Class| {
            self.doc
                .resolve(file, index)
                .is_some_and(|hit| hit.symbol.class == class)
        };
        (is(name, Class::Variant) && is(owner, Class::Enum)).then(|| words(&tokens[start..=owner]))
    }

    fn declared(&self, place: Place, depth: usize) -> Option<String> {
        let depth = self.step(depth)?;
        let (file, start, end) = self.source(place, depth);
        let tokens = self.tokens(file);
        if let [_, .., dot, index] = tokens.get(start..end)?
            && dot.text == "."
        {
            let Kind::Number(index) = index.kind else {
                return None;
            };
            let outer = self.declared((file, start, end - 2), depth)?;
            return member(&outer, usize::try_from(index).ok()?).map(str::to_owned);
        }
        let last = path(tokens, start, end);
        if last + 1 != end || tokens[last].kind != Kind::Identifier {
            return None;
        }
        let hit = self.doc.resolve(file, last)?;
        annotation(self.doc, hit.file, hit.symbol)
    }

    fn source(&self, place: Place, depth: usize) -> Place {
        let (file, start, end) = place;
        let tokens = self.tokens(file);
        let Some(depth) = self.step(depth) else {
            return place;
        };
        let Some(span) = tokens.get(start..end).filter(|span| !span.is_empty()) else {
            return place;
        };
        let last = path(tokens, start, end);
        let next = match span {
            _ if last + 1 == end && tokens[last].kind == Kind::Identifier => {
                self.doc.resolve(file, last).and_then(|hit| {
                    let (from, to) = unannotated(self.doc, hit.file, hit.symbol)?;
                    Some((hit.file, from, to))
                })
            }
            [_, .., dot, index] if dot.text == "." => match index.kind {
                Kind::Number(index) => {
                    let (inner, from, to) = self.source((file, start, end - 2), depth);
                    let index = usize::try_from(index).ok();
                    parts(self.tokens(inner), from, to)
                        .and_then(|parts| parts.get(index?).copied())
                        .map(|(from, to)| (inner, from, to))
                }
                _ => None,
            },
            _ => None,
        };
        next.map_or(place, |next| self.source(next, depth))
    }
}

fn bytes(tokens: &[Token], start: usize, end: usize) -> Option<String> {
    let [token] = tokens.get(start..end)? else {
        return None;
    };
    if token.kind != Kind::ByteString {
        return None;
    }
    let length = recant_syntax::decode_byte_string(&token.text)?.len();
    Some(format!("[u8; {length}]"))
}

fn path(tokens: &[Token], start: usize, end: usize) -> usize {
    let mut last = start;
    while last + 2 < end
        && tokens[last].kind == Kind::Identifier
        && tokens[last + 1].text == "::"
        && tokens[last + 2].kind == Kind::Identifier
    {
        last += 2;
    }
    last
}

fn words(tokens: &[Token]) -> String {
    tokens.iter().map(|t| t.text.as_str()).collect()
}

fn braced(tokens: &[Token], name: usize, end: usize, opens: &[&str]) -> bool {
    name + 1 < end
        && opens.contains(&tokens[name + 1].text.as_str())
        && opener(tokens, end - 1) == Some(name + 1)
}

fn parts(tokens: &[Token], start: usize, end: usize) -> Option<Vec<(usize, usize)>> {
    let close = end.checked_sub(1).filter(|close| *close > start)?;
    if tokens[start].text != "(" || opener(tokens, close) != Some(start) {
        return None;
    }
    let commas = crate::const_array_shape::commas(tokens, start + 1, close)?;
    let mut from = start + 1;
    let mut spans = Vec::new();
    for comma in commas.iter().copied().chain([close]) {
        if comma > from {
            spans.push((from, comma));
        }
        from = comma + 1;
    }
    (!commas.is_empty()).then_some(spans)
}
