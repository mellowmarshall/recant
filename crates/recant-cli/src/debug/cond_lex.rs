#[derive(Clone, Copy)]
pub(super) enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy)]
pub(super) enum Tok<'a> {
    Open,
    Close,
    Not,
    And,
    Or,
    Cmp(&'static str, Op),
    Atom(&'a str),
}

const SYMBOLS: [(&str, Tok<'static>); 11] = [
    ("==", Tok::Cmp("==", Op::Eq)),
    ("!=", Tok::Cmp("!=", Op::Ne)),
    ("<=", Tok::Cmp("<=", Op::Le)),
    (">=", Tok::Cmp(">=", Op::Ge)),
    ("&&", Tok::And),
    ("||", Tok::Or),
    ("<", Tok::Cmp("<", Op::Lt)),
    (">", Tok::Cmp(">", Op::Gt)),
    ("!", Tok::Not),
    ("(", Tok::Open),
    (")", Tok::Close),
];

const ATOM_MARKS: &str = "_.[]:";

impl Tok<'_> {
    pub fn text(&self) -> &str {
        match self {
            Tok::Open => "(",
            Tok::Close => ")",
            Tok::Not => "!",
            Tok::And => "&&",
            Tok::Or => "||",
            Tok::Cmp(sym, _) => sym,
            Tok::Atom(a) => a,
        }
    }
}

pub(super) fn tokens(text: &str) -> Result<Vec<Tok<'_>>, String> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    while let Some(first) = rest.chars().next() {
        let len = match SYMBOLS.iter().find(|(sym, _)| rest.starts_with(sym)) {
            Some((sym, tok)) => {
                out.push(*tok);
                sym.len()
            }
            None => {
                let sign = usize::from(first == '-');
                let body = &rest[sign..];
                let len = body
                    .find(|c: char| !(c.is_alphanumeric() || ATOM_MARKS.contains(c)))
                    .unwrap_or(body.len());
                if len == 0 {
                    return Err(match first {
                        '=' => "`=` is not an operator: use `==`".into(),
                        '&' => "`&` is not an operator: use `&&`".into(),
                        '|' => "`|` is not an operator: use `||`".into(),
                        c => format!("unexpected `{c}`"),
                    });
                }
                out.push(Tok::Atom(&rest[..sign + len]));
                sign + len
            }
        };
        rest = rest[len..].trim_start();
    }
    Ok(out)
}
