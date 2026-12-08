use super::consts::{Out, field_names, leaf, parts, wide};
use super::js;
use recant_syntax::const_typed::{ConstData, ConstShape, ConstType};

pub(super) fn python(
    shape: &ConstShape,
    data: &ConstData,
    name: &str,
    out: &mut Out<'_>,
) -> String {
    let ty = py_type(shape, out);
    let value = py_value(shape, data, out);
    format!("{name}: {ty} = {value}\n")
}

fn py_type(shape: &ConstShape, out: &mut Out<'_>) -> String {
    match shape {
        ConstShape::Scalar(ConstType::Bool) => "bool".into(),
        ConstShape::Scalar(_) | ConstShape::Enum(_) => "int".into(),
        ConstShape::Array(item, _) => format!("tuple[{}, ...]", py_type(item, out)),
        ConstShape::Tuple(items) => {
            let items: Vec<String> = items.iter().map(|s| py_type(s, out)).collect();
            format!("tuple[{}]", items.join(", "))
        }
        ConstShape::Struct(raw, fields) => {
            if let Some(name) = out.lookup(shape) {
                return name;
            }
            let body: String = field_names(fields, "python")
                .into_iter()
                .zip(fields)
                .map(|(field, (_, s))| format!("    {field}: {}\n", py_type(s, out)))
                .collect();
            if out.defined() == 0 {
                out.defs += "from typing import NamedTuple as _recant_NamedTuple\n";
            }
            let name = out.define(shape, raw);
            out.defs += &format!("class {name}(_recant_NamedTuple):\n{body}");
            name
        }
    }
}

fn py_value(shape: &ConstShape, data: &ConstData, out: &mut Out<'_>) -> String {
    if let Some(leaf) = leaf(shape, data, "python") {
        return leaf;
    }
    let items: Vec<String> = parts(shape, data)
        .into_iter()
        .map(|(s, d)| py_value(s, d, out))
        .collect();
    if let ConstShape::Struct(_, fields) = shape {
        let ty = py_type(shape, out);
        let args: Vec<String> = field_names(fields, "python")
            .into_iter()
            .zip(items)
            .map(|(field, value)| format!("{field}={value}"))
            .collect();
        return format!("{ty}({})", args.join(", "));
    }
    let comma = if items.len() == 1 { "," } else { "" };
    format!("({}{comma})", items.join(", "))
}

pub(super) fn js(shape: &ConstShape, data: &ConstData, name: &str, lang: &str) -> String {
    let ts = matches!(lang, "ts" | "typescript");
    format!(
        "export const {name}{} = {};\n",
        js::annotation(ts, &ts_type(shape)),
        js_value(shape, data, ts)
    )
}

fn ts_type(shape: &ConstShape) -> String {
    match shape {
        ConstShape::Scalar(ConstType::Bool) => "boolean".into(),
        ConstShape::Scalar(ty) if wide(*ty) => "bigint".into(),
        ConstShape::Scalar(_) | ConstShape::Enum(_) => "number".into(),
        ConstShape::Array(item, _) => {
            let item = ts_type(item);
            if item.starts_with("readonly") {
                format!("readonly ({item})[]")
            } else {
                format!("readonly {item}[]")
            }
        }
        ConstShape::Tuple(items) => {
            let items: Vec<String> = items.iter().map(ts_type).collect();
            format!("readonly [{}]", items.join(", "))
        }
        ConstShape::Struct(_, fields) => {
            let body: Vec<String> = field_names(fields, "ts")
                .into_iter()
                .zip(fields)
                .map(|(field, (_, s))| format!("readonly {field}: {}", ts_type(s)))
                .collect();
            format!("{{ {} }}", body.join("; "))
        }
    }
}

fn js_value(shape: &ConstShape, data: &ConstData, ts: bool) -> String {
    if let Some(leaf) = leaf(shape, data, "js") {
        return leaf;
    }
    let items: Vec<String> = parts(shape, data)
        .into_iter()
        .map(|(s, d)| js_value(s, d, ts))
        .collect();
    if let ConstShape::Struct(_, fields) = shape {
        let body: Vec<String> = field_names(fields, "js")
            .into_iter()
            .zip(items)
            .map(|(field, value)| format!("{field}: {value}"))
            .collect();
        return format!("Object.freeze({{ {} }})", body.join(", "));
    }
    if ts && matches!(shape, ConstShape::Tuple(_)) {
        return format!("Object.freeze([{}] as const)", items.join(", "));
    }
    format!("Object.freeze([{}])", items.join(", "))
}
