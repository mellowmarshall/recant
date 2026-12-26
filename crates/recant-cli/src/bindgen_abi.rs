#![doc = "Portable co-processor ABI layout, ARM64 (`aarch64`) target metadata, and C99 compile-time assertions."]

use super::Kernel;
use recant_syntax::host_layout::{Field, Kind, Record};
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub(super) const ABI_VERSION: u32 = 1;
pub(super) const ABI_MAGIC: u32 = 0x5243_4E54;

#[doc = "Co-processor host ABI target profile for `recant bindgen`."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    #[doc = "Portable host target (default)."]
    #[default]
    Host,
    #[doc = "64-bit ARM (`aarch64` / AAPCS64) little-endian co-processor host."]
    Aarch64,
    #[doc = "64-bit x86-64 (System V / Win64) little-endian co-processor host."]
    X86_64,
    #[doc = "32-bit ARM Cortex-M (`thumbv7em` / AAPCS32) `no_std` co-processor host."]
    Thumbv7em,
}

impl Target {
    #[doc = "Parse a `--target` CLI argument value."]
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "host" => Ok(Self::Host),
            "aarch64" | "arm64" => Ok(Self::Aarch64),
            "x86_64" | "x86-64" => Ok(Self::X86_64),
            "thumbv7em" => Ok(Self::Thumbv7em),
            other => Err(format!(
                "bindgen --target must be host, aarch64 (or arm64), x86_64, or thumbv7em, not `{other}`"
            )),
        }
    }

    #[doc = "Canonical target name."]
    pub fn name(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Aarch64 => "aarch64",
            Self::X86_64 => "x86_64",
            Self::Thumbv7em => "thumbv7em",
        }
    }

    pub(super) fn id(self) -> u32 {
        match self {
            Self::Host => 0,
            Self::Aarch64 => 1,
            Self::X86_64 => 2,
            Self::Thumbv7em => 3,
        }
    }

    pub(super) fn ptr_bits(self) -> u32 {
        match self {
            Self::Host => 0,
            Self::Aarch64 | Self::X86_64 => 64,
            Self::Thumbv7em => 32,
        }
    }
}

pub(super) struct FieldLayout {
    pub(super) name: String,
    pub(super) offset: usize,
}

pub(super) struct StructLayout {
    pub(super) name: String,
    pub(super) size: usize,
    pub(super) align: usize,
    pub(super) fields: Vec<FieldLayout>,
}

pub(super) struct KernelAbi {
    pub(super) records: Vec<StructLayout>,
    pub(super) state: StructLayout,
    pub(super) word_count: usize,
    pub(super) memory_words: usize,
    pub(super) frame_bytes: usize,
}

fn align_up(offset: usize, align: usize) -> usize {
    let rem = offset % align;
    if rem == 0 {
        offset
    } else {
        offset + (align - rem)
    }
}

fn scalar_layout(ty: &str) -> (usize, usize) {
    match ty {
        "u64" | "i64" => (8, 8),
        _ => (4, 4),
    }
}

fn field_layout(kind: &Kind, computed: &BTreeMap<String, (usize, usize)>) -> (usize, usize) {
    match kind {
        Kind::Word(t) => scalar_layout(t),
        Kind::Array(n, t) => {
            let (sz, al) = scalar_layout(t);
            (sz * (*n as usize), al)
        }
        Kind::MultiArray(dims, t) => {
            let (sz, al) = scalar_layout(t);
            let total = dims.iter().fold(1usize, |acc, d| acc * (*d as usize));
            (sz * total, al)
        }
        Kind::Record(t) => computed[t],
        Kind::RecordArray(n, t) => {
            let (sz, al) = computed[t];
            (sz * (*n as usize), al)
        }
    }
}

fn order_records<'a>(r: &'a Record, k: &'a Kernel, out: &mut Vec<&'a Record>) {
    if out.iter().any(|done| done.name == r.name) {
        return;
    }
    for f in &r.fields {
        if let Kind::Record(t) | Kind::RecordArray(_, t) = &f.kind
            && let Some(inner) = k.layout.records.iter().find(|inner| &inner.name == t)
        {
            order_records(inner, k, out);
        }
    }
    out.push(r);
}

fn compute_struct(
    name: String,
    fields: &[Field],
    extras: &[(&str, usize, usize)],
    computed: &BTreeMap<String, (usize, usize)>,
) -> StructLayout {
    let mut offset = 0usize;
    let mut max_align = 1usize;
    let mut out_fields = Vec::new();
    for f in fields {
        let (sz, al) = field_layout(&f.kind, computed);
        offset = align_up(offset, al);
        out_fields.push(FieldLayout {
            name: f.name.clone(),
            offset,
        });
        offset += sz;
        max_align = max_align.max(al);
    }
    if fields.is_empty() && extras.is_empty() {
        out_fields.push(FieldLayout {
            name: "recant_empty".into(),
            offset: 0,
        });
        offset = 4;
        max_align = 4;
    }
    for &(ename, sz, al) in extras {
        offset = align_up(offset, al);
        out_fields.push(FieldLayout {
            name: ename.into(),
            offset,
        });
        offset += sz;
        max_align = max_align.max(al);
    }
    StructLayout {
        name,
        size: align_up(offset, max_align),
        align: max_align,
        fields: out_fields,
    }
}

impl KernelAbi {
    pub(super) fn compute(k: &Kernel) -> Self {
        let mut ordered = Vec::new();
        for r in &k.layout.records {
            order_records(r, k, &mut ordered);
        }
        let mut computed = BTreeMap::new();
        let mut records = Vec::with_capacity(ordered.len());
        for r in ordered {
            let full = format!("{}{}", k.ty, r.name);
            let layout = compute_struct(full, &r.fields, &[], &computed);
            computed.insert(r.name.clone(), (layout.size, layout.align));
            records.push(layout);
        }
        let slots_bytes = k.slots.max(1) * 4;
        let flags_bytes = k.words.len().max(1) * 4;
        let state = compute_struct(
            k.state(),
            &k.layout.globals,
            &[
                ("recant_slots", slots_bytes, 4),
                ("recant_flags", flags_bytes, 4),
            ],
            &computed,
        );
        let word_count = k.words.len();
        let memory_words = k.memory.len();
        let frame_bytes = (4 + 2 * word_count + memory_words) * 4;
        Self {
            records,
            state,
            word_count,
            memory_words,
            frame_bytes,
        }
    }
}

pub(super) fn emit_c_abi(k: &Kernel, abi: &KernelAbi, target: Target) -> String {
    let p = &k.prefix;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "enum {{ {p}_ABI_VERSION = {ABI_VERSION}, {p}_ABI_MAGIC = 0x{ABI_MAGIC:08X}, \
         {p}_ABI_TARGET_ID = {}, {p}_ABI_PTR_BITS = {}, {p}_ABI_STATE_SIZE = {}, \
         {p}_ABI_STATE_ALIGN = {}, {p}_ABI_WORD_COUNT = {}, {p}_ABI_MEMORY_WORDS = {}, \
         {p}_ABI_FRAME_BYTES = {} }};",
        target.id(),
        target.ptr_bits(),
        abi.state.size,
        abi.state.align,
        abi.word_count,
        abi.memory_words,
        abi.frame_bytes,
    );
    let _ = writeln!(
        out,
        "typedef char {p}_recant_abi_u32[(sizeof(uint32_t) == 4) ? 1 : -1];"
    );
    let _ = writeln!(
        out,
        "typedef char {p}_recant_abi_u64[(sizeof(uint64_t) == 8) ? 1 : -1];"
    );
    let _ = writeln!(
        out,
        "typedef char {p}_recant_abi_i64[(sizeof(int64_t) == 8) ? 1 : -1];"
    );
    out.push_str(
        "#if defined(__aarch64__) || defined(_M_ARM64) || defined(__x86_64__) || defined(_M_X64) || defined(__ARM_EABI__)\n",
    );
    for (r_idx, st) in abi
        .records
        .iter()
        .chain(std::iter::once(&abi.state))
        .enumerate()
    {
        let ty = &st.name;
        let _ = writeln!(
            out,
            "typedef struct {p}_recant_align_{r_idx} {{ char c; {ty} v; }} {p}_recant_align_{r_idx};"
        );
        let _ = writeln!(
            out,
            "typedef char {p}_recant_abi_sz_{r_idx}[(sizeof({ty}) == {}) ? 1 : -1];",
            st.size
        );
        let _ = writeln!(
            out,
            "typedef char {p}_recant_abi_al_{r_idx}[(offsetof({p}_recant_align_{r_idx}, v) == {}) ? 1 : -1];",
            st.align
        );
        for (f_idx, field) in st.fields.iter().enumerate() {
            let _ = writeln!(
                out,
                "typedef char {p}_recant_abi_off_{r_idx}_{f_idx}[(offsetof({ty}, {}) == {}) ? 1 : -1];",
                field.name, field.offset
            );
        }
    }
    out.push_str("#endif\n");
    out
}

pub(super) fn emit_c_exports(k: &Kernel) -> String {
    let p = &k.prefix;
    let state = k.state();
    format!(
        "#ifdef {p}_DEFINE_ABI_SYMBOLS\n\
         int {p}_abi_forward({state} *s) {{ return {p}_forward(s); }}\n\
         int {p}_abi_backward({state} *s) {{ return {p}_backward(s); }}\n\
         int {p}_abi_pack_le(const {state} *s, uint8_t *buf, size_t len) {{ return {p}_pack_le(s, buf, len); }}\n\
         int {p}_abi_unpack_le({state} *s, const uint8_t *buf, size_t len) {{ return {p}_unpack_le(s, buf, len); }}\n\
         #endif\n"
    )
}
