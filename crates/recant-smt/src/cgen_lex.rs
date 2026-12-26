#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IntLit {
    pub(crate) val: u64,
    pub(crate) unsigned: bool,
    pub(crate) long: u8,
    pub(crate) hex_or_oct: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tok {
    Ident(String),
    Num(IntLit),
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Semi,
    Comma,
    Question,
    Colon,
    Plus,
    Minus,
    Star,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Bang,
    Eq,
    PlusEq,
    MinusEq,
    XorEq,
    AndEq,
    OrEq,
    EqEq,
    BangEq,
    Lt,
    Le,
    Gt,
    Ge,
    Shl,
    Shr,
    AndAnd,
    OrOr,
}

fn lex_number(s: &str, b: &[u8], i: &mut usize) -> Result<IntLit, String> {
    let n = b.len();
    let start = *i;
    let hex = b[*i] == b'0' && *i + 1 < n && matches!(b[*i + 1], b'x' | b'X');
    let oct = !hex && b[*i] == b'0' && *i + 1 < n && b[*i + 1].is_ascii_digit();
    if hex {
        *i += 2;
        let digits_start = *i;
        while *i < n && b[*i].is_ascii_hexdigit() {
            *i += 1;
        }
        if *i == digits_start {
            return Err("hexadecimal integer literal has no digits".into());
        }
    } else {
        while *i < n && b[*i].is_ascii_digit() {
            *i += 1;
        }
    }
    let num_end = *i;
    let suf_start = *i;
    while *i < n && (b[*i].is_ascii_alphanumeric() || b[*i] == b'_') {
        *i += 1;
    }
    let (unsigned, long) = parse_suffix(&s[suf_start..*i])?;
    let raw = &s[start..num_end];
    let val = if hex {
        u64::from_str_radix(&raw[2..], 16)
    } else if oct {
        if raw.bytes().any(|d| d > b'7') {
            return Err(format!("invalid octal integer literal `{raw}`"));
        }
        u64::from_str_radix(raw, 8)
    } else {
        raw.parse::<u64>()
    }
    .map_err(|_| format!("invalid integer literal `{raw}`"))?;
    Ok(IntLit {
        val,
        unsigned,
        long,
        hex_or_oct: hex || oct,
    })
}

fn parse_suffix(suf: &str) -> Result<(bool, u8), String> {
    match suf {
        "" => Ok((false, 0)),
        "u" | "U" => Ok((true, 0)),
        "l" | "L" => Ok((false, 1)),
        "ll" | "LL" => Ok((false, 2)),
        "ul" | "uL" | "Ul" | "UL" | "lu" | "lU" | "Lu" | "LU" => Ok((true, 1)),
        "ull" | "uLL" | "Ull" | "ULL" | "llu" | "llU" | "LLu" | "LLU" => Ok((true, 2)),
        other => Err(format!("unsupported C integer literal suffix `{other}`")),
    }
}

pub(crate) fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let b = s.as_bytes();
    let (mut i, n) = (0usize, b.len());
    let mut out = Vec::new();
    while i < n {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < n && b[i + 1] == b'/' {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && i + 1 < n && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < n && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            if i + 1 >= n {
                return Err("unterminated C block comment".into());
            }
            i += 2;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(Tok::Ident(s[start..i].to_string()));
            continue;
        }
        if c.is_ascii_digit() {
            out.push(Tok::Num(lex_number(s, b, &mut i)?));
            continue;
        }
        let two = (i + 1 < n).then(|| (c, b[i + 1]));
        if let Some(tok) = match two {
            Some((b'+', b'=')) => Some(Tok::PlusEq),
            Some((b'-', b'=')) => Some(Tok::MinusEq),
            Some((b'^', b'=')) => Some(Tok::XorEq),
            Some((b'&', b'=')) => Some(Tok::AndEq),
            Some((b'|', b'=')) => Some(Tok::OrEq),
            Some((b'=', b'=')) => Some(Tok::EqEq),
            Some((b'!', b'=')) => Some(Tok::BangEq),
            Some((b'<', b'=')) => Some(Tok::Le),
            Some((b'>', b'=')) => Some(Tok::Ge),
            Some((b'<', b'<')) => Some(Tok::Shl),
            Some((b'>', b'>')) => Some(Tok::Shr),
            Some((b'&', b'&')) => Some(Tok::AndAnd),
            Some((b'|', b'|')) => Some(Tok::OrOr),
            _ => None,
        } {
            out.push(tok);
            i += 2;
            continue;
        }
        let tok = match c {
            b'(' => Tok::LParen,
            b')' => Tok::RParen,
            b'{' => Tok::LBrace,
            b'}' => Tok::RBrace,
            b'[' => Tok::LBracket,
            b']' => Tok::RBracket,
            b';' => Tok::Semi,
            b',' => Tok::Comma,
            b'?' => Tok::Question,
            b':' => Tok::Colon,
            b'+' => Tok::Plus,
            b'-' => Tok::Minus,
            b'*' => Tok::Star,
            b'&' => Tok::Amp,
            b'|' => Tok::Pipe,
            b'^' => Tok::Caret,
            b'~' => Tok::Tilde,
            b'!' => Tok::Bang,
            b'=' => Tok::Eq,
            b'<' => Tok::Lt,
            b'>' => Tok::Gt,
            _ => return Err(format!("unsupported C character `{}`", c as char)),
        };
        out.push(tok);
        i += 1;
    }
    Ok(out)
}
