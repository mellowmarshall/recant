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

#[test]
fn stage1_matches_rust_depth_thresholds_on_p1_and_p2_constructs() {
    let cases: &[Case] = &[
        (
            "ed26 a[E] += 1",
            |n| format!("x\narray a[4]\nprocedure main\n  a[{}] += 1\n", b(n)),
            900,
            1000,
        ),
        (
            "ed26 x ^= a[E]",
            |n| format!("x\narray a[4]\nprocedure main\n  x ^= a[{}]\n", b(n)),
            900,
            1000,
        ),
        (
            "ed26 array q[E]",
            |n| format!("array q[{}]\nx\nprocedure main\n  skip\n", u(n)),
            900,
            1000,
        ),
        (
            "ed26 array q[(E)]",
            |n| format!("array q[({})]\nx\nprocedure main\n  skip\n", u(n)),
            900,
            1000,
        ),
        (
            "ed26 struct array a[E]",
            |n| {
                format!(
                    "struct S {{ array a[{}] }}\nx\nprocedure main\n  skip\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed26 struct array a[(E)]",
            |n| {
                format!(
                    "struct S {{ array a[({})] }}\nx\nprocedure main\n  skip\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 a[E] += 1",
            |n| {
                format!(
                    "{E}x: u32\na: [u32; 4]\nfn main() {{\n  a[{}] += 1\n}}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 x ^= a[E]",
            |n| {
                format!(
                    "{E}x: u32\na: [u32; 4]\nfn main() {{\n  x ^= a[{}]\n}}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 x ^= (a[E])",
            |n| {
                format!(
                    "{E}x: u32\na: [u32; 4]\nfn main() {{\n  x ^= (a[{}])\n}}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 s.x ^= a[E]",
            |n| {
                format!(
                    "{E}struct S {{ x: u32 }}\ns: S\na: [u32; 4]\nfn main() {{\n  s.x ^= a[{}]\n}}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 requires E",
            |n| {
                format!(
                    "{E}x: u32\nfn main()\n  requires {} == 0\n{{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 ensures E",
            |n| {
                format!(
                    "{E}x: u32\nfn main()\n  ensures {} == 0\n{{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 requires a[E]",
            |n| {
                format!(
                    "{E}a: [u32; 4]\nfn main()\n  requires a[{}] == 0\n{{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 ensures a[E]",
            |n| {
                format!(
                    "{E}a: [u32; 4]\nfn main()\n  ensures a[{}] == 0\n{{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 fi E",
            |n| {
                format!(
                    "{E}x: u32\nfn main() {{\n  if 1 {{ skip }} fi {}\n}}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 else fi E",
            |n| {
                format!(
                    "{E}x: u32\nfn main() {{\n  if 1 {{ skip }} else {{ skip }} fi {}\n}}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 else if fi E",
            |n| {
                format!(
                    "{E}x: u32\nfn main() {{\n  if 0 {{ skip }} else if 0 {{ skip }} fi {}\n}}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 local init E",
            |n| {
                format!(
                    "{E}x: u32\nfn main() {{\n  local t: u32 = {} {{ skip }} delocal t = 0\n}}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 delocal E",
            |n| {
                format!(
                    "{E}x: u32\nfn main() {{\n  local t: u32 = 0 {{ skip }} delocal t = {}\n}}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 array u32 q[E]",
            |n| format!("{E}array u32 q[{}]\nx: u32\nfn main() {{ skip }}\n", u(n)),
            900,
            1000,
        ),
        (
            "ed27 q: [u32; E]",
            |n| format!("{E}q: [u32; {}]\nx: u32\nfn main() {{ skip }}\n", u(n)),
            900,
            1000,
        ),
        (
            "ed27 q: [u32; (E)]",
            |n| format!("{E}q: [u32; ({})]\nx: u32\nfn main() {{ skip }}\n", u(n)),
            900,
            1000,
        ),
        (
            "ed27 q: [u32; ((E))]",
            |n| format!("{E}q: [u32; (({}))]\nx: u32\nfn main() {{ skip }}\n", u(n)),
            900,
            1000,
        ),
        (
            "ed27 struct array u32 a[E]",
            |n| {
                format!(
                    "{E}struct S {{ array u32 a[{}] }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 struct f: [u32; E]",
            |n| {
                format!(
                    "{E}struct S {{ f: [u32; {}] }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 struct f: [u32; (E)]",
            |n| {
                format!(
                    "{E}struct S {{ f: [u32; ({})] }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 const A: [u32; E2]",
            |n| {
                format!(
                    "{E}const A: [u32; {}] = [0]\nx: u32\nfn main() {{ skip }}\n",
                    u(2 * (n / 2))
                )
            },
            900,
            1000,
        ),
        (
            "ed27 const A: [[u32; 1]; E2]",
            |n| {
                format!(
                    "{E}const A: [[u32; 1]; {}] = [[0]]\nx: u32\nfn main() {{ skip }}\n",
                    u(2 * (n / 2))
                )
            },
            900,
            1000,
        ),
        (
            "ed27 const A: [u32; 2] = [E, 1]",
            |n| {
                format!(
                    "{E}const A: [u32; 2] = [{}, 1]\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 const A: [u32; 2] = [E; 2]",
            |n| {
                format!(
                    "{E}const A: [u32; 2] = [{}; 2]\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 const A: [[u32; 1]; 2] = [[E], [1]]",
            |n| {
                format!(
                    "{E}const A: [[u32; 1]; 2] = [[{}], [1]]\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 const A: [u32; 1] = [(E)]",
            |n| {
                format!(
                    "{E}const A: [u32; 1] = [({})]\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 const P = S { f: E }",
            |n| {
                format!(
                    "{E}struct S {{ f: u32 }}\nconst P: S = S {{ f: {} }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 const P = T { f: S { f: E } }",
            |n| {
                format!(
                    "{E}struct S {{ f: u32 }}\nstruct T {{ f: S }}\nconst P: T = T {{ f: S {{ f: {} }} }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 const assert !true",
            |n| format!("{E}const assert {}\nx: u32\nfn main() {{ skip }}\n", bf(n)),
            450,
            505,
        ),
        (
            "ed27 const assert !false",
            |n| format!("{E}const assert {}\nx: u32\nfn main() {{ skip }}\n", bg(n)),
            450,
            505,
        ),
        (
            "ed27 const assert (true)",
            |n| {
                format!(
                    "{E}const assert ({})\nx: u32\nfn main() {{ skip }}\n",
                    bf(n)
                )
            },
            450,
            505,
        ),
        (
            "ed27 cfn let = if cond E",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ let mut a: u32 = 0; let b = if {} == 0 {{ 1 }} else {{ 0 }}; a += b; a }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn let = if then E",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ let mut a: u32 = 0; let b = if false {{ {} }} else {{ 0 }}; a += b; a }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn let = if else E",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ let mut a: u32 = 0; let b = if false {{ 1 }} else {{ {} }}; a += b; a }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn let = if else if E",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ let mut a: u32 = 0; let b = if false {{ 1 }} else if {} == 0 {{ 1 }} else {{ 0 }}; a += b; a }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn let = if else if*10 else E",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ let mut a: u32 = 0; let b = if false {{ 1 }}{} else {{ {} }}; a += b; a }}\nx: u32\nfn main() {{ skip }}\n",
                    " else if false { 1 }".repeat(10),
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn for lo E..2",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ let mut a: u32 = 0; for i in {}..2 {{ a += 1 }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn for hi 0..E",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ let mut a: u32 = 0; for i in 0..{} {{ a += 1 }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn for lo (E)&1..=2",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ let mut a: u32 = 0; for i in ({}) & 1..=2 {{ a += 1 }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn for body E",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ let mut a: u32 = 0; for i in 0..2 {{ a += {} }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn assert E",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ assert {} != 7; 1 }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn match stmt scrut",
            |n| {
                format!(
                    "{E}const fn f(x: u32) -> u32 {{ let mut a: u32 = 0; match x + {} {{ 0 => {{ a += 1 }}, _ => {{ a += 2 }} }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn match stmt arm",
            |n| {
                format!(
                    "{E}const fn f(x: u32) -> u32 {{ let mut a: u32 = 0; match x {{ 0 => {{ a += {} }}, _ => {{ a += 2 }} }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed26 x += BK",
            |n| format!("x\nk\nprocedure main\n  x += {}\n", bk(n)),
            900,
            1000,
        ),
        (
            "ed26 x ^= a[BK]",
            |n| format!("x\nk\narray a[4]\nprocedure main\n  x ^= a[{}]\n", bk(n)),
            900,
            1000,
        ),
        (
            "ed26 a[BK] += 1",
            |n| format!("x\nk\narray a[4]\nprocedure main\n  a[{}] += 1\n", bk(n)),
            900,
            1000,
        ),
        (
            "ed26 if BK fi 1",
            |n| format!("x\nk\nprocedure main\n  if {} == 0 then skip fi 1\n", bk(n)),
            900,
            1000,
        ),
        (
            "ed26 if 1 fi BK",
            |n| format!("x\nk\nprocedure main\n  if 1 then skip fi {}\n", bk(n)),
            900,
            1000,
        ),
        (
            "ed26 local BK",
            |n| {
                format!(
                    "x\nk\nprocedure main\n  local t = {} do skip delocal t = 0\n",
                    bk(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed26 delocal BK",
            |n| {
                format!(
                    "x\nk\nprocedure main\n  local t = 0 do skip delocal t = {}\n",
                    bk(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed26 from BK until 1",
            |n| format!("x\nk\nprocedure main\n  from {} do skip until 1\n", bk(n)),
            900,
            1000,
        ),
        (
            "ed26 from 1 until BK",
            |n| format!("x\nk\nprocedure main\n  from 1 do skip until {}\n", bk(n)),
            900,
            1000,
        ),
        (
            "ed26 inv BK",
            |n| {
                format!(
                    "x\nk\nprocedure main\n  from x == 0 invariant {} == 0 do x += 1 until x == 1\n",
                    bk(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 const S 2nd field",
            |n| {
                format!(
                    "{E}struct S {{ f: u32, g: u32 }}\nconst P: S = S {{ f: 1, g: {} }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 const S 3rd field",
            |n| {
                format!(
                    "{E}struct S {{ f: u32, g: u32, h: u32 }}\nconst P: S = S {{ f: 1, g: 2, h: {} }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn let S 2nd field",
            |n| {
                format!(
                    "{E}struct S {{ f: u32, g: u32 }}\nconst fn c() -> u32 {{ let r = S {{ f: 1, g: {} }}; 1 }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn let S 3rd field",
            |n| {
                format!(
                    "{E}struct S {{ f: u32, g: u32, h: u32 }}\nconst fn c() -> u32 {{ let r = S {{ f: 1, g: 2, h: {} }}; 1 }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn ret S 2nd field",
            |n| {
                format!(
                    "{E}struct S {{ f: u32, g: u32 }}\nconst fn c() -> S {{ S {{ f: 1, g: {} }} }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
        (
            "ed27 cfn nested T 2nd S 2nd",
            |n| {
                format!(
                    "{E}struct S {{ f: u32, g: u32 }}\nstruct T {{ a: u32, b: S }}\nconst fn c() -> u32 {{ let r = T {{ a: 1, b: S {{ f: 1, g: {} }} }}; 1 }}\nx: u32\nfn main() {{ skip }}\n",
                    u(n)
                )
            },
            900,
            1000,
        ),
    ];
    for &(name, make, lo, hi) in cases {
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

#[test]
fn stage1_matches_called_const_fn_depth_thresholds() {
    let cases: &[Case] = &[
        (
            "cfn uncalled",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ skip }}\n",
                    plus(n)
                )
            },
            995,
            1001,
        ),
        (
            "cfn untyped C=f()",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ {} }}\nconst C = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            995,
            1001,
        ),
        (
            "cfn typed C:u32=f()",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            995,
            1001,
        ),
        (
            "cfn untyped f<-g",
            |n| {
                format!(
                    "{E}const fn g() -> u32 {{ {} }}\nconst fn f() -> u32 {{ g() }}\nconst C = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            994,
            1000,
        ),
        (
            "cfn typed f<-g",
            |n| {
                format!(
                    "{E}const fn g() -> u32 {{ {} }}\nconst fn f() -> u32 {{ g() }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            994,
            1000,
        ),
        (
            "cfn typed f<-g<-h",
            |n| {
                format!(
                    "{E}const fn h() -> u32 {{ {} }}\nconst fn g() -> u32 {{ h() }}\nconst fn f() -> u32 {{ g() }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            992,
            999,
        ),
        (
            "cfn runtime x+=f()",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ x += f() }}\n",
                    plus(n)
                )
            },
            995,
            1001,
        ),
        (
            "cfn runtime x+=f<-g",
            |n| {
                format!(
                    "{E}const fn g() -> u32 {{ {} }}\nconst fn f() -> u32 {{ g() }}\nx: u32\nfn main() {{ x += f() }}\n",
                    plus(n)
                )
            },
            994,
            1000,
        ),
        (
            "cfn const assert f()",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ {} }}\nconst assert f() == {}\nx: u32\nfn main() {{ x += 1 }}\n",
                    plus(n),
                    n + 1
                )
            },
            994,
            1000,
        ),
        (
            "cfn let a=e",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ let a: u32 = {}\n a }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            994,
            1000,
        ),
        (
            "cfn tail if(true)",
            |n| {
                format!(
                    "{E}const fn f(b: bool) -> u32 {{ if b {{ {} }} else {{ 0 }} }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            994,
            1000,
        ),
        (
            "cfn tail if(false)",
            |n| {
                format!(
                    "{E}const fn f(b: bool) -> u32 {{ if b {{ {} }} else {{ 0 }} }}\nconst C: u32 = f(false)\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            994,
            1001,
        ),
        (
            "cfn tail if-elif-else",
            |n| {
                format!(
                    "{E}const fn f(a: u32) -> u32 {{ if a == 1 {{ 0 }} else if a == 2 {{ {} }} else {{ 1 }} }}\nconst C: u32 = f(2)\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            993,
            999,
        ),
        (
            "cfn tail if inside if",
            |n| {
                format!(
                    "{E}const fn f(b: bool) -> u32 {{ if b {{ if b {{ {} }} else {{ 0 }} }} else {{ 0 }} }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            993,
            999,
        ),
        (
            "cfn multi-let in tail if",
            |n| {
                format!(
                    "{E}const fn f(b: bool) -> u32 {{ if b {{ let a: u32 = 1\n let c: u32 = 2\n a + c + {} }} else {{ 0 }} }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            992,
            999,
        ),
        (
            "cfn if ret/ret",
            |n| {
                format!(
                    "{E}const fn f(b: bool) -> u32 {{ if b {{ return {} }} else {{ return 0 }} }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            994,
            1000,
        ),
        (
            "cfn if; 0",
            |n| {
                format!(
                    "{E}const fn f(b: bool) -> u32 {{ if b {{ {} }} else {{ 0 }}\n 0 }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            994,
            1000,
        ),
        (
            "cfn let=if(false)",
            |n| {
                format!(
                    "{E}const fn f(b: bool) -> u32 {{ let a: u32 = if b {{ {} }} else {{ 0 }}\n a }}\nconst C: u32 = f(false)\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            994,
            1001,
        ),
        (
            "cfn rec f(3)",
            |n| {
                format!(
                    "{E}const fn f(n: u32) -> u32 {{ if n == 0 {{ {} }} else {{ f(n - 1) }} }}\nconst C: u32 = f(3)\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            988,
            995,
        ),
        (
            "cfn f(arg=e)",
            |n| {
                format!(
                    "{E}const fn f(a: u32) -> u32 {{ a }}\nconst C: u32 = f({})\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            994,
            1000,
        ),
        (
            "cfn f(1)+e",
            |n| {
                format!(
                    "{E}const fn f(a: u32) -> u32 {{ a }}\nconst C: u32 = f(1) + {}\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            993,
            999,
        ),
        (
            "cfn g(e) in f",
            |n| {
                format!(
                    "{E}const fn g(a: u32) -> u32 {{ a }}\nconst fn f() -> u32 {{ g({}) }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            993,
            1000,
        ),
        (
            "cfn stmt if(false)",
            |n| {
                format!(
                    "{E}const fn f(b: bool) -> u32 {{ if b {{ return {} }}\n return 0 }}\nconst C: u32 = f(false)\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            995,
            1001,
        ),
        (
            "cfn while { tail if }",
            |n| {
                format!(
                    "{E}const fn f(b: bool) -> u32 {{ while b {{ if b {{ {} }} else {{ 0 }} }}\n 0 }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            993,
            1000,
        ),
        (
            "cfn for { tail if }",
            |n| {
                format!(
                    "{E}const fn f() -> u32 {{ for i in 0..1 {{ if true {{ {} }} else {{ 0 }} }}\n 0 }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus(n)
                )
            },
            993,
            1000,
        ),
        (
            "cfn typed R.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_from("R.a", n)
                )
            },
            992,
            1000,
        ),
        (
            "cfn untyped R.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst C = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_from("R.a", n)
                )
            },
            992,
            1000,
        ),
        (
            "cfn runtime R.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ x += f() }}\n",
                    plus_from("R.a", n)
                )
            },
            992,
            1000,
        ),
        (
            "cfn assert R.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst assert f() == {}\nx: u32\nfn main() {{ x += 1 }}\n",
                    plus_from("R.a", n),
                    n + 1
                )
            },
            992,
            1000,
        ),
        (
            "cfn callee R.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn g() -> u32 {{ {} }}\nconst fn f() -> u32 {{ g() }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_from("R.a", n)
                )
            },
            992,
            1000,
        ),
        (
            "cfn let p=R p.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ let p: P = R\n {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_from("p.a", n)
                )
            },
            992,
            1000,
        ),
        (
            "cfn X+R.a",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_to("R.a", n)
                )
            },
            992,
            1000,
        ),
        (
            "cfn R.i.b+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_from("R.i.b", n)
                )
            },
            992,
            1000,
        ),
        (
            "cfn let p=R p.i.b+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ let p: P = R\n {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_from("p.i.b", n)
                )
            },
            992,
            1000,
        ),
        (
            "cfn 3*R.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_from("R.a + R.a + R.a", n)
                )
            },
            990,
            1000,
        ),
        (
            "cfn dead if R.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ if false {{ return {} }}\n return 0 }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_from("R.a", n)
                )
            },
            994,
            1001,
        ),
        (
            "cfn dead if p.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ let p: P = R\n if false {{ return {} }}\n return 0 }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_from("p.a", n)
                )
            },
            994,
            1001,
        ),
        (
            "cfn uncalled R.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                    plus_from("R.a", n)
                )
            },
            994,
            1001,
        ),
        (
            "cfn uncalled R.i.b+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                    plus_from("R.i.b", n)
                )
            },
            994,
            1001,
        ),
        (
            "cfn uncalled let p.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ let p: P = R\n {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                    plus_from("p.a", n)
                )
            },
            994,
            1001,
        ),
        (
            "cfn uncalled let p.i.b+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ let p: P = R\n {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                    plus_from("p.i.b", n)
                )
            },
            994,
            1001,
        ),
        (
            "cfn uncalled param p.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f(p: P) -> u32 {{ {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                    plus_from("p.a", n)
                )
            },
            994,
            1001,
        ),
        (
            "cfn uncalled param p.i.b+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f(p: P) -> u32 {{ {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                    plus_from("p.i.b", n)
                )
            },
            994,
            1001,
        ),
        (
            "cfn called tail if R.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ let c: bool = true\n if c {{ {} }} else {{ 0 }} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_from("R.a", n)
                )
            },
            992,
            1000,
        ),
        (
            "cfn uncalled tail if R.a+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ let c: bool = true\n if c {{ {} }} else {{ 0 }} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                    plus_from("R.a", n)
                )
            },
            992,
            1000,
        ),
        (
            "cfn called tail if R.i.b+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ let c: bool = true\n if c {{ {} }} else {{ 0 }} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                    plus_from("R.i.b", n)
                )
            },
            992,
            1000,
        ),
        (
            "cfn uncalled tail if R.i.b+X",
            |n| {
                format!(
                    "{REC_HDR}const fn f() -> u32 {{ let c: bool = true\n if c {{ {} }} else {{ 0 }} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                    plus_from("R.i.b", n)
                )
            },
            992,
            1000,
        ),
    ];
    for &(name, make, lo, hi) in cases {
        let rt = bsearch(name, "rust", make, rust_const_depth_ok, lo, hi);
        let st = bsearch(name, "stage1", make, stage1_depth_ok, lo, hi);
        assert_eq!(st, rt, "{name}: rust={rt} stage1={st}");
    }
}
