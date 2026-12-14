use recant_ast::ast::Spelled;
use recant_mir::ir::{BinOp, Expr, ShiftOp};
use std::fmt::Write as _;

pub(super) fn expr(out: &mut String, e: &Expr) -> String {
    GoExpr { out, next: 0 }.word(e)
}

struct GoExpr<'a> {
    out: &'a mut String,
    next: u32,
}

impl GoExpr<'_> {
    fn word(&mut self, e: &Expr) -> String {
        match e {
            Expr::Lit(v) => format!("uint32({v})"),
            Expr::Val(v) => format!("v[{}]", v.0),
            Expr::Not(a) => format!("recantBoolToU32({} == 0)", self.word(a)),
            Expr::Wide(..) => unreachable!("host bindings refuse 64-bit lane operations"),
            Expr::Shift(op, a, n) => format!(
                "recantShift({}, {n}, {})",
                self.word(a),
                *op == ShiftOp::Left
            ),
            Expr::Bin(op, a, b) => {
                let a = self.word(a);
                let b = self.word(b);
                match op {
                    BinOp::Add => format!("recantAdd({a}, {b})"),
                    BinOp::Sub => format!("recantSub({a}, {b})"),
                    BinOp::Mul => format!("recantMul({a}, {b})"),
                    BinOp::Eq | BinOp::Lt => format!("recantBoolToU32({a} {} {b})", op.spelling()),
                    BinOp::Shl | BinOp::Shr => {
                        format!("recantShift({a}, {b}, {})", *op == BinOp::Shl)
                    }
                    BinOp::Sar => format!("recantSar({a}, {b})"),
                    BinOp::Div | BinOp::Rem | BinOp::SDiv | BinOp::SRem => self.division(*op, a, b),
                    _ => format!("({a} {} {b})", op.spelling()),
                }
            }
        }
    }

    fn division(&mut self, op: BinOp, a: String, b: String) -> String {
        let t = format!("ex_{}", self.next);
        self.next += 1;
        let (x, y) = (format!("{t}_a"), format!("{t}_b"));
        let _ = writeln!(self.out, "{x}, {y} := {a}, {b}");
        let signed = matches!(op, BinOp::SDiv | BinOp::SRem);
        let overflow = if signed {
            format!(" || ({x} == 0x80000000 && {y} == 0xffffffff)")
        } else {
            String::new()
        };
        let _ = writeln!(self.out, "if {y} == 0{overflow} {{ return StopSAssert }}");
        let operand = |r: &str| {
            if signed {
                format!("int64(int32({r}))")
            } else {
                r.to_owned()
            }
        };
        let symbol = &op.spelling()[..1];
        let _ = writeln!(
            self.out,
            "{t} := uint32({} {symbol} {})\n_ = {t}",
            operand(&x),
            operand(&y)
        );
        t
    }
}

pub(super) fn runtime() -> &'static str {
    r#"
func recantBoolToU32(b bool) uint32 {
if b { return 1 }
return 0
}
func recantAdd(a, b uint32) uint32 { return a + b }
func recantSub(a, b uint32) uint32 { return a - b }
func recantMul(a, b uint32) uint32 { return a * b }
func recantShift(a, b uint32, left bool) uint32 {
if b >= 32 { return 0 }
if left { return a << b }
return a >> b
}
func recantSar(a, b uint32) uint32 {
if b > 31 { b = 31 }
return ((a ^ 0x80000000) >> b) - (uint32(0x80000000) >> b)
}
"#
}
