//! A reader for the ISO 14977 EBNF subset spec/lang/grammar.ebnf uses (its
//! header defines the subset): productions `name = body ;` with `,`, `|`,
//! `[ ]`, `{ }`, `( )`, `-`, quoted terminals, `? ... ?` special sequences
//! and `(* ... *)` comments, which may nest.

/// One EBNF expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    /// `a , b , ...`
    Seq(Vec<Expr>),
    /// `a | b | ...`
    Alt(Vec<Expr>),
    /// `[ a ]`
    Opt(Box<Expr>),
    /// `{ a }`
    Rep(Box<Expr>),
    /// a quoted terminal
    Term(String),
    /// a production name
    Ref(String),
    /// `a - b`
    Except(Box<Expr>, Box<Expr>),
    /// the text of `? ... ?`, trimmed
    Special(String),
}

/// One production.
#[derive(Debug, Clone)]
pub struct Production {
    /// Its name, with inner white space folded to one space.
    pub name: String,
    /// Its body.
    pub body: Expr,
    /// The line it starts on (1-based).
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Name(String),
    Term(String),
    Special(String),
    Sym(char),
}

/// Read every production of `src`, or say where the text leaves the subset.
pub fn parse(src: &str) -> Result<Vec<Production>, String> {
    let toks = lex(src)?;
    let mut p = Reader { toks, i: 0 };
    let mut out = Vec::new();
    while p.i < p.toks.len() {
        let line = p.line();
        let name = match p.next() {
            Some(Tok::Name(n)) => n,
            other => {
                return Err(format!(
                    "line {line}: expected a production name, found {other:?}"
                ));
            }
        };
        p.sym('=')?;
        let body = p.alt()?;
        p.sym(';')?;
        out.push(Production { name, body, line });
    }
    Ok(out)
}

fn lex(src: &str) -> Result<Vec<(Tok, usize)>, String> {
    let c: Vec<char> = src.chars().collect();
    let (mut i, mut line, mut out) = (0, 1, Vec::new());
    while i < c.len() {
        let ch = c[i];
        if ch == '\n' {
            line += 1;
            i += 1;
        } else if ch.is_whitespace() {
            i += 1;
        } else if ch == '(' && c.get(i + 1) == Some(&'*') {
            let (start, mut depth) = (line, 0usize);
            loop {
                match (c.get(i), c.get(i + 1)) {
                    (Some('('), Some('*')) => (depth, i) = (depth + 1, i + 2),
                    (Some('*'), Some(')')) => {
                        (depth, i) = (depth - 1, i + 2);
                        if depth == 0 {
                            break;
                        }
                    }
                    (Some(ch), _) => {
                        line += usize::from(*ch == '\n');
                        i += 1;
                    }
                    (None, _) => return Err(format!("line {start}: unclosed comment")),
                }
            }
        } else if ch == '"' || ch == '\'' || ch == '?' {
            let close = c[i + 1..].iter().position(|&x| x == ch || x == '\n');
            let Some(n) = close.filter(|&n| c[i + 1 + n] == ch) else {
                return Err(format!("line {line}: unclosed {ch}"));
            };
            let text: String = c[i + 1..i + 1 + n].iter().collect();
            let tok = if ch == '?' {
                Tok::Special(text.trim().to_string())
            } else if text.is_empty() {
                return Err(format!("line {line}: empty terminal"));
            } else {
                Tok::Term(text)
            };
            out.push((tok, line));
            i += n + 2;
        } else if ch.is_ascii_alphabetic() {
            let mut words = Vec::new();
            while i < c.len() && c[i].is_ascii_alphabetic() {
                let start = i;
                while i < c.len() && (c[i].is_ascii_alphanumeric()) {
                    i += 1;
                }
                words.push(c[start..i].iter().collect::<String>());
                let mut j = i;
                while j < c.len() && c[j] == ' ' {
                    j += 1;
                }
                if j > i && j < c.len() && c[j].is_ascii_alphabetic() {
                    i = j;
                }
            }
            out.push((Tok::Name(words.join(" ")), line));
        } else if "=;|,-[]{}()".contains(ch) {
            out.push((Tok::Sym(ch), line));
            i += 1;
        } else {
            return Err(format!("line {line}: unexpected character {ch:?}"));
        }
    }
    Ok(out)
}

struct Reader {
    toks: Vec<(Tok, usize)>,
    i: usize,
}

impl Reader {
    fn line(&self) -> usize {
        self.toks
            .get(self.i)
            .or(self.toks.last())
            .map_or(0, |t| t.1)
    }

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|t| &t.0)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.i).map(|t| t.0.clone());
        self.i += 1;
        t
    }

    fn sym(&mut self, s: char) -> Result<(), String> {
        let line = self.line();
        match self.next() {
            Some(Tok::Sym(c)) if c == s => Ok(()),
            other => Err(format!("line {line}: expected {s:?}, found {other:?}")),
        }
    }

    fn eat(&mut self, s: char) -> bool {
        let hit = self.peek() == Some(&Tok::Sym(s));
        self.i += usize::from(hit);
        hit
    }

    fn alt(&mut self) -> Result<Expr, String> {
        let mut alts = vec![self.seq()?];
        while self.eat('|') {
            alts.push(self.seq()?);
        }
        Ok(if alts.len() == 1 {
            alts.remove(0)
        } else {
            Expr::Alt(alts)
        })
    }

    fn seq(&mut self) -> Result<Expr, String> {
        let mut parts = vec![self.except()?];
        while self.eat(',') {
            parts.push(self.except()?);
        }
        Ok(if parts.len() == 1 {
            parts.remove(0)
        } else {
            Expr::Seq(parts)
        })
    }

    fn except(&mut self) -> Result<Expr, String> {
        let a = self.primary()?;
        if self.eat('-') {
            let b = self.primary()?;
            return Ok(Expr::Except(Box::new(a), Box::new(b)));
        }
        Ok(a)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let line = self.line();
        let group = |p: &mut Self, close: char| -> Result<Expr, String> {
            let e = p.alt()?;
            p.sym(close)?;
            Ok(e)
        };
        match self.next() {
            Some(Tok::Name(n)) => Ok(Expr::Ref(n)),
            Some(Tok::Term(t)) => Ok(Expr::Term(t)),
            Some(Tok::Special(s)) => Ok(Expr::Special(s)),
            Some(Tok::Sym('[')) => Ok(Expr::Opt(Box::new(group(self, ']')?))),
            Some(Tok::Sym('{')) => Ok(Expr::Rep(Box::new(group(self, '}')?))),
            Some(Tok::Sym('(')) => group(self, ')'),
            other => Err(format!(
                "line {line}: expected a name, a terminal or a group, found {other:?}"
            )),
        }
    }
}
