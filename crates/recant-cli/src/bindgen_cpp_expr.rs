use recant_ast::ast::Spelled;
use recant_mir::ir::{BinOp, Expr, ShiftOp};
use std::fmt::Write as _;

pub(super) fn expr(out: &mut String, e: &Expr) -> String {
    CppExpr { out, next: 0 }.word(e)
}

struct CppExpr<'a> {
    out: &'a mut String,
    next: u32,
}

impl CppExpr<'_> {
    fn word(&mut self, e: &Expr) -> String {
        match e {
            Expr::Lit(v) => format!("UINT32_C({v})"),
            Expr::Val(v) => format!("v[{}]", v.0),
            Expr::Not(a) => format!("((::std::uint32_t)({} == 0))", self.word(a)),
            Expr::Wide(..) => unreachable!("host bindings refuse 64-bit lane operations"),
            Expr::Shift(op, a, n) => {
                let a = self.word(a);
                if *n >= 32 {
                    "UINT32_C(0)".into()
                } else {
                    let op = if *op == ShiftOp::Left { "<<" } else { ">>" };
                    format!("((::std::uint32_t)({a} {op} {n}))")
                }
            }
            Expr::Bin(op, a, b) => {
                let a = self.word(a);
                let b = self.word(b);
                if op.is_partial() || op.is_shift() {
                    self.extended(*op, a, b)
                } else if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) {
                    let helper = match op {
                        BinOp::Add => "recant_add",
                        BinOp::Sub => "recant_sub",
                        _ => "recant_mul",
                    };
                    format!("{helper}({a}, {b})")
                } else {
                    format!("((::std::uint32_t)({a} {} {b}))", op.spelling())
                }
            }
        }
    }

    fn extended(&mut self, op: BinOp, a: String, b: String) -> String {
        let t = format!("ex_{}", self.next);
        self.next += 1;
        let (x, y) = (format!("{t}_a"), format!("{t}_b"));
        let _ = writeln!(self.out, "::std::uint32_t {x} = {a}, {y} = {b};");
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
                let _ = writeln!(self.out, "if ({y} == 0{overflow}) return Stop::SAssert;");
                let operand = |r: &str| {
                    if signed {
                        format!("((::std::int64_t){r} - ((::std::int64_t)({r} >> 31) << 32))")
                    } else {
                        r.to_string()
                    }
                };
                let symbol = &op.spelling()[..1];
                format!("{} {symbol} {}", operand(&x), operand(&y))
            }
            _ => unreachable!(),
        };
        let _ = writeln!(
            self.out,
            "::std::uint32_t {t} = (::std::uint32_t)({value}); (void){t};"
        );
        t
    }
}

pub(super) fn runtime() -> &'static str {
    r#"
inline ::std::uint32_t recant_add(::std::uint32_t a, ::std::uint32_t b) noexcept {
return static_cast<::std::uint32_t>(static_cast<::std::uint64_t>(a) + b);
}
inline ::std::uint32_t recant_sub(::std::uint32_t a, ::std::uint32_t b) noexcept {
return static_cast<::std::uint32_t>(static_cast<::std::uint64_t>(a) - b);
}
inline ::std::uint32_t recant_mul(::std::uint32_t a, ::std::uint32_t b) noexcept {
return static_cast<::std::uint32_t>(static_cast<::std::uint64_t>(a) * b);
}
template<class T, class U> inline void recant_store(T& target, U value) noexcept {
target = static_cast<T>(value);
}
"#
}
