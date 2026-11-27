//! Pointer parameter attribute normalization for the clang front
//! (`crate::clang`, #4, #51, #53).
//!
//! Clang emits pointer parameter attributes in a different order than rustc and
//! includes assumption hints (`nocapture`, `readnone`, `dead_on_return`,
//! `initializes(...)`) that are refinements to drop. This module orders the
//! remaining recognized attributes to match `crate::gate_define::PTR_ATTRIBUTES`
//! directly (Playbook §4 single source of truth) without ever inventing
//! `noalias` or `dereferenceable` or dropping unknown attributes.

/// Split a parameter string into space-separated items outside `(...)`/`[...]`.
fn split_attr_items(s: &str) -> Option<Vec<&str>> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0i32, None);
    for (i, ch) in s.char_indices() {
        match ch {
            '(' | '[' => {
                start.get_or_insert(i);
                depth += 1;
            }
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ' ' if depth == 0 => {
                if let Some(a) = start.take() {
                    out.push(&s[a..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if depth != 0 {
        return None;
    }
    if let Some(a) = start {
        out.push(&s[a..]);
    }
    Some(out)
}

/// Normalize a clang `ptr ... %v` parameter to `order` (in production,
/// `crate::gate_define::PTR_ATTRIBUTES`), dropping only pure assumption hints
/// (`nocapture`, `readnone`, `dead_on_return`, `initializes(...)`). Any
/// unknown, duplicate, or conflicting attribute leaves `p` unchanged so
/// `gate_define` fails closed.
pub(crate) fn normalize_ptr_param_in(p: &str, order: &[&str]) -> String {
    let Some(items) = split_attr_items(p) else {
        return p.to_string();
    };
    if items.len() < 2 || items[0] != "ptr" || !items[items.len() - 1].starts_with('%') {
        return p.to_string();
    }
    let name = items[items.len() - 1];
    let attrs = &items[1..items.len() - 1];
    let mut slots: Vec<Option<String>> = vec![None; order.len()];
    let (mut has_readonly, mut has_writeonly) = (false, false);
    let mut i = 0;
    while i < attrs.len() {
        let tok = attrs[i];
        i += 1;
        let drop_hint = matches!(tok, "nocapture" | "readnone" | "dead_on_return")
            || (tok.starts_with("dead_on_return(") && tok.ends_with(')'))
            || (tok.starts_with("initializes(") && tok.ends_with(')'));
        if drop_hint {
            continue;
        }
        let (key, val) = match tok {
            t if t.starts_with("sret(") && t.ends_with(')') => ("sret", t.to_string()),
            "align" => {
                let Some(&n) = attrs.get(i) else {
                    return p.to_string();
                };
                i += 1;
                ("align", format!("align {n}"))
            }
            "captures(none)" | "captures(address)" => ("captures", tok.to_string()),
            t if t.starts_with("dereferenceable(") && t.ends_with(')') => {
                ("dereferenceable", t.to_string())
            }
            t if !matches!(
                t,
                "sret" | "align" | "captures" | "dereferenceable" | "initializes"
            ) && order.contains(&t) =>
            {
                (t, t.to_string())
            }
            _ => return p.to_string(),
        };
        let Some(slot) = order.iter().position(|&a| a == key) else {
            return p.to_string();
        };
        if slots[slot].replace(val).is_some() {
            return p.to_string();
        }
        has_readonly |= key == "readonly";
        has_writeonly |= key == "writeonly";
    }
    if has_readonly && has_writeonly {
        return p.to_string();
    }
    let mut out = Vec::with_capacity(slots.len() + 2);
    out.push("ptr".to_string());
    out.extend(slots.into_iter().flatten());
    out.push(name.to_string());
    out.join(" ")
}

/// Normalize a clang `ptr ... %v` parameter to `gate_define::PTR_ATTRIBUTES`
/// order.
pub(crate) fn normalize_ptr_param(p: &str) -> String {
    normalize_ptr_param_in(p, &crate::gate_define::PTR_ATTRIBUTES)
}

#[cfg(test)]
mod tests {
    use super::{normalize_ptr_param, normalize_ptr_param_in};
    use crate::gate_define::PTR_ATTRIBUTES;

    #[test]
    fn pointer_params_normalize_safely_and_fail_closed_on_unknowns() {
        assert_eq!(
            normalize_ptr_param(
                "ptr nocapture noalias writeonly nonnull noundef align 4 dereferenceable(16) initializes((0, 4), (8, 12)) %0"
            ),
            "ptr noalias noundef nonnull writeonly align 4 dereferenceable(16) %0"
        );
        assert_eq!(
            normalize_ptr_param(
                "ptr noalias noundef readnone align 4 captures(none) dead_on_return dereferenceable(16) %0"
            ),
            "ptr noalias noundef align 4 captures(none) dereferenceable(16) %0"
        );
        let reversed: Vec<&str> = PTR_ATTRIBUTES.iter().copied().rev().collect();
        assert_eq!(
            normalize_ptr_param_in(
                "ptr noalias noundef readonly align 4 captures(none) dereferenceable(16) %0",
                &reversed
            ),
            "ptr dereferenceable(16) captures(none) align 4 readonly noundef noalias %0"
        );
        for bad in [
            "ptr noalias byval([16 x i8]) align 4 dereferenceable(16) %0",
            "ptr noalias noundef dereferenceable_or_null(16) %0",
            "ptr noalias readonly writeonly dereferenceable(16) %0",
            "ptr noalias dereferenceable %0",
            "ptr noalias initializes %0",
        ] {
            assert_eq!(normalize_ptr_param(bad), bad);
        }
    }
}
