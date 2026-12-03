use recant_syntax::diag::{Code, Diagnostic};
use recant_syntax::edition;
use recant_syntax::engine::{self, Cst, Special, Stream};
use recant_syntax::grammar::{HASH, KW_PROCEDURE, Rule};
use recant_syntax::lexer::{Kind, Token, lex};
use recant_syntax::span::Span;

struct Tokens<'a>(&'a [Token]);

impl Stream for Tokens<'_> {
    fn size(&self) -> usize {
        self.0.len()
    }

    fn terminal(&self, at: usize, text: &str) -> Option<usize> {
        let token = self.0.get(at)?;
        token.matches_terminal(text).then_some(at + 1)
    }

    fn class(&self, at: usize, rule: Rule) -> Option<bool> {
        let kind = self.0.get(at).map(|token| token.kind);
        match rule {
            Rule::Identifier => Some(kind == Some(Kind::Identifier)),
            Rule::Number => Some(matches!(kind, Some(Kind::Number(_) | Kind::WideNumber(_)))),
            Rule::StringLiteral => Some(kind == Some(Kind::String)),
            Rule::CharacterLiteral => Some(matches!(kind, Some(Kind::Character(_)))),
            Rule::ByteStringLiteral => Some(kind == Some(Kind::ByteString)),
            _ => None,
        }
    }

    fn special(&self, _: usize, _: Special) -> Option<usize> {
        None
    }

    fn is_keyword(&self, _: usize, _: usize) -> bool {
        false
    }
}

pub(crate) fn parse(source: &str) -> Result<(Vec<Token>, Cst), Vec<Diagnostic>> {
    let lexed = lex(source);
    let tokens = lexed.tokens;
    edition::check_leading(&tokens).map_err(|d| vec![d])?;
    let header_only = !tokens.iter().any(|token| {
        token.kind == Kind::Terminal && matches!(token.text.as_str(), KW_PROCEDURE | HASH)
    });
    let rule = if header_only {
        Rule::ModuleHeader
    } else {
        Rule::Program
    };
    if lexed.errors.is_empty()
        && let Ok(tree) = engine::run(&Tokens(&tokens), rule, 0)
        && tree.end == tokens.len()
    {
        edition::declared(&tokens, &tree).map_err(|d| vec![d])?;
        return Ok((tokens, tree));
    }
    Err(recant_syntax::parse(source).err().unwrap_or_else(|| {
        vec![error(
            lexed.end,
            "expected a Recant program or module header",
        )]
    }))
}

pub(crate) fn error(at: usize, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        code: Code::Syntax,
        span: Span::point(at),
        message: message.into(),
        expected: Vec::new(),
    }
}
