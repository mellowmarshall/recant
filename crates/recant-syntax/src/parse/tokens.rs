use crate::edition;
use crate::engine::{Special, Stream};
use crate::grammar::Rule;
use crate::lexer::{Kind, Token};

pub(crate) struct Tokens<'a> {
    pub(crate) toks: &'a [Token],
    pub(crate) source: Option<&'a str>,
}

impl Stream for Tokens<'_> {
    fn size(&self) -> usize {
        self.toks.len()
    }

    fn terminal(&self, i: usize, t: &str) -> Option<usize> {
        let k = self.toks.get(i)?;
        k.matches_terminal(t).then_some(i + 1)
    }

    fn class(&self, i: usize, r: Rule) -> Option<bool> {
        let want = |k: &Kind| match r {
            Rule::Identifier => Some(matches!(k, Kind::Identifier | Kind::Error)),
            Rule::Number => Some(matches!(
                k,
                Kind::Number(_) | Kind::WideNumber(_) | Kind::Error
            )),
            Rule::StringLiteral => Some(matches!(k, Kind::String | Kind::Error)),
            Rule::CharacterLiteral => Some(matches!(k, Kind::Character(_) | Kind::Error)),
            Rule::ByteStringLiteral => Some(matches!(k, Kind::ByteString | Kind::Error)),
            _ => None,
        };
        match self.toks.get(i) {
            Some(t) => want(&t.kind),
            None => want(&Kind::Terminal).map(|_| false),
        }
    }

    fn special(&self, i: usize, special: Special) -> Option<usize> {
        if special == Special::ModernEdition {
            return edition::is_modern(self.toks).then_some(i);
        }
        if special == Special::SpatialEdition {
            return edition::is_spatial(self.toks).then_some(i);
        }
        let src = self.source?;
        if special != Special::LineBoundary {
            return None;
        }
        let start = i
            .checked_sub(1)
            .and_then(|prev| self.toks.get(prev))
            .map_or(0, |tok| tok.span.end);
        let end = self.toks.get(i).map(|tok| tok.span.start);
        end.is_none_or(|end| {
            src.get(start..end)
                .is_some_and(|gap| gap.contains(['\r', '\n']))
        })
        .then_some(i)
    }

    fn is_keyword(&self, _: usize, _: usize) -> bool {
        false
    }

    fn is_error(&self, i: usize) -> bool {
        self.toks.get(i).is_some_and(|t| t.kind == Kind::Error)
    }
}
