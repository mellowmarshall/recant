use super::Kernel;
use super::js::annotation;
use recant_syntax::host_layout::{Field, Kind, Layout};

pub(super) fn identifier(raw: &str) -> Result<(), String> {
    const RESERVED: &str = "break case catch class const continue debugger default delete do else enum export extends false finally for function if import in instanceof new null return super switch this throw true try typeof var void while with yield let static implements interface package private protected public await arguments eval any bigint boolean never number object string symbol undefined unknown type namespace readonly as from of async declare abstract override satisfies __proto__ constructor prototype toString valueOf hasOwnProperty RecantStop RecantStopCode RecantError State";
    if !raw.starts_with(|c: char| c.is_ascii_alphabetic())
        || !raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || raw.starts_with("recant_")
        || RESERVED.split_whitespace().any(|s| s == raw)
    {
        Err(format!(
            "unsupported JavaScript/TypeScript host identifier `{raw}`"
        ))
    } else {
        Ok(())
    }
}

pub(super) fn validate(layout: &Layout, prefix: &str, ty: &str) -> Result<(), String> {
    let reserved = [
        format!("{ty}State"),
        format!("create{ty}State"),
        format!("{prefix}_forward"),
        format!("{prefix}_backward"),
    ];
    for name in layout
        .records
        .iter()
        .map(|r| &r.name)
        .chain(layout.globals.iter().map(|f| &f.name))
        .chain(
            layout
                .records
                .iter()
                .flat_map(|r| r.fields.iter().map(|f| &f.name)),
        )
    {
        identifier(name)?;
        if reserved.contains(name) {
            return Err(format!(
                "host identifier `{name}` conflicts with binding API"
            ));
        }
    }
    Ok(())
}

fn scalar(t: &str) -> (&'static str, &'static str) {
    match t {
        "bool" => ("boolean", "false"),
        "i64" | "u64" => ("bigint", "0n"),
        _ => ("number", "0"),
    }
}

fn shape(kind: &Kind, k: &Kernel) -> (String, String) {
    match kind {
        Kind::Word(t) => {
            let (ty, value) = scalar(t);
            (ty.into(), value.into())
        }
        Kind::Record(t) => (
            t.clone(),
            defaults(
                &k.layout
                    .records
                    .iter()
                    .find(|r| r.name == *t)
                    .expect("host record")
                    .fields,
                k,
            ),
        ),
        Kind::Array(n, t) => array(*n, shape(&Kind::Word(t), k)),
        Kind::MultiArray(dims, t) => dims
            .iter()
            .rev()
            .fold(shape(&Kind::Word(t), k), |value, n| array(*n, value)),
        Kind::RecordArray(n, t) => array(*n, shape(&Kind::Record(t.clone()), k)),
    }
}

fn array(n: u32, (ty, value): (String, String)) -> (String, String) {
    (
        format!("{ty}[]"),
        format!("Array.from({{ length: {n} }}, () => ({value}))"),
    )
}

fn defaults(fields: &[Field], k: &Kernel) -> String {
    format!(
        "{{ {} }}",
        fields
            .iter()
            .map(|f| format!("{}: {}", f.name, shape(&f.kind, k).1))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn interface(name: &str, fields: &[Field], k: &Kernel, extras: &str) -> String {
    let mut out = format!("export interface {name} {{\n");
    for f in fields {
        out += &format!("{}: {};\n", f.name, shape(&f.kind, k).0);
    }
    out + extras + "}\n"
}

pub(super) fn records(k: &Kernel, ts: bool) -> String {
    let mut out = String::new();
    if ts {
        for r in &k.layout.records {
            out += &interface(&r.name, &r.fields, k, "");
        }
        out += &interface(
            &k.state(),
            &k.layout.globals,
            k,
            "recant_slots: number[];\nrecant_flags: number[];\n",
        );
    }
    let mut fields = k.layout.globals.clone();
    for (name, n) in [
        ("recant_slots", k.slots.max(1)),
        ("recant_flags", k.words.len().max(1)),
    ] {
        fields.push(Field {
            name: name.into(),
            kind: Kind::Array(n as u32, "u32"),
        });
    }
    out + &format!(
        "export function create{}(){} {{\nreturn {};\n}}\n",
        k.state(),
        annotation(ts, &k.state()),
        defaults(&fields, k)
    )
}

pub(super) fn validation(fields: &[Field], path: &str, k: &Kernel, depth: usize) -> String {
    let mut out = format!("recant_object({path});\n");
    for f in fields {
        out += &validate_kind(&f.kind, &format!("{path}.{}", f.name), k, depth);
    }
    out
}

fn validate_kind(kind: &Kind, path: &str, k: &Kernel, depth: usize) -> String {
    match kind {
        Kind::Word(t) => match *t {
            "bool" => format!("if (typeof {path} !== 'boolean') throw new RecantError(6);\n"),
            "i64" | "u64" => {
                let (min, max) = if *t == "i64" {
                    ("-9223372036854775808n", "9223372036854775807n")
                } else {
                    ("0n", "18446744073709551615n")
                };
                format!(
                    "if (typeof {path} !== 'bigint' || {path} < {min} || {path} > {max}) throw new RecantError(6);\n"
                )
            }
            _ => {
                let (min, max) = match *t {
                    "i8" => ("-128", "127"),
                    "u8" => ("0", "255"),
                    "i16" => ("-32768", "32767"),
                    "u16" => ("0", "65535"),
                    "i32" => ("-2147483648", "2147483647"),
                    _ => ("0", "4294967295"),
                };
                format!("recant_number({path}, {min}, {max});\n")
            }
        },
        Kind::Record(t) => validation(
            &k.layout
                .records
                .iter()
                .find(|r| r.name == *t)
                .expect("host record")
                .fields,
            path,
            k,
            depth,
        ),
        Kind::Array(n, t) => validate_array(*n, &Kind::Word(t), path, k, depth),
        Kind::RecordArray(n, t) => validate_array(*n, &Kind::Record(t.clone()), path, k, depth),
        Kind::MultiArray(dims, t) => {
            let inner = if dims.len() == 1 {
                Kind::Word(t)
            } else {
                Kind::MultiArray(dims[1..].to_vec(), t)
            };
            validate_array(dims[0], &inner, path, k, depth)
        }
    }
}

fn validate_array(n: u32, inner: &Kind, path: &str, k: &Kernel, depth: usize) -> String {
    let item = format!("recant_item{depth}");
    format!(
        "recant_array({path}, {n}, 2);\nfor (const {item} of {path}) {{\n{}}}\n",
        validate_kind(inner, &item, k, depth + 1)
    )
}

pub(super) fn runtime(ts: bool) -> String {
    let unknown = annotation(ts, "unknown");
    let number = annotation(ts, "number");
    let stop = annotation(ts, "RecantStopCode");
    format!(
        "function recant_object(value{unknown}) {{\nif (value === null || typeof value !== 'object' || (Object.getPrototypeOf(value) !== Object.prototype && Object.getPrototypeOf(value) !== null)) throw new RecantError(6);\n}}\nfunction recant_array(value{unknown}, size{number}, stop{stop}) {{\nif (!Array.isArray(value) || value.length !== size) throw new RecantError(stop);\n}}\nfunction recant_number(value{unknown}, min{number}, max{number}) {{\nif (typeof value !== 'number' || !Number.isInteger(value) || Object.is(value, -0) || value < min || value > max) throw new RecantError(6);\n}}\n"
    )
}
