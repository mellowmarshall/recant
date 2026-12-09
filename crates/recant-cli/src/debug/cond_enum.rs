use super::{
    engine::Session,
    path::{self, Host},
};
use crate::named_enum::{self, Value};
use crate::named_store;
use recant_syntax::host_enums::EnumInfo;

pub(super) enum Rhs {
    Slots(Vec<usize>),
    Tag(u32),
}

enum Arg<'a> {
    Var(&'a EnumInfo, Vec<usize>),
    Tag(&'a EnumInfo, Vec<usize>),
    Lit,
    Other(Option<String>),
}

fn arg<'a>(text: &str, s: &'a Session, host: &'a Host) -> Arg<'a> {
    if text.contains("::") {
        return Arg::Lit;
    }
    if text.starts_with("m[")
        || matches!(text, "true" | "false")
        || named_store::integer(text).is_some()
    {
        return Arg::Other(None);
    }
    let Ok(layout) = path::layout(host) else {
        return Arg::Other(None);
    };
    match named_store::slots(layout, &s.names, text) {
        Ok((Value::UnitEnum(info), slots)) => Arg::Var(info, slots),
        Ok((Value::EnumTag(info), slots)) => Arg::Tag(info, slots),
        Ok(_) => Arg::Other(None),
        Err(e) => Arg::Other(Some(e)),
    }
}

fn rank(a: &Arg<'_>) -> u8 {
    match a {
        Arg::Var(..) => 0,
        Arg::Tag(..) => 1,
        Arg::Lit => 2,
        Arg::Other(_) => 3,
    }
}

pub(super) fn parse(
    lhs: &str,
    rhs: &str,
    sym: &str,
    s: &Session,
    host: &Host,
) -> Option<Result<(Vec<usize>, Rhs), String>> {
    let (l, r) = (arg(lhs, s, host), arg(rhs, s, host));
    let ((a, at), (b, bt)) = match rank(&l) <= rank(&r) {
        true => ((l, lhs), (r, rhs)),
        false => ((r, rhs), (l, lhs)),
    };
    let equality = matches!(sym, "==" | "!=");
    let out = match (a, b) {
        (Arg::Tag(..) | Arg::Other(_), Arg::Tag(..) | Arg::Other(_)) => return None,
        (Arg::Var(..) | Arg::Tag(..), _) if !equality => Err(format!(
            "`{sym}` does not apply to enum `{at}`: compare enums with == or !="
        )),
        (Arg::Var(i, x), Arg::Var(j, y)) if i.record == j.record => Ok((x, Rhs::Slots(y))),
        (Arg::Var(i, _), Arg::Var(j, _)) => Err(format!(
            "type mismatch: `{at}` is `{}` but `{bt}` is `{}`",
            i.source, j.source
        )),
        (Arg::Var(i, x) | Arg::Tag(i, x), Arg::Lit) => {
            named_enum::variant(i, bt).map(|n| (x, Rhs::Tag(n)))
        }
        (Arg::Var(i, _), _) => Err(format!(
            "type mismatch: `{at}` is enum `{0}`: compare it with `{0}::<Variant>` or another `{0}` value, or compare `{at}.tag` with an integer",
            i.source
        )),
        (Arg::Lit, Arg::Lit) => Err(format!(
            "`{lhs}` and `{rhs}` are both variants: compare a unit enum value with a variant"
        )),
        (_, Arg::Other(Some(e))) => Err(e),
        _ => Err(format!(
            "`{bt}` is not a unit enum value: `{at}` compares only with a unit enum"
        )),
    };
    Some(out)
}
