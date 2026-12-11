use crate::named_store::{At, Tree};
use recant_syntax::host_layout::{Field, Kind, Layout};
use recant_syntax::render::string;

enum Value {
    Int(i128),
    Bool(bool),
    List(Vec<Value>),
    Tuple(Vec<Value>),
    Record(Vec<(String, Value)>),
}

pub(crate) struct Named {
    globals: Vec<(String, Value)>,
}

pub(crate) type Read<'r> = dyn Fn(Vec<usize>) -> Vec<u32> + 'r;

pub(crate) enum Part<'a> {
    Field(&'a Field, At),
    Record(&'a str, At),
    Array(At, &'a [u32], &'static str, u32),
}

pub(crate) fn decode(layout: &Layout, vars: &[String], words: &[u32]) -> Result<Named, String> {
    let tree = Tree { layout, vars };
    let read = reader(words);
    let globals = layout
        .globals
        .iter()
        .map(|f| Ok((f.name.clone(), value(&tree, &read, f, &At::default())?)))
        .collect::<Result<_, String>>()?;
    Ok(Named { globals })
}

pub(crate) fn reader(words: &[u32]) -> impl Fn(Vec<usize>) -> Vec<u32> + '_ {
    |slots| {
        slots
            .into_iter()
            .map(|s| words.get(s).copied().unwrap_or(0))
            .collect()
    }
}

pub(crate) fn part_text(
    tree: &Tree<'_>,
    read: &Read<'_>,
    part: &Part<'_>,
) -> Result<String, String> {
    let v = match part {
        Part::Field(field, parent) => value(tree, read, field, parent)?,
        Part::Record(record, at) => record_value(tree, read, record, at.clone())?,
        Part::Array(at, shape, ty, prefix) => array(tree, read, at, shape, ty, *prefix)?,
    };
    Ok(human(&v))
}

fn value(tree: &Tree<'_>, read: &Read<'_>, field: &Field, parent: &At) -> Result<Value, String> {
    let at = parent.child(&field.name);
    Ok(match &field.kind {
        Kind::Word(ty) => scalar(ty, &read(tree.scalar(&at)?)),
        Kind::Array(n, ty) => array(tree, read, &at, &[*n], ty, 0)?,
        Kind::MultiArray(shape, ty) => array(tree, read, &at, shape, ty, 0)?,
        Kind::Record(record) => record_value(tree, read, record, at.into_record(None))?,
        Kind::RecordArray(n, record) => Value::List(
            (0..*n)
                .map(|row| record_value(tree, read, record, at.clone().into_record(Some(row))))
                .collect::<Result<_, _>>()?,
        ),
    })
}

fn record_value(tree: &Tree<'_>, read: &Read<'_>, record: &str, at: At) -> Result<Value, String> {
    let fields = tree.fields(record)?;
    let tuple = record.starts_with("Tuple")
        && fields
            .iter()
            .enumerate()
            .all(|(i, f)| f.name == format!("f{i}"));
    let values = fields
        .iter()
        .map(|f| Ok((f.name.clone(), value(tree, read, f, &at)?)))
        .collect::<Result<Vec<_>, String>>()?;
    Ok(match tuple {
        true => Value::Tuple(values.into_iter().map(|(_, v)| v).collect()),
        false => Value::Record(values),
    })
}

fn array(
    tree: &Tree<'_>,
    read: &Read<'_>,
    at: &At,
    shape: &[u32],
    ty: &str,
    prefix: u32,
) -> Result<Value, String> {
    let Some((&n, rest)) = shape.split_first() else {
        return Ok(scalar(ty, &read(tree.element(&at.path, prefix)?)));
    };
    Ok(Value::List(
        (0..n)
            .map(|i| array(tree, read, at, rest, ty, prefix * n + i))
            .collect::<Result<_, _>>()?,
    ))
}

fn scalar(ty: &str, w: &[u32]) -> Value {
    let lo = w.first().copied().unwrap_or(0);
    let wide = u64::from(lo) | (u64::from(w.get(1).copied().unwrap_or(0)) << 32);
    Value::Int(match ty {
        "bool" => return Value::Bool(lo != 0),
        "u8" => (lo as u8).into(),
        "i8" => (lo as u8 as i8).into(),
        "u16" => (lo as u16).into(),
        "i16" => (lo as u16 as i16).into(),
        "i32" => (lo as i32).into(),
        "u64" => wide.into(),
        "i64" => (wide as i64).into(),
        _ => lo.into(),
    })
}

pub(crate) fn scalar_text(ty: &str, words: &[u32]) -> String {
    human(&scalar(ty, words))
}

pub(crate) fn scalar_int(ty: &str, words: &[u32]) -> i128 {
    match scalar(ty, words) {
        Value::Int(n) => n,
        Value::Bool(b) => b.into(),
        _ => 0,
    }
}

fn human(v: &Value) -> String {
    let list = |vs: &[Value]| vs.iter().map(human).collect::<Vec<_>>().join(", ");
    match v {
        Value::Int(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::List(vs) => format!("[{}]", list(vs)),
        Value::Tuple(vs) => format!("({})", list(vs)),
        Value::Record(fs) => {
            let fields: Vec<_> = fs
                .iter()
                .map(|(k, v)| format!("{k}: {}", human(v)))
                .collect();
            format!("{{ {} }}", fields.join(", "))
        }
    }
}

fn json(v: &Value) -> String {
    let list = |vs: &[Value]| vs.iter().map(json).collect::<Vec<_>>().join(",");
    match v {
        Value::Int(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::List(vs) | Value::Tuple(vs) => format!("[{}]", list(vs)),
        Value::Record(fs) => object(fs),
    }
}

fn object(fields: &[(String, Value)]) -> String {
    let fields: Vec<_> = fields
        .iter()
        .map(|(k, v)| format!("{}:{}", string(k), json(v)))
        .collect();
    format!("{{{}}}", fields.join(","))
}

impl Named {
    pub(crate) fn human(&self) -> String {
        if self.globals.is_empty() {
            return "(no globals)\n".into();
        }
        self.globals
            .iter()
            .map(|(k, v)| format!("{k} = {}\n", human(v)))
            .collect()
    }

    pub(crate) fn line(&self) -> String {
        let fields: Vec<_> = (self.globals.iter())
            .map(|(k, v)| format!("{k}: {}", human(v)))
            .collect();
        match fields.is_empty() {
            true => "{}".into(),
            false => format!("{{ {} }}", fields.join(", ")),
        }
    }

    pub(crate) fn json(&self) -> String {
        object(&self.globals)
    }
}

pub(crate) fn report(
    layout: &Layout,
    vars: &[String],
    words: Option<&[u32]>,
    json: bool,
) -> Result<String, crate::exit::Exit> {
    let named = words
        .map(|w| decode(layout, vars, w))
        .transpose()
        .map_err(|e| crate::stages::fail(crate::exit::Exit::Internal, format!("--named: {e}")))?;
    Ok(match (named, json) {
        (Some(n), true) => format!(",\"named\":{}", n.json()),
        (None, true) => ",\"named\":null".into(),
        (Some(n), false) => n.human(),
        (None, false) => String::new(),
    })
}

pub(crate) fn run(
    file: &str,
    src: &str,
    m: &recant_mir::ir::Module,
    opts: &crate::args::RunOpts,
    input: &[u32],
) -> Result<crate::exit::Exit, crate::exit::Exit> {
    let layout = crate::named_store::layout_src(file, src)?;
    let (line, exit, last) = crate::stages::outcome(m, opts, input)?;
    let named = report(&layout, &m.vars, last.as_deref(), false)?;
    crate::stages::say(&format!("{line}\n{named}"))?;
    Ok(exit)
}
