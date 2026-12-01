//! Recursive instantiation of top-level `struct` variables (expanding nested
//! `struct` fields and fixed-length `array` fields in declaration order) for
//! [`crate::structs`].

use crate::arrays::ArrayInfo;
use crate::ast::Name;
use crate::diag::{Code, Diagnostic};
use crate::span::Span;
use crate::structs::{FieldKind, StructInstance, StructLayout};
use std::collections::{HashMap, HashSet};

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
                FieldKind::Scalar => {
                    let slot = fresh_field_slot(key_prefix, &f.name, self.taken_store);
                    self.layout.field_slots.insert(slot.clone());
                    self.layout.field_display.insert(slot.clone(), disp);
                    self.vars.push(Name {
                        text: slot.clone(),
                        span,
                    });
                    scalars.insert(f.name.clone(), slot.clone());
                    ordered_slots.push(slot);
                }
                FieldKind::Array { len } => {
                    let arr_key = fresh_field_slot(key_prefix, &f.name, self.taken_store);
                    self.layout.array_field_slots.insert(arr_key.clone());
                    self.layout
                        .field_display
                        .insert(arr_key.clone(), disp.clone());
                    let base = *self.total_words;
                    if *len > 0 {
                        match self.total_words.checked_add(*len) {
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
                    self.arrays
                        .insert(arr_key.clone(), ArrayInfo { base, len: *len });
                    arrays.insert(f.name.clone(), (arr_key.clone(), *len));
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
