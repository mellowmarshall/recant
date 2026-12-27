use crate::bindgen_fixtures::{OPT_CONSTS_VECTORS, comp_consts_src, opt_consts_pair};
use crate::bindgen_native::NativeBatch;
use crate::bindgen_vectors::{Dir, Golden, Lane, bindgen_ok, eval_golden, file_layout, word_index};
use crate::support::{examples_dir, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;
use std::path::Path;

const OTHER: &str = "edition \"2027\"\nenum Mode { Idle, Add(u32), Pair { x: u32, y: u32 } }\n";

const WIDE: &str = r#"edition "2027"
import "other.rc" as other
enum Big { Off, Wide(u64), Neg { v: i64, k: u32 } }
struct Holder { b: Big, n: u32, mo: other::Mode, cells: [u32; 2] }
const LIMIT: u32 = 7
const ADD: u32 = other::Mode::Add
h: Holder
modes: [other::Mode; 3]
grid: [[u32; 2]; 2]
w: i64
i: u32
fn main() {
  match h.b {
    Big::Off => { h.n += LIMIT },
    Big::Wide(x) => { x += 1 },
    Big::Neg { v, k } => { v -= 1; k += 2 },
  }
  retag modes[i]: other::Mode::Idle -> other::Mode::Add
  match h.mo {
    other::Mode::Idle => { h.cells[1] += 3 },
    other::Mode::Add(a) => { a += ADD },
    other::Mode::Pair { x, y } => { x += y },
  }
  w -= 5
  grid[1][0] += 2
}
"#;

const MODES: &str = "edition \"2027\"
enum Mode { Idle, Active, Done }
const DEFAULT_MODE: Mode = Mode::Active
const MODES: [Mode; 2] = [Mode::Idle, Mode::Done]
struct Cfg { mode: Mode, limit: u16 }
const CFG: Cfg = Cfg { mode: Mode::Done, limit: 7 }
const PAIR: (Mode, u8) = (Mode::Active, 9)
x: u32
fn main() { x += 5 }
";

fn capitalize(prefix: &str) -> String {
    let mut ty = prefix.to_string();
    ty[..1].make_ascii_uppercase();
    ty
}

fn assign_tagged(lang: &str, ty: &str, paths: &[Option<Lane>], words: &[u32]) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = if lang == "c" {
        format!("{{ {ty}State s = {{0}};\n")
    } else {
        format!("{{ let mut s = {ty}State::default();\n")
    };
    for (i, lane) in paths.iter().enumerate() {
        let Some(lane) = lane.as_ref().filter(|l| !l.low) else {
            continue;
        };
        let path = &lane.path;
        body += &match (lane.high, lang) {
            (None, "c") => format!("s.{path} = UINT32_C({});\n", words[i]),
            (None, _) => format!("s.{path} = {}u32;\n", words[i]),
            (Some(signed), _) => {
                let v = words[i - 1] as u64 | ((words[i] as u64) << 32);
                match (signed, lang) {
                    (false, "c") => format!("s.{path} = UINT64_C({v});\n"),
                    (true, "c") => format!("s.{path} = (int64_t)UINT64_C({v});\n"),
                    (false, _) => format!("s.{path} = {v}u64;\n"),
                    (true, _) => format!("s.{path} = {v}u64 as i64;\n"),
                }
            }
        };
    }
    if lang == "rust" {
        body += "let before = s.clone();\n";
    }
    body
}

fn compare_tagged(lang: &str, paths: &[Option<Lane>], words: &[u32]) -> String {
    let mut body = String::new();
    for (lane, want) in paths.iter().zip(words) {
        let Some(lane) = lane else {
            assert_eq!(*want, 0);
            continue;
        };
        let (path, shift) = (&lane.path, if lane.high.is_some() { 32 } else { 0 });
        body += &if lang == "c" {
            format!("assert((uint32_t)((uint64_t)s.{path} >> {shift}) == UINT32_C({want}));\n")
        } else {
            format!("assert_eq!(((s.{path} as u64) >> {shift}) as u32, {want}u32);\n")
        };
    }
    body
}

fn stop_tagged(
    lang: &str,
    prefix: &str,
    dir: &str,
    stop: &str,
    paths: &[Option<Lane>],
    start: &[u32],
) -> String {
    if lang == "rust" {
        return format!(
            "assert_eq!({prefix}_{dir}(&mut s), Err(RecantStop::{stop}));\n\
             assert_eq!(s, before);\n"
        );
    }
    format!("assert({prefix}_{dir}(&s) == {prefix}_{stop});\n")
        + "for (size_t i = 0; i < sizeof s.recant_flags / sizeof s.recant_flags[0]; i++) \
           assert(s.recant_flags[i] == 0);\n"
        + &compare_tagged(lang, paths, start)
}

fn tagged_case(
    lang: &str,
    prefix: &str,
    ty: &str,
    paths: &[Option<Lane>],
    g: &Golden,
) -> (String, bool) {
    let mut body = assign_tagged(lang, ty, paths, &g.start);
    let reached = match &g.forward {
        Outcome::Ok(end) => {
            body += &if lang == "c" {
                format!("assert({prefix}_forward(&s) == {prefix}_OK);\n")
            } else {
                format!("assert_eq!({prefix}_forward(&mut s), Ok(()));\n")
            };
            body += &compare_tagged(lang, paths, end);
            body += &if lang == "c" {
                format!("assert({prefix}_backward(&s) == {prefix}_OK);\n")
            } else {
                format!("assert_eq!({prefix}_backward(&mut s), Ok(()));\n")
            };
            body += &compare_tagged(lang, paths, &g.start);
            if lang == "rust" {
                body += "assert_eq!(s, before);\n";
            }
            true
        }
        Outcome::Stop(s) => {
            body += &stop_tagged(lang, prefix, "forward", s, paths, &g.start);
            if let Some(s) = &g.backward_stop {
                body += &stop_tagged(lang, prefix, "backward", s, paths, &g.start);
            }
            false
        }
    };
    (body + "}\n", reached)
}

fn push_tagged_file(
    batch: &mut NativeBatch,
    file: &Path,
    goldens: &[Golden],
    extra: &[&str],
    tail: [&str; 2],
) -> (String, String, String) {
    let prefix = format!("k{}", batch.next_id());
    let ty = capitalize(&prefix);
    let (_, paths) = file_layout(file);
    let mut bodies = [String::new(), String::new()];
    for (idx, lang) in ["c", "rust"].into_iter().enumerate() {
        let mut reached = (false, false);
        for g in goldens {
            let (text, ok) = tagged_case(lang, &prefix, &ty, &paths, g);
            bodies[idx] += &text;
            reached = (reached.0 || ok, reached.1 || !ok);
        }
        assert_eq!(reached, (true, true), "{file:?} needs Ok and stop vectors");
        bodies[idx] += &tail[idx].replace("kernel_", &format!("{prefix}_"));
    }
    let c = bindgen_ok(file, "c", &prefix, extra);
    let rs = bindgen_ok(file, "rust", &prefix, extra);
    batch.push(&prefix, &c, &bodies[0], &rs, &bodies[1]);
    (ty, c, rs)
}

fn committed_tagged(relative: &str) -> (std::path::PathBuf, Vec<Golden>) {
    let file = examples_dir().join(relative);
    let src = std::fs::read_to_string(&file).unwrap();
    let starts = runs(&src).unwrap();
    let inputs: Vec<(Vec<u32>, u32, u32)> = starts
        .iter()
        .map(|r| (r.start.clone(), r.fuel, r.budget))
        .collect();
    let goldens = eval_golden(&file, &inputs);
    for (run, g) in starts.iter().zip(&goldens) {
        assert_eq!(g.forward, run.want, "{relative}");
    }
    (file, goldens)
}

pub(super) fn push_tagged(batch: &mut NativeBatch) {
    let (retag, retag_g) = committed_tagged("../ed2027/retag_fsm.rc");
    push_tagged_file(batch, &retag, &retag_g, &[], ["", ""]);
    let (tagged, tagged_g) = committed_tagged("scoped/tagged_state.rc");
    let (ty, c, rs) = push_tagged_file(batch, &tagged, &tagged_g, &[], ["", ""]);
    assert!(c.contains(&format!("{ty}State_1")), "{c}");
    assert!(rs.contains(&format!("{ty}State_1")), "{rs}");
    push_tagged_file(batch, &tagged, &tagged_g, &["--opt"], ["", ""]);

    let dir = Dir::new("bindgen-tagged-wide");
    dir.write("other.rc", OTHER);
    let file = dir.write("wide.rc", WIDE);
    let (_, paths) = file_layout(&file);
    let zero = vec![0; paths.len()];
    let set = |pairs: &[(&str, u32)]| {
        let mut start = zero.clone();
        for (path, value) in pairs {
            start[word_index(&paths, path)] = *value;
        }
        (start, 4096, 4096)
    };
    let starts = [
        set(&[]),
        set(&[("h.b.tag", 1), ("h.b.p0", u32::MAX), ("h.b.p1", u32::MAX)]),
        set(&[("h.b.tag", 2), ("h.b.p1", 0x8000_0000), ("h.mo.tag", 1)]),
        set(&[("h.mo.tag", 2), ("h.mo.p0", 4), ("h.mo.p1", 9), ("i", 2)]),
        set(&[("h.b.tag", 3)]),
        set(&[("modes[1].tag", 1), ("i", 1)]),
        set(&[("i", 3)]),
    ];
    let lane = word_index(&paths, "w");
    assert!(
        paths[lane + 1]
            .as_ref()
            .is_some_and(|l| l.high == Some(true))
    );
    let goldens = eval_golden(&file, &starts);
    let (ty, c, _) = push_tagged_file(
        batch,
        &file,
        &goldens,
        &["--consts"],
        [
            "assert(kernel_LIMIT == 7u && kernel_ADD == 1u);\n",
            "assert_eq!((LIMIT, ADD), (7, 1));\n",
        ],
    );
    assert!(
        c.contains(&format!("typedef struct {ty}other_Mode {{")),
        "{c}"
    );
    assert!(c.find(&format!("struct {ty}Big {{")) < c.find(&format!("struct {ty}Holder {{")));
    push_tagged_file(batch, &file, &goldens, &["--opt"], ["", ""]);
}

pub(super) fn push_consts_and_enums(batch: &mut NativeBatch) {
    let dir = Dir::new("bindgen-native-consts");
    let (c_plain, c_opt) = opt_consts_pair(&dir, "c", "optplain", "optk", false);
    assert!(c_plain.contains("UINT32_C(3)") && c_plain.contains("UINT32_C(0)"));
    assert!(c_opt.contains("UINT32_C(7)") && !c_opt.contains("UINT32_C(3)"));
    assert!(c_opt.contains("static const int64_t optk_MOST = (-9223372036854775807LL - 1);"));
    let (rs_plain, rs_opt) = opt_consts_pair(&dir, "rust", "optplain", "optk", false);
    assert!(rs_opt.contains("pub const MOST: i64 = -9223372036854775808;"));
    let _ = batch.next_id();
    batch.push("optplain", &c_plain, "", &rs_plain, "");
    let mut c_body = String::from(
        "assert(optk_ROUNDS == 16u && optk_LOW == -128 && optk_NEG == INT32_MIN);\n\
         assert(optk_WIDE == UINT64_MAX && optk_MOST == INT64_MIN && optk_ON && !optk_OFF);\n\
         assert(sizeof optk_ONE / sizeof optk_ONE[0] == 1 && optk_ONE[0] == 7u);\n\
         assert(sizeof optk_SBOX == 4 && optk_SBOX[0] == 1u && optk_SBOX[1] == 2u && \
         optk_SBOX[2] == 5u && optk_SBOX[3] == 10u);\n\
         assert(sizeof optk_TAG == 2 && optk_TAG[0] == 'O' && optk_TAG[1] == 'K' && \
         optk_const_forward == 5u);\n",
    );
    let mut rs_body = String::from(
        "const _: () = assert!(ROUNDS == 16 && LOW == i8::MIN && NEG == i32::MIN);\n\
         assert_eq!(WIDE, u64::MAX);\nassert_eq!(MOST, i64::MIN);\nassert!(ON && !OFF);\n\
         assert_eq!(ONE, [7u32]);\nassert_eq!(SBOX, [1u8, 2, 5, 10]);\n\
         assert_eq!(&TAG, b\"OK\");\nassert_eq!(forward, 5u32);\n\
         let _ = (super::optplain::OptplainPair { a: 1, b: 2 }, OptkPair { a: 1, b: 2 }, PAIR);\n",
    );
    for v in OPT_CONSTS_VECTORS {
        c_body += &format!(
            "{{ OptplainState p = {{0}}; OptkState o = {{0}};\n\
             p.x = o.x = {}u; p.y = o.y = {}u; p.a = o.a = {}u;\n\
             assert(optplain_forward(&p) == optplain_OK && optk_forward(&o) == optk_OK);\n\
             assert(p.x == o.x && p.y == o.y && p.a == o.a && o.x == {}u && o.y == {}u);\n\
             assert(optplain_backward(&p) == optplain_OK && optk_backward(&o) == optk_OK);\n\
             assert(o.x == {}u && o.y == {}u && p.x == o.x && p.y == o.y); }}\n",
            v[0], v[1], v[2], v[3], v[4], v[0], v[1]
        );
        rs_body += &format!(
            "{{ let mut p = super::optplain::OptplainState::default(); \
             let mut o = OptkState::default();\n\
             p.x = {0}; o.x = {0}; p.y = {1}; o.y = {1}; p.a = {2}; o.a = {2};\n\
             assert!(super::optplain::optplain_forward(&mut p).is_ok() && \
             optk_forward(&mut o).is_ok());\n\
             assert_eq!((p.x, p.y, p.a), (o.x, o.y, o.a));\n\
             assert_eq!((o.x, o.y), ({3}, {4}));\n\
             assert!(super::optplain::optplain_backward(&mut p).is_ok() && \
             optk_backward(&mut o).is_ok());\n\
             assert_eq!((p.x, p.y, o.x, o.y), ({0}, {1}, {0}, {1})); }}\n",
            v[0], v[1], v[2], v[3], v[4]
        );
    }
    let _ = batch.next_id();
    batch.push("optk", &c_opt, &c_body, &rs_opt, &rs_body);

    let comp_rc = dir.write("comp.rc", &comp_consts_src(false));
    let comp_c = bindgen_ok(&comp_rc, "c", "comp", &["--consts"]);
    for line in [
        "#include <stdbool.h>\n",
        "static const int16_t comp_G2[2][3] = { { 1, -2, 3 }, { -4, 5, -6 } };\n",
        "static const struct { int16_t x; bool y; } comp_PTS[2] = { { 1, true }, { -2, false } };\n",
        "static const struct { uint32_t _0; int64_t _1; bool _2; } comp_T = { 7u, -9LL, true };\n",
        "static const uint32_t comp_ONE[1][1] = { { 42u } };\n",
    ] {
        assert!(comp_c.contains(line), "{line}\n{comp_c}");
    }
    let comp_rs = bindgen_ok(&comp_rc, "rust", "comp", &["--consts"]);
    for line in [
        "pub const G2: [[i16; 3]; 2] = [[1, -2, 3], [-4, 5, -6]];\n",
        "pub const T: (u32, i64, bool) = (7, -9, true);\n",
        "pub const PAIRS: [(u8, i16); 2] = [(1, -1), (2, -2)];\n",
        "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct Point {\n    pub x: i16,\n    pub y: bool,\n}\n",
    ] {
        assert!(comp_rs.contains(line), "{line}\n{comp_rs}");
    }
    assert_eq!(comp_rs.matches("pub struct Point ").count(), 1, "{comp_rs}");
    let _ = batch.next_id();
    batch.push(
        "comp",
        &comp_c,
        "{ int n = 1;\n\
         assert(sizeof comp_G2 == 6 * sizeof(int16_t) && sizeof comp_G2[0] == 3 * sizeof(int16_t));\n\
         assert(comp_G2[0][0] == 1 && comp_G2[0][1] == -2 && comp_G2[0][2] == 3);\n\
         assert(comp_G2[1][0] == -4 && comp_G2[1][1] == 5 && comp_G2[1][2] == -6);\n\
         for (int i = 0; i < 2; i++) for (int j = 0; j < 2; j++) for (int k = 0; k < 2; k++) \
         assert(comp_G3[i][j][k] == n++);\n\
         assert(sizeof comp_G3 == 8 && comp_ORIGIN.x == -3 && comp_ORIGIN.y);\n\
         assert(comp_BIG.a == UINT32_MAX && comp_BIG.on && comp_BIG.w == INT64_MIN);\n\
         assert(comp_BIG.arr[0] == 9 && comp_BIG.arr[1] == 8 && comp_BIG.p.x == INT16_MIN && !comp_BIG.p.y);\n\
         assert(comp_BIG.t._0 == 255 && comp_BIG.t._1);\n\
         assert(sizeof comp_PTS / sizeof comp_PTS[0] == 2 && comp_PTS[0].x == 1 && comp_PTS[0].y && \
         comp_PTS[1].x == -2 && !comp_PTS[1].y);\n\
         assert(comp_T._0 == 7u && comp_T._1 == -9 && comp_T._2);\n\
         assert(comp_PAIRS[0]._0 == 1 && comp_PAIRS[0]._1 == -1 && comp_PAIRS[1]._0 == 2 && comp_PAIRS[1]._1 == -2);\n\
         assert(sizeof comp_ONE == sizeof(uint32_t) && comp_ONE[0][0] == 42u);\n\
         assert(comp_const_forward[0][0] == UINT64_MAX && comp_const_forward[1][0] == 0u);\n\
         CompState s = {0}; assert(comp_forward(&s) == comp_OK && s.x == 1u);\n\
         assert(comp_backward(&s) == comp_OK && s.x == 0u); }\n",
        &comp_rs,
        "assert_eq!(G2, [[1i16, -2, 3], [-4, 5, -6]]);\n\
         assert_eq!(G3, [[[1u8, 2], [3, 4]], [[5, 6], [7, 8]]]);\n\
         assert_eq!(ORIGIN, Point { x: -3, y: true });\n\
         assert_eq!(BIG, Big { a: u32::MAX, on: true, w: i64::MIN, arr: [9, 8], \
         p: Point { x: i16::MIN, y: false }, t: (255, true) });\n\
         assert_eq!(PTS, [Point { x: 1, y: true }, Point { x: -2, y: false }]);\n\
         assert_eq!(T, (7u32, -9i64, true));\n\
         assert_eq!(PAIRS, [(1u8, -1i16), (2, -2)]);\n\
         assert_eq!(ONE, [[42u32]]);\nassert_eq!(forward, [[u64::MAX], [0]]);\n\
         let mut s = CompState::default();\n\
         assert_eq!(comp_forward(&mut s), Ok(())); assert_eq!(s.x, 1);\n\
         assert_eq!(comp_backward(&mut s), Ok(())); assert_eq!(s.x, 0);\n",
    );

    let modes_rc = dir.write("modes.rc", MODES);
    let _ = batch.next_id();
    batch.push(
        "umodes",
        &bindgen_ok(&modes_rc, "c", "umodes", &["--consts"]),
        "{ assert(umodes_DEFAULT_MODE == 1u && umodes_MODES[0] == 0u && umodes_MODES[1] == 2u);\n\
         assert(umodes_CFG.mode == 2u && umodes_CFG.limit == 7u && umodes_PAIR._0 == 1u && umodes_PAIR._1 == 9u);\n\
         UmodesState s = {0}; s.x = 10u;\n\
         assert(umodes_forward(&s) == umodes_OK && s.x == 15u);\n\
         assert(umodes_backward(&s) == umodes_OK && s.x == 10u); }\n",
        &bindgen_ok(&modes_rc, "rust", "umodes", &["--consts"]),
        "assert_eq!(DEFAULT_MODE, 1); assert_eq!(MODES, [0, 2]);\n\
         assert_eq!(CFG, Cfg { mode: 2, limit: 7 }); assert_eq!(PAIR, (1, 9));\n\
         let mut s = UmodesState { x: 10, recant_slots: [0], recant_flags: [0] };\n\
         umodes_forward(&mut s).unwrap(); assert_eq!(s.x, 15);\n\
         umodes_backward(&mut s).unwrap(); assert_eq!(s.x, 10);\n",
    );

    let base = "edition \"2027\"\nenum Mode { Idle, Active, Done }\n\
                struct Cfg { mode: Mode, limit: u16 }\nx: u32\n";
    for (idx, extra) in [
        "enum Msg { Ping, Val { x: u32 } }",
        "mode: Mode",
        "modes: [Mode; 2]",
        "cfg: Cfg",
    ]
    .into_iter()
    .enumerate()
    {
        let src = dir.write(
            &format!("enum_state_{idx}.rc"),
            &format!("{base}{extra}\nfn main() {{ x += 5 }}\n"),
        );
        assert_eq!(
            recant(&["check", src.to_str().unwrap()]).code,
            Exit::Ok,
            "{extra}"
        );
        let prefix = format!("k{}", batch.next_id());
        let ty = capitalize(&prefix);
        batch.push(
            &prefix,
            &bindgen_ok(&src, "c", &prefix, &[]),
            &format!(
                "{{ {ty}State s = {{0}}; assert({prefix}_forward(&s) == 0 && s.x == 5); \
                 assert({prefix}_backward(&s) == 0 && s.x == 0); }}\n"
            ),
            &bindgen_ok(&src, "rust", &prefix, &[]),
            &format!(
                "let mut s = {ty}State::default(); assert_eq!({prefix}_forward(&mut s), Ok(())); \
                 assert_eq!(s.x, 5); assert_eq!({prefix}_backward(&mut s), Ok(())); \
                 assert_eq!(s, {ty}State::default());\n"
            ),
        );
    }
}
