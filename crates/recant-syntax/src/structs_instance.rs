//! Struct type definition validation and recursive instantiation of top-level
//! `struct` variables (expanding nested `struct` fields and fixed-length
//! `array` fields in declaration order) for [`crate::structs`].

use crate::arrays::ArrayInfo;
use crate::structs::{
    FieldDecl, FieldKind, MAX_STRUCT_DEPTH, MAX_STRUCT_LEAVES, StructDef, StructField,
    StructInstance, StructLayout, existing_kind, resolve_const,
};
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

/// Validate and register `struct Type { ... }` in `layout`.
pub(crate) fn define_struct(
    name: &Name,
    fields: &[FieldDecl],
    layout: &mut StructLayout,
    arrays: &HashMap<String, ArrayInfo>,
    errors: &mut Vec<Diagnostic>,
) {
    if let Some(what) = existing_kind(&name.text, layout, arrays) {
        let msg = if what == "struct type" {
            format!("struct type `{}` is declared twice", name.text)
        } else {
            format!(
                "struct type `{}` has the name of a declared {what}",
                name.text
            )
        };
        errors.push(Diagnostic::new(Code::Duplicate, name.span, msg));
        return;
    }
    let mut seen_fields = HashSet::new();
    let mut resolved_fields = Vec::with_capacity(fields.len());
    let mut leaf_count = 0usize;
    let mut depth = 1usize;
    let mut has_arrays = false;
    let mut has_invalid = false;
    for f in fields {
        let (fname, secret) = match f {
            FieldDecl::Scalar {
                name: n, secret, ..
            }
            | FieldDecl::Array {
                name: n, secret, ..
            }
            | FieldDecl::Struct {
                name: n, secret, ..
            } => (n, *secret),
        };
        if !seen_fields.insert(fname.text.as_str()) {
            errors.push(Diagnostic::new(
                Code::Duplicate,
                fname.span,
                format!(
                    "field `{}` is declared twice in struct `{}`",
                    fname.text, name.text
                ),
            ));
            continue;
        }
        let kind = match f {
            FieldDecl::Scalar { ty, .. } => {
                leaf_count = leaf_count.saturating_add(ty.words() as usize);
                FieldKind::Scalar(*ty)
            }
            FieldDecl::Array {
                name: fnm,
                elem_ty,
                size,
                ..
            } => {
                leaf_count = leaf_count.saturating_add(1);
                has_arrays = true;
                let resolved = resolve_const(size, layout, errors);
                if resolved == Some(0) {
                    errors.push(Diagnostic::new(
                        Code::ArraySize,
                        size.span(),
                        format!(
                            "array field `{}` in struct `{}` must have length at least 1",
                            fnm.text, name.text
                        ),
                    ));
                }
                FieldKind::Array {
                    dims: if resolved.is_some_and(|len| len > 0) {
                        crate::multi_dim::dimensions(size, layout, errors).unwrap_or_default()
                    } else {
                        Vec::new()
                    },
                    len: resolved.unwrap_or(0),
                    elem_ty: *elem_ty,
                }
            }
            FieldDecl::Struct {
                type_name,
                infer_enum,
                ..
            } => {
                crate::record_arrays::ensure(layout, type_name, errors);
                let key = layout.record_key(&type_name.text, *infer_enum);
                if let Some(sub) = layout.types.get(key.as_ref()) {
                    leaf_count = leaf_count.saturating_add(sub.leaf_count);
                    depth = depth.max(sub.depth.saturating_add(1));
                    has_arrays |= sub.has_arrays;
                    FieldKind::Struct {
                        type_name: key.into_owned(),
                    }
                } else if layout.bad_types.contains(key.as_ref()) {
                    has_invalid = true;
                    FieldKind::Invalid
                } else {
                    let msg = if type_name.text == name.text {
                        format!(
                            "struct `{}` cannot contain itself (recursive struct types are not allowed)",
                            name.text
                        )
                    } else {
                        format!("unknown struct type `{}`", type_name.text)
                    };
                    errors.push(Diagnostic::new(Code::UnknownStruct, type_name.span, msg));
                    has_invalid = true;
                    FieldKind::Invalid
                }
            }
        };
        resolved_fields.push(StructField {
            name: fname.text.clone(),
            kind,
            secret,
        });
    }
    if has_invalid {
        layout.bad_types.insert(name.text.clone());
        return;
    }
    if depth > MAX_STRUCT_DEPTH {
        errors.push(Diagnostic::new(
            Code::TooDeep,
            name.span,
            format!(
                "struct `{}` nests more than {MAX_STRUCT_DEPTH} levels deep",
                name.text
            ),
        ));
        layout.bad_types.insert(name.text.clone());
        return;
    }
    if leaf_count > MAX_STRUCT_LEAVES {
        errors.push(Diagnostic::new(
            Code::TooDeep,
            name.span,
            format!(
                "struct `{}` expands to more than {MAX_STRUCT_LEAVES} leaf fields",
                name.text
            ),
        ));
        layout.bad_types.insert(name.text.clone());
        return;
    }
    layout.types.insert(
        name.text.clone(),
        StructDef {
            variants: None,
            fields: resolved_fields,
            leaf_count,
            depth,
            has_arrays,
        },
    );
}

/// Instantiate top-level `struct` variable `var_name` of type `type_name`,
/// allocating core store words for leaf scalar fields, contiguous core memory
/// slices for leaf array fields, and sub-struct instances in `layout.instances`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn instantiate_struct(
    type_name: &str,
    var_name: &str,
    span: Span,
    layout: &mut StructLayout,
    vars: &mut Vec<Name>,
    arrays: &mut HashMap<String, ArrayInfo>,
    taken_store: &mut HashSet<String>,
    total_words: &mut u32,
    errors: &mut Vec<Diagnostic>,
) -> StructInstance {
    let mut ctx = InstCtx {
        layout,
        vars,
        arrays,
        taken_store,
        total_words,
        errors,
    };
    ctx.instantiate(type_name, var_name, var_name, span)
}

struct InstCtx<'a> {
    layout: &'a mut StructLayout,
    vars: &'a mut Vec<Name>,
    arrays: &'a mut HashMap<String, ArrayInfo>,
    taken_store: &'a mut HashSet<String>,
    total_words: &'a mut u32,
    errors: &'a mut Vec<Diagnostic>,
}

impl InstCtx<'_> {
    fn instantiate(
        &mut self,
        type_name: &str,
        key_prefix: &str,
        disp_prefix: &str,
        span: Span,
    ) -> StructInstance {
        let fields = self
            .layout
            .types
            .get(type_name)
            .map(|d| d.fields.clone())
            .unwrap_or_default();
        let mut scalars = HashMap::new();
        let mut arrays = HashMap::new();
        let mut sub_structs = HashMap::new();
        let mut ordered_slots = Vec::new();
        let mut ordered_arrays = Vec::new();

        for f in &fields {
            let disp = format!("{disp_prefix}.{}", f.name);
            match &f.kind {
                FieldKind::Scalar(ty) => {
                    let slot = fresh_field_slot(key_prefix, &f.name, self.taken_store);
                    self.layout.field_slots.insert(slot.clone());
                    self.layout.scalar_types.insert(slot.clone(), *ty);
                    self.layout.field_display.insert(slot.clone(), disp.clone());
                    let name = Name {
                        text: slot.clone(),
                        span,
                    };
                    scalars.insert(f.name.clone(), slot);
                    if ty.is_wide() {
                        let pair = crate::wide_places::core_words(&name);
                        for (word, lane) in pair.into_iter().zip(crate::wide_places::PARAM_LANES) {
                            if !self.taken_store.insert(word.text.clone()) {
                                self.errors.push(Diagnostic::new(
                                    Code::Duplicate,
                                    span,
                                    format!(
                                        "64-bit field {disp} needs the reserved store name {}",
                                        word.text
                                    ),
                                ));
                            }
                            self.layout.field_slots.insert(word.text.clone());
                            self.layout
                                .field_display
                                .insert(word.text.clone(), disp.clone());
                            scalars.insert(format!("{}{lane}", f.name), word.text.clone());
                            ordered_slots.push(word.text.clone());
                            self.vars.push(word);
                        }
                    } else {
                        ordered_slots.push(name.text.clone());
                        self.vars.push(name);
                    }
                }
                FieldKind::Array { len, elem_ty, dims } => {
                    let arr_key = fresh_field_slot(key_prefix, &f.name, self.taken_store);
                    self.layout.array_dims.insert(arr_key.clone(), dims.clone());
                    self.layout.array_field_slots.insert(arr_key.clone());
                    self.layout
                        .field_display
                        .insert(arr_key.clone(), disp.clone());
                    let base = *self.total_words;
                    if *len > 0 {
                        match len.checked_mul(elem_ty.words()).and_then(|words| self.total_words.checked_add(words)) {
                            Some(next) => *self.total_words = next,
                            None => self.errors.push(Diagnostic::new(
                                Code::ArraySize,
                                span,
                                format!(
                                    "array field `{disp}` pushes total declared array memory past 2^32 - 1 words"
                                ),
                            )),
                        }
                    }
                    self.arrays.insert(
                        arr_key.clone(),
                        ArrayInfo {
                            base,
                            len: *len,
                            elem_ty: *elem_ty,
                        },
                    );
                    arrays.insert(f.name.clone(), (arr_key.clone(), *len, *elem_ty));
                    ordered_arrays.push(arr_key);
                }
                FieldKind::Struct { type_name: sub_ty } => {
                    let sub_key = fresh_field_slot(key_prefix, &f.name, self.taken_store);
                    let child = self.instantiate(sub_ty, &sub_key, &disp, span);
                    for (rel, slot) in &child.scalars {
                        scalars.insert(format!("{}.{rel}", f.name), slot.clone());
                    }
                    for (rel, info) in &child.arrays {
                        arrays.insert(format!("{}.{rel}", f.name), info.clone());
                    }
                    sub_structs.insert(f.name.clone(), sub_key.clone());
                    for (rel, k) in &child.sub_structs {
                        sub_structs.insert(format!("{}.{rel}", f.name), k.clone());
                    }
                    ordered_slots.extend(child.ordered_slots.iter().cloned());
                    ordered_arrays.extend(child.ordered_arrays.iter().cloned());
                    self.layout.instances.insert(sub_key, child);
                }
                FieldKind::Invalid => {}
            }
        }

        StructInstance {
            type_name: type_name.to_string(),
            scalars,
            arrays,
            sub_structs,
            ordered_slots,
            ordered_arrays,
        }
    }
}

fn fresh_field_slot(var: &str, field: &str, taken: &mut HashSet<String>) -> String {
    let stem = format!("{var}__{field}");
    let mut slot = stem.clone();
    let mut k = 0usize;
    while taken.contains(&slot) {
        k += 1;
        slot = format!("{stem}_{k}");
    }
    taken.insert(slot.clone());
    slot
}
