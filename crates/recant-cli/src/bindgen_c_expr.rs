use recant_ast::ast::Spelled;
use recant_mir::ir::{BinOp, Expr, ShiftOp};
use std::fmt::Write as _;

pub(super) fn expr(out: &mut String, e: &Expr) -> String {
    CExpr { out, next: 0 }.word(e)
}

struct CExpr<'a> {
    out: &'a mut String,
    next: u32,
}

impl CExpr<'_> {
    fn word(&mut self, e: &Expr) -> String {
        match e {
            Expr::Lit(v) => format!("UINT32_C({v})"),
            Expr::Val(v) => format!("v[{}]", v.0),
            Expr::Not(a) => format!("((uint32_t)({} == 0))", self.word(a)),
            Expr::Wide(..) => unreachable!("host bindings refuse 64-bit lane operations"),
            Expr::Shift(op, a, n) => {
                let a = self.word(a);
                if *n >= 32 {
                    "UINT32_C(0)".into()
                } else {
                    let op = if *op == ShiftOp::Left { "<<" } else { ">>" };
                    format!("((uint32_t)({a} {op} {n}))")
                }
            }
            Expr::Bin(op, a, b) => {
                let a = self.word(a);
                let b = self.word(b);
                if op.is_partial() || op.is_shift() {
                    self.extended(*op, a, b)
                } else if *op == BinOp::Mul {
                    format!("((uint32_t)((uint64_t)({a}) * (uint64_t)({b})))")
                } else {
                    format!("((uint32_t)({a} {} {b}))", op.spelling())
                }
            }
        }
    }

    fn extended(&mut self, op: BinOp, a: String, b: String) -> String {
        let t = format!("ex_{}", self.next);
        self.next += 1;
        let (x, y) = (format!("{t}_a"), format!("{t}_b"));
        let _ = writeln!(self.out, "uint32_t {x} = {a}, {y} = {b};");
        let value = match op {
            BinOp::Shl | BinOp::Shr => format!("{y} < 32 ? {x} {} {y} : 0", op.spelling()),
            BinOp::Sar => {
                let _ = writeln!(self.out, "{y} = {y} < 31 ? {y} : 31;");
                format!("(({x} ^ UINT32_C(0x80000000)) >> {y}) - (UINT32_C(0x80000000) >> {y})")
            }
            BinOp::Div | BinOp::Rem | BinOp::SDiv | BinOp::SRem => {
                let signed = matches!(op, BinOp::SDiv | BinOp::SRem);
                let overflow = if signed {
                    format!(" || ({x} == UINT32_C(0x80000000) && {y} == UINT32_MAX)")
                } else {
                    String::new()
                };
                let _ = writeln!(self.out, "if ({y} == 0{overflow}) return 1;");
                let operand = |r: &str| {
                    if signed {
                        format!("((int64_t){r} - ((int64_t)({r} >> 31) << 32))")
                    } else {
                        r.to_string()
                    }
                };
                let symbol = &op.spelling()[..1];
                format!("{} {symbol} {}", operand(&x), operand(&y))
            }
            _ => unreachable!(),
        };
        let _ = writeln!(self.out, "uint32_t {t} = (uint32_t)({value}); (void){t};");
        t
    }
}
