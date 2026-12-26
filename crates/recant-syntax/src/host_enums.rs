#![doc = "Nominal enum metadata for host layout records."]

use crate::enums::{Field, VariantFields};
use crate::structs::{FieldKind, StructDef, StructLayout};
use crate::types::ScalarType;
use std::collections::HashMap;

#[doc = "One enum type that appears in a host layout."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumInfo {
    #[doc = "The host record name that stores this enum."]
    pub record: String,
    #[doc = "The source spelling of the enum type, such as `Mode` or `lib::Mode`."]
    pub source: String,
    #[doc = "Variant names in tag order."]
    pub variants: Vec<String>,
    #[doc = "Whether no variant carries a payload."]
    pub unit_only: bool,
    #[doc = "For each variant in tag order, the meaning of every payload word `p0`, `p1`, ... of the enum."]
    pub variant_payloads: Vec<Vec<PayloadSlot>>,
}

#[doc = "The meaning of one enum payload word while a given variant is active."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PayloadSlot {
    #[doc = "The active variant does not use this word."]
    Unused,
    #[doc = "A full 32-bit word with no narrower domain."]
    Raw,
    #[doc = "A `bool` stored as 0 or 1."]
    Bool,
    #[doc = "A sub-word integer of `bits` bits."]
    Small {
        #[doc = "The width in bits."]
        bits: u32,
        #[doc = "Whether the integer is signed."]
        signed: bool,
    },
    #[doc = "The low word of a 64-bit integer; the next word holds its high word."]
    WideLow {
        #[doc = "Whether the integer is signed."]
        signed: bool,
    },
    #[doc = "The high word of a 64-bit integer."]
    WideHigh,
    #[doc = "The tag of a nested enum; its `payload_words` payload words follow this word."]
    EnumTag {
        #[doc = "The host record name of the nested enum."]
        record: String,
        #[doc = "The number of variants of the nested enum."]
        count: u32,
        #[doc = "The number of payload words of the nested enum."]
        payload_words: usize,
    },
}

pub(crate) fn collect(
    records: &[(&String, &StructDef)],
    tuple_names: &HashMap<String, String>,
    layout: &StructLayout,
) -> Vec<EnumInfo> {
    let mut found: Vec<(&String, &StructDef)> = records.to_vec();
    let mut todo: Vec<&String> = records.iter().map(|(name, _)| *name).collect();
    let mut extra = Vec::new();
    while let Some(name) = todo.pop() {
        let Some(def) = layout.types.get(name) else {
            continue;
        };
        let mut reached: Vec<&String> = def
            .fields
            .iter()
            .filter_map(|f| match &f.kind {
                FieldKind::Struct { type_name } => Some(type_name),
                _ => None,
            })
            .collect();
        for v in def.variants.iter().flatten() {
            reached.extend(fields(&v.fields).filter_map(|f| f.record.as_ref()));
        }
        for r in reached {
            let Some((key, def)) = layout.types.get_key_value(&resolve(layout, r)) else {
                continue;
            };
            if !found.iter().any(|(n, _)| *n == key) {
                found.push((key, def));
                extra.push((key, def));
                todo.push(key);
            }
        }
    }
    extra.sort_by_key(|(name, def)| (def.depth, *name));
    records
        .iter()
        .chain(&extra)
        .filter_map(|(name, def)| {
            let variants = def.variants.as_ref()?;
            let words = def.fields.len().saturating_sub(1);
            Some(EnumInfo {
                record: crate::host_layout_records::record_name(name, tuple_names),
                source: name.strip_prefix("enum ").unwrap_or(name).to_owned(),
                variants: variants.iter().map(|v| v.name.clone()).collect(),
                unit_only: variants
                    .iter()
                    .all(|v| matches!(v.fields, VariantFields::Unit)),
                variant_payloads: variants
                    .iter()
                    .map(|v| {
                        let mut out = Vec::new();
                        for f in fields(&v.fields) {
                            if out.len() < f.offset {
                                out.resize(f.offset, PayloadSlot::Raw);
                            }
                            field(layout, tuple_names, f, &mut out);
                        }
                        out.resize(words.max(out.len()), PayloadSlot::Unused);
                        out
                    })
                    .collect(),
            })
        })
        .collect()
}

fn fields(v: &VariantFields) -> Box<dyn Iterator<Item = &Field> + '_> {
    match v {
        VariantFields::Unit => Box::new(std::iter::empty()),
        VariantFields::Tuple(fs) => Box::new(fs.iter()),
        VariantFields::Record(fs) => Box::new(fs.iter().map(|(_, f)| f)),
    }
}

fn resolve(layout: &StructLayout, name: &str) -> String {
    match layout.types.contains_key(name) {
        true => name.to_owned(),
        false => crate::enums::type_key(name),
    }
}

fn field(
    layout: &StructLayout,
    tuple_names: &HashMap<String, String>,
    f: &Field,
    out: &mut Vec<PayloadSlot>,
) {
    match &f.record {
        None => scalar(f.ty, out),
        Some(r) => record(layout, tuple_names, &resolve(layout, r), out),
    }
}

fn scalar(ty: ScalarType, out: &mut Vec<PayloadSlot>) {
    let signed = ty.is_signed();
    match ty {
        ScalarType::Bool => out.push(PayloadSlot::Bool),
        ScalarType::U8 | ScalarType::I8 => out.push(PayloadSlot::Small { bits: 8, signed }),
        ScalarType::U16 | ScalarType::I16 => out.push(PayloadSlot::Small { bits: 16, signed }),
        ScalarType::U64 | ScalarType::I64 | ScalarType::Q32 => {
            out.push(PayloadSlot::WideLow { signed });
            out.push(PayloadSlot::WideHigh);
        }
        ScalarType::U32 | ScalarType::I32 | ScalarType::Q16 | ScalarType::Word => {
            out.push(PayloadSlot::Raw)
        }
    }
}

fn record(
    layout: &StructLayout,
    tuple_names: &HashMap<String, String>,
    name: &str,
    out: &mut Vec<PayloadSlot>,
) {
    let Some(def) = layout.types.get(name) else {
        return;
    };
    if let Some(variants) = &def.variants {
        let payload_words = def.fields.len().saturating_sub(1);
        out.push(PayloadSlot::EnumTag {
            record: crate::host_layout_records::record_name(name, tuple_names),
            count: variants.len() as u32,
            payload_words,
        });
        out.extend(std::iter::repeat_n(PayloadSlot::Raw, payload_words));
        return;
    }
    for f in &def.fields {
        match &f.kind {
            FieldKind::Scalar(ty) => scalar(*ty, out),
            FieldKind::Struct { type_name } => record(layout, tuple_names, type_name, out),
            FieldKind::Array { .. } | FieldKind::Invalid => {}
        }
    }
}
