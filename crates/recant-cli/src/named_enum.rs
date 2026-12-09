use crate::named_store::{At, Tree, parse_value};
use recant_syntax::host_enums::EnumInfo;
use recant_syntax::host_layout::Layout;

#[derive(Clone, Copy)]
pub(crate) enum Value<'a> {
    Scalar(&'static str),
    UnitEnum(&'a EnumInfo),
    EnumTag(&'a EnumInfo),
}

pub(crate) fn info<'a>(layout: &'a Layout, record: &str) -> Option<&'a EnumInfo> {
    layout.enums.iter().find(|e| e.record == record)
}

pub(crate) fn whole<'a>(
    tree: &Tree<'a>,
    info: &'a EnumInfo,
    at: At,
    path: &str,
) -> Result<(Value<'a>, Vec<usize>), String> {
    if !info.unit_only {
        let payload = tree
            .fields(&info.record)?
            .iter()
            .find(|f| f.name != "tag")
            .map_or_else(String::new, |f| {
                format!(" and payload fields such as `{path}.{}`", f.name)
            });
        return Err(format!(
            "`{path}` is `{}`, an enum with payload fields: use `{path}.tag`{payload} instead",
            info.source
        ));
    }
    Ok((Value::UnitEnum(info), tree.scalar(&at.child("tag"))?))
}

pub(crate) fn variant(info: &EnumInfo, v: &str) -> Result<u32, String> {
    let want = format!(
        "expected `{}::<Variant>` ({})",
        info.source,
        info.variants.join(", ")
    );
    let (ty, name) = v
        .rsplit_once("::")
        .filter(|(ty, name)| !ty.is_empty() && !name.is_empty())
        .ok_or_else(|| format!("`{v}` is not an enum variant: {want}"))?;
    if ty != info.source {
        return Err(format!(
            "`{v}` names enum `{ty}`, not `{}`: {want}",
            info.source
        ));
    }
    info.variants
        .iter()
        .position(|n| n == name)
        .map(|i| i as u32)
        .ok_or_else(|| format!("`{name}` is not a variant of `{}`: {want}", info.source))
}

pub(crate) fn parse(value: Value<'_>, path: &str, v: &str) -> Result<Vec<u32>, String> {
    match value {
        Value::Scalar(ty) => parse_value(ty, v),
        Value::EnumTag(info) if v.contains("::") => Ok(vec![variant(info, v)?]),
        Value::EnumTag(_) => parse_value("u32", v),
        Value::UnitEnum(info) if !v.contains("::") && crate::named_store::integer(v).is_some() => {
            Err(format!(
                "`{path}` is enum `{}`: give `{}::<Variant>` or set `{path}.tag` to an integer",
                info.source, info.source
            ))
        }
        Value::UnitEnum(info) => Ok(vec![variant(info, v)?]),
    }
}
