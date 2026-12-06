use super::{Cell, Kernel};
use recant_syntax::host_layout::{Field, Kind};

pub(super) fn identifier(name: &str) -> Result<(), String> {
    if !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        || name.starts_with("recant_")
    {
        Err(format!("unsupported host identifier `{name}`"))
    } else {
        Ok(())
    }
}

pub(super) fn name(raw: &str) -> String {
    const RESERVED: &str = "False None True and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield match case";
    if RESERVED.split_whitespace().any(|s| s == raw) {
        format!("_recant_{raw}")
    } else {
        raw.into()
    }
}

fn record_type(raw: &str, k: &Kernel) -> String {
    let full = format!("{}{raw}", k.ty);
    if full == k.state() || matches!(full.as_str(), "RecantStop" | "RecantError") {
        format!("_recant_type_{full}")
    } else {
        name(&full)
    }
}

pub(super) fn path(raw: &str) -> String {
    raw.split('.')
        .map(|part| {
            let end = part.find('[').unwrap_or(part.len());
            format!("{}{}", name(&part[..end]), &part[end..])
        })
        .collect::<Vec<_>>()
        .join(".")
}

fn scalar_type(ty: &str) -> &'static str {
    if ty == "bool" { "bool" } else { "int" }
}

fn scalar_default(ty: &str) -> &'static str {
    if ty == "bool" { "False" } else { "0" }
}

fn declaration(f: &Field, k: &Kernel) -> String {
    let (ty, value, factory) = match &f.kind {
        Kind::Word(t) => (scalar_type(t).into(), scalar_default(t).into(), false),
        Kind::Array(n, t) => (
            format!("list[{}]", scalar_type(t)),
            format!("[{} for _ in range({n})]", scalar_default(t)),
            true,
        ),
        Kind::MultiArray(dims, t) => {
            let mut ty = scalar_type(t).to_string();
            let mut value = scalar_default(t).to_string();
            for n in dims.iter().rev() {
                ty = format!("list[{ty}]");
                value = format!("[{value} for _ in range({n})]");
            }
            (ty, value, true)
        }
        Kind::Record(t) => {
            let ty = record_type(t, k);
            let value = format!("{ty}()");
            (ty, value, true)
        }
        Kind::RecordArray(n, t) => {
            let ty = record_type(t, k);
            (
                format!("list[{ty}]"),
                format!("[{ty}() for _ in range({n})]"),
                true,
            )
        }
    };
    let value = if factory {
        format!("_recant_field(default_factory=lambda: {value})")
    } else {
        value
    };
    format!("    {}: {ty} = {value}\n", name(&f.name))
}

pub(super) fn records(k: &Kernel) -> String {
    let mut out = String::new();
    for r in &k.layout.records {
        out += &format!("\n@_recant_dataclass\nclass {}:\n", record_type(&r.name, k));
        if r.fields.is_empty() {
            out += "    pass\n";
        }
        for f in &r.fields {
            out += &declaration(f, k);
        }
    }
    out += &format!("\n@_recant_dataclass\nclass {}:\n", k.state());
    for f in &k.layout.globals {
        out += &declaration(f, k);
    }
    for (name, n) in [
        ("recant_slots", k.slots.max(1)),
        ("recant_flags", k.words.len().max(1)),
    ] {
        out +=
            &format!("    {name}: list[int] = _recant_field(default_factory=lambda: [0] * {n})\n");
    }
    out
}

pub(super) fn validate(fields: &[Field], prefix: &str, k: &Kernel, depth: usize) -> String {
    let mut out = String::new();
    for f in fields {
        let path = format!("{prefix}.{}", name(&f.name));
        out += &validate_kind(&f.kind, &path, k, depth);
    }
    out
}

fn validate_kind(kind: &Kind, path: &str, k: &Kernel, depth: usize) -> String {
    match kind {
        Kind::Word(_) => String::new(),
        Kind::Record(t) => {
            let fields = &k
                .layout
                .records
                .iter()
                .find(|r| r.name == *t)
                .expect("host record")
                .fields;
            validate(fields, path, k, depth)
        }
        Kind::Array(n, _) => format!("_recant_length({path}, {n})\n"),
        Kind::MultiArray(dims, t) => {
            let mut out = format!("_recant_length({path}, {})\n", dims[0]);
            if dims.len() > 1 {
                let var = format!("_recant_item{depth}");
                let body =
                    validate_kind(&Kind::MultiArray(dims[1..].to_vec(), t), &var, k, depth + 1);
                out += &format!(
                    "for {var} in {path}:\n{}",
                    super::python_proc::indent(&body, 1)
                );
            }
            out
        }
        Kind::RecordArray(n, t) => {
            let mut out = format!("_recant_length({path}, {n})\n");
            let var = format!("_recant_item{depth}");
            let body = validate_kind(&Kind::Record(t.clone()), &var, k, depth + 1);
            if !body.is_empty() {
                out += &format!(
                    "for {var} in {path}:\n{}",
                    super::python_proc::indent(&body, 1)
                );
            }
            out
        }
    }
}

fn word_type<'a>(raw: &str, k: &'a Kernel) -> &'a str {
    let mut fields = &k.layout.globals;
    for part in raw.split('.') {
        let key = part.split('[').next().expect("field");
        let Some(field) = fields.iter().find(|f| f.name == key) else {
            return "word";
        };
        match &field.kind {
            Kind::Word(t) | Kind::Array(_, t) | Kind::MultiArray(_, t) => return t,
            Kind::Record(t) | Kind::RecordArray(_, t) => {
                fields = &k
                    .layout
                    .records
                    .iter()
                    .find(|r| r.name == *t)
                    .expect("host record")
                    .fields;
            }
        }
    }
    unreachable!("scalar cell")
}

pub(super) fn load(cell: &Cell) -> String {
    match cell {
        Cell::Zero => "0".into(),
        Cell::Word(p) | Cell::Low(p) => format!("(int(state.{}) & 0xFFFFFFFF)", path(p)),
        Cell::High { path: p, .. } => format!("((int(state.{}) >> 32) & 0xFFFFFFFF)", path(p)),
    }
}

pub(super) fn store(cell: &Cell, bank: &str, i: usize, k: &Kernel) -> String {
    let (raw, value) = match cell {
        Cell::Zero | Cell::Low(_) => return String::new(),
        Cell::Word(p) => {
            let value = format!("{bank}[{i}]");
            let value = match word_type(p, k) {
                "bool" => format!("bool({value})"),
                "i8" => format!("_recant_signed({value}, 8)"),
                "i16" => format!("_recant_signed({value}, 16)"),
                "i32" => format!("_recant_signed({value}, 32)"),
                "u8" => format!("({value} & 255)"),
                "u16" => format!("({value} & 65535)"),
                _ => value,
            };
            (p, value)
        }
        Cell::High { path, signed } => {
            let value = format!("({bank}[{}] | ({bank}[{i}] << 32))", i - 1);
            (
                path,
                if *signed {
                    format!("_recant_signed({value}, 64)")
                } else {
                    value
                },
            )
        }
    };
    format!("state.{} = {value}\n", path(raw))
}
