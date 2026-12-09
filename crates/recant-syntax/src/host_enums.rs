#![doc = "Nominal enum metadata for host layout records."]

use crate::enums::VariantFields;
use crate::structs::StructDef;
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
}

pub(crate) fn collect(
    records: &[(&String, &StructDef)],
    tuple_names: &HashMap<String, String>,
) -> Vec<EnumInfo> {
    records
        .iter()
        .filter_map(|(name, def)| {
            let variants = def.variants.as_ref()?;
            Some(EnumInfo {
                record: crate::host_layout::record_name(name, tuple_names),
                source: name.strip_prefix("enum ").unwrap_or(name).to_owned(),
                variants: variants.iter().map(|v| v.name.clone()).collect(),
                unit_only: variants
                    .iter()
                    .all(|v| matches!(v.fields, VariantFields::Unit)),
            })
        })
        .collect()
}
