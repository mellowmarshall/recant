use crate::analysis::Analysis;
use crate::const_let_methods::{UNTYPED, typed};
use crate::symbols::{Class, Symbol};
use recant_syntax::lexer::{Kind, Token};

const NOMINAL: [Class; 3] = [Class::Struct, Class::Enum, Class::TypeAlias];

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == ':'
}

pub(crate) fn cast(tokens: &[Token]) -> Option<String> {
    match tokens {
        [word] if matches!(word.text.as_str(), "true" | "false") => Some("bool".into()),
        [value @ .., cast, ty] if cast.matches_terminal("as") => {
            let plain = value
                .iter()
                .all(|t| !crate::const_let_types::PREDICATES.contains(&t.text.as_str()));
            (plain && typed(&ty.text)).then(|| ty.text.clone())
        }
        _ => None,
    }
}

pub(crate) fn scalar(doc: &Analysis, file: usize, symbol: &Symbol, depth: usize) -> Option<String> {
    let depth = depth.checked_sub(1)?;
    if let Some(ty) = symbol.scalar.as_deref().filter(|ty| *ty != "word") {
        return (ty == "bool" || typed(ty)).then(|| ty.to_owned());
    }
    let value = symbol.initializer.as_ref()?;
    let tokens = doc.graph.files[file].tokens.get(value.start..value.end)?;
    if let Some(ty) = cast(tokens) {
        return Some(ty);
    }
    match tokens {
        [number] if matches!(number.kind, Kind::Number(_)) => Some(UNTYPED.into()),
        [.., name] if name.kind == Kind::Identifier && tokens.iter().all(path) => {
            let hit = doc.resolve(file, value.end - 1)?;
            (hit.symbol.class == Class::Const)
                .then(|| scalar(doc, hit.file, hit.symbol, depth))
                .flatten()
        }
        _ => None,
    }
}

fn path(token: &Token) -> bool {
    token.kind == Kind::Identifier || token.text == "::"
}

impl Analysis {
    fn nominal(&self, file: usize, name: &str) -> Option<(usize, &Symbol)> {
        let hit = match name.split_once("::") {
            Some((alias, member)) => self.exported_in(self.module(file, alias)?, member, &NOMINAL),
            None => NOMINAL
                .iter()
                .find_map(|class| self.named(file, 0, name, Some(*class))),
        }?;
        Some((hit.file, hit.symbol))
    }

    fn spelling(&self, home: usize, symbol: &Symbol) -> Option<String> {
        let same = |name: &str| {
            self.nominal(0, name)
                .is_some_and(|(file, found)| file == home && std::ptr::eq(found, symbol))
        };
        if same(&symbol.name) {
            return Some(symbol.name.clone());
        }
        self.graph.files[0]
            .imports
            .iter()
            .filter_map(|import| import.alias.as_deref())
            .map(|alias| format!("{alias}::{}", symbol.name))
            .find(|path| same(path))
    }

    fn respelled(&self, file: usize, ty: &str, strict: bool) -> Option<String> {
        if file == 0 {
            return Some(ty.to_owned());
        }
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
            match self.nominal(file, name) {
                Some((home, symbol)) => {
                    if strict && home != file {
                        return None;
                    }
                    match self.spelling(home, symbol) {
                        Some(path) => out.push_str(&path),
                        None if strict => return None,
                        None => out.push_str(&symbol.name),
                    }
                }
                None if strict
                    && !crate::symbols::scalar(name)
                    && !name.bytes().next().is_some_and(|b| b.is_ascii_digit()) =>
                {
                    return None;
                }
                None => out.push_str(name),
            }
        }
        Some(out)
    }

    pub(crate) fn spelled(&self, file: usize, ty: &str) -> Option<String> {
        self.respelled(file, ty, true)
    }

    pub(crate) fn shown(&self, file: usize, ty: &str) -> String {
        self.respelled(file, ty, false)
            .unwrap_or_else(|| ty.to_owned())
    }
}
