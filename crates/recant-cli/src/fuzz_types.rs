use super::enums::{Enums, Role};
use crate::named_enum;
use crate::named_runs::Names;
use crate::named_store::{At, Set, Tree, slots};
use recant_ast::contracts::Subject;
use recant_syntax::host_enums::PayloadSlot;
use recant_syntax::host_layout::{Field, Kind as Shape, Layout};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Raw,
    High,
    Bool,
    Small { bits: u32, signed: bool },
    Wide { hi: usize, signed: bool },
}

#[derive(Clone, Copy)]
pub(super) enum Shrink {
    Skip,
    Unsigned,
    Signed,
    Wide { hi: usize, signed: bool },
}

pub(super) struct Generator(pub(super) u64);

impl Generator {
    pub(super) fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as u32
    }

    fn edge(i: u64) -> u32 {
        match i % 52 {
            0 => 0,
            1 => 1,
            2 => 2,
            3 => u32::MAX,
            4 => i32::MIN as u32,
            5 => i32::MAX as u32,
            6..=37 => 1 << (i % 52 - 6),
            k => (k - 35) as u32,
        }
    }

    fn raw(&mut self, attempt: u64) -> u32 {
        if attempt < 52 {
            Self::edge(attempt)
        } else if self.next().is_multiple_of(2) {
            Self::edge(u64::from(self.next()))
        } else {
            self.next()
        }
    }

    pub(super) fn pick<T: Copy>(
        &mut self,
        attempt: u64,
        edges: &[T],
        random: impl FnOnce(&mut Self) -> T,
    ) -> T {
        if attempt < 52 {
            edges[attempt as usize % edges.len()]
        } else if self.next().is_multiple_of(2) {
            edges[self.next() as usize % edges.len()]
        } else {
            random(self)
        }
    }

    pub(super) fn small(&mut self, attempt: u64, bits: u32, signed: bool) -> u32 {
        let max = u32::MAX >> (32 - bits);
        let half = 1u32 << (bits - 1);
        let negative = [0, 1, u32::MAX, half - 1, half.wrapping_neg()];
        let positive = [0, 1, 2, half - 1, half, max - 1, max];
        let edges: &[u32] = if signed { &negative } else { &positive };
        self.pick(attempt, edges, |g| {
            let v = g.next() & max;
            match signed {
                true => (((v << (32 - bits)) as i32) >> (32 - bits)) as u32,
                false => v,
            }
        })
    }

    pub(super) fn wide(&mut self, attempt: u64) -> u64 {
        const EDGES: [u64; 9] = [
            0,
            1,
            2,
            u32::MAX as u64,
            1 << 32,
            (1 << 32) + 1,
            i64::MIN as u64,
            i64::MAX as u64,
            u64::MAX,
        ];
        self.pick(attempt, &EDGES, |g| {
            u64::from(g.next()) | (u64::from(g.next()) << 32)
        })
    }
}

pub(super) struct Types {
    kinds: Vec<Kind>,
    zero: Vec<usize>,
    tags: Vec<(usize, u32)>,
    pins: Vec<(usize, u32)>,
    enums: Enums,
}

impl Types {
    pub(super) fn new(
        width: usize,
        layout: Option<&Layout>,
        vars: &[String],
        zero: &[usize],
        tags: &[(usize, u32)],
        pins: Vec<(usize, u32)>,
    ) -> Self {
        let mut kinds = vec![Kind::Raw; width];
        let mut tags = tags.to_vec();
        let mut enums = Enums::default();
        if let Some(layout) = layout {
            let tree = Tree { layout, vars };
            enums = Enums::new(&tree, width);
            for field in &layout.globals {
                leaves(&tree, field, &At::default(), &mut |ty, at, count| {
                    if let (Some(n @ 1..), &[slot]) = (count, &at[..])
                        && slot < width
                        && !zero.contains(&slot)
                        && !tags.iter().any(|&(t, _)| t == slot)
                    {
                        tags.push((slot, n));
                    }
                    assign(&mut kinds, ty, at)
                });
            }
        }
        Self {
            kinds,
            zero: zero.to_vec(),
            tags,
            pins,
            enums,
        }
    }

    fn fixed(&self, i: usize) -> bool {
        self.pinned(i) || self.zero.contains(&i)
    }

    fn settle(&self, input: &mut [u32], generate: Option<(&mut Generator, u64)>) {
        self.enums.shape(input, &|i| self.fixed(i), generate);
        for &i in &self.zero {
            input[i] = 0;
        }
        for &(i, v) in &self.pins {
            input[i] = v;
        }
    }

    pub(super) fn normalize(&self, input: &mut [u32]) {
        self.settle(input, None);
    }

    fn pinned(&self, i: usize) -> bool {
        self.pins.iter().any(|&(p, _)| p == i)
    }

    pub(super) fn admits(&self, input: &[u32]) -> bool {
        self.pins.iter().all(|&(i, v)| input.get(i) == Some(&v))
    }

    pub(super) fn input(&self, g: &mut Generator, attempt: u64) -> Vec<u32> {
        let mut input = vec![0; self.kinds.len()];
        for i in 0..input.len() {
            match self.kinds[i] {
                Kind::Raw => input[i] = g.raw(attempt),
                Kind::High => {}
                Kind::Bool => input[i] = g.pick(attempt, &[0, 1], |g| g.next() & 1),
                Kind::Small { bits, signed } => input[i] = g.small(attempt, bits, signed),
                Kind::Wide { hi, .. } => {
                    let v = g.wide(attempt);
                    input[i] = v as u32;
                    input[hi] = (v >> 32) as u32;
                }
            }
        }
        for &i in &self.zero {
            input[i] = 0;
        }
        for &(i, count) in &self.tags {
            if !self.pinned(i) {
                input[i] %= count;
            }
        }
        for &(i, v) in &self.pins {
            input[i] = v;
        }
        self.settle(&mut input, Some((g, attempt)));
        input
    }

    pub(super) fn shrink(&self, input: &[u32], i: usize) -> Shrink {
        if self.fixed(i) {
            return Shrink::Skip;
        }
        if let Some(Role { kind, next, .. }) = self.enums.role(input, i, &|s| self.fixed(s)) {
            return match (kind, next) {
                (PayloadSlot::Unused | PayloadSlot::WideHigh, _) => Shrink::Skip,
                (PayloadSlot::Small { signed: true, .. }, _) => Shrink::Signed,
                (&PayloadSlot::WideLow { signed }, Some(hi)) if !self.pinned(hi) => {
                    Shrink::Wide { hi, signed }
                }
                (PayloadSlot::WideLow { .. }, _) => Shrink::Skip,
                _ => Shrink::Unsigned,
            };
        }
        match self.kinds[i] {
            Kind::High => Shrink::Skip,
            Kind::Small { signed: true, .. } => Shrink::Signed,
            Kind::Wide { hi, signed } if !self.pinned(hi) => Shrink::Wide { hi, signed },
            Kind::Wide { .. } => Shrink::Skip,
            Kind::Raw | Kind::Bool | Kind::Small { .. } => Shrink::Unsigned,
        }
    }
}

fn assign(kinds: &mut [Kind], ty: &str, at: Vec<usize>) {
    if at.iter().any(|&s| s >= kinds.len()) {
        return;
    }
    let kind = match (ty, &at[..]) {
        ("bool", [_]) => Kind::Bool,
        ("u8" | "i8", [_]) => Kind::Small {
            bits: 8,
            signed: ty == "i8",
        },
        ("u16" | "i16", [_]) => Kind::Small {
            bits: 16,
            signed: ty == "i16",
        },
        ("u64" | "i64", &[_, hi]) => {
            kinds[hi] = Kind::High;
            Kind::Wide {
                hi,
                signed: ty == "i64",
            }
        }
        _ => return,
    };
    kinds[at[0]] = kind;
}

type Leaf<'f> = dyn FnMut(&str, Vec<usize>, Option<u32>) + 'f;

fn leaves(tree: &Tree<'_>, field: &Field, parent: &At, out: &mut Leaf<'_>) {
    let at = parent.child(&field.name);
    let mut elements = |n: u32, ty: &str| {
        for flat in 0..n {
            if let Ok(s) = tree.element(&at.path, flat) {
                out(ty, s, None);
            }
        }
    };
    match &field.kind {
        Shape::Word(ty) => {
            if let Ok(s) = tree.scalar(&at) {
                out(ty, s, None);
            }
        }
        Shape::Array(n, ty) => elements(*n, ty),
        Shape::MultiArray(dims, ty) => elements(dims.iter().product(), ty),
        Shape::Record(record) => fields(tree, record, &at.into_record(None), out),
        Shape::RecordArray(n, record) => {
            for row in 0..*n {
                fields(tree, record, &at.clone().into_record(Some(row)), out);
            }
        }
    }
}

fn fields(tree: &Tree<'_>, record: &str, at: &At, out: &mut Leaf<'_>) {
    let count = named_enum::info(tree.layout, record).map(|e| e.variants.len() as u32);
    for f in tree.fields(record).unwrap_or_default() {
        let tag = count.filter(|_| f.name == "tag");
        leaves(tree, f, at, &mut |ty, s, c| out(ty, s, c.or(tag)));
    }
}

pub(super) fn pins(
    layout: &Layout,
    vars: &[String],
    sets: &[Set],
    uses_memory: bool,
    width: usize,
) -> Result<Vec<(usize, u32)>, String> {
    let mut pins: Vec<(usize, u32)> = Vec::new();
    for (path, value) in sets {
        let (ty, at) = slots(layout, vars, path).map_err(|e| format!("`{path}`: {e}"))?;
        if !uses_memory && at.iter().any(|&s| s >= vars.len()) {
            return Err(format!(
                "`{path}`: array has no memory because the program never accesses it"
            ));
        }
        if at.iter().any(|&s| s >= width) {
            return Err(format!("`{path}`: a slot outside the store"));
        }
        let words =
            named_enum::parse(ty, path, value).map_err(|e| format!("`{path}={value}`: {e}"))?;
        for (&s, &w) in at.iter().zip(&words) {
            pins.retain(|&(p, _)| p != s);
            pins.push((s, w));
        }
    }
    Ok(pins)
}

fn strip_braces(spec: &str) -> Result<&str, String> {
    (spec.trim().strip_prefix('{'))
        .and_then(|s| s.strip_suffix('}'))
        .filter(|s| !s.contains(['{', '}']))
        .ok_or_else(|| format!("--replay `{spec}`: want `{{ PATH = VALUE, ... }}`"))
}

pub(super) fn validate_named_replay(spec: &str) -> Result<(), String> {
    let inner = strip_braces(spec)?;
    crate::named_runs::parse_entries(inner).map_err(|e| format!("--replay: {e}"))?;
    Ok(())
}

pub(super) fn named_replay(names: &Names, spec: &str, width: usize) -> Result<Vec<u32>, String> {
    let inner = strip_braces(spec)?;
    let mut words = names.words(inner).map_err(|e| format!("--replay: {e}"))?;
    if words.len() > width {
        return Err(format!(
            "--replay has {} words; expected {width}",
            words.len()
        ));
    }
    words.resize(width, 0);
    Ok(words)
}

pub(super) fn hidden_zero(sub: &Subject, layout: Option<&Layout>, width: usize) -> Vec<usize> {
    let declared =
        |name: &str| layout.is_some_and(|l| l.array_leaves.iter().any(|(core, _, _)| core == name));
    let n = sub.program.vars.len();
    let mut zero = sub.zero.clone();
    for r in sub.arrays.iter() {
        if r.name.starts_with('$') && !declared(&r.name) {
            let (base, len) = (n + r.base as usize, r.len as usize);
            zero.extend((base..base + len).filter(|&i| i < width));
        }
    }
    zero.sort_unstable();
    zero.dedup();
    zero
}
