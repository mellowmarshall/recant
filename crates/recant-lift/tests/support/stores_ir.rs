//! Hand-written IR with stores at a run-time index (#387), in rustc's
//! form, for both readers' near misses (recant-lift `tests/stores.rs`,
//! recant-smt `tests/certs/stores.rs`).

/// `@f(t: &mut [u32; 8], u: &[u32; 8], i, v)` with the body `body`: `t`
/// written, `u` read.
pub fn store_fn(body: &str) -> String {
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f(ptr noalias noundef align 4 dereferenceable(32) %t, ptr noalias noundef readonly align 4 dereferenceable(32) %u, i32 noundef %i, i32 noundef %v) {{\nstart:\n{body}}}\n"
    )
}

/// A pointer `%p` at `i & mask` into `t` in steps of `step`.
pub fn at(mask: u32, step: &str) -> String {
    format!(
        "  %m = and i32 %i, {mask}\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw {step}, ptr %t, i64 %k\n"
    )
}

/// `t[i & mask] = v`.
pub fn put_ir(mask: u32) -> String {
    store_fn(&format!(
        "{}  store i32 %v, ptr %p, align 4\n  ret void\n",
        at(mask, "[4 x i8]")
    ))
}

/// `t[i & 7] ^= u[1]`, then `t[i & 7] += v` (a load after a store of the
/// same word), then `t[(i >> 3) & 7] = t[i & 7]`.
pub fn update_ir() -> String {
    store_fn(&format!(
        "{}  %q = getelementptr inbounds nuw i8, ptr %u, i64 4\n  %w = load i32, ptr %q, align 4\n  %x = load i32, ptr %p, align 4\n  %y = xor i32 %x, %w\n  store i32 %y, ptr %p, align 4\n  %z = load i32, ptr %p, align 4\n  %s = add i32 %z, %v\n  store i32 %s, ptr %p, align 4\n  %h = lshr i32 %i, 3\n  %n = and i32 %h, 7\n  %j = zext nneg i32 %n to i64\n  %r = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %j\n  %e = load i32, ptr %p, align 4\n  store i32 %e, ptr %r, align 4\n  ret void\n",
        at(7, "[4 x i8]")
    ))
}

/// `if v != 0 { t[i & 7] = v }`: a store outside the block that returns.
pub fn branch_ir() -> String {
    store_fn(&format!(
        "  %c = icmp eq i32 %v, 0\n  br i1 %c, label %done, label %s\ns:\n{}  store i32 %v, ptr %p, align 4\n  br label %done\ndone:\n  ret void\n",
        at(7, "[4 x i8]")
    ))
}

/// `t[i & 7] = v`, and `t[1]` read at a constant index.
pub fn mixed_ir() -> String {
    store_fn(&format!(
        "{}  store i32 %v, ptr %p, align 4\n  %q = getelementptr inbounds nuw i8, ptr %t, i64 4\n  %x = load i32, ptr %q, align 4\n  ret void\n",
        at(7, "[4 x i8]")
    ))
}

/// A store at a run-time index into a constant global: the words 0 to 7,
/// as rustc writes a table (`[32 x i8] c"..."`, the one form the gate
/// takes, #509), so the store rule is what refuses it.
pub fn global_store_ir() -> String {
    let words: String = (0..8).map(|k| format!("\\0{k}\\00\\00\\00")).collect();
    // the data layout first, then the table, then the function (#509)
    let f = store_fn(
        "  %m = and i32 %i, 7\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr @G, i64 %k\n  store i32 %v, ptr %p, align 4\n  store i32 %v, ptr %t, align 4\n  ret void\n",
    );
    let (layout, rest) = f.split_once('\n').expect("the layout line");
    format!(
        "{layout}\n@G = private unnamed_addr constant [32 x i8] c\"{words}\", align 4\n\n{rest}"
    )
}

/// [`global_store_ir`] with the store into `@G` at the constant byte 4
/// (the other store path of each reader, #516).
pub fn global_fixed_store_ir() -> String {
    global_store_ir().replace(
        "%m = and i32 %i, 7\n  %k = zext nneg i32 %m to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr @G, i64 %k",
        "%p = getelementptr inbounds nuw i8, ptr @G, i64 4",
    )
}

/// The update of [`update_ir`] behind a declared `noalias` scope (rustc
/// writes the declaration where it inlines a function with `noalias`
/// parameters), its accesses with scope metadata.
pub fn scoped_ir() -> String {
    update_ir()
        .replace(
            "start:\n",
            "start:\n  tail call void @llvm.experimental.noalias.scope.decl(metadata !3)\n",
        )
        .replace(
            "store i32 %y, ptr %p, align 4",
            "store i32 %y, ptr %p, align 4, !alias.scope !3",
        )
        + "!1 = distinct !{!1}\n!2 = distinct !{!2, !1}\n!3 = !{!2}\n"
}

/// `t[i & 7] = v + u[0]` (`add nuw` with `nuw`, so poison when it wraps),
/// then `t[(i >> 3) & 7] = v`, or with `flag` the second store `v ^ 1`
/// where the add wraps: LLVM poisons only the first word, so the second
/// word is `v` on every run (the review's near miss of a poison flag for
/// the whole memory).
pub fn poison_ir(nuw: bool, flag: bool) -> String {
    let add = if nuw { "add nuw" } else { "add" };
    let second = match flag {
        true => {
            "  %c = icmp ult i32 %a, %v\n  %z = zext i1 %c to i32\n  %x = xor i32 %v, %z\n  store i32 %x, ptr %r, align 4\n"
        }
        false => "  store i32 %v, ptr %r, align 4\n",
    };
    store_fn(&format!(
        "  %w = load i32, ptr %u, align 4\n  %a = {add} i32 %v, %w\n{}  store i32 %a, ptr %p, align 4\n  %h = lshr i32 %i, 3\n  %n = and i32 %h, 7\n  %j = zext nneg i32 %n to i64\n  %r = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %j\n{second}  ret void\n",
        at(7, "[4 x i8]")
    ))
}

/// `t[i & 7] = v`, a loop of `i` passes that touches no memory, then
/// `t[(i >> 3) & 7] = v`: a store before and after a loop (#423). With
/// `narrow`, `t` is `&mut [u16; 8]` and `v` an `i16`.
pub fn looped_ir(narrow: bool) -> String {
    let (w, align, step) = match narrow {
        true => ("i16", 2, "[2 x i8]"),
        false => ("i32", 4, "[4 x i8]"),
    };
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f(ptr noalias noundef align {align} dereferenceable({}) %t, i32 noundef %i, {w} noundef %v) {{\nstart:\n{}  store {w} %v, ptr %p, align {align}\n  br label %l\nl:\n  %n = phi i32 [ 0, %start ], [ %n1, %l ]\n  %n1 = add i32 %n, 1\n  %c = icmp eq i32 %n1, %i\n  br i1 %c, label %done, label %l\ndone:\n  %h = lshr i32 %i, 3\n  %e = and i32 %h, 7\n  %j = zext nneg i32 %e to i64\n  %r = getelementptr inbounds nuw {step}, ptr %t, i64 %j\n  store {w} %v, ptr %r, align {align}\n  ret void\n}}\n",
        8 * align,
        at(7, step)
    )
}

/// `t[i & 7] += c` with `t: &mut [uW; 8]` (`W` of `w` bits) and `c` the
/// constant `k` or, with `None`, the parameter `v: uW`: one
/// read-modify-write (#432). With `twice`, the old word is stored at
/// `t[(i >> 3) & 7]` too: a second use of the load, so the store keeps
/// its history word.
pub fn rmw_ir(w: u32, k: Option<i32>, twice: bool) -> String {
    let b = w / 8;
    let step = match b {
        1 => "i8".to_string(),
        b => format!("[{b} x i8]"),
    };
    let c = k.map_or("%v".to_string(), |k| k.to_string());
    let second = match twice {
        true => format!(
            "  %h = lshr i32 %i, 3\n  %n = and i32 %h, 7\n  %j = zext nneg i32 %n to i64\n  %r = getelementptr inbounds nuw {step}, ptr %t, i64 %j\n  store i{w} %x, ptr %r, align {b}\n"
        ),
        false => String::new(),
    };
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f(ptr noalias noundef align {b} dereferenceable({}) %t, i32 noundef %i, i{w} noundef %v) {{\nstart:\n{}  %x = load i{w}, ptr %p, align {b}\n  %y = add i{w} %x, {c}\n  store i{w} %y, ptr %p, align {b}\n{second}  ret void\n}}\n",
        8 * b,
        at(7, &step)
    )
}

/// `rmw_ir`'s forms: width, constant, and the load's second use.
pub const RMW_FORMS: [(u32, Option<i32>, bool); 8] = [
    (32, None, false),
    (32, Some(-1), false),
    (16, Some(1), false),
    (16, None, false),
    (8, None, false),
    (8, Some(-3), false),
    (16, Some(1), true),
    (32, Some(1), true),
];
