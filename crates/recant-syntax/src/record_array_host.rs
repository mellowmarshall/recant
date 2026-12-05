use crate::host_layout::Kind;
use crate::record_arrays::parts;
use crate::structs::{FieldKind, StructLayout};

pub(crate) fn kind(name: &str) -> Kind {
    if let Some((record, len)) = parts(name) {
        Kind::RecordArray(
            len.parse().expect("resolved array length"),
            super::host_layout::record_name(record),
        )
    } else {
        Kind::Record(super::host_layout::record_name(name))
    }
}

pub(crate) fn path(layout: &StructLayout, ty: &str, root: &str, relative: &str) -> String {
    let (mut ty, mut out) = match parts(ty) {
        Some((record, _)) => (record, format!("{root}[]")),
        None => (ty, root.to_owned()),
    };
    for name in relative.split('.') {
        out.push('.');
        out.push_str(&crate::tuples::host_field(name));
        if let Some(field) = layout
            .types
            .get(ty)
            .and_then(|def| def.fields.iter().find(|f| f.name == name))
            && let FieldKind::Struct { type_name } = &field.kind
        {
            if let Some((record, _)) = parts(type_name) {
                ty = record;
                out.push_str("[]");
            } else {
                ty = type_name;
            }
        }
    }
    out
}
