use crate::named_store::{self, At, Segment, Tree};
use crate::named_store_render::{self as render, Part};
use recant_syntax::host_layout::{Field, Kind, Layout};
use std::cell::RefCell;

pub(super) type Scalar = Option<(&'static str, Vec<usize>)>;

fn canonical(segments: &[Segment]) -> String {
    let parts: Vec<String> = segments
        .iter()
        .map(|seg| {
            let index: String = seg.index.iter().map(|i| format!("[{i}]")).collect();
            format!("{}{index}", seg.name)
        })
        .collect();
    parts.join(".")
}

fn record_fields<'a>(layout: &'a Layout, record: &str) -> Result<&'a [Field], String> {
    layout
        .records
        .iter()
        .find(|r| r.name == record)
        .map(|r| r.fields.as_slice())
        .ok_or_else(|| format!("record `{record}` is not in the host layout"))
}

fn slice<'a>(
    field: &'a Field,
    parent: &At,
    at: At,
    shape: &'a [u32],
    ty: &'static str,
    seg: &Segment,
) -> Result<Part<'a>, String> {
    if seg.index.is_empty() {
        return Ok(Part::Field(field, parent.clone()));
    }
    if seg.index.len() > shape.len() {
        return Err(named_store::dims(&seg.name, shape.len(), seg.index.len()));
    }
    let mut flat = 0;
    for (axis, (&i, &n)) in seg.index.iter().zip(shape).enumerate() {
        if i >= n {
            return Err(named_store::bounds(&seg.name, axis, i, n));
        }
        flat = flat * n + i;
    }
    Ok(Part::Array(at, &shape[seg.index.len()..], ty, flat))
}

fn part<'a>(layout: &'a Layout, segments: &[Segment]) -> Result<Part<'a>, String> {
    let mut fields = layout.globals.as_slice();
    let mut at = At::default();
    for (i, seg) in segments.iter().enumerate() {
        let last = i + 1 == segments.len();
        let field = named_store::find(fields, &seg.name).ok_or_else(|| match i {
            0 => format!("unknown variable `{}`", seg.name),
            _ => format!("unknown field `{}`", seg.name),
        })?;
        let child = at.child(&field.name);
        let found = match &field.kind {
            Kind::Word(_) if seg.index.is_empty() => Part::Field(field, at.clone()),
            Kind::Word(ty) => return Err(format!("`{}` is a {ty} scalar, not an array", seg.name)),
            Kind::Array(n, ty) => slice(field, &at, child, std::slice::from_ref(n), ty, seg)?,
            Kind::MultiArray(shape, ty) => slice(field, &at, child, shape, ty, seg)?,
            Kind::Record(record) => {
                if !seg.index.is_empty() {
                    return Err(format!("`{}` is a record, not an array", seg.name));
                }
                if !last {
                    at = child.into_record(None);
                    fields = record_fields(layout, record)?;
                    continue;
                }
                Part::Field(field, at.clone())
            }
            Kind::RecordArray(n, record) => match seg.index[..] {
                [] if last => Part::Field(field, at.clone()),
                [] => {
                    return Err(format!(
                        "`{}` is an array of {n} records: select an element with [i]",
                        seg.name
                    ));
                }
                [row] if row < *n => {
                    let element = child.into_record(Some(row));
                    if last {
                        Part::Record(record, element)
                    } else {
                        at = element;
                        fields = record_fields(layout, record)?;
                        continue;
                    }
                }
                [row] => return Err(named_store::bounds(&seg.name, 0, row, *n)),
                _ => return Err(named_store::dims(&seg.name, 1, seg.index.len())),
            },
        };
        if !last {
            return Err(format!("`{}` has no fields", seg.name));
        }
        return Ok(found);
    }
    Err("empty path".into())
}

pub(super) fn show(
    layout: &Layout,
    vars: &[String],
    words: &[u32],
    path: &str,
) -> Result<(String, String), String> {
    let segments = named_store::parse_path(path)?;
    let found = part(layout, &segments)?;
    let tree = Tree { layout, vars };
    let value = render::part_text(&tree, &render::reader(words), &found)?;
    Ok((canonical(&segments), value))
}

#[doc = "The canonical name of `path` and, when it names one scalar, its declared type and store slots."]
pub(super) fn scalar(
    layout: &Layout,
    vars: &[String],
    path: &str,
) -> Result<(String, Scalar), String> {
    let segments = named_store::parse_path(path)?;
    let found = part(layout, &segments)?;
    let ty = match &found {
        Part::Field(field, _) => match field.kind {
            Kind::Word(ty) => Some(ty),
            _ => None,
        },
        Part::Array(_, [], ty, _) => Some(*ty),
        _ => None,
    };
    let Some(ty) = ty else {
        return Ok((canonical(&segments), None));
    };
    let seen = RefCell::new(Vec::new());
    let read = |slots: Vec<usize>| {
        let words = vec![0; slots.len()];
        seen.borrow_mut().extend(slots);
        words
    };
    render::part_text(&Tree { layout, vars }, &read, &found)?;
    Ok((canonical(&segments), Some((ty, seen.into_inner()))))
}
