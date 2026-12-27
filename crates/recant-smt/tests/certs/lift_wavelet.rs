use crate::key_gen_ir;
use crate::support::z3;
use recant_lift::Lifted;
use recant_smt::cert::{self, Outcome};
use recant_smt::{lift_mem, lift_struct, llvm_ir};

const SLICES: [(&str, u32); 1] = [("x.0", 64)];
const NAME: &str = "wavelet::d4_forward_int_inplace";

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn symbol(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "wavelet", "d4_forward_int_inplace")
}

fn both() -> (llvm_ir::Func, Lifted) {
    let ir = ir();
    let sym = symbol(ir);
    let f = llvm_ir::read_with(ir, &sym, &SLICES).expect("checker reads real D4 IR");
    let l = recant_lift::lift_with(ir, &sym, &SLICES).expect("lifter lifts real D4 IR");
    (f, l)
}

fn filtered_module(ir: &str, mut keep: impl FnMut(&str) -> bool) -> (Vec<String>, String) {
    let mut kept = Vec::new();
    let mut kept_bodies = Vec::new();
    let mut head = Vec::new();
    let mut tail = Vec::new();
    let mut meta: std::collections::BTreeMap<&str, (usize, &str)> =
        std::collections::BTreeMap::new();
    let mut cur: Option<(String, bool, Vec<&str>)> = None;
    for (idx, l) in ir.lines().enumerate() {
        if l.starts_with("define ") {
            let name = l
                .split_once('@')
                .and_then(|(_, t)| t.split_once('('))
                .map(|(n, _)| n.trim_matches('"'))
                .expect("define symbol");
            let want = keep(name);
            cur = Some((name.to_string(), want, if want { vec![l] } else { vec![] }));
            continue;
        }
        if let Some((name, want, mut lines)) = cur.take() {
            if want {
                lines.push(l);
            }
            if l == "}" {
                if want {
                    kept.push(name);
                    kept_bodies.extend(lines);
                }
            } else {
                cur = Some((name, want, lines));
            }
            continue;
        }
        if l.starts_with("source_filename") || l.starts_with("target ") || l.starts_with('@') {
            head.push(l);
        } else if l.starts_with("declare ") || l.starts_with("attributes ") {
            tail.push(l);
        } else if let Some((h, _)) = l.split_once('=')
            && let Some(id) = h.trim().strip_prefix('!')
            && !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_digit())
        {
            meta.insert(id, (idx, l));
        }
    }
    fn bang_nums(s: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'!' {
                let start = i + 1;
                let mut end = start;
                while end < b.len() && b[end].is_ascii_digit() {
                    end += 1;
                }
                if end > start {
                    out.push(&s[start..end]);
                    i = end;
                    continue;
                }
            }
            i += 1;
        }
        out
    }
    let mut stack: Vec<&str> = head
        .iter()
        .chain(kept_bodies.iter())
        .flat_map(|x| bang_nums(x))
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    let mut keep_meta = std::collections::BTreeMap::new();
    while let Some(id) = stack.pop() {
        if seen.insert(id)
            && let Some(&(ord, ml)) = meta.get(id)
        {
            keep_meta.insert(ord, ml);
            stack.extend(bang_nums(ml));
        }
    }
    tail.extend(keep_meta.into_values());
    let text = format!(
        "{}\n\n{}\n\n{}\n",
        head.join("\n"),
        kept_bodies.join("\n"),
        tail.join("\n")
    );
    (kept, text)
}

fn wavelet_module(ir: &str, sym: &str) -> String {
    filtered_module(ir, |name| name == sym).1
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_lift_wavelet_readers_agree_on_real_workloads_ir() {
    let ir = ir();
    let sym = symbol(ir);
    const BEACHHEAD_MODS: &[&str] = &[
        "7wavelet",
        "6aes128",
        "8chacha20",
        "6sha256",
        "8poly1305",
        "5crc32",
        "3fir",
        "3iir",
        "3fft",
        "5xcorr",
        "3ekf",
        "3pid",
    ];
    let (names, sub) = filtered_module(ir, |name| {
        name.contains("16recant_workloads")
            && !name.contains("4core")
            && !name.contains("5alloc")
            && BEACHHEAD_MODS.iter().any(|m| name.contains(m))
    });
    let lifter = recant_lift::gate(&sub).expect("lifter IR gate");
    let checker = llvm_ir::gate(&sub).expect("checker IR gate");
    let mut accepted = 0;
    let mut refused = 0;
    let mut mismatches = Vec::new();
    for name in &names {
        let slices: &[(&str, u32)] = if name == &sym { &SLICES } else { &[] };
        let a = recant_lift::parse::function_with_gated(&lifter, name, slices);
        let b = llvm_ir::read_with_gated(&checker, name, slices);
        match (a, b) {
            (Ok(_), Ok(_)) => accepted += 1,
            (Err(_), Err(_)) => refused += 1,
            (a, b) => mismatches.push(format!("{name}: {:?} vs {:?}", a.err(), b.err())),
        }
    }
    println!(
        "recant_workloads ({} bytes, {} defs): {accepted} accepted, {refused} refused, {} mismatches",
        sub.len(),
        names.len(),
        mismatches.len()
    );
    assert!(
        accepted >= 20,
        "expected workloads accepted, got {accepted}"
    );
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_lift_wavelet_structural_check_matches_all_three_passes() {
    let (f, l) = both();
    assert_eq!(f.rets, [32; 64]);
    assert_eq!(l.inputs, [32; 65]);
    assert_eq!(l.unrolled.len(), 3);
    lift_struct::check(&f, &l).expect("structural agreement across all three passes");
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_lift_wavelet_refuses_readonly_store_and_detects_changed_coefficient() {
    let ir = ir();
    let sym = symbol(ir);
    let small = wavelet_module(ir, &sym);
    let bad = key_gen_ir::edit(&small, &sym, "%x.0, i32 noundef range", |line| {
        line.replacen("nonnull align 4", "nonnull readonly align 4", 1)
    });
    let e = llvm_ir::read_with(&bad, &sym, &SLICES).unwrap_err();
    assert!(e.contains("store into slice"), "{e}");
    let f = llvm_ir::read_with(&small, &sym, &SLICES).expect("checker reads real D4 IR");
    let mutant = key_gen_ir::edit(&small, &sym, ", 113512", |line| {
        line.replace(", 113512", ", 113511")
    });
    let wrong = recant_lift::lift_with(&mutant, &sym, &SLICES).expect("valid IR mutant");
    let e = lift_struct::check(&f, &wrong).expect_err("detect changed multiply");
    assert!(e.contains("mul") || e.contains("instance"), "{e}");
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_lift_wavelet_certificates_prove_with_z3() {
    let (f, l) = both();
    let z3 = z3();
    for c in [
        lift_struct::certificate(&f, &l, NAME).expect("structural certificate"),
        lift_mem::wrapper(&f, &l, NAME).expect("memory-wrapper certificate"),
    ] {
        let verdict = cert::prove(&z3, &c).expect("live solver");
        println!(
            "{}: {:?}, {} lemmas, rlimit {}",
            c.name,
            verdict.outcome,
            c.lemmas.len(),
            verdict.rlimit
        );
        assert!(matches!(verdict.outcome, Outcome::Proved), "{verdict:?}");
    }
    let ir = ir();
    let sym = symbol(ir);
    let store = key_gen_ir::body(ir, &sym)
        .lines()
        .find(|line| line.trim_start().starts_with("store i32 "))
        .expect("a D4 store");
    let mutant = key_gen_ir::edit(ir, &sym, store, |line| {
        let (value, _) = line.split_once(", ptr ").expect("store pointer");
        format!(
            "  %wavelet.past = getelementptr [4 x i8], ptr %x.0, i32 %x.1\n{value}, ptr %wavelet.past, align 4"
        )
    });
    let bad_f = llvm_ir::read_with(&mutant, &sym, &SLICES).expect("mutant IR reads");
    let bad_l = recant_lift::lift_with(&mutant, &sym, &SLICES).expect("mutant IR lifts");
    let certificate = lift_struct::certificate(&bad_f, &bad_l, NAME).expect("mutant certificate");
    let bound = certificate
        .lemmas
        .iter()
        .find(|lemma| lemma.name == "lift-rule slice access bound")
        .expect("the read/write bound");
    let verdict = cert::prove(&z3, bound).expect("live solver");
    assert!(
        matches!(verdict.outcome, Outcome::Refuted(_)),
        "{verdict:?}"
    );
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_lift_wavelet_r1_parity_zext_i8_const_load_and_offset_gt_32() {
    let ir = ir();
    let sym = symbol(ir);
    let small = wavelet_module(ir, &sym);
    let first_sext = key_gen_ir::body(&small, &sym)
        .lines()
        .find(|line| line.contains(" = sext i32 "))
        .expect("a D4 sext i32 to i64");
    let zext_ir = key_gen_ir::edit(&small, &sym, first_sext, |line| {
        let (lhs, rhs) = line.split_once(" = sext i32 ").expect("sext");
        let src = rhs.split_once(" to i64").expect("to i64").0;
        format!("  %r1.b = trunc i32 {src} to i8\n{lhs} = zext i8 %r1.b to i64")
    });
    assert!(recant_lift::lift_with(&zext_ir, &sym, &SLICES).is_err());
    assert!(llvm_ir::read_with(&zext_ir, &sym, &SLICES).is_err());

    let first_load = key_gen_ir::body(&small, &sym)
        .lines()
        .find(|line| line.trim_start().contains(" = load i32, ptr %"))
        .expect("a D4 slice load");
    let const_load_ir = key_gen_ir::edit(&small, &sym, first_load, |line| {
        let (lhs, _) = line.split_once(" = load i32, ptr ").expect("load");
        format!("{lhs} = load i32, ptr %x.0, align 4")
    });
    let cf = llvm_ir::read_with(&const_load_ir, &sym, &SLICES)
        .expect("checker reads constant-offset RV32IM mutable-slice load");
    let cl = recant_lift::lift_with(&const_load_ir, &sym, &SLICES)
        .expect("lifter lifts constant-offset RV32IM mutable-slice load");
    lift_struct::check(&cf, &cl).expect("structural check agrees on constant-offset load");
    lift_struct::certificate(&cf, &cl, NAME).expect("certificate builds without 32-64 underflow");

    let offset_load_ir = key_gen_ir::edit(&small, &sym, first_load, |line| {
        let (lhs, _) = line.split_once(" = load i32, ptr ").expect("load");
        format!(
            "  %r1.p33 = getelementptr [4 x i8], ptr %x.0, i32 33\n{lhs} = load i32, ptr %r1.p33, align 4"
        )
    });
    let of = llvm_ir::read_with(&offset_load_ir, &sym, &SLICES)
        .expect("checker reads k=33 slice load under two64");
    let ol = recant_lift::lift_with(&offset_load_ir, &sym, &SLICES)
        .expect("lifter lifts k=33 slice load under two64");
    lift_struct::check(&of, &ol).expect("structural check agrees on k=33 offset load");
}
