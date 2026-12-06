use super::{Cell, Kernel};
use recant_syntax::host_layout::{Field, Kind, Layout};
use std::collections::BTreeSet;

pub(super) fn name(raw: &str) -> String {
    let mut out = raw.to_string();
    out[..1].make_ascii_uppercase();
    out
}

pub(super) fn identifier(raw: &str) -> Result<(), String> {
    const RESERVED: &str = "break default func interface select case defer go map struct chan else goto package switch const fallthrough if range type continue for import return var any append bool byte cap clear close comparable complex complex64 complex128 copy delete error false float32 float64 imag int int8 int16 int32 int64 iota len make max min new nil panic print println real recover rune string true uint uint8 uint16 uint32 uint64 uintptr init";
    const API: &str = "State Stop StopOk StopSAssert StopSMem StopSHorizon StopSParked StopSNull StopSCheck Forward Backward RecantSlots RecantFlags RecantEmpty";
    if !raw.starts_with(|c: char| c.is_ascii_alphabetic())
        || !raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || raw.starts_with("recant_")
        || RESERVED.split_whitespace().any(|s| s == raw)
        || API.split_whitespace().any(|s| s == raw)
    {
        Err(format!("unsupported Go host identifier `{raw}`"))
    } else {
        Ok(())
    }
}

pub(super) fn package(raw: &str) -> Result<(), String> {
    identifier(raw)?;
    if raw == "main"
        || !raw
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        Err(format!("unsupported Go package identifier `{raw}`"))
    } else {
        Ok(())
    }
}

fn distinct<'a>(names: impl Iterator<Item = &'a str>, reserved: &str) -> Result<(), String> {
    let mut taken = BTreeSet::new();
    for raw in names {
        identifier(raw)?;
        if reserved.split_whitespace().any(|s| s == name(raw)) {
            return Err(format!(
                "Go exported identifier conflicts with binding API: {raw}"
            ));
        }
        if !taken.insert(name(raw)) {
            return Err(format!("Go capitalization collision for `{raw}`"));
        }
    }
    Ok(())
}

pub(super) fn validate(layout: &Layout) -> Result<(), String> {
    distinct(
        layout.records.iter().map(|r| r.name.as_str()),
        "State Stop StopOk StopSAssert StopSMem StopSHorizon StopSParked StopSNull StopSCheck Forward Backward RecantSlots RecantFlags RecantEmpty",
    )?;
    distinct(
        layout.globals.iter().map(|f| f.name.as_str()),
        "RecantSlots RecantFlags RecantEmpty",
    )?;
    for r in &layout.records {
        distinct(r.fields.iter().map(|f| f.name.as_str()), "")?;
    }
    Ok(())
}

fn scalar(ty: &str) -> &'static str {
    match ty {
        "bool" => "bool",
        "i8" => "int8",
        "u8" => "uint8",
        "i16" => "int16",
        "u16" => "uint16",
        "i32" => "int32",
        "i64" => "int64",
        "u64" => "uint64",
        _ => "uint32",
    }
}

fn declaration(f: &Field) -> String {
    let ty = match &f.kind {
        Kind::Word(t) => scalar(t).into(),
        Kind::Array(n, t) => format!("[{n}]{}", scalar(t)),
        Kind::MultiArray(dims, t) => dims
            .iter()
            .rev()
            .fold(scalar(t).into(), |ty, n| format!("[{n}]{ty}")),
        Kind::Record(t) => name(t),
        Kind::RecordArray(n, t) => format!("[{n}]{}", name(t)),
    };
    format!("{} {ty}\n", name(&f.name))
}

fn record(raw: &str, fields: &[Field], extras: &str) -> String {
    let mut out = format!("type {} struct {{\n", name(raw));
    for f in fields {
        out += &declaration(f);
    }
    out + extras + "}\n"
}

pub(super) fn records(k: &Kernel) -> String {
    let mut out = String::new();
    let mut emitted = BTreeSet::new();
    for r in &k.layout.records {
        emit_record(&r.name, k, &mut emitted, &mut out);
    }
    let extras = format!(
        "RecantSlots [{}]uint32\nRecantFlags [{}]uint32\n",
        k.slots.max(1),
        k.words.len().max(1)
    );
    out + &record("State", &k.layout.globals, &extras)
}

fn emit_record(raw: &str, k: &Kernel, emitted: &mut BTreeSet<String>, out: &mut String) {
    if !emitted.insert(raw.to_owned()) {
        return;
    }
    let r = k
        .layout
        .records
        .iter()
        .find(|r| r.name == raw)
        .expect("host record");
    for field in &r.fields {
        if let Kind::Record(t) | Kind::RecordArray(_, t) = &field.kind {
            emit_record(t, k, emitted, out);
        }
    }
    *out += &record(&r.name, &r.fields, "");
}

fn path(raw: &str) -> String {
    raw.split('.')
        .map(|part| {
            if let Some(rest) = part.strip_prefix("recant_slots") {
                format!("RecantSlots{rest}")
            } else {
                name(part)
            }
        })
        .collect::<Vec<_>>()
        .join(".")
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

pub(super) fn load(cell: &Cell, k: &Kernel) -> String {
    match cell {
        Cell::Zero => "0".into(),
        Cell::Word(p) if word_type(p, k) == "bool" => format!("recantBoolToU32(s.{})", path(p)),
        Cell::Word(p) | Cell::Low(p) => format!("uint32(s.{})", path(p)),
        Cell::High { path: p, .. } => format!("uint32(uint64(s.{}) >> 32)", path(p)),
    }
}

pub(super) fn store(cell: &Cell, bank: &str, i: usize, k: &Kernel) -> String {
    let (raw, value) = match cell {
        Cell::Zero | Cell::Low(_) => return String::new(),
        Cell::Word(p) => {
            let value = if word_type(p, k) == "bool" {
                format!("{bank}[{i}] != 0")
            } else {
                format!("{}({bank}[{i}])", scalar(word_type(p, k)))
            };
            (p, value)
        }
        Cell::High { path, signed } => (
            path,
            format!(
                "{}(uint64({bank}[{}]) | (uint64({bank}[{i}]) << 32))",
                if *signed { "int64" } else { "uint64" },
                i - 1
            ),
        ),
    };
    format!("s.{} = {value}\n", path(raw))
}
