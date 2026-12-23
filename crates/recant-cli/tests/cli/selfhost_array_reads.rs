use crate::cgen::width;
use crate::selfhost::{Main, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/array_expr_reads.rc");

const DECLS: &str = "edition \"2027\"
const N: u32 = 2
const K: [u32; 4] = [0, 1, 1, 2]
struct Point { x: u32, y: u8 }
struct Buffer { a: [u32; 4], k: u32 }
i: u32
j: u32
out: u32
x8: u8
x16: u16
si: i32
out64: u64
a: [u32; 4]
b: [u32; 4]
bytes: [u8; 4]
ints: [i32; 4]
w: [u64; 2]
pts: [Point; 4]
buf: Buffer
grid: [[u32; 4]; 3]
mw: [[u64; 2]; 2]
mb: [[u8; 2]; N]
";

fn program(fns: &str, body: &str) -> String {
    format!("{DECLS}{fns}fn main() {{\n{body}\n}}\n")
}

fn stores(vars: usize, all: usize) -> Vec<Vec<u32>> {
    let mut seed = 0x2545_f491u32;
    let globals = 9;
    (0..6)
        .map(|round| {
            (0..all)
                .map(|at| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    match (round, at) {
                        (0, _) => 0,
                        (_, at) if at >= globals && at < vars => 0,
                        (5, _) => seed % 4,
                        _ => seed % 2,
                    }
                })
                .collect()
        })
        .collect()
}

fn agrees(src: &str, stores: impl Fn(usize, usize) -> Vec<Vec<u32>>) -> (usize, usize) {
    let f = Temp::with("array_reads.rc", src);
    let path = f.path().to_str().expect("path");
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{src}\n{}", mir.err);
    let vars = mir
        .out
        .lines()
        .next()
        .expect("vars")
        .split_whitespace()
        .count()
        - 1;
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    assert!(
        part.contains(&format!("#define RC_NVARS ((size_t){vars})")),
        "other variables than {vars}:\n{src}"
    );
    let bin = native(&part);
    let (mut done, mut stopped) = (0, 0);
    for store in stores(vars, width(&part)) {
        let start = csv(&store);
        for way in [&[][..], &["--backward"][..]] {
            let mut args = vec!["run", path, "--fuel", "65536", "--budget", "65536"];
            args.extend(["--store", start.as_str()]);
            args.extend(way);
            let want = recant(&args);
            let mut args = vec!["--store", start.as_str()];
            args.extend(way);
            let (code, got) = exec(bin.bin.path(), &args);
            assert_eq!(
                (code == Some(0), got.as_str()),
                (want.code == Exit::Ok, want.out.trim_end()),
                "{src}\nstore={start} {way:?}"
            );
            if code != Some(0) {
                stopped += 1;
                continue;
            }
            done += 1;
            if way.is_empty() {
                let end = got.replace("] m [", ",").replace(['[', ']', ' '], "");
                let back = exec(bin.bin.path(), &["--backward", "--store", &end]);
                let first = back.1.replace("] m [", ",").replace(['[', ']', ' '], "");
                assert_eq!((back.0, first), (Some(0), start.clone()), "{src}");
            }
        }
    }
    (done, stopped)
}

fn all_agree(fns: &str, bodies: &[&str]) {
    for body in bodies {
        let (done, _) = agrees(&program(fns, body), stores);
        assert!(done > 0, "every store stops: {body}");
    }
}

fn stops(bodies: &[&str]) {
    for body in bodies {
        let (done, stopped) = agrees(&program("", body), stores);
        assert!(done == 0 && stopped > 0, "a store finishes: {body}");
    }
}

fn check_offset(src: &str, text: &str) -> usize {
    let at = text
        .split(".rc:")
        .nth(1)
        .unwrap_or_else(|| panic!("no position: {text}"));
    let mut at = at.split(':').map(|n| n.parse::<usize>());
    let (line, col) = (
        at.next().expect("line").expect("line"),
        at.next().expect("column").expect("column"),
    );
    let before: usize = src.lines().take(line - 1).map(|l| l.len() + 1).sum();
    before + col - 1
}

fn refused_at(src: &str, code: &str) {
    let f = Temp::with("array_reads_bad.rc", src);
    let check = recant(&["check".as_ref(), f.path().as_os_str()]);
    let text = format!("{}{}", check.out, check.err);
    assert_eq!(check.code, Exit::Diagnostics, "{src}");
    assert!(text.contains(code), "{src}\n{text}");
    let o = run(stage1(Main::Emit), f.path());
    assert_ne!(o.status.code(), Some(0), "stage 1 accepted:\n{src}");
    assert_eq!(
        String::from_utf8_lossy(&o.stdout).trim_end(),
        format!("refused {}", check_offset(src, &text)),
        "{src}\n{text}"
    );
}

#[test]
fn stage1_runs_the_array_read_showcase_both_ways() {
    let starts = [[0, 1], [1, 1], [1, 0], [2, 1]];
    let (done, stopped) = agrees(SHOWCASE, |_, all| {
        starts
            .iter()
            .map(|s| {
                let mut store = s.to_vec();
                store.resize(all, 0);
                store
            })
            .collect()
    });
    assert!(done > 0 && stopped > 0, "{done} {stopped}");
}

#[test]
fn stage1_reads_array_elements_in_every_statement() {
    all_agree(
        "",
        &[
            "out += a[i] * b[j] + a[i]\nout -= a[b[j]]\nout ^= a[1] & 3",
            "a[i] += b[j] + 1\nb[j] ^= a[i]\nbuf.a[i] -= b[1]",
            "a[0] ^= b[i & 1]\na[b[0]] <=> a[1]\na[b[1] as u32] <=> a[2]\nout <=> a[b[0]]",
            "out64 += w[1] + 1\nw[0] ^= out64\nsi += ints[j] - 1\nout += bytes[i] as u32",
            "out += pts[i].x * pts[1].x\nout ^= pts[j].x\npts[i].x += a[1]\nx8 += pts[j].y",
            "assert(a[i] <= 3)\nfor k in a[i]..b[j] { out += k }",
            "local t: u32 = a[i] + 1 { out += t } delocal t = a[i] + 1",
            "local t: u64 = w[i & 1] { out64 += t } delocal t = w[i & 1]",
            "with { let r: u32 = a[i] } do { out += r }",
            "if a[i] == b[j] { out += 1 } else { out += 2 }\nif a[i] { out += 4 } fi a[i]",
            "if K[i & 3] { out += 1 } fi K[i & 3]\nif K[1] == a[j] { out += 1 } fi K[1] == a[j]",
            "for k in 0..(a[0] + len(b)) { b[0] += 1 }\nfor k in 0..(b[1] + len(a)) { out += a[2] }",
            "for k in 0..3 { if a[k] < a[k + 1] { a[k] <=> a[k + 1] } fi a[k + 1] < a[k] }",
        ],
    );
}

#[test]
fn stage1_checks_each_matrix_axis_and_flattens_rows() {
    all_agree(
        "",
        &[
            "out += grid[i][j] + grid[1][2]\nout ^= grid[i][j]",
            "grid[i][j] += out + 1\ngrid[j][i] ^= a[i]\ngrid[i][3] -= a[j]",
            "out64 += mw[i & 1][j & 1]\nmw[i & 1][0] += out64\nx8 += mb[j & 1][1]\nmb[0][i & 1] ^= x8",
            "out += grid[a[i] & 1][b[j]]\nout += grid[grid[0][1] & 1][j]",
            "for r in 0..3 { for c in 0..4 { grid[r][c] += 5 } }",
            "for r in 0..3 { out += grid[r][i]\ngrid[r][j] += a[i] }",
            "for c in 0..2 { out += grid[i][c]\nif grid[c][i] { out += 1 } fi grid[c][i] }",
            "grid[i][j] <=> out\na[i] <=> grid[1][j]\ngrid[0][i] <=> grid[1][j]",
            "local t: u32 = grid[i][j] { out += t } delocal t = grid[i][j]",
            "assert(grid[i][j] == grid[i][j])",
        ],
    );
    stops(&[
        "out += grid[3][0]",
        "out += grid[0][4]",
        "grid[0][4] += 1",
        "out += grid[0 - 1][0]",
        "out += grid[1073741824][0]",
        "grid[1][1] <=> grid[1][1]",
    ]);
}

#[test]
fn stage1_types_each_matrix_axis_alone() {
    for body in [
        "wide_row[x8][150] += 7\nout += wide_row[x8][x8]",
        "wide_row[x8 + 255][3] += 1",
        "wide_row[x8][x8 + 255] += 1",
        "out += grid[x16 + 65535][x8]",
        "out += grid[x8][i]\nout += grid[i][x16]",
        "out += grid[i == 0][j == 1]",
        "for r in 0..3 { out += grid[r][x8] }",
    ] {
        let decl = "wide_row: [[u32; 200]; 3]\ni: u32\n";
        let src = program("", body).replacen("i: u32\n", decl, 1);
        let (done, _) = agrees(&src, stores);
        assert!(done > 0, "every store stops: {body}");
    }
}

#[test]
fn stage1_repeats_a_condition_without_fi() {
    all_agree(
        "",
        &[
            "if grid[0][1] != grid[1][0] { out ^= a[1] }",
            "if grid[grid[0][2] & 1][3] == grid[2][1] { out64 += w[0] }",
            "if grid[i][j] <= grid[1][1] || a[i] == 1 { out += pts[j].x } else { out -= 1 }",
            "if a[i] + 1 { j += 1 }\nif a[i & 3] == 1 && b[1] != 0 { j += 1 }",
        ],
    );
    for body in [
        "if a[i] == 1 { i += 1 }",
        "if grid[i][0] == 1 { i += 1 }",
        "if grid[0][i] == 1 { i += 1 }",
        "if grid[0][i + 1] == 1 { for k in 0..2 { i += 1 } }",
        "if grid[0][a[i]] == 1 { a[1] += 1 }",
        "if grid[0][i] == 1 { i <=> j }",
        "if grid[0][i] == 1 { out += 1 } else { i += 1 }",
        "if grid[0][1] == 1 { grid[i][j] += 1 }",
    ] {
        refused_at(&program("", body), "R-WF-026");
    }
}

#[test]
fn stage1_allocates_and_checks_array_locals() {
    all_agree(
        "",
        &[
            "local z: [u32; 3] { z[0] += 7\nout += z[i & 1]\nz[0] -= 7 } delocal z",
            "local z: [u64; 2] { z[1] += 4294967297\nout64 += z[i & 1]\nz[1] -= 4294967297 } delocal z",
            "local z: [u8; N] { z[1] += 200\nx8 += z[1]\nz[1] -= 200 } delocal z",
            "local z: [i32; N * 2] { z[3] -= 3\nsi += z[3]\nz[3] += 3 } delocal z",
            "local z: [u32; 2] { local v: [u32; 2] { v[1] += i\nz[0] += v[1]\nout += z[0]\nz[0] -= v[1]\nv[1] -= i } delocal v } delocal z",
            "local z: [u32; 2] { z[0] += 1\nz[0] -= 1 } delocal z\nlocal z: [u32; 3] { z[2] += j\nout += z[2]\nz[2] -= j } delocal z",
            "for k in 0..2 { local z: [u32; 2] { z[k] += 5\nout += z[k]\nz[k] -= 5 } delocal z }",
            "if i == 1 { local z: [u32; 1] { z[0] += 1\nout += z[0]\nz[0] -= 1 } delocal z }",
            "local z: [u32; 4] { for k in 0..4 { z[k] += grid[1][k] }\nfor k in 0..4 { out += z[k] * a[k] }\nfor k in 0..4 { z[k] -= grid[1][k] } } delocal z",
        ],
    );
    all_agree(
        "fn fill(z: &mut [u32; 3], k: &u32) { z[1] += k }
fn drain(z: &mut [u32; 3], k: &u32) { z[1] -= k }
fn take(z: &[u32; 3], o: &mut u32) { o += z[1] }
fn down(o: &mut u32, k: &u32) { local z: [u32; 2] { z[0] += 1
if k > 0 { local n: u32 = k - 1 { cant down(o, &n) } delocal n = k - 1 }
o += z[0]\nz[0] -= 1 } delocal z }
",
        &[
            "local z: [u32; 3] { cant fill(&mut z, &i)\ncant take(&z, &mut out)\ncant drain(&mut z, &i) } delocal z",
            "cant down(&mut out, &i)",
        ],
    );
    all_agree(
        "fn sized<const Q: u32>(o: &mut u32) {
local z: [u32; Q] { z[1] += Q\no += z[1]\nz[1] -= Q } delocal z }
",
        &["cant sized::<2>(&mut out)\ncant sized::<3>(&mut out)"],
    );
    stops(&[
        "local z: [u32; 3] { z[2] += 7 } delocal z",
        "local z: [u64; 2] { z[1] += 4294967296 } delocal z",
        "local z: [u64; 2] { z[0] += 1 } delocal z",
        "local z: [u32; 3] { out += z[3] } delocal z",
    ]);
}

#[test]
fn stage1_keeps_a_branch_in_a_with_setup_beside_array_forms() {
    let branch = "with { if i == 1 { i += 1 } } do { out += i }";
    let forms = [
        "out += a[0] + 1",
        "out += grid[i & 1][1] * 3\ngrid[0][j & 3] += 2",
        "if a[1] == b[1] { j += 1 }",
    ];
    let hold = "local z: [u32; 2] { z[1] += 3\nout += z[i & 1]\nz[1] -= 3 } delocal z";
    let fns = format!(
        "fn form() {{ {} }}\nfn hold() {{ {hold} }}\nfn branch() {{ {branch} }}\n",
        forms.join("\n")
    );
    let mixed = "with { if i == 1 { i += 1 } } do { out += a[1] + i }
with { let r: u32 = a[1]\nif i == 1 { i += 1 } else { i += 2 } } do { out += r + i }";
    for body in [
        format!(
            "{branch}\n{}\n{branch}",
            forms.join(format!("\n{branch}\n").as_str())
        ),
        "cant form()\ncant branch()".to_owned(),
        mixed.to_owned(),
    ] {
        let (done, stopped) = agrees(&program(&fns, &body), stores);
        assert!(done > 0 && stopped == 0, "{done} {stopped}: {body}");
    }
    all_agree(
        &fns,
        &[
            &format!("{hold}\n{branch}"),
            &format!("{branch}\n{hold}"),
            "cant hold()\ncant branch()",
        ],
    );
}

#[test]
fn stage1_keeps_casts_in_repeated_expressions() {
    let wide = |vars: usize, all: usize| {
        (0..6)
            .map(|round| {
                (0..all)
                    .map(|at| match (round, at) {
                        (_, at) if at >= 9 && at < vars => 0,
                        (0, _) => 0,
                        (_, at) => [256, 257, 1, 0, 65537][(at + round) % 5],
                    })
                    .collect()
            })
            .collect()
    };
    let types = ["u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64"];
    let mut bodies = [String::new(), String::new()];
    for (at, ty) in types.iter().enumerate() {
        bodies[0] += &format!("if (a[1] as {ty}) == 1 {{ out += {} }}\n", 1 << at);
        bodies[1] += &format!(
            "with {{ if (a[1] as {ty}) == 1 {{ j += 1 }} else {{ j += 2 }} }} do {{ out += j << {} }}\n",
            2 * at
        );
    }
    for body in bodies {
        let (done, stopped) = agrees(&program("", &body), wide);
        assert!(done > 0 && stopped == 0, "{done} {stopped}: {body}");
    }
    for ty in ["u8", "u16"] {
        let body = format!(
            "out += grid[(i as {ty})][0]
grid[1][(i as {ty})] += 1
grid[(i as {ty})][0] <=> out"
        );
        let (done, stopped) = agrees(&program("", &body), wide);
        assert!(
            done > 0 && (ty == "u16" || stopped == 0),
            "{done} {stopped}: {body}"
        );
    }
}

#[test]
fn stage1_reports_hidden_types_where_check_does() {
    for body in [
        "if w[0] { out += 1 }",
        "if w[i & 1] + 1 { out += 1 } else { out += 2 }",
        "if w[0] == 1 { out += 1 } fi w[0]",
        "if a[0] == 1 { out += 1 } fi out64",
        "local s: u8 = a[0] { skip } delocal s = 0",
        "local s: u8 = 0 { skip } delocal s = a[0]",
        "local s: u64 = a[0] { skip } delocal s = 0",
        "local s: u32 = w[0] { skip } delocal s = 0",
    ] {
        refused_at(&program("", body), "R-WF-027");
    }
    all_agree(
        "",
        &["if bytes[1] { out += 1 }\nif ints[0] { out += 2 }\nif a[1] + 1 { out += 4 }"],
    );
}

fn with_modes(body: &str) -> String {
    let decls = "enum Mode { A, B, V(u32) }\nmode: Mode\ni: u32\n";
    program("", body).replacen("i: u32\n", decls, 1)
}

#[test]
fn stage1_sees_condition_writes_in_enum_match_arms() {
    let arms = |first: &str, second: &str| {
        format!("match mode {{ Mode::A => {{ {first} }}, _ => {{ {second} }} }}")
    };
    for (cond, write) in [
        ("a[0] == 1", "a[0] += 1"),
        ("a[0] == 1", "a[2] <=> out"),
        ("a[i & 3] == 1", "i += 1"),
        ("a[0] == 1 && j == 2", "j += 1"),
        ("grid[0][1] == 1", "grid[1][1] += 1"),
    ] {
        let first = arms(write, "out += 1");
        let last = arms("out += 1", write);
        let payload = format!(
            "match mode {{ Mode::A => {{ out += 1 }}, Mode::B => {{ out += 2 }}, Mode::V(x) => {{ out += x\n{write} }} }}"
        );
        for body in [
            format!("if {cond} {{ {first} }}"),
            format!("if {cond} {{ {last} }}"),
            format!("if {cond} {{ {payload} }}"),
            format!("if {cond} {{ out += 1 }} else {{ {first} }}"),
            format!("if {cond} {{ if x8 == 1 {{ {first} }} }}"),
            format!("if {cond} {{ for k in 0..2 {{ {last} }} }}"),
            format!("if {cond} {{ with {{ b[0] += 1 }} do {{ {first} }} }}"),
        ] {
            refused_at(&with_modes(&body), "R-WF-026");
        }
    }
    refused_at(
        &with_modes(&format!(
            "for k in 0..a[0] {{ {} }}",
            arms("a[0] += 1", "out += 1")
        )),
        "R-WF-010",
    );
    for body in [
        format!("if a[0] == 1 {{ {} }}", arms("out += 1", "j += 2")),
        format!("if a[i & 3] == 1 {{ {} }}", arms("b[0] += 1", "out += 1")),
    ] {
        let (done, _) = agrees(&with_modes(&body), stores);
        assert!(done > 0, "every store stops: {body}");
    }
}

#[test]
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
