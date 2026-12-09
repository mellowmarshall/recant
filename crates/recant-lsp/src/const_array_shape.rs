use crate::analysis::{Analysis, Resolved};
use crate::const_let_methods::BYTES;
use crate::record_array_symbols::INDEXED;
use crate::symbols::{Class, Symbol};
use recant_syntax::lexer::Token;

pub(crate) const UNKNOWN: &str = "?";

const ELEMENT: [&str; 2] = ["first", "last"];
const SPLIT: &str = "split_at";
const ENDS: [&str; 2] = ["split_first", "split_last"];
const WHOLE: [&str; 11] = [
    "reverse",
    "set",
    "swap",
    "fill",
    "rotate_left",
    "rotate_right",
    "concat",
    "slice",
    "take",
    "skip",
    "repeat",
];

pub(crate) fn element(ty: &str) -> Option<&str> {
    let ty = ty.trim();
    if ty == BYTES {
        return Some("u8");
    }
    let inner = ty.strip_prefix('[')?.strip_suffix(']')?;
    let mut depth = 0usize;
    for (at, c) in inner.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.checked_sub(1)?,
            ';' if depth == 0 => return Some(inner[..at].trim()),
            _ => {}
        }
    }
    None
}

pub(crate) fn transposed(ty: &str) -> Option<String> {
    let length = |ty: &str| {
        Some(
            ty.trim()
                .strip_suffix(']')?
                .rsplit_once(';')?
                .1
                .trim()
                .to_owned(),
        )
    };
    let row = element(ty).filter(|row| row.starts_with('['))?;
    let item = element(row)?;
    Some(format!("[[{item}; {}]; {}]", length(ty)?, length(row)?))
}

pub(crate) fn member(ty: &str, index: usize) -> Option<&str> {
    let inner = ty.trim().strip_prefix('(')?.strip_suffix(')')?;
    let mut depth = 0usize;
    let mut from = 0;
    let mut found = 0;
    for (at, c) in inner.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                if found == index {
                    return Some(inner[from..at].trim());
                }
                found += 1;
                from = at + 1;
            }
            _ => {}
        }
    }
    (found == index).then(|| inner[from..].trim())
}

pub(crate) fn declared(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<String> {
    let text = &doc.graph.files[file].text;
    let annotation = text
        .get(symbol.selection.end..symbol.signature.end)?
        .trim_start()
        .strip_prefix(':')?
        .trim_start();
    if !annotation.starts_with('[') {
        return None;
    }
    let mut depth = 0usize;
    let mut ty = String::new();
    let mut gap = false;
    for c in annotation.chars() {
        if c.is_whitespace() {
            gap = true;
            continue;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_';
        if gap && word(c) && ty.chars().next_back().is_some_and(word) {
            ty.push(' ');
        }
        gap = false;
        ty.push(c);
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(crate::let_annotation::spaced(&ty));
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn subscript(tokens: &[Token], open: usize, close: usize) -> bool {
    close > open + 1 && marks(tokens, open + 1, close).is_some_and(|marks| marks.is_empty())
}

pub(crate) fn marks(tokens: &[Token], start: usize, end: usize) -> Option<Vec<usize>> {
    let mut found = Vec::new();
    let mut nesting = 0usize;
    for (index, token) in tokens.iter().enumerate().take(end).skip(start) {
        match token.text.as_str() {
            "(" | "[" | "{" => nesting += 1,
            ")" | "]" | "}" => nesting = nesting.checked_sub(1)?,
            "," | ";" | ".." | "..=" if nesting == 0 => found.push(index),
            _ => {}
        }
    }
    Some(found)
}

pub(crate) fn commas(tokens: &[Token], start: usize, end: usize) -> Option<Vec<usize>> {
    let mut found = Vec::new();
    let mut nesting = 0usize;
    let mut angles = 0usize;
    for (index, token) in tokens.iter().enumerate().take(end).skip(start) {
        match token.text.as_str() {
            "(" | "[" | "{" => nesting += 1,
            ")" | "]" | "}" => nesting = nesting.checked_sub(1)?,
            "<" if index > 0 && tokens[index - 1].text == "::" => angles += 1,
            ">" if angles > 0 => angles -= 1,
            "," if nesting == 0 && angles == 0 => found.push(index),
            _ => {}
        }
    }
    Some(found)
}

pub(crate) fn annotates(doc: &Analysis, offset: usize, ty: &str) -> bool {
    let mut nested = false;
    !ty.starts_with('(')
        || ty.split('[').skip(1).all(|part| {
            let end = part.find(|c| !word(c)).unwrap_or(part.len());
            let name = &part[..end];
            let outer = std::mem::replace(&mut nested, end == 0 && !part.starts_with('('));
            end == 0
                || name == "bool"
                || crate::const_let_methods::typed(name)
                || !outer && flat(doc, 0, offset, name, 8)
        })
}

fn flat(doc: &Analysis, file: usize, offset: usize, name: &str, depth: usize) -> bool {
    let Some(depth) = depth.checked_sub(1) else {
        return false;
    };
    if let Some((file, offset, target)) = doc.alias(file, offset, name) {
        return target == "bool"
            || crate::const_let_methods::typed(target)
            || target.chars().all(word) && flat(doc, file, offset, target, depth);
    }
    let nominal = |class| match name.split_once("::") {
        Some((module, member)) => doc
            .module(file, module)
            .and_then(|target| doc.exported_in(target, member, &[class])),
        None => doc.named(file, offset, name, Some(class)),
    };
    let Some(hit) = nominal(Class::Struct) else {
        return nominal(Class::Enum).is_some();
    };
    doc.indexes[hit.file]
        .iter()
        .filter(|field| field.owner.as_deref() == Some(hit.symbol.name.as_str()))
        .all(|field| match (field.class, field.struct_type.as_deref()) {
            (Class::Field, None) => true,
            (Class::Field, Some(ty)) => {
                let ty = ty.strip_prefix("type ").unwrap_or(ty);
                flat(doc, hit.file, field.selection.start, ty, depth)
            }
            (Class::Array, _) => false,
            _ => true,
        })
}

fn nesting(ty: &str) -> (usize, &str) {
    let mut rest = ty.trim_start();
    loop {
        let bare = rest.trim_start_matches('&').trim_start();
        let bare = ["mut", "secret"]
            .iter()
            .find_map(|word| {
                bare.strip_prefix(word)
                    .filter(|tail| !tail.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
            })
            .map_or(bare, str::trim_start);
        if bare.len() == rest.len() {
            break;
        }
        rest = bare;
    }
    let mut layers = 0;
    while let Some(inner) = rest.strip_prefix('[') {
        layers += 1;
        rest = inner.trim_start();
    }
    let end = rest.find(|c| !word(c)).unwrap_or(rest.len());
    (layers, &rest[..end])
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == ':'
}

impl Analysis {
    fn alias(&self, file: usize, offset: usize, name: &str) -> Option<(usize, usize, &str)> {
        let alias = match name.split_once("::") {
            Some((module, member)) => self
                .module(file, module)
                .and_then(|target| self.exported_in(target, member, &[Class::TypeAlias])),
            None => self.named(file, offset, name, Some(Class::TypeAlias)),
        }?;
        let symbol = alias.symbol;
        let target = self.graph.files[alias.file]
            .text
            .get(symbol.selection.end..symbol.signature.end)
            .and_then(|text| text.trim_start().strip_prefix('='))?;
        Some((alias.file, symbol.selection.start, target.trim()))
    }

    pub(crate) fn expanded(&self, file: usize, offset: usize, ty: &str) -> Option<String> {
        if ty.contains('{') {
            return Some(ty.to_owned());
        }
        self.unfolded(file, offset, ty, &mut 64, false)
    }

    pub(crate) fn localized(&self, offset: usize, ty: &str) -> Option<String> {
        if ty.contains('{') {
            return Some(ty.to_owned());
        }
        self.unfolded(0, offset, ty, &mut 64, true)
    }

    fn unfolded(
        &self,
        file: usize,
        offset: usize,
        ty: &str,
        budget: &mut usize,
        local: bool,
    ) -> Option<String> {
        let mut out = String::new();
        let mut rest = ty;
        while let Some(first) = rest.chars().next() {
            let end = rest.find(|c| !word(c)).unwrap_or(rest.len());
            if end == 0 {
                out.push(first);
                rest = &rest[first.len_utf8()..];
                continue;
            }
            let (name, tail) = rest.split_at(end);
            rest = tail;
            match self.alias(file, offset, name) {
                Some((file, offset, target)) => {
                    *budget = budget.checked_sub(1)?;
                    out.push_str(&self.unfolded(file, offset, target, budget, local)?);
                }
                None if local => out.push_str(&self.spelled(file, name)?),
                None => out.push_str(name),
            }
        }
        Some(out)
    }

    fn layers(&self, file: usize, offset: usize, ty: &str) -> usize {
        let (mut total, name) = nesting(ty);
        let mut name = name.to_owned();
        let (mut file, mut offset) = (file, offset);
        for _ in 0..16 {
            let Some((next, start, target)) = self.alias(file, offset, &name) else {
                break;
            };
            let (layers, inner) = nesting(target);
            total += layers;
            name = inner.to_owned();
            (file, offset) = (next, start);
        }
        total
    }

    fn depth(&self, hit: &Resolved<'_>, before: usize) -> usize {
        let symbol = hit.symbol;
        let offset = symbol.selection.start;
        let annotation = self.graph.files[hit.file]
            .text
            .get(symbol.selection.end..symbol.signature.end)
            .and_then(|text| text.trim_start().strip_prefix(':'));
        if let Some(ty) = annotation {
            return self.layers(hit.file, offset, ty);
        }
        if let Some(ty) = crate::const_receiver::shape(self, hit.file, symbol, before) {
            return self.layers(hit.file, offset, &ty);
        }
        if symbol.class == Class::Array {
            return 1;
        }
        symbol
            .scalar
            .as_deref()
            .map_or(0, |ty| self.layers(hit.file, offset, ty))
    }

    pub(crate) fn fields(
        &self,
        file: usize,
        base: usize,
        offset: usize,
    ) -> Option<impl Iterator<Item = Resolved<'_>>> {
        let (hit, layers) = self.chain(file, base, offset)?;
        if layers > 0 {
            return None;
        }
        self.members(&hit)
    }

    pub(crate) fn chain(
        &self,
        file: usize,
        base: usize,
        offset: usize,
    ) -> Option<(Resolved<'_>, usize)> {
        let tokens = &self.graph.files[file].tokens;
        let path = crate::record_array_symbols::field_path(tokens, base)?;
        let mut names = path.into_iter();
        names.next()?;
        let root = crate::record_array_symbols::field_base(tokens, base)?;
        let before = if file == 0 { root } else { 0 };
        let mut hit = self.qualified(file, root, offset)?;
        let mut layers = self.depth(&hit, before);
        while let Some(name) = names.next() {
            if name == INDEXED {
                layers = layers.checked_sub(1)?;
            } else if layers == 0 {
                hit = self
                    .members(&hit)
                    .and_then(|mut members| members.find(|field| field.symbol.name == name))?;
                layers = self.depth(&hit, before);
            } else if ELEMENT.contains(&name) || name == "flatten" && layers > 1 {
                layers -= 1;
            } else if matches!(name, "chunks" | "windows") {
                layers += 1;
            } else if name == SPLIT {
                names.next().filter(|half| matches!(*half, "0" | "1"))?;
            } else if ENDS.contains(&name) {
                let half = names.next().filter(|half| matches!(*half, "0" | "1"))?;
                if (half == "0") == (name == ENDS[0]) {
                    layers -= 1;
                }
            } else if !WHOLE.contains(&name) && (name != "transpose" || layers < 2) {
                return None;
            }
        }
        Some((hit, layers))
    }
}
