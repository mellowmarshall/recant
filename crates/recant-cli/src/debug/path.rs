use super::cmd::index;
use super::cmd_types::Format;
use super::engine::Session;
use crate::named_store::{self, At, Segment, Tree};
use crate::named_store_render::{self as render, Part};
use recant_syntax::host_layout::{Field, Kind, Layout};
use std::cell::RefCell;

pub(super) type Host = Result<Layout, String>;

pub(super) struct Typed<'a> {
    tree: Tree<'a>,
    part: Part<'a>,
    canonical: String,
}

fn format_segments(segments: &[Segment]) -> String {
    segments
        .iter()
        .map(|seg| {
            let mut s = seg.name.clone();
            for i in &seg.index {
                s.push_str(&format!("[{i}]"));
            }
            s
        })
        .collect::<Vec<_>>()
        .join(".")
}

pub(super) fn layout(host: &Host) -> Result<&Layout, String> {
    host.as_ref()
        .map_err(|e| format!("typed paths are unavailable: {e}"))
}

pub(super) fn structured(path: &str) -> bool {
    path.contains(['.', '['])
}

pub(super) fn resolve<'a>(
    layout: &'a Layout,
    vars: &'a [String],
    path: &str,
) -> Result<Typed<'a>, String> {
    let segments = named_store::parse_path(path)?;
    let tree = Tree { layout, vars };
    let mut fields = layout.globals.as_slice();
    let mut at = At::default();
    for (i, seg) in segments.iter().enumerate() {
        let last = i + 1 == segments.len();
        let field = named_store::find(fields, &seg.name).ok_or_else(|| match i {
            0 => format!("unknown variable `{}`", seg.name),
            _ => format!("unknown field `{}`", seg.name),
        })?;
        let child = at.child(&field.name);
        let part = match &field.kind {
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
        return Ok(Typed {
            tree,
            part,
            canonical: format_segments(&segments),
        });
    }
    Err("empty path".into())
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

impl Typed<'_> {
    pub fn canonical(&self) -> &str {
        &self.canonical
    }

    pub fn scalar(&self) -> Option<&'static str> {
        match &self.part {
            Part::Field(field, _) => match field.kind {
                Kind::Word(ty) => Some(ty),
                _ => None,
            },
            Part::Array(_, [], ty, _) => Some(ty),
            _ => None,
        }
    }

    pub fn slots(&self) -> Result<Vec<usize>, String> {
        let seen = RefCell::new(Vec::new());
        let read = |slots: Vec<usize>| {
            let words = vec![0; slots.len()];
            seen.borrow_mut().extend(slots);
            words
        };
        render::part_text(&self.tree, &read, &self.part)?;
        Ok(seen.into_inner())
    }

    pub fn text(&self, words: &[u32]) -> Result<String, String> {
        render::part_text(&self.tree, &render::reader(words), &self.part)
    }
}

pub(super) fn show(s: &Session, host: &Host, path: Option<&str>) -> Result<String, String> {
    let layout = layout(host)?;
    let words = s.words();
    match path {
        None => Ok(render::decode(layout, &s.names, &words)?.human()),
        Some(path) => {
            let typed = resolve(layout, &s.names, path)?;
            Ok(format!("{} = {}\n", typed.canonical(), typed.text(&words)?))
        }
    }
}

fn park(s: &Session, slots: &[usize]) -> &'static str {
    let mark = slots
        .iter()
        .find_map(|slot| s.state.vars.get(*slot).and_then(|cell| cell.park));
    match mark {
        None => "",
        Some(false) => " park=peak",
        Some(true) => " park=NullZero",
    }
}

pub(super) fn formatted(format: Format, name: &str, bits: u64, width: u32, park: &str) -> String {
    match format {
        Format::Hex if width == 64 => format!("{name} = 0x{bits:016x}{park}\n"),
        Format::Hex => format!("{name} = 0x{bits:08x}{park}\n"),
        Format::Unsigned => format!("{name} = {bits}{park}\n"),
        Format::Signed => {
            let shift = 64 - width;
            format!("{name} = {}{park}\n", ((bits << shift) as i64) >> shift)
        }
        Format::Binary => format!("{name} = 0b{bits:0width$b}{park}\n", width = width as usize),
    }
}

pub(super) fn show_as(
    s: &Session,
    host: &Host,
    format: Format,
    target: &str,
) -> Result<String, String> {
    if let Some(addr) = target.strip_prefix("m[").and_then(|r| r.strip_suffix(']')) {
        let addr = index(addr)?;
        let word = s
            .state
            .mem
            .get(addr)
            .ok_or_else(|| format!("memory address `{target}` is out of range"))?;
        let name = format!("m[{addr}]");
        return Ok(formatted(format, &name, (*word).into(), 32, ""));
    }
    let typed = layout(host).and_then(|l| resolve(l, &s.names, target));
    let refused = || {
        format!(
            "format `/{}` applies to integer targets, not `{target}`",
            format.spec()
        )
    };
    match typed {
        Ok(t) => {
            let width = match t.scalar() {
                None | Some("bool") => return Err(refused()),
                Some("u8" | "i8") => 8,
                Some("u16" | "i16") => 16,
                Some("u64" | "i64") => 64,
                Some(_) => 32,
            };
            let slots = t.slots()?;
            let park = park(s, &slots);
            let words = render::reader(&s.words())(slots);
            let wide = words
                .iter()
                .rev()
                .fold(0u64, |acc, w| (acc << 32) | u64::from(*w));
            let bits = wide & (u64::MAX >> (64 - width));
            Ok(formatted(format, t.canonical(), bits, width, park))
        }
        Err(e) => match s.names.iter().position(|n| n == target) {
            Some(i) => Ok(formatted(
                format,
                target,
                s.state.vars[i].w.into(),
                32,
                park(s, &[i]),
            )),
            None if structured(target) => Err(e),
            None => Err("unknown variable or struct prefix".into()),
        },
    }
}
