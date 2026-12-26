use crate::cgen_expr::{CType, PtrBase};
use crate::cgen_lex::Tok;
use crate::cgen_parse::{CAssignOp, CStmt, Parser, VarTarget};
use crate::machine::Code;

impl Parser {
    pub(crate) fn parse_block(&mut self) -> Result<Vec<CStmt>, String> {
        self.expect(&Tok::LBrace)?;
        let mut out = Vec::new();
        while !self.peek_is(&Tok::RBrace) {
            out.push(self.parse_stmt()?);
        }
        self.expect(&Tok::RBrace)?;
        Ok(out)
    }

    fn parse_stmt(&mut self) -> Result<CStmt, String> {
        if self.peek_is(&Tok::LBrace) {
            return Ok(CStmt::Block(self.parse_block()?));
        }
        if self.peek_is(&Tok::LParen)
            && self.peek_at(1) == Some(&Tok::Ident("void".into()))
            && self.peek_at(2) == Some(&Tok::RParen)
            && self.peek_at(3) == Some(&Tok::Ident("v".into()))
            && self.peek_at(4) == Some(&Tok::Semi)
        {
            self.pos += 5;
            return Ok(CStmt::Nop);
        }
        let Tok::Ident(head) = self
            .peek()
            .cloned()
            .ok_or_else(|| "unexpected end of C function".to_string())?
        else {
            return Err(format!(
                "unsupported statement starting at {:?}",
                self.peek()
            ));
        };
        match head.as_str() {
            "const" => self.parse_decl(false),
            s if parse_ctype(s).is_some() => self.parse_decl(true),
            "if" => self.parse_if(),
            "for" => self.parse_for(),
            "RC_ASSERT" => {
                self.bump();
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                self.expect(&Tok::Semi)?;
                Ok(CStmt::Assert(cond))
            }
            "RC_REQUIRE" => {
                self.bump();
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::Comma)?;
                let code = parse_stop_code(&self.expect_ident()?)?;
                self.expect(&Tok::RParen)?;
                self.expect(&Tok::Semi)?;
                Ok(CStmt::Require { cond, code })
            }
            "RC_RANGE" => self.parse_range(),
            "rc_stop" => {
                self.bump();
                self.expect(&Tok::LParen)?;
                let code = parse_stop_code(&self.expect_ident()?)?;
                self.expect(&Tok::RParen)?;
                self.expect(&Tok::Semi)?;
                Ok(CStmt::Stop(code))
            }
            "rc_put64" => {
                self.bump();
                self.expect(&Tok::LParen)?;
                let (base, idx) = self.parse_ptr_offset()?;
                if base != PtrBase::Store {
                    return Err("rc_put64 target must be store `v + idx`".into());
                }
                self.expect(&Tok::Comma)?;
                let rhs = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                self.expect(&Tok::Semi)?;
                Ok(CStmt::Put64 { idx, rhs })
            }
            "v" => self.parse_var_assign(),
            "rc_m" => self.parse_mem_assign(None),
            s if s.starts_with("rc_p") || s.starts_with("rc_main_") => {
                let callee = self.expect_ident()?;
                self.expect(&Tok::LParen)?;
                self.expect_kw("v")?;
                self.expect(&Tok::RParen)?;
                self.expect(&Tok::Semi)?;
                Ok(CStmt::Call(callee))
            }
            _ => self.parse_ident_stmt(),
        }
    }

    fn expect_range_u32(&mut self) -> Result<u32, String> {
        match self.bump() {
            Some(Tok::Num(lit)) => {
                if lit.long == 1 {
                    return Err(
                        "platform-dependent C long literal suffix is outside the modeled fragment"
                            .into(),
                    );
                }
                u32::try_from(lit.val).map_err(|_| format!("RC_RANGE bound {} > u32", lit.val))
            }
            other => Err(format!("expected integer literal, got {other:?}")),
        }
    }

    fn parse_range(&mut self) -> Result<CStmt, String> {
        self.bump();
        self.expect(&Tok::LParen)?;
        let target = match self.expect_ident()? {
            ref s if s == "v" => {
                self.expect(&Tok::LBracket)?;
                let idx = self.expect_usize()?;
                self.expect(&Tok::RBracket)?;
                VarTarget::Store(idx)
            }
            name => VarTarget::Local(name),
        };
        self.expect(&Tok::Comma)?;
        let lo = self.expect_range_u32()?;
        self.expect(&Tok::Comma)?;
        let hi = self.expect_range_u32()?;
        self.expect(&Tok::RParen)?;
        self.expect(&Tok::Semi)?;
        Ok(CStmt::Range { target, lo, hi })
    }

    fn parse_decl(&mut self, mutable: bool) -> Result<CStmt, String> {
        if !mutable {
            self.expect_kw("const")?;
        }
        let ty_name = self.expect_ident()?;
        let ty = parse_ctype(&ty_name)
            .ok_or_else(|| format!("unsupported C declaration type `{ty_name}`"))?;
        if mutable && ty == CType::U32 && self.eat(&Tok::Star) {
            self.expect_kw("restrict")?;
            let alias = self.expect_ident()?;
            self.expect(&Tok::Eq)?;
            self.expect_kw("rc_m")?;
            self.expect(&Tok::Semi)?;
            return Ok(CStmt::AliasMem(alias));
        }
        let name = self.expect_ident()?;
        if !mutable && self.eat(&Tok::LBracket) {
            if ty != CType::U32 {
                return Err(format!("unsupported array element type `{ty_name}`"));
            }
            let len = self.expect_usize()?;
            self.expect(&Tok::RBracket)?;
            self.expect(&Tok::Eq)?;
            self.expect(&Tok::LBrace)?;
            let mut init = Vec::with_capacity(len);
            if !self.peek_is(&Tok::RBrace) {
                loop {
                    init.push(self.parse_expr()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
            }
            self.expect(&Tok::RBrace)?;
            self.expect(&Tok::Semi)?;
            if init.len() != len {
                return Err(format!(
                    "array `{name}` length {len} does not match {} initializers",
                    init.len()
                ));
            }
            return Ok(CStmt::DeclArray { name, init });
        }
        self.expect(&Tok::Eq)?;
        let mut decls = vec![(name, self.parse_expr()?)];
        while self.eat(&Tok::Comma) {
            let next_name = self.expect_ident()?;
            self.expect(&Tok::Eq)?;
            let next_init = self.parse_expr()?;
            decls.push((next_name, next_init));
        }
        self.expect(&Tok::Semi)?;
        Ok(CStmt::DeclScalars { mutable, ty, decls })
    }

    fn parse_assign_op(&mut self) -> Result<CAssignOp, String> {
        match self.bump() {
            Some(Tok::Eq) => Ok(CAssignOp::Set),
            Some(Tok::PlusEq) => Ok(CAssignOp::Add),
            Some(Tok::MinusEq) => Ok(CAssignOp::Sub),
            Some(Tok::XorEq) => Ok(CAssignOp::Xor),
            Some(Tok::AndEq) => Ok(CAssignOp::And),
            Some(Tok::OrEq) => Ok(CAssignOp::Or),
            other => Err(format!("unsupported assignment operator {other:?}")),
        }
    }

    fn parse_var_assign(&mut self) -> Result<CStmt, String> {
        self.expect_kw("v")?;
        self.expect(&Tok::LBracket)?;
        let idx = self.expect_usize()?;
        self.expect(&Tok::RBracket)?;
        let op = self.parse_assign_op()?;
        let rhs = self.parse_expr()?;
        self.expect(&Tok::Semi)?;
        Ok(CStmt::AssignVar { idx, op, rhs })
    }

    fn parse_mem_assign(&mut self, base: Option<String>) -> Result<CStmt, String> {
        if base.is_none() {
            self.expect_kw("rc_m")?;
        }
        self.expect(&Tok::LBracket)?;
        let addr = self.parse_expr()?;
        self.expect(&Tok::RBracket)?;
        self.expect(&Tok::Eq)?;
        let rhs = self.parse_expr()?;
        self.expect(&Tok::Semi)?;
        Ok(CStmt::AssignMem { base, addr, rhs })
    }

    fn parse_ident_stmt(&mut self) -> Result<CStmt, String> {
        let name = self.expect_ident()?;
        if self.peek_is(&Tok::LBracket) {
            return self.parse_mem_assign(Some(name));
        }
        if matches!(
            self.peek(),
            Some(Tok::Eq | Tok::PlusEq | Tok::MinusEq | Tok::XorEq | Tok::AndEq | Tok::OrEq)
        ) {
            let op = self.parse_assign_op()?;
            let rhs = self.parse_expr()?;
            self.expect(&Tok::Semi)?;
            return Ok(CStmt::AssignLocal { name, op, rhs });
        }
        Err(format!("unsupported C statement `{name}`"))
    }

    fn parse_if(&mut self) -> Result<CStmt, String> {
        self.expect_kw("if")?;
        self.expect(&Tok::LParen)?;
        let cond = self.parse_expr()?;
        self.expect(&Tok::RParen)?;
        if self.peek() == Some(&Tok::Ident("break".into())) {
            self.bump();
            self.expect(&Tok::Semi)?;
            return Ok(CStmt::BreakIf(cond));
        }
        let then_body = self.parse_block()?;
        let else_body = if self.peek() == Some(&Tok::Ident("else".into())) {
            self.bump();
            self.parse_block()?
        } else {
            Vec::new()
        };
        Ok(CStmt::If {
            cond,
            then_body,
            else_body,
        })
    }

    fn parse_for(&mut self) -> Result<CStmt, String> {
        self.expect_kw("for")?;
        self.expect(&Tok::LParen)?;
        self.expect(&Tok::Semi)?;
        self.expect(&Tok::Semi)?;
        self.expect(&Tok::RParen)?;
        let body = self.parse_block()?;
        Ok(CStmt::Loop(body))
    }
}

pub(crate) fn parse_ctype(s: &str) -> Option<CType> {
    match s {
        "int" => Some(CType::Int),
        "uint32_t" => Some(CType::U32),
        "int32_t" => Some(CType::I32),
        "uint64_t" => Some(CType::U64),
        "int64_t" => Some(CType::I64),
        _ => None,
    }
}

fn parse_stop_code(s: &str) -> Result<Code, String> {
    match s {
        "RC_SASSERT" => Ok(Code::Assert),
        "RC_SMEM" => Ok(Code::Mem),
        "RC_SPARKED" => Ok(Code::Parked),
        "RC_SNULL" => Ok(Code::Null),
        "RC_SHORIZON" => Ok(Code::Horizon),
        other => Err(format!("unsupported stop code `{other}`")),
    }
}
