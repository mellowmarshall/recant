use super::consts::{Out, field_names, leaf, native, parts};
use recant_syntax::const_typed::{ConstData, ConstShape};

pub(super) fn c(shape: &ConstShape, data: &ConstData, name: &str) -> String {
    format!(
        "static const {} = {};\n",
        c_decl(shape, name),
        c_value(shape, data)
    )
}

fn c_decl(shape: &ConstShape, name: &str) -> String {
    let mut dims = String::new();
    let mut base = shape;
    while let ConstShape::Array(item, n) = base {
        dims += &format!("[{n}]");
        base = item;
    }
    let base = match base {
        ConstShape::Scalar(ty) => native(*ty, "c").to_string(),
        ConstShape::Enum(_) => "uint32_t".into(),
        ConstShape::Tuple(items) => {
            c_struct(items.iter().enumerate().map(|(i, s)| (format!("_{i}"), s)))
        }
        ConstShape::Struct(_, fields) => c_struct(
            field_names(fields, "c")
                .into_iter()
                .zip(fields.iter().map(|(_, s)| s)),
        ),
        ConstShape::Array(..) => unreachable!("arrays are unwrapped"),
    };
    format!("{base} {name}{dims}")
}

fn c_struct<'a>(fields: impl Iterator<Item = (String, &'a ConstShape)>) -> String {
    let body: String = fields
        .map(|(name, shape)| format!(" {};", c_decl(shape, &name)))
        .collect();
    format!("struct {{{body} }}")
}

fn c_value(shape: &ConstShape, data: &ConstData) -> String {
    leaf(shape, data, "c").unwrap_or_else(|| {
        let items: Vec<String> = parts(shape, data)
            .into_iter()
            .map(|(s, d)| c_value(s, d))
            .collect();
        format!("{{ {} }}", items.join(", "))
    })
}

pub(super) fn cpp(shape: &ConstShape, data: &ConstData, name: &str, out: &mut Out<'_>) -> String {
    let ty = cpp_type(shape, out);
    let value = match shape {
        ConstShape::Array(item, _)
            if matches!(**item, ConstShape::Scalar(_) | ConstShape::Enum(_)) =>
        {
            c_value(shape, data)
        }
        _ => cpp_value(shape, data),
    };
    format!("inline constexpr {ty} {name} = {value};\n")
}

fn cpp_type(shape: &ConstShape, out: &mut Out<'_>) -> String {
    match shape {
        ConstShape::Scalar(ty) => native(*ty, "cpp").into(),
        ConstShape::Enum(_) => "std::uint32_t".into(),
        ConstShape::Array(item, n) => format!("std::array<{}, {n}>", cpp_type(item, out)),
        ConstShape::Tuple(items) => {
            let fields = items.iter().enumerate().map(|(i, s)| (format!("_{i}"), s));
            cpp_struct(shape, "Tuple", fields.collect(), out)
        }
        ConstShape::Struct(raw, fields) => {
            let names = field_names(fields, "cpp");
            let fields = names.into_iter().zip(fields.iter().map(|(_, s)| s));
            cpp_struct(shape, raw, fields.collect(), out)
        }
    }
}

fn cpp_struct(
    shape: &ConstShape,
    candidate: &str,
    fields: Vec<(String, &ConstShape)>,
    out: &mut Out<'_>,
) -> String {
    if let Some(name) = out.lookup(shape) {
        return name;
    }
    let body: String = fields
        .into_iter()
        .map(|(field, s)| format!(" {} {field};", cpp_type(s, out)))
        .collect();
    let name = out.define(shape, candidate);
    out.defs += &format!("struct {name} {{{body} }};\n");
    name
}

fn cpp_value(shape: &ConstShape, data: &ConstData) -> String {
    leaf(shape, data, "cpp").unwrap_or_else(|| {
        let items: Vec<String> = parts(shape, data)
            .into_iter()
            .map(|(s, d)| cpp_value(s, d))
            .collect();
        let list = items.join(", ");
        if matches!(shape, ConstShape::Array(..)) {
            format!("{{ {{ {list} }} }}")
        } else {
            format!("{{ {list} }}")
        }
    })
}
