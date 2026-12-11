use crate::args::{HINT, RunOpts};
use crate::exit::Exit;
use crate::named_enum::{self, Value};
use crate::stages::{self, fail};
use recant_mir::ir::Module;
use recant_syntax::host_layout::{Field, Kind, Layout};

pub(crate) type Set = (String, String);

pub(crate) fn sets<'a>(
    specs: impl IntoIterator<Item = &'a str>,
    store: bool,
) -> Result<Vec<Set>, String> {
    let sets = specs
        .into_iter()
        .map(parse_set)
        .collect::<Result<Vec<_>, _>>()?;
    if store && !sets.is_empty() {
        return Err("--set cannot be combined with --store".into());
    }
    Ok(sets)
}

fn parse_set(spec: &str) -> Result<Set, String> {
    let (path, value) = spec
        .split_once('=')
        .ok_or_else(|| format!("--set `{spec}`: expected PATH=VALUE"))?;
    if path.trim().is_empty() {
        return Err(format!("--set `{spec}`: empty path"));
    }
    if value.trim().is_empty() {
        return Err(format!("--set `{spec}`: empty value"));
    }
    Ok((path.trim().to_owned(), value.trim().to_owned()))
}

pub(crate) fn layout_src(file: &str, src: &str) -> Result<Layout, Exit> {
    layout_src_with(file, src, &|p| std::fs::read_to_string(p))
}

fn layout_src_with(
    file: &str,
    src: &str,
    read: &(dyn Fn(&std::path::Path) -> std::io::Result<String> + Sync),
) -> Result<Layout, Exit> {
    recant_syntax::host_layout::read_file_tagged_with(std::path::Path::new(file), src, false, read)
        .map_err(|ds| {
            stages::report(file, &ds, src);
            Exit::Diagnostics
        })
}

pub(crate) fn resolve_src(
    file: &str,
    src: &str,
    m: &Module,
    sets: &[Set],
    o: &RunOpts,
) -> Result<RunOpts, Exit> {
    resolve_src_on("", file, src, m, sets, o, &|p| std::fs::read_to_string(p))
}

#[doc = "Resolve `--set` and declared array storage from single-pass compilation products without re-parsing."]
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_prepared(
    file: &str,
    src: &str,
    m: &Module,
    sets: &[Set],
    o: &RunOpts,
    arrays: &[recant_ast::contracts::Region],
    layout: Option<&recant_syntax::contracts::CapturedLayout>,
    read: &(dyn Fn(&std::path::Path) -> std::io::Result<String> + Sync),
) -> Result<RunOpts, Exit> {
    if sets.is_empty() {
        if o.store.is_some() || !stages::uses_memory(m) {
            return Ok(o.clone());
        }
        let words = arrays
            .iter()
            .map(|r| r.base.saturating_add(r.len))
            .max()
            .unwrap_or(0);
        return Ok(memory_store(m, o, words));
    }
    let owned;
    let layout = match layout {
        Some(Ok(layout)) => layout,
        Some(Err(ds)) => {
            stages::report(file, ds, src);
            return Err(Exit::Diagnostics);
        }
        None => {
            owned = layout_src_with(file, src, read)?;
            &owned
        }
    };
    apply_sets("", layout, m, sets, o)
}

pub(crate) fn resolve_on(
    side: &str,
    file: &str,
    m: &Module,
    sets: &[Set],
    o: &RunOpts,
) -> Result<RunOpts, Exit> {
    if sets.is_empty() && (o.store.is_some() || !stages::uses_memory(m)) {
        return Ok(o.clone());
    }
    let src = match std::fs::read_to_string(file) {
        Ok(src) => src,
        Err(_) if sets.is_empty() => return Ok(o.clone()),
        Err(e) => return Err(fail(Exit::Io, format!("{file}: {e}"))),
    };
    resolve_src_on(side, file, &src, m, sets, o, &|p| {
        std::fs::read_to_string(p)
    })
}

fn resolve_src_on(
    side: &str,
    file: &str,
    src: &str,
    m: &Module,
    sets: &[Set],
    o: &RunOpts,
    read: &(dyn Fn(&std::path::Path) -> std::io::Result<String> + Sync),
) -> Result<RunOpts, Exit> {
    if sets.is_empty() {
        if o.store.is_some() || !stages::uses_memory(m) {
            return Ok(o.clone());
        }
        return Ok(memory_store(
            m,
            o,
            declared_memory_src_with(file, src, read),
        ));
    }
    let layout = layout_src_with(file, src, read)?;
    apply_sets(side, &layout, m, sets, o)
}

fn memory_store(m: &Module, o: &RunOpts, words: u32) -> RunOpts {
    let store = (words > 0).then(|| vec![0; m.vars.len() + words as usize]);
    RunOpts { store, ..o.clone() }
}

fn apply_sets(
    side: &str,
    layout: &Layout,
    m: &Module,
    sets: &[Set],
    o: &RunOpts,
) -> Result<RunOpts, Exit> {
    let mut store = build(layout, &m.vars, sets)
        .map_err(|e| fail(Exit::Usage, format!("--set {side}{e} {HINT}")))?;
    if !stages::uses_memory(m) {
        store.truncate(m.vars.len());
    }
    Ok(RunOpts {
        store: Some(store),
        ..o.clone()
    })
}

pub(crate) fn declared_memory(file: &str) -> u32 {
    let Ok(src) = std::fs::read_to_string(file) else {
        return 0;
    };
    declared_memory_src_with(file, &src, &|p| std::fs::read_to_string(p))
}

fn declared_memory_src_with(
    file: &str,
    src: &str,
    read: &(dyn Fn(&std::path::Path) -> std::io::Result<String> + Sync),
) -> u32 {
    recant_syntax::host_layout::read_file_tagged_with(std::path::Path::new(file), src, false, read)
        .map_or(0, |layout| memory(&layout))
}

fn memory(layout: &Layout) -> u32 {
    layout
        .arrays
        .iter()
        .map(|(_, base, len)| base.saturating_add(*len))
        .max()
        .unwrap_or(0)
}

pub(crate) fn blank(layout: &Layout, vars: &[String]) -> Vec<u32> {
    vec![0; vars.len() + memory(layout) as usize]
}

fn build(layout: &Layout, vars: &[String], sets: &[Set]) -> Result<Vec<u32>, String> {
    let mut store = blank(layout, vars);
    for (path, value) in sets {
        let (ty, slots) = slots(layout, vars, path).map_err(|e| format!("`{path}`: {e}"))?;
        let words =
            named_enum::parse(ty, path, value).map_err(|e| format!("`{path}={value}`: {e}"))?;
        write(&mut store, &slots, &words)?;
    }
    Ok(store)
}

pub(crate) fn slots<'a>(
    layout: &'a Layout,
    vars: &'a [String],
    path: &str,
) -> Result<(Value<'a>, Vec<usize>), String> {
    let tree = Tree { layout, vars };
    parse_path(path).and_then(|segments| tree.locate(&segments, path))
}

pub(crate) fn write(store: &mut [u32], slots: &[usize], words: &[u32]) -> Result<(), String> {
    for (&slot, &word) in slots.iter().zip(words) {
        *store.get_mut(slot).ok_or("a slot outside the store")? = word;
    }
    Ok(())
}

pub(crate) struct Segment {
    pub(crate) name: String,
    pub(crate) index: Vec<u32>,
}

pub(crate) fn parse_path(path: &str) -> Result<Vec<Segment>, String> {
    path.split('.')
        .map(|part| {
            let (name, mut rest) = part.split_at(part.find('[').unwrap_or(part.len()));
            if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                return Err(format!("malformed path segment `{part}`"));
            }
            let mut index = Vec::new();
            while !rest.is_empty() {
                let (i, tail) = rest
                    .strip_prefix('[')
                    .and_then(|r| r.split_once(']'))
                    .ok_or_else(|| format!("malformed index in `{part}`"))?;
                if !i.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(format!("index `{i}` is not a non-negative integer"));
                }
                index.push(i.parse().map_err(|_| format!("index `{i}` is too large"))?);
                rest = tail;
            }
            Ok(Segment {
                name: name.to_owned(),
                index,
            })
        })
        .collect()
}

#[derive(Clone, Default)]
pub(crate) struct At {
    pub(crate) path: String,
    pub(crate) row: Option<u32>,
}

impl At {
    pub(crate) fn child(&self, name: &str) -> At {
        let mut path = self.path.clone();
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(name);
        At {
            path,
            row: self.row,
        }
    }

    pub(crate) fn into_record(mut self, row: Option<u32>) -> At {
        if row.is_some() {
            self.path.push_str("[]");
        }
        self.row = row.or(self.row);
        self
    }
}

pub(crate) struct Tree<'a> {
    pub(crate) layout: &'a Layout,
    pub(crate) vars: &'a [String],
}

impl<'a> Tree<'a> {
    pub(crate) fn fields(&self, record: &str) -> Result<&'a [Field], String> {
        self.layout
            .records
            .iter()
            .find(|r| r.name == record)
            .map(|r| r.fields.as_slice())
            .ok_or_else(|| format!("record `{record}` is not in the host layout"))
    }

    fn var(&self, core: &str) -> Result<usize, String> {
        self.vars
            .iter()
            .position(|v| v == core)
            .ok_or_else(|| format!("`{core}` has no slot in the lowered program"))
    }

    pub(crate) fn scalar(&self, at: &At) -> Result<Vec<usize>, String> {
        if let Some(row) = at.row {
            return self.element(&at.path, row);
        }
        if let Some(w) = self.layout.wide_scalars.iter().find(|w| w.path == at.path) {
            return w.words.iter().map(|core| self.var(core)).collect();
        }
        let (core, _) = self
            .layout
            .scalar_leaves
            .iter()
            .find(|(_, p)| *p == at.path)
            .ok_or_else(|| format!("`{}` is not a host scalar", at.path))?;
        Ok(vec![self.var(core)?])
    }

    pub(crate) fn element(&self, path: &str, flat: u32) -> Result<Vec<usize>, String> {
        let (core, _, _) = self
            .layout
            .array_leaves
            .iter()
            .find(|(_, p, _)| p == path)
            .ok_or_else(|| format!("`{path}` is not a host array"))?;
        let (_, base, _) = self
            .layout
            .arrays
            .iter()
            .find(|(name, _, _)| name == core)
            .ok_or_else(|| format!("`{path}` has no memory region"))?;
        let width = if self.layout.wide_arrays.iter().any(|(c, _)| c == core) {
            2
        } else {
            1
        };
        let start = self.vars.len() + (base + flat * width) as usize;
        Ok((start..start + width as usize).collect())
    }

    fn locate(&self, segments: &[Segment], path: &str) -> Result<(Value<'a>, Vec<usize>), String> {
        let mut fields = self.layout.globals.as_slice();
        let mut at = At::default();
        let mut parent = None;
        for (i, seg) in segments.iter().enumerate() {
            let last = i + 1 == segments.len();
            let field = find(fields, &seg.name).ok_or_else(|| match i {
                0 => format!("unknown variable `{}`", seg.name),
                _ => format!("unknown field `{}`", seg.name),
            })?;
            at = at.child(&field.name);
            let indexed = |what: &str| match seg.index.is_empty() {
                true => Ok(()),
                false => Err(format!("`{}` is {what}, not an array", seg.name)),
            };
            match &field.kind {
                Kind::Word(ty) => {
                    indexed(&format!("a {ty} scalar"))?;
                    if !last {
                        return Err(format!("`{}` is a {ty} scalar with no fields", seg.name));
                    }
                    let value = match parent {
                        Some(info) if field.name == "tag" => Value::EnumTag(info),
                        _ => Value::Scalar(ty),
                    };
                    return Ok((value, self.scalar(&at)?));
                }
                Kind::Array(n, ty) => return self.array(&at, &[*n], ty, seg, last),
                Kind::MultiArray(dims, ty) => return self.array(&at, dims, ty, seg, last),
                Kind::Record(record) => {
                    indexed("a record")?;
                    at = at.into_record(None);
                    fields = self.fields(record)?;
                    parent = named_enum::info(self.layout, record);
                }
                Kind::RecordArray(n, record) => {
                    let row = match seg.index[..] {
                        [row] if row < *n => row,
                        [row] => return Err(bounds(&seg.name, 0, row, *n)),
                        [] => {
                            return Err(format!(
                                "`{}` is an array of {n} records: select an element with [i]",
                                seg.name
                            ));
                        }
                        _ => return Err(dims(&seg.name, 1, seg.index.len())),
                    };
                    at = at.into_record(Some(row));
                    fields = self.fields(record)?;
                    parent = named_enum::info(self.layout, record);
                }
            }
            if let (true, Some(info)) = (last, parent) {
                return named_enum::whole(self, info, at, path);
            }
            if last {
                return Err(format!(
                    "`{}` is a record: select one scalar field",
                    seg.name
                ));
            }
        }
        Err("empty path".into())
    }

    fn array(
        &self,
        at: &At,
        shape: &[u32],
        ty: &'static str,
        seg: &Segment,
        last: bool,
    ) -> Result<(Value<'a>, Vec<usize>), String> {
        if !last {
            return Err(format!("`{}` is an array of {ty} with no fields", seg.name));
        }
        if seg.index.is_empty() {
            return Err(format!(
                "`{}` is an array: select one element with {}",
                seg.name,
                "[i]".repeat(shape.len())
            ));
        }
        if seg.index.len() != shape.len() {
            return Err(dims(&seg.name, shape.len(), seg.index.len()));
        }
        let mut flat = 0;
        for (axis, (&i, &n)) in seg.index.iter().zip(shape).enumerate() {
            if i >= n {
                return Err(bounds(&seg.name, axis, i, n));
            }
            flat = flat * n + i;
        }
        Ok((Value::Scalar(ty), self.element(&at.path, flat)?))
    }
}

pub(crate) fn find<'a>(fields: &'a [Field], name: &str) -> Option<&'a Field> {
    let tuple = name
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| format!("f{name}"));
    fields
        .iter()
        .find(|f| f.name == name || tuple.as_deref() == Some(f.name.as_str()))
}

pub(crate) fn bounds(name: &str, axis: usize, i: u32, n: u32) -> String {
    format!("index {i} is out of bounds for axis {axis} of `{name}` (length {n})")
}

pub(crate) fn dims(name: &str, want: usize, got: usize) -> String {
    format!("`{name}` has {want} dimension(s) but {got} index(es) were given")
}

pub(crate) fn range(ty: &str) -> (i128, i128) {
    match ty {
        "u8" => (0, u8::MAX.into()),
        "i8" => (i8::MIN.into(), i8::MAX.into()),
        "u16" => (0, u16::MAX.into()),
        "i16" => (i16::MIN.into(), i16::MAX.into()),
        "i32" => (i32::MIN.into(), i32::MAX.into()),
        "u64" => (0, u64::MAX.into()),
        "i64" => (i64::MIN.into(), i64::MAX.into()),
        _ => (0, u32::MAX.into()),
    }
}

pub(crate) fn integer(v: &str) -> Option<i128> {
    let (negative, body) = v.strip_prefix('-').map_or((false, v), |b| (true, b));
    let (digits, radix) = match body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        Some(hex) => (hex, 16),
        None => (body, 10),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let magnitude = u128::from_str_radix(digits, radix)
        .ok()
        .and_then(|m| i128::try_from(m).ok())
        .unwrap_or(i128::MAX);
    Some(if negative { -magnitude } else { magnitude })
}

pub(crate) fn parse_value(ty: &str, v: &str) -> Result<Vec<u32>, String> {
    if ty == "bool" {
        return match v {
            "true" | "1" => Ok(vec![1]),
            "false" | "0" => Ok(vec![0]),
            _ => Err(format!("`{v}` is not a bool: true, false, 0 or 1")),
        };
    }
    let (lo, hi) = range(ty);
    let n = integer(v).ok_or_else(|| format!("`{v}` is not a decimal or 0x hex integer"))?;
    if !(lo..=hi).contains(&n) {
        return Err(format!("{v} is out of range for {ty} ({lo}..={hi})"));
    }
    let bits = n as u64;
    Ok(match ty {
        "u64" | "i64" => vec![bits as u32, (bits >> 32) as u32],
        _ => vec![bits as u32],
    })
}
