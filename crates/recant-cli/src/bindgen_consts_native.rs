use super::consts::{Out, field_names, leaf, native, parts};
use recant_syntax::const_typed::{ConstData, ConstShape};

pub(super) fn rust(shape: &ConstShape, data: &ConstData, name: &str, out: &mut Out<'_>) -> String {
    let ty = rust_type(shape, out);
    let value = rust_value(shape, data, out);
    format!("#[allow(dead_code, non_upper_case_globals)]\npub const {name}: {ty} = {value};\n")
}

fn rust_type(shape: &ConstShape, out: &mut Out<'_>) -> String {
    match shape {
        ConstShape::Scalar(ty) => native(*ty, "rust").into(),
        ConstShape::Enum(_) => "u32".into(),
        ConstShape::Array(item, n) => format!("[{}; {n}]", rust_type(item, out)),
        ConstShape::Tuple(items) => {
            let items: Vec<String> = items.iter().map(|s| rust_type(s, out)).collect();
            tuple(&items)
        }
        ConstShape::Struct(raw, fields) => {
            if let Some(name) = out.lookup(shape) {
                return name;
            }
            let body: String = field_names(fields, "rust")
                .into_iter()
                .zip(fields)
                .map(|(field, (_, s))| format!("    pub {field}: {},\n", rust_type(s, out)))
                .collect();
            let name = out.define(shape, raw);
            out.defs += &format!(
                "#[allow(dead_code, non_camel_case_types, non_snake_case)]\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct {name} {{\n{body}}}\n"
            );
            name
        }
    }
}

fn tuple(items: &[String]) -> String {
    let comma = if items.len() == 1 { "," } else { "" };
    format!("({}{comma})", items.join(", "))
}

fn rust_value(shape: &ConstShape, data: &ConstData, out: &mut Out<'_>) -> String {
    if let Some(leaf) = leaf(shape, data, "rust") {
        return leaf;
    }
    let items: Vec<String> = parts(shape, data)
        .into_iter()
        .map(|(s, d)| rust_value(s, d, out))
        .collect();
    match shape {
        ConstShape::Tuple(_) => tuple(&items),
        ConstShape::Struct(_, fields) => {
            let ty = rust_type(shape, out);
            let body: Vec<String> = field_names(fields, "rust")
                .into_iter()
                .zip(items)
                .map(|(field, value)| format!("{field}: {value}"))
                .collect();
            format!("{ty} {{ {} }}", body.join(", "))
        }
        _ => format!("[{}]", items.join(", ")),
    }
}

pub(super) fn go(shape: &ConstShape, data: &ConstData, name: &str) -> String {
    match shape {
        ConstShape::Scalar(_) | ConstShape::Enum(_) => {
            let value = go_value(shape, data, false);
            format!("const {name} {} = {value}\n", go_type(shape))
        }
        _ => format!("var {name} = {}\n", go_value(shape, data, false)),
    }
}

fn go_type(shape: &ConstShape) -> String {
    match shape {
        ConstShape::Scalar(ty) => native(*ty, "go").into(),
        ConstShape::Enum(_) => "uint32".into(),
        ConstShape::Array(item, n) => format!("[{n}]{}", go_type(item)),
        ConstShape::Tuple(_) | ConstShape::Struct(..) => {
            let fields: Vec<String> = go_fields(shape)
                .into_iter()
                .zip(go_shapes(shape))
                .map(|(field, s)| format!("{field} {}", go_type(s)))
                .collect();
            format!("struct {{ {} }}", fields.join("; "))
        }
    }
}

fn go_fields(shape: &ConstShape) -> Vec<String> {
    match shape {
        ConstShape::Tuple(items) => (0..items.len()).map(|i| format!("F{i}")).collect(),
        ConstShape::Struct(_, fields) => field_names(fields, "go"),
        _ => Vec::new(),
    }
}

fn go_shapes(shape: &ConstShape) -> Vec<&ConstShape> {
    match shape {
        ConstShape::Tuple(items) => items.iter().collect(),
        ConstShape::Struct(_, fields) => fields.iter().map(|(_, s)| s).collect(),
        _ => Vec::new(),
    }
}

fn go_value(shape: &ConstShape, data: &ConstData, elide: bool) -> String {
    if let Some(leaf) = leaf(shape, data, "go") {
        return leaf;
    }
    let ty = if elide { String::new() } else { go_type(shape) };
    let items: Vec<String> = match shape {
        ConstShape::Array(..) => parts(shape, data)
            .into_iter()
            .map(|(s, d)| go_value(s, d, true))
            .collect(),
        _ => go_fields(shape)
            .into_iter()
            .zip(parts(shape, data))
            .map(|(field, (s, d))| format!("{field}: {}", go_value(s, d, false)))
            .collect(),
    };
    format!("{ty}{{{}}}", items.join(", "))
}
