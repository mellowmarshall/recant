use super::{cpp_layout, go_layout, ident, js, js_layout, python_layout};
use recant_syntax::const_typed::{ConstType, TypedConst};
use std::collections::BTreeSet;

pub(super) fn attach(text: String, consts: &[TypedConst], lang: &str, prefix: &str) -> String {
    let mut taken: BTreeSet<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .chain("int bool tuple number bigint boolean readonly Object freeze".split(' '))
        .map(String::from)
        .collect();
    let mut block = String::new();
    if lang == "c" && consts.iter().any(|c| c.ty == ConstType::Bool) {
        block += "#include <stdbool.h>\n";
    }
    for c in consts.iter().filter(|c| !c.array || !c.values.is_empty()) {
        let mut raw = c.name.clone();
        let name = loop {
            let candidate = spelled(&raw, lang, prefix);
            if valid(&candidate, lang) && !taken.contains(&candidate) {
                break candidate;
            }
            raw = format!("const_{raw}");
        };
        block += &declaration(c, &name, lang);
        taken.insert(name);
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

fn spelled(raw: &str, lang: &str, prefix: &str) -> String {
    match lang {
        "c" => format!("{prefix}_{raw}"),
        "go" => {
            let words: String = raw
                .split('_')
                .filter(|w| !w.is_empty())
                .map(|w| go_layout::name(&w.to_ascii_lowercase()))
                .collect();
            format!("{}{words}", go_layout::name(prefix))
        }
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

fn wide(ty: ConstType) -> bool {
    matches!(ty, ConstType::I64 | ConstType::U64)
}

fn native(ty: ConstType, lang: &str) -> &'static str {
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

fn literal(ty: ConstType, v: i128, lang: &str) -> String {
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

fn declaration(c: &TypedConst, name: &str, lang: &str) -> String {
    let items: Vec<String> = c.values.iter().map(|v| literal(c.ty, *v, lang)).collect();
    let n = items.len();
    let list = items.join(", ");
    let value = items.first().cloned().unwrap_or_default();
    let ty = native(c.ty, lang);
    match (lang, c.array) {
        ("c", false) => format!("static const {ty} {name} = {value};\n"),
        ("c", true) => format!("static const {ty} {name}[{n}] = {{ {list} }};\n"),
        ("cpp" | "c++", false) => format!("inline constexpr {ty} {name} = {value};\n"),
        ("cpp" | "c++", true) => {
            format!("inline constexpr std::array<{ty}, {n}> {name} = {{ {list} }};\n")
        }
        ("rust", false) => format!(
            "#[allow(dead_code, non_upper_case_globals)]\npub const {name}: {ty} = {value};\n"
        ),
        ("rust", true) => format!(
            "#[allow(dead_code, non_upper_case_globals)]\npub const {name}: [{ty}; {n}] = [{list}];\n"
        ),
        ("go", false) => format!("const {name} {ty} = {value}\n"),
        ("go", true) => format!("var {name} = [{n}]{ty}{{{list}}}\n"),
        ("python" | "py", false) => {
            let ty = if c.ty == ConstType::Bool {
                "bool"
            } else {
                "int"
            };
            format!("{name}: {ty} = {value}\n")
        }
        ("python" | "py", true) => {
            let ty = if c.ty == ConstType::Bool {
                "bool"
            } else {
                "int"
            };
            let comma = if n == 1 { "," } else { "" };
            format!("{name}: tuple[{ty}, ...] = ({list}{comma})\n")
        }
        (_, array) => {
            let ts = matches!(lang, "ts" | "typescript");
            let ty = match c.ty {
                ConstType::Bool => "boolean",
                t if wide(t) => "bigint",
                _ => "number",
            };
            let (ty, value) = if array {
                (
                    format!("readonly {ty}[]"),
                    format!("Object.freeze([{list}])"),
                )
            } else {
                (ty.to_string(), value)
            };
            format!(
                "export const {name}{} = {value};\n",
                js::annotation(ts, &ty)
            )
        }
    }
}
