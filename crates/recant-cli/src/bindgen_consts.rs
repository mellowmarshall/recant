use super::python_layout;
use super::{consts_c, consts_native, consts_script, cpp_layout, go_layout, ident, js_layout};
use recant_syntax::const_typed::{ConstData, ConstShape, ConstType, TypedConst};
use std::collections::BTreeSet;

pub(super) struct Out<'a> {
    pub(super) lang: &'a str,
    taken: BTreeSet<String>,
    types: Vec<(ConstShape, String)>,
    pub(super) defs: String,
}

impl Out<'_> {
    pub(super) fn lookup(&self, shape: &ConstShape) -> Option<String> {
        self.types
            .iter()
            .find(|(s, _)| s == shape)
            .map(|(_, n)| n.clone())
    }

    pub(super) fn define(&mut self, shape: &ConstShape, candidate: &str) -> String {
        let base: String = candidate
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let base = base.trim_matches('_').replace("__", "_");
        let base = if base.starts_with(|c: char| c.is_ascii_alphabetic()) {
            base
        } else {
            format!("T{base}")
        };
        let name = (1..)
            .map(|n| match n {
                1 => base.clone(),
                n => format!("{base}{n}"),
            })
            .find(|n| valid(n, self.lang) && !self.taken.contains(n))
            .expect("unbounded candidates");
        self.taken.insert(name.clone());
        self.types.push((shape.clone(), name.clone()));
        name
    }

    pub(super) fn defined(&self) -> usize {
        self.types.len()
    }
}

pub(super) fn attach(text: String, consts: &[TypedConst], lang: &str, prefix: &str) -> String {
    let mut out = Out {
        lang,
        taken: text
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .chain("int bool tuple number bigint boolean readonly Object freeze".split(' '))
            .map(String::from)
            .collect(),
        types: Vec::new(),
        defs: String::new(),
    };
    let mut block = String::new();
    if lang == "c" && consts.iter().any(|c| has_bool(&c.shape)) {
        block += "#include <stdbool.h>\n";
    }
    for c in consts {
        let mut raw = c.name.clone();
        let name = loop {
            let candidate = spelled(&raw, lang, prefix);
            if valid(&candidate, lang) && !out.taken.contains(&candidate) {
                break candidate;
            }
            raw = format!("const_{raw}");
        };
        out.taken.insert(name.clone());
        let decl = declaration(c, &name, &mut out);
        block += &std::mem::take(&mut out.defs);
        block += &decl;
    }
    if lang == "c" {
        let body = text.strip_suffix("#endif\n").expect("C header guard");
        format!("{body}{block}#endif\n")
    } else if matches!(lang, "cpp" | "c++") {
        let body = text.strip_suffix("}\n#endif\n").expect("C++ namespace");
        format!("{body}{block}}}\n#endif\n")
    } else if matches!(lang, "python" | "py") && !block.is_empty() {
        format!("{text}\n{block}")
    } else {
        text + &block
    }
}

fn declaration(c: &TypedConst, name: &str, out: &mut Out<'_>) -> String {
    match out.lang {
        "c" => consts_c::c(&c.shape, &c.data, name),
        "cpp" | "c++" => consts_c::cpp(&c.shape, &c.data, name, out),
        "rust" => consts_native::rust(&c.shape, &c.data, name, out),
        "go" => consts_native::go(&c.shape, &c.data, name),
        "python" | "py" => consts_script::python(&c.shape, &c.data, name, out),
        _ => consts_script::js(&c.shape, &c.data, name, out.lang),
    }
}

fn has_bool(shape: &ConstShape) -> bool {
    match shape {
        ConstShape::Scalar(ty) => *ty == ConstType::Bool,
        ConstShape::Array(item, _) => has_bool(item),
        ConstShape::Tuple(items) => items.iter().any(has_bool),
        ConstShape::Struct(_, fields) => fields.iter().any(|(_, s)| has_bool(s)),
        ConstShape::Enum(_) => false,
    }
}

pub(super) fn parts<'a>(
    shape: &'a ConstShape,
    data: &'a ConstData,
) -> Vec<(&'a ConstShape, &'a ConstData)> {
    let ConstData::Items(items) = data else {
        return Vec::new();
    };
    match shape {
        ConstShape::Array(item, _) => items.iter().map(|d| (&**item, d)).collect(),
        ConstShape::Tuple(shapes) => shapes.iter().zip(items).collect(),
        ConstShape::Struct(_, fields) => fields.iter().map(|(_, s)| s).zip(items).collect(),
        _ => Vec::new(),
    }
}

pub(super) fn field_names(fields: &[(String, ConstShape)], lang: &str) -> Vec<String> {
    let mut used = BTreeSet::new();
    fields
        .iter()
        .enumerate()
        .map(|(i, (raw, _))| {
            let base = if lang == "go" {
                camel(raw)
            } else {
                raw.clone()
            };
            let positional = if lang == "go" { "F" } else { "f" };
            let mut tries = vec![base.clone(), format!("{base}_")];
            tries.extend(
                (0..)
                    .map(|n| match n {
                        0 => format!("{positional}{i}"),
                        n => format!("{positional}{i}_{n}"),
                    })
                    .take(used.len() + 2),
            );
            let name = tries
                .into_iter()
                .find(|n| !used.contains(n) && field_valid(n, lang))
                .expect("positional field name");
            used.insert(name.clone());
            name
        })
        .collect()
}

fn field_valid(name: &str, lang: &str) -> bool {
    if matches!(lang, "python" | "py") {
        return python_layout::identifier(name).is_ok() && python_layout::name(name) == name;
    }
    ident::host_identifier(name, lang).is_ok()
}

fn camel(raw: &str) -> String {
    raw.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| go_layout::name(&w.to_ascii_lowercase()))
        .collect()
}

fn spelled(raw: &str, lang: &str, prefix: &str) -> String {
    match lang {
        "c" => format!("{prefix}_{raw}"),
        "go" => format!("{}{}", go_layout::name(prefix), camel(raw)),
        _ => raw.into(),
    }
}

fn valid(name: &str, lang: &str) -> bool {
    match lang {
        "c" => true,
        "rust" => ident::host_identifier(name, "rust").is_ok(),
        "cpp" | "c++" => cpp_layout::identifier(name).is_ok(),
        "go" => go_layout::identifier(name).is_ok(),
        "python" | "py" => {
            python_layout::identifier(name).is_ok() && python_layout::name(name) == name
        }
        _ => js_layout::identifier(name).is_ok(),
    }
}

pub(super) fn wide(ty: ConstType) -> bool {
    matches!(ty, ConstType::I64 | ConstType::U64)
}

pub(super) fn native(ty: ConstType, lang: &str) -> &'static str {
    let i = ty as usize;
    match lang {
        "c" => [
            "bool", "int8_t", "uint8_t", "int16_t", "uint16_t", "int32_t", "uint32_t", "int64_t",
            "uint64_t",
        ][i],
        "go" => [
            "bool", "int8", "uint8", "int16", "uint16", "int32", "uint32", "int64", "uint64",
        ][i],
        "rust" => ["bool", "i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64"][i],
        _ => [
            "bool",
            "std::int8_t",
            "std::uint8_t",
            "std::int16_t",
            "std::uint16_t",
            "std::int32_t",
            "std::uint32_t",
            "std::int64_t",
            "std::uint64_t",
        ][i],
    }
}

pub(super) fn literal(ty: ConstType, v: i128, lang: &str) -> String {
    if ty == ConstType::Bool {
        return match (lang, v != 0) {
            ("python" | "py", true) => "True".into(),
            ("python" | "py", false) => "False".into(),
            (_, on) => on.to_string(),
        };
    }
    match lang {
        "c" | "cpp" | "c++" => match ty {
            ConstType::I64 if v == i128::from(i64::MIN) => "(-9223372036854775807LL - 1)".into(),
            ConstType::I64 => format!("{v}LL"),
            ConstType::U64 => format!("{v}ULL"),
            ConstType::I32 if v == i128::from(i32::MIN) => "(-2147483647 - 1)".into(),
            ConstType::U8 | ConstType::U16 | ConstType::U32 => format!("{v}u"),
            _ => v.to_string(),
        },
        "ts" | "typescript" | "js" | "javascript" if wide(ty) => format!("{v}n"),
        _ => v.to_string(),
    }
}

pub(super) fn leaf(shape: &ConstShape, data: &ConstData, lang: &str) -> Option<String> {
    match (shape, data) {
        (ConstShape::Scalar(ty), ConstData::Scalar(v)) => Some(literal(*ty, *v, lang)),
        (_, ConstData::Tag(_, v)) => Some(literal(ConstType::U32, i128::from(*v), lang)),
        _ => None,
    }
}
