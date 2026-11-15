//! The bound of a run-time index that is a `phi` of constants (#539, on a
//! 32-bit target). On RV32IM the index of a `getelementptr` is the `i32`
//! word itself (`crate::memory`, #511). In rustc's
//! `deflate::length_index` that word is
//! `%.lcssa = phi i32 [ 28, %start ], [ 27, %bb6.i.1 ], ..., [ 0, %bb6.i.28 ]`:
//! the value is picked by the block the run came from, and every value
//! is a constant.
//!
//! The bound of such a `phi` is its largest incoming constant: the `phi`
//! takes one of its incoming values, and each is a constant at most that
//! large. An incoming value that is not a non-negative decimal constant
//! (a local value, `undef`, `poison`, a negative constant) gives no bound:
//! the index is then bounded by nothing, and the access is refused by
//! name. The host's index is a `zext` to `i64` (`crate::memory`); its
//! rules do not change.
//!
//! The checker proves the same statement again on its own reading
//! (recant-smt `lift_load_phi`), with no code shared.

/// The bound of `%name` when it is an `i32` `phi` of `body` whose every
/// incoming value is a constant (the module documentation).
pub(crate) fn bound(body: &str, name: &str) -> Option<u32> {
    let list = body.lines().find_map(|l| {
        let (n, rhs) = l.trim().split_once(" = ")?;
        let n = n.strip_prefix('%')?.trim_matches('"');
        (n == name).then_some(rhs)
    })?;
    let mut max = 0;
    for pair in crate::parse::parts(list.strip_prefix("phi i32 ")?) {
        let inner = pair.strip_prefix('[')?.strip_suffix(']')?;
        let ps = crate::parse::parts(inner);
        let [v, _from] = ps.as_slice() else {
            return None;
        };
        max = max.max(v.parse::<u32>().ok()?);
    }
    Some(max)
}
