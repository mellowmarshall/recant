use super::js::annotation;
use recant_ast::ast::Spelled;
use recant_mir::ir::{BinOp, Expr, ShiftOp};
use std::fmt::Write as _;

pub(super) fn expr(out: &mut String, e: &Expr) -> String {
    JsExpr { out, next: 0 }.word(e)
}

struct JsExpr<'a> {
    out: &'a mut String,
    next: u32,
}

impl JsExpr<'_> {
    fn word(&mut self, e: &Expr) -> String {
        match e {
            Expr::Lit(v) => v.to_string(),
            Expr::Val(v) => format!("v[{}]", v.0),
            Expr::Not(a) => format!("Number({} === 0)", self.word(a)),
            Expr::Wide(..) => unreachable!("host bindings refuse 64-bit lane operations"),
            Expr::Shift(op, a, n) => format!(
                "recant_shift({}, {n}, {})",
                self.word(a),
                *op == ShiftOp::Left
            ),
            Expr::Bin(op, a, b) => {
                let a = self.word(a);
                let b = self.word(b);
                match op {
                    BinOp::Add | BinOp::Sub | BinOp::Xor | BinOp::And | BinOp::Or => {
                        format!("(({a} {} {b}) >>> 0)", op.spelling())
                    }
                    BinOp::Mul => format!("(Math.imul({a}, {b}) >>> 0)"),
                    BinOp::Eq => format!("Number({a} === {b})"),
                    BinOp::Lt => format!("Number({a} < {b})"),
                    BinOp::Shl | BinOp::Shr => {
                        format!("recant_shift({a}, {b}, {})", *op == BinOp::Shl)
                    }
                    BinOp::Sar => format!("recant_sar({a}, {b})"),
                    BinOp::Div | BinOp::Rem | BinOp::SDiv | BinOp::SRem => self.division(*op, a, b),
                }
            }
        }
    }

    fn division(&mut self, op: BinOp, a: String, b: String) -> String {
        let t = format!("ex_{}", self.next);
        self.next += 1;
        let (x, y) = (format!("{t}_a"), format!("{t}_b"));
        let _ = writeln!(self.out, "const {x} = {a}, {y} = {b};");
        let signed = matches!(op, BinOp::SDiv | BinOp::SRem);
        let overflow = if signed {
            format!(" || ({x} === 0x80000000 && {y} === 0xffffffff)")
        } else {
            String::new()
        };
        let _ = writeln!(self.out, "if ({y} === 0{overflow}) return 1;");
        let operand = |v: &str| {
            if signed {
                format!("({v} | 0)")
            } else {
                v.into()
            }
        };
        let value = format!("{} {} {}", operand(&x), &op.spelling()[..1], operand(&y));
        let value = if matches!(op, BinOp::Div | BinOp::SDiv) {
            format!("Math.trunc({value})")
        } else {
            format!("({value})")
        };
        let _ = writeln!(self.out, "const {t} = {value} >>> 0;");
        t
    }
}

pub(super) fn runtime(ts: bool) -> String {
    let n = annotation(ts, "number");
    let b = annotation(ts, "boolean");
    format!(
        "function recant_shift(x{n}, y{n}, left{b}){n} {{\nreturn y < 32 ? (left ? ((x << y) >>> 0) : (x >>> y)) : 0;\n}}\nfunction recant_sar(x{n}, y{n}){n} {{\nreturn ((x | 0) >> (y < 31 ? y : 31)) >>> 0;\n}}\n"
    )
}
