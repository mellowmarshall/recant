use recant_mir::ir::{BinOp, Expr, ShiftOp};

pub(super) fn runtime() -> &'static str {
    r#"
def _recant_signed(value, bits):
    sign = 1 << (bits - 1)
    return ((value & ((1 << bits) - 1)) ^ sign) - sign

def _recant_shift(a, b, left):
    if b >= 32:
        return 0
    return ((a << b) if left else (a >> b)) & 0xFFFFFFFF

def _recant_div(a, b, signed, remainder):
    if signed:
        a, b = _recant_signed(a, 32), _recant_signed(b, 32)
    if b == 0 or (signed and a == -2147483648 and b == -1):
        raise RecantError(RecantStop.SAssert)
    q = abs(a) // abs(b)
    if (a < 0) ^ (b < 0):
        q = -q
    return (a - q * b if remainder else q) & 0xFFFFFFFF

def _recant_rotate(a, b, left):
    b &= 31
    return (((a << b) | (a >> ((-b) & 31))) if left else
            ((a >> b) | (a << ((-b) & 31)))) & 0xFFFFFFFF

def _recant_length(value, size):
    if not isinstance(value, list) or len(value) != size:
        raise RecantError(RecantStop.SMem)

def _recant_record(value, cls):
    if not isinstance(value, cls):
        raise RecantError(RecantStop.SCheck)

def _recant_bool(value):
    if not isinstance(value, bool):
        raise RecantError(RecantStop.SCheck)

def _recant_int(value, lo, hi):
    if not isinstance(value, int) or isinstance(value, bool) or value < lo or value > hi:
        raise RecantError(RecantStop.SCheck)

def _recant_flag(value):
    if not isinstance(value, int) or isinstance(value, bool) or value not in (0, 1, 2):
        raise RecantError(RecantStop.SCheck)
"#
}

pub(super) fn expr(e: &Expr) -> String {
    match e {
        Expr::Lit(v) => v.to_string(),
        Expr::Val(v) => format!("v[{}]", v.0),
        Expr::Not(a) => format!("int({} == 0)", expr(a)),
        Expr::Wide(..) => unreachable!("host bindings refuse 64-bit lane operations"),
        Expr::Shift(op, a, n) => format!(
            "_recant_shift({}, {n}, {})",
            expr(a),
            if *op == ShiftOp::Left {
                "True"
            } else {
                "False"
            }
        ),
        Expr::Bin(op, a, b) => {
            let (a, b) = (expr(a), expr(b));
            match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Xor | BinOp::And | BinOp::Or => {
                    let symbol = match op {
                        BinOp::Add => "+",
                        BinOp::Sub => "-",
                        BinOp::Mul => "*",
                        BinOp::Xor => "^",
                        BinOp::And => "&",
                        BinOp::Or => "|",
                        _ => unreachable!(),
                    };
                    format!("(({a} {symbol} {b}) & 0xFFFFFFFF)")
                }
                BinOp::Eq => format!("int({a} == {b})"),
                BinOp::Lt => format!("int({a} < {b})"),
                BinOp::Shl | BinOp::Shr => format!(
                    "_recant_shift({a}, {b}, {})",
                    if *op == BinOp::Shl { "True" } else { "False" }
                ),
                BinOp::Sar => format!("((_recant_signed({a}, 32) >> min({b}, 31)) & 0xFFFFFFFF)"),
                BinOp::Div | BinOp::Rem | BinOp::SDiv | BinOp::SRem => format!(
                    "_recant_div({a}, {b}, {}, {})",
                    if matches!(op, BinOp::SDiv | BinOp::SRem) {
                        "True"
                    } else {
                        "False"
                    },
                    if matches!(op, BinOp::Rem | BinOp::SRem) {
                        "True"
                    } else {
                        "False"
                    }
                ),
            }
        }
    }
}
