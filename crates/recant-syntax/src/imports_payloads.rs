use crate::structs::StructLayout;
use std::collections::HashSet;

pub(crate) fn absorb(into: &mut StructLayout, from: StructLayout, taken: &mut HashSet<String>) {
    for key in from.payloads {
        if let Some(instance) = from.instances.get(&key) {
            into.instances.insert(key.clone(), instance.clone());
        }
        if from.vars.contains(&key) {
            into.vars.insert(key.clone());
        }
        taken.insert(key.clone());
        into.payloads.insert(key);
    }
    into.slot_display.extend(from.slot_display);
}

pub(crate) fn merge(into: &mut StructLayout, from: &StructLayout) {
    into.payloads.extend(from.payloads.iter().cloned());
    into.vars.extend(from.vars.iter().cloned());
    into.instances
        .extend(from.instances.iter().map(|(k, v)| (k.clone(), v.clone())));
    into.slot_display.extend(
        from.slot_display
            .iter()
            .map(|(k, v)| (k.clone(), v.clone())),
    );
}

pub(crate) fn checked(root: &StructLayout, imported: &StructLayout) -> StructLayout {
    let mut layout = StructLayout {
        types: root.types.clone(),
        ..StructLayout::default()
    };
    merge(&mut layout, imported);
    layout
}
