#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_reports_moved_tokens_of_generic_procedures_inside_the_source() {
    let chain = " + 1".repeat(997);
    let src = program(
        &format!("fn f<const Q: u32>(o: &mut u32) {{ if Q + a[0]{chain} {{ o += 1 }} }}\n"),
        "cant f::<1>(&mut out)",
    );
    let f = Temp::with("array_reads_deep.rc", &src);
    let check = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(check.code, Exit::Ok, "{}", check.err);
    let o = run(stage1(Main::Emit), f.path());
    let at = src.find("Q + a[0]").expect("the condition");
    assert_eq!(
        String::from_utf8_lossy(&o.stdout).trim_end(),
        format!("refused {at}")
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_unbuilt_array_forms_with_an_offset() {
    for (decls, body, at) in [
        (
            "enum Mode { A, B }\nmode: Mode\n",
            "match mode { Mode::A => { local z: [u32; 1] { out += 1 } delocal z }, Mode::B => { out += 2 } }",
            "z: [u32; 1] {",
        ),
        ("", "if K[a[0] & 3] { out += 1 }", "a[0] & 3] {"),
        (
            "const fn sq(v: u32) -> u32 { return v * v }\n",
            "if a[0] == sq(2) { out += 1 }",
            "sq(2) {",
        ),
    ] {
        let src = program("", body).replacen("i: u32\n", &format!("{decls}i: u32\n"), 1);
        let f = Temp::with("array_reads_limit.rc", &src);
        let check = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(check.code, Exit::Ok, "{src}\n{}", check.err);
        let o = run(stage1(Main::Emit), f.path());
        assert_ne!(o.status.code(), Some(0), "stage 1 accepted:\n{src}");
        let text = String::from_utf8_lossy(&o.stdout).into_owned();
        let offset = text
            .trim_end()
            .strip_prefix("refused ")
            .and_then(|n| n.parse::<usize>().ok());
        assert!(offset.is_some(), "no offset: {text:?}\n{src}");
        assert!(
            src[offset.expect("offset")..].starts_with(at),
            "{text:?}\n{src}"
        );
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_places_array_locals_in_source_order() {
    let src = "edition \"2027\"
n: u32
out: u32
a: [u32; 4]
fn f() {
for k in 0..2 { local p: [u64; 1] { out += 1 } delocal p }
if n == 3 { local q: [u8; 2] { out += 1 } delocal q }
}
fn main() {
if n == 1 {
local r: [u32; 2] { if a[0] == 0 { local s: [u64; 2] { out += 1 } delocal s } } delocal r
} else { local t: [u32; 3] { out += 1 } delocal t }
if n == 2 { local u: [u16; 1] { out += 1 } delocal u } fi n == 2
cant f()
if n == 1 { cant sized::<3>() }
}
fn sized<const Q: u32>() { local v: [u32; Q] { out += 1 } delocal v }
";
    let (done, stopped) = agrees(src, |vars, all| {
        (vars..all)
            .flat_map(|at| (0..4).map(move |n| (at, n)))
            .map(|(at, n)| {
                let mut store = vec![0; all];
                store[0] = n;
                store[at] = 1;
                store
            })
            .collect()
    });
    assert!(done > 0 && stopped > 0, "{done} {stopped}");
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_keeps_fields_and_procedures_named_like_an_array_local() {
    all_agree(
        "fn step(o: &mut u32) { o += 1 }\n",
        &[
            "local k: [u32; 2] { buf.k += 1\nk[1] += 2\nout += k[1] + buf.k\nk[1] -= 2 } delocal k",
            "local x: [u32; 2] { out += pts[i].x + x[0]\npts[1].x += 3 } delocal x",
            "local y: [u8; 2] { x8 += pts[1].y + y[1] } delocal y",
            "local step: [u32; 2] { step[1] += 2\ncant step(&mut out)\nout += step[1]\nrecant step(&mut j)\nstep[1] -= 2 } delocal step",
        ],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_reads_matrices_in_generic_procedures() {
    let cell = "fn cell<const Q: u32>(o: &mut u32, c: &u32) {
o += grid[Q][c] + grid[0][1]
grid[1][c] += Q
for r in 0..Q { o += grid[r][c] }
}
";
    all_agree(
        cell,
        &["cant cell::<1>(&mut out, &j)\ncant cell::<2>(&mut out, &i)"],
    );
    refused_at(
        &program(
            "fn row<const Q: u32>(o: &mut u32) { o += grid[Q] }\n",
            "cant row::<1>(&mut out)",
        ),
        "R-WF-016",
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_keeps_borrow_conflicts_on_moved_reads() {
    let nested = "fn g(q: &mut u32) { q += a[0] }\nfn f(p: &mut u32) { cant g(p) }\n";
    let cycle = "fn rd() { out += a[0] }
fn f(k: &mut u32, s: &u32) {
if k != 0 { cant rd()\nk -= 1\ncant f(k, s)\nk += 1 } fi k != 0
}
";
    for (fns, body) in [
        ("fn f(p: &mut u32) { p += a[0] }\n", "cant f(&mut a[i])"),
        (
            "fn f(p: &mut u32) { out += grid[1][i]\np += 1 }\n",
            "cant f(&mut i)",
        ),
        ("fn f(p: &mut u32) { p += b[a[0]] }\n", "cant f(&mut a[i])"),
        ("fn f(p: &u32) { out += a[0] + p }\n", "cant f(&a[i])"),
        (
            "fn f(p: &mut [u32; 4]) { out += a[0]\np[0] += 1 }\n",
            "cant f(&mut a)",
        ),
        (
            "fn f(p: &mut u32) { out += a[i]\np += 1 }\n",
            "cant f(&mut i)",
        ),
        (
            "fn f(p: &mut u32) { if a[0] == 1 { out += 1 } fi a[0] == 1\np += 1 }\n",
            "cant f(&mut a[i])",
        ),
        (nested, "cant f(&mut a[i])"),
        (cycle, "cant f(&mut j, &a[i])"),
    ] {
        refused_at(&program(fns, body), "R-CHG-010");
    }
    all_agree(
        "fn f(p: &mut u32) { p += b[grid[0][1] & 1] }\n",
        &["cant f(&mut a[i])"],
    );
    all_agree(
        "fn f(p: &mut u32) { p += a[0] + b[1] }\n",
        &["cant f(&mut out)\ncant f(&mut buf.k)"],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_bad_arrays_where_check_does() {
    for (body, code) in [
        ("out += (0].x", "R-SYN-001"),
        ("out += (a[0]].x", "R-SYN-001"),
        ("pts[(0].x += 1", "R-SYN-001"),
        ("out <=> [0].x", "R-SYN-001"),
        ("out += a[(0].0", "R-SYN-001"),
        ("out += grid[i]", "R-WF-016"),
        ("grid[i] += 1", "R-WF-016"),
        ("out += a[i][j]", "R-WF-016"),
        ("out += grid[i][j][0]", "R-WF-016"),
        ("out += grid", "R-WF-016"),
        ("grid[0][0][0] += 1", "R-WF-016"),
        ("grid[0][0][0] <=> out", "R-WF-016"),
        ("out <=> grid[0][0][0]", "R-WF-016"),
        ("grid[0][0] += grid[0][0]", "R-WF-028"),
        ("a[0] += a[0]", "R-WF-004"),
        ("out += grid[out64][0]", "R-WF-027"),
        ("out += grid[0][out64]", "R-WF-027"),
        ("out += grid[si][0]", "R-WF-027"),
        ("out += grid[0][si]", "R-WF-027"),
        ("local z: [u32; 0] { skip } delocal z", "R-WF-014"),
        ("local z: [u32; i] { skip } delocal z", "R-WF-014"),
        ("local z: [u32; 4294967295] { skip } delocal z", "R-WF-014"),
        ("local z: [u32; 2] { skip } delocal y", "R-WF-008"),
        ("local z: [u32; 2] = 0 { skip } delocal z", "R-WF-027"),
        ("local z: [u32; 2] { skip } delocal z = 0", "R-WF-027"),
        ("local out: [u32; 2] { skip } delocal out", "R-WF-007"),
        ("local a: [u32; 2] { skip } delocal a", "R-WF-007"),
        ("local N: [u32; 2] { skip } delocal N", "R-WF-007"),
        (
            "for k in 0..2 { local k: [u32; 2] { skip } delocal k }",
            "R-WF-007",
        ),
        (
            "local z: [u32; 2] { local z: [u32; 2] { skip } delocal z } delocal z",
            "R-WF-007",
        ),
        (
            "local z: [u32; 2] { skip } delocal z\nout += z[0]",
            "R-WF-003",
        ),
        ("local z: [Buffer; 2] { skip } delocal z", "R-WF-016"),
    ] {
        refused_at(&program("", body), code);
    }
    for decl in [
        "z: [[u32; 0]; 2]",
        "z: [[u32; 2]; 0]",
        "z: [[u32; 65536]; 65536]",
    ] {
        let src = format!("edition \"2027\"\nout: u32\n{decl}\nfn main() {{ out += 1 }}\n");
        refused_at(&src, "R-WF-014");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_counts_array_reads_and_locals_like_check() {
    let forms = [
        "out += a[i]",
        "out += grid[i][j]",
        "grid[i][j] += out",
        "grid[i][j] <=> out",
        "if grid[i][j] == 1 { out += 1 }",
        "local t: u32 = grid[i][j] { out += t } delocal t = grid[i][j]",
        "local z: [u32; 3] { z[0] += 7\nout += z[0]\nz[0] -= 7 } delocal z",
        "local z: [u64; 2] { skip } delocal z",
    ];
    for form in forms {
        for class in ["data", "control", "memory"] {
            let source = |limit: u32| {
                program(
                    &format!("#[budget({class} <= {limit})]\nfn f() {{ {form} }}\n"),
                    "cant f()",
                )
            };
            let accepted = |limit: u32| {
                let f = Temp::with("array_reads_budget.rc", &source(limit));
                recant(&["check".as_ref(), f.path().as_os_str()]).code == Exit::Ok
            };
            let (mut least, mut top) = (0, 256);
            while least < top {
                let middle = (least + top) / 2;
                if accepted(middle) {
                    top = middle;
                } else {
                    least = middle + 1;
                }
            }
            assert!(least < 256, "no limit: {class}: {form}");
            let at = |limit: u32| {
                let f = Temp::with("array_reads_budget.rc", &source(limit));
                emitted(f.path()).is_some()
            };
            assert!(at(least), "{class} {least}: {form}");
            assert!(least == 0 || !at(least - 1), "{class} {least}: {form}");
        }
    }
}
