use crate::grammar::Rule;

pub(crate) fn binary(op: Rule) -> Option<Rule> {
    use Rule::*;
    Some(match op {
        AddAssign => Plus,
        SubtractAssign => Minus,
        XorAssign => Xor,
        MultiplyAssign => Times,
        DivideAssign => Divide,
        RemainderAssign => Remainder,
        AndAssign => And,
        OrAssign => Or,
        ShiftLeftAssign => ShiftLeft,
        ShiftRightAssign => ShiftRight,
        RotateLeftAssign | RotateRightAssign => op,
        _ => return None,
    })
}
