use crate::selfhost_emit::emitted;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";

fn u(n: usize) -> String {
    format!("{}1", "~".repeat(n))
}

fn b(n: usize) -> String {
    format!("{}1", "!".repeat(n))
}

fn bk(n: usize) -> String {
    format!("{}k", "!".repeat(n))
}

fn bf(n: usize) -> String {
    format!("{}true", "!".repeat(2 * n))
}

fn bg(n: usize) -> String {
    format!("{}false", "!".repeat(2 * n + 1))
}

fn rust_depth_ok(src: &str) -> bool {
    let f = Temp::with("parity.rc", src);
    let r = recant(&["check".as_ref(), f.path().as_os_str()]);
    if r.code == Exit::Ok {
        true
    } else if r.code == Exit::Diagnostics && r.err.contains("R-SYN-002") {
        false
    } else {
        panic!("unexpected recant check result: {r:?}\nsrc:\n{src}");
    }
}

fn stage1_depth_ok(src: &str) -> bool {
    let f = Temp::with("parity_s1.rc", src);
    emitted(f.path()).is_some()
}

fn bsearch(
    name: &str,
    side: &str,
    make: fn(usize) -> String,
    ok: fn(&str) -> bool,
    lo: usize,
    hi: usize,
) -> usize {
    assert!(ok(&make(lo)), "{name} ({side}): expected accept at lo={lo}");
    assert!(
        !ok(&make(hi)),
        "{name} ({side}): expected refuse at hi={hi}"
    );
    let (mut l, mut h) = (lo, hi);
    while l + 1 < h {
        let m = (l + h) / 2;
        if ok(&make(m)) {
            l = m;
        } else {
            h = m;
        }
    }
    l
}

type Case = (&'static str, fn(usize) -> String, usize, usize);

include!("selfhost_limits_parity_expressions.rs");
include!("selfhost_limits_parity_initializers.rs");

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_rust_depth_thresholds_on_p1_and_p2_constructs() {
    for &(name, make, lo, hi) in EXPRESSIONS.iter().chain(INITIALIZERS) {
        let rt = bsearch(name, "rust", make, rust_depth_ok, lo, hi);
        let st = bsearch(name, "stage1", make, stage1_depth_ok, lo, hi);
        assert_eq!(st, rt, "{name}: rust={rt} stage1={st}");
    }
}

fn rust_const_depth_ok(src: &str) -> bool {
    let f = Temp::with("parity_cfn.rc", src);
    let r = recant(&["check".as_ref(), f.path().as_os_str()]);
    if r.code == Exit::Ok {
        true
    } else if r.code == Exit::Diagnostics
        && (r.err.contains("R-WF-017") || r.err.contains("R-SYN-002"))
    {
        false
    } else {
        panic!("unexpected recant check result: {r:?}\nsrc:\n{src}");
    }
}

fn plus(n: usize) -> String {
    let mut s = String::with_capacity(n * 4 + 1);
    s.push('1');
    for _ in 0..n {
        s.push_str(" + 1");
    }
    s
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_ed2026_contract_lane_calls() {
    for op in [
        "udiv64", "urem64", "sdiv64", "srem64", "umulhi64", "smulhi64",
    ] {
        for half in ["lo", "hi"] {
            let call = format!("{op}.{half}(1, 0, 1, 0)");
            for src in [
                format!(
                    "x\nprocedure p(x) requires {call} == 0\n  x += 1\nprocedure main\n  call p(x)\n"
                ),
                format!(
                    "x\nprocedure p(x) ensures {call} == 0\n  x += 1\nprocedure main\n  call p(x)\n"
                ),
                format!(
                    "x\nprocedure main\n  from x == 0 invariant {call} == 0 do x += 1 until x == 1\n"
                ),
                format!(
                    "x\nprocedure main\n  from x == 0 decreases {call} do x += 1 until x == 1\n"
                ),
            ] {
                let f = Temp::with("lane_contract_bad.rc", &src);
                let r = recant(&["check".as_ref(), f.path().as_os_str()]);
                assert_eq!(r.code, Exit::Diagnostics, "{src}: {r:?}");
                assert!(r.err.contains("R-SYN-001"), "{src}: {r:?}");
                assert!(emitted(f.path()).is_none(), "wrongly accepted: {src}");
            }
        }
    }
    for src in [
        "x\nprocedure p(x) requires 1 + udiv64.lo(1, 0, 1, 0) == 1\n  x += 1\nprocedure main\n  call p(x)\n",
        "x\nprocedure main\n  from x == 0 invariant (udiv64.lo(1, 0, 1, 0)) == 0 do x += 1 until x == 1\n",
    ] {
        let f = Temp::with("lane_contract_expr_bad.rc", src);
        let r = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(r.code, Exit::Diagnostics, "{src}: {r:?}");
        assert!(emitted(f.path()).is_none(), "wrongly accepted: {src}");
    }
    for src in [
        "x\nprocedure main\n  x ^= udiv64.lo(1, 0, 1, 0)\n",
        "x\nprocedure main\n  if udiv64.lo(1, 0, 1, 0) == 0 then x += 1 fi udiv64.lo(1, 0, 1, 0) == 0\n",
        "x\nprocedure main\n  assert udiv64.lo(1, 0, 1, 0) == 0\n",
        "u64 w\nprocedure main\n  from w == 0 invariant w == 0 do w += 1 until w == 1\n",
    ] {
        let f = Temp::with("lane_contract_ok.rc", src);
        let r = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(r.code, Exit::Ok, "{src}: {r:?}");
        assert!(emitted(f.path()).is_some(), "falsely refused: {src}");
    }
}

fn plus_from(head: &str, n: usize) -> String {
    let mut s = String::with_capacity(head.len() + n * 4);
    s.push_str(head);
    for _ in 0..n {
        s.push_str(" + 1");
    }
    s
}

fn plus_to(tail: &str, n: usize) -> String {
    let mut s = String::with_capacity(tail.len() + n * 4);
    for _ in 0..n {
        s.push_str("1 + ");
    }
    s.push_str(tail);
    s
}

const REC_HDR: &str = "edition \"2027\"\nstruct Inner { b: u32 }\nstruct P { a: u32, i: Inner }\nconst R: P = P { a: 1, i: Inner { b: 2 } }\n";

include!("selfhost_limits_parity_calls.rs");
include!("selfhost_limits_parity_record_calls.rs");

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_called_const_fn_depth_thresholds() {
    for &(name, make, lo, hi) in CALLS.iter().chain(RECORD_CALLS) {
        let rt = bsearch(name, "rust", make, rust_const_depth_ok, lo, hi);
        let st = bsearch(name, "stage1", make, stage1_depth_ok, lo, hi);
        assert_eq!(st, rt, "{name}: rust={rt} stage1={st}");
    }
}
