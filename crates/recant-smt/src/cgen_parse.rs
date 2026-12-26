use crate::cgen_expr::CExpr;
use crate::cgen_lex::{Tok, lex};
use crate::machine::Code;
use crate::sha256;
use std::collections::HashMap;

const PINNED_RUNTIME_SHA256: &str =
    "940e6c27c7ff9e8215d5bd5077bd7fbe11bb7cf4e4ea6dd35b589a807174c447";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CAssignOp {
    Set,
    Add,
    Sub,
    Xor,
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum VarTarget {
    Store(usize),
    Local(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CStmt {
    Nop,
    Block(Vec<CStmt>),
    AliasMem(String),
    DeclScalars {
        mutable: bool,
        ty: crate::cgen_expr::CType,
        decls: Vec<(String, CExpr)>,
    },
    DeclArray {
        name: String,
        init: Vec<CExpr>,
    },
    AssignVar {
        idx: usize,
        op: CAssignOp,
        rhs: CExpr,
    },
    AssignLocal {
        name: String,
        op: CAssignOp,
        rhs: CExpr,
    },
    AssignMem {
        base: Option<String>,
        addr: CExpr,
        rhs: CExpr,
    },
    Put64 {
        idx: usize,
        rhs: CExpr,
    },
    If {
        cond: CExpr,
        then_body: Vec<CStmt>,
        else_body: Vec<CStmt>,
    },
    BreakIf(CExpr),
    Loop(Vec<CStmt>),
    Assert(CExpr),
    Require {
        cond: CExpr,
        code: Code,
    },
    Range {
        target: VarTarget,
        lo: u32,
        hi: u32,
    },
    Stop(Code),
    Call(String),
}

#[derive(Clone, Debug)]
pub(crate) struct CUnit {
    pub(crate) nvars: usize,
    pub(crate) memory: bool,
    pub(crate) msize: u32,
    pub(crate) funcs: HashMap<String, Vec<CStmt>>,
}

pub(crate) fn parse_unit(src: &str) -> Result<CUnit, String> {
    let start = src
        .find("#define RC_NVARS")
        .ok_or_else(|| "missing RC_NVARS definition".to_string())?;
    let preamble = src[..start]
        .strip_suffix('\n')
        .ok_or_else(|| "missing newline after C99 runtime preamble".to_string())?;
    if sha256::hex(preamble.as_bytes()) != PINNED_RUNTIME_SHA256 {
        return Err("C99 runtime preamble does not match pinned verified runtime.c".into());
    }
    let tail = &src[start..];
    let end = tail
        .find("static int rc_usage(")
        .or_else(|| tail.find("\nint main("))
        .unwrap_or(tail.len());
    let (nvars, memory, msize, region) = parse_header_and_body(&tail[..end])?;
    let toks = lex(&region)?;
    let mut parser = Parser { toks, pos: 0 };
    let funcs = parser.parse_funcs()?;
    Ok(CUnit {
        nvars,
        memory,
        msize,
        funcs,
    })
}

fn parse_define_usize(line: &str, prefix: &str) -> Result<usize, String> {
    if line.contains('\\') {
        return Err(format!("line continuation not allowed in `{prefix}`"));
    }
    let rest = line
        .trim()
        .strip_prefix(prefix)
        .ok_or_else(|| format!("expected `{prefix}`, got `{}`", line.trim()))?
        .trim();
    let digits = rest
        .trim_start_matches('(')
        .trim_start_matches("(size_t)")
        .trim_start_matches("size_t)")
        .trim()
        .trim_end_matches(')')
        .trim_end_matches('u');
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("cannot parse `{prefix}` value `{rest}`"));
    }
    if digits.len() > 1 && digits.starts_with('0') {
        if digits.bytes().any(|b| b > b'7') {
            return Err(format!("invalid octal `{prefix}` value `{rest}`"));
        }
        return usize::from_str_radix(digits, 8)
            .map_err(|_| format!("cannot parse octal `{prefix}` value `{rest}`"));
    }
    digits
        .parse::<usize>()
        .map_err(|_| format!("cannot parse `{prefix}` value `{rest}`"))
}

fn parse_header_and_body(s: &str) -> Result<(usize, bool, u32, String), String> {
    let mut lines = s.lines();
    let mut next_nonempty = || lines.by_ref().find(|l| !l.trim().is_empty());
    let l_nvars = next_nonempty().ok_or_else(|| "missing `#define RC_NVARS`".to_string())?;
    let nvars = parse_define_usize(l_nvars, "#define RC_NVARS")?;
    let l_mem = next_nonempty().ok_or_else(|| "missing `#define RC_MEMORY`".to_string())?;
    let mem_val = parse_define_usize(l_mem, "#define RC_MEMORY")?;
    if mem_val > 1 {
        return Err(format!("RC_MEMORY must be 0 or 1, got {mem_val}"));
    }
    let l_msize = next_nonempty().ok_or_else(|| "missing `#define RC_MSIZE`".to_string())?;
    let msize = u32::try_from(parse_define_usize(l_msize, "#define RC_MSIZE")?)
        .map_err(|_| "RC_MSIZE exceeds u32".to_string())?;
    let mut out = String::with_capacity(s.len());
    for line in lines {
        if line.trim_start().starts_with('#') {
            return Err(format!(
                "unsupported C preprocessor directive `{}`",
                line.trim()
            ));
        }
        out.push_str(line);
        out.push('\n');
    }
    Ok((nvars, mem_val != 0, msize, out))
}

pub(crate) struct Parser {
    pub(crate) toks: Vec<Tok>,
    pub(crate) pos: usize,
}

impl Parser {
    pub(crate) fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    pub(crate) fn peek_at(&self, offset: usize) -> Option<&Tok> {
        self.toks.get(self.pos + offset)
    }

    pub(crate) fn peek_is(&self, want: &Tok) -> bool {
        self.peek() == Some(want)
    }

    pub(crate) fn bump(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos)?.clone();
        self.pos += 1;
        Some(t)
    }

    pub(crate) fn eat(&mut self, want: &Tok) -> bool {
        if self.peek_is(want) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    pub(crate) fn expect(&mut self, want: &Tok) -> Result<(), String> {
        match self.bump() {
            Some(ref got) if got == want => Ok(()),
            other => Err(format!("expected {want:?}, got {other:?}")),
        }
    }

    pub(crate) fn expect_ident(&mut self) -> Result<String, String> {
        match self.bump() {
            Some(Tok::Ident(s)) => Ok(s),
            other => Err(format!("expected identifier, got {other:?}")),
        }
    }

    pub(crate) fn expect_kw(&mut self, kw: &str) -> Result<(), String> {
        match self.bump() {
            Some(Tok::Ident(ref s)) if s == kw => Ok(()),
            other => Err(format!("expected `{kw}`, got {other:?}")),
        }
    }

    pub(crate) fn expect_usize(&mut self) -> Result<usize, String> {
        match self.bump() {
            Some(Tok::Num(lit)) => {
                usize::try_from(lit.val).map_err(|_| format!("index {} too large", lit.val))
            }
            other => Err(format!("expected integer literal, got {other:?}")),
        }
    }

    pub(crate) fn peek_cast_type(&self) -> Option<crate::cgen_expr::CType> {
        if self.peek_at(2) != Some(&Tok::RParen) {
            return None;
        }
        match self.peek_at(1) {
            Some(Tok::Ident(s)) => crate::cgen_parse_stmt::parse_ctype(s),
            _ => None,
        }
    }

    fn parse_funcs(&mut self) -> Result<HashMap<String, Vec<CStmt>>, String> {
        let mut funcs = HashMap::new();
        while self.peek().is_some() {
            self.expect_kw("static")?;
            let cls = self.expect_ident()?;
            if cls != "RC_UNUSED" && cls != "RC_INLINE" {
                return Err(format!("unsupported storage attribute `{cls}`"));
            }
            self.expect_kw("void")?;
            let name = self.expect_ident()?;
            self.expect(&Tok::LParen)?;
            self.expect_kw("uint32_t")?;
            self.expect(&Tok::Star)?;
            self.expect_kw("restrict")?;
            self.expect_kw("v")?;
            self.expect(&Tok::RParen)?;
            if self.eat(&Tok::Semi) {
                continue;
            }
            let body = self.parse_block()?;
            if funcs.insert(name.clone(), body).is_some() {
                return Err(format!("duplicate C function definition `{name}`"));
            }
        }
        Ok(funcs)
    }
}
