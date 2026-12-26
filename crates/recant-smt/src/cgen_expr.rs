use crate::cgen_lex::{IntLit, Tok};
use crate::cgen_parse::Parser;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CType {
    Int,
    U32,
    I32,
    U64,
    I64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CUnOp {
    Not,
    BitNot,
    Neg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CBinOp {
    Add,
    Sub,
    Mul,
    Xor,
    And,
    Or,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    LogAnd,
    LogOr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PtrBase {
    Store,
    Local(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CExpr {
    Lit(IntLit),
    Var(usize),
    Mem(Box<CExpr>),
    Local(String),
    Index(String, Box<CExpr>),
    Cast(CType, Box<CExpr>),
    Unary(CUnOp, Box<CExpr>),
    Binary(CBinOp, Box<CExpr>, Box<CExpr>),
    Ternary(Box<CExpr>, Box<CExpr>, Box<CExpr>),
    Helper(String, Vec<CExpr>),
    Get64 { base: PtrBase, offset: usize },
}

impl Parser {
    pub(crate) fn parse_expr(&mut self) -> Result<CExpr, String> {
        self.parse_ternary()
    }

    fn parse_ternary(&mut self) -> Result<CExpr, String> {
        let c = self.parse_log_or()?;
        if self.eat(&Tok::Question) {
            let t = self.parse_expr()?;
            self.expect(&Tok::Colon)?;
            let e = self.parse_ternary()?;
            return Ok(CExpr::Ternary(Box::new(c), Box::new(t), Box::new(e)));
        }
        Ok(c)
    }

    fn parse_log_or(&mut self) -> Result<CExpr, String> {
        let mut lhs = self.parse_log_and()?;
        while self.eat(&Tok::OrOr) {
            let rhs = self.parse_log_and()?;
            lhs = CExpr::Binary(CBinOp::LogOr, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_log_and(&mut self) -> Result<CExpr, String> {
        let mut lhs = self.parse_bitor()?;
        while self.eat(&Tok::AndAnd) {
            let rhs = self.parse_bitor()?;
            lhs = CExpr::Binary(CBinOp::LogAnd, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_bitor(&mut self) -> Result<CExpr, String> {
        let mut lhs = self.parse_bitxor()?;
        while self.eat(&Tok::Pipe) {
            let rhs = self.parse_bitxor()?;
            lhs = CExpr::Binary(CBinOp::Or, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_bitxor(&mut self) -> Result<CExpr, String> {
        let mut lhs = self.parse_bitand()?;
        while self.eat(&Tok::Caret) {
            let rhs = self.parse_bitand()?;
            lhs = CExpr::Binary(CBinOp::Xor, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_bitand(&mut self) -> Result<CExpr, String> {
        let mut lhs = self.parse_eq()?;
        while self.eat(&Tok::Amp) {
            let rhs = self.parse_eq()?;
            lhs = CExpr::Binary(CBinOp::And, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_eq(&mut self) -> Result<CExpr, String> {
        let mut lhs = self.parse_rel()?;
        loop {
            let op = if self.eat(&Tok::EqEq) {
                CBinOp::Eq
            } else if self.eat(&Tok::BangEq) {
                CBinOp::Ne
            } else {
                break;
            };
            let rhs = self.parse_rel()?;
            lhs = CExpr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_rel(&mut self) -> Result<CExpr, String> {
        let mut lhs = self.parse_shift()?;
        loop {
            let op = if self.eat(&Tok::Lt) {
                CBinOp::Lt
            } else if self.eat(&Tok::Le) {
                CBinOp::Le
            } else if self.eat(&Tok::Gt) {
                CBinOp::Gt
            } else if self.eat(&Tok::Ge) {
                CBinOp::Ge
            } else {
                break;
            };
            let rhs = self.parse_shift()?;
            lhs = CExpr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_shift(&mut self) -> Result<CExpr, String> {
        let mut lhs = self.parse_add()?;
        loop {
            let op = if self.eat(&Tok::Shl) {
                CBinOp::Shl
            } else if self.eat(&Tok::Shr) {
                CBinOp::Shr
            } else {
                break;
            };
            let rhs = self.parse_add()?;
            lhs = CExpr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<CExpr, String> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = if self.eat(&Tok::Plus) {
                CBinOp::Add
            } else if self.eat(&Tok::Minus) {
                CBinOp::Sub
            } else {
                break;
            };
            let rhs = self.parse_mul()?;
            lhs = CExpr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<CExpr, String> {
        let mut lhs = self.parse_unary()?;
        while self.eat(&Tok::Star) {
            let rhs = self.parse_unary()?;
            lhs = CExpr::Binary(CBinOp::Mul, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<CExpr, String> {
        if self.eat(&Tok::Bang) {
            return Ok(CExpr::Unary(CUnOp::Not, Box::new(self.parse_unary()?)));
        }
        if self.eat(&Tok::Tilde) {
            return Ok(CExpr::Unary(CUnOp::BitNot, Box::new(self.parse_unary()?)));
        }
        if self.eat(&Tok::Minus) {
            return Ok(CExpr::Unary(CUnOp::Neg, Box::new(self.parse_unary()?)));
        }
        if self.peek_is(&Tok::LParen)
            && let Some(ty) = self.peek_cast_type()
        {
            self.bump();
            self.bump();
            self.expect(&Tok::RParen)?;
            let inner = self.parse_unary()?;
            return Ok(CExpr::Cast(ty, Box::new(inner)));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<CExpr, String> {
        match self.bump() {
            Some(Tok::Num(lit)) => Ok(CExpr::Lit(lit)),
            Some(Tok::LParen) => {
                let e = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                Ok(e)
            }
            Some(Tok::Ident(name)) => self.parse_ident_expr(name),
            other => Err(format!("unsupported expression token {other:?}")),
        }
    }

    fn parse_ident_expr(&mut self, name: String) -> Result<CExpr, String> {
        if name == "v" && self.eat(&Tok::LBracket) {
            let idx = self.expect_usize()?;
            self.expect(&Tok::RBracket)?;
            return Ok(CExpr::Var(idx));
        }
        if name == "rc_m" && self.eat(&Tok::LBracket) {
            let addr = self.parse_expr()?;
            self.expect(&Tok::RBracket)?;
            return Ok(CExpr::Mem(Box::new(addr)));
        }
        if name == "rc_get64" && self.eat(&Tok::LParen) {
            let (base, offset) = self.parse_ptr_offset()?;
            self.expect(&Tok::RParen)?;
            return Ok(CExpr::Get64 { base, offset });
        }
        if self.eat(&Tok::LParen) {
            let mut args = Vec::new();
            if !self.peek_is(&Tok::RParen) {
                loop {
                    args.push(self.parse_expr()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
            }
            self.expect(&Tok::RParen)?;
            return Ok(CExpr::Helper(name, args));
        }
        if self.eat(&Tok::LBracket) {
            let idx = self.parse_expr()?;
            self.expect(&Tok::RBracket)?;
            return Ok(CExpr::Index(name, Box::new(idx)));
        }
        Ok(CExpr::Local(name))
    }

    pub(crate) fn parse_ptr_offset(&mut self) -> Result<(PtrBase, usize), String> {
        let base = match self.bump() {
            Some(Tok::Ident(s)) if s == "v" => PtrBase::Store,
            Some(Tok::Ident(s)) => PtrBase::Local(s),
            other => return Err(format!("unsupported pointer base {other:?}")),
        };
        let offset = if self.eat(&Tok::Plus) {
            self.expect_usize()?
        } else {
            0
        };
        Ok((base, offset))
    }
}
