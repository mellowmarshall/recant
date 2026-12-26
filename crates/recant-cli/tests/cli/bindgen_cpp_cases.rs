use super::CppBatch;
use crate::bindgen_fixtures::{OPT_CONSTS_VECTORS, comp_consts_src, opt_consts_pair};
use crate::bindgen_vectors::{COMMITTED, Dir, Lane, bindgen_ok, mir_module, mir_run};
use crate::support::{Temp, examples_dir, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;

fn assign(ns: &str, paths: &[Option<Lane>], words: &[u32]) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = format!("{{ {ns}::State s;\n");
    for (i, lane) in paths.iter().enumerate() {
        let Some(lane) = lane else { continue };
        if lane.low {
            continue;
        }
        let value = if lane.high.is_some() {
            words[i - 1] as u64 | ((words[i] as u64) << 32)
        } else {
            words[i] as u64
        };
        body += &format!(
            "[]<class T>(T& x) {{ x = static_cast<T>(UINT64_C({value})); }}(s.{});\n",
            lane.path
        );
    }
    body + "auto before = s;\n"
}

fn compare(paths: &[Option<Lane>], words: &[u32]) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = String::new();
    for (lane, want) in paths.iter().zip(words) {
        let Some(lane) = lane else {
            assert_eq!(*want, 0);
            continue;
        };
        let shift = if lane.high.is_some() { 32 } else { 0 };
        body += &format!(
            "assert(static_cast<std::uint32_t>(static_cast<std::uint64_t>(s.{}) >> {shift}) \
             == UINT32_C({want}));\n",
            lane.path
        );
    }
    body
}

fn vector_case(
    ns: &str,
    checked: &recant_mir::wf::Checked<'_>,
    paths: &[Option<Lane>],
    start: &[u32],
    fuel: u32,
    budget: u32,
    want: Option<&Outcome>,
) -> String {
    let expected = mir_run(checked, start, false, fuel, budget);
    if let Some(w) = want {
        assert_eq!(&expected, w);
    }
    let mut body = assign(ns, paths, start);
    match expected {
        Outcome::Ok(end) => {
            body += &format!("assert({ns}::ok({ns}::forward(s)));\n");
            body += &compare(paths, &end);
            match mir_run(checked, &end, true, fuel, budget) {
                Outcome::Ok(restored) => {
                    assert_eq!(restored, start);
                    body += &format!("assert({ns}::ok({ns}::backward(s))); assert(s == before);\n");
                    body += &compare(paths, start);
                }
                Outcome::Stop(stop) => {
                    body += &format!(
                        "before = s; assert({ns}::backward(s) == {ns}::Stop::{stop}); \
                         assert(s == before);\n"
                    );
                }
            }
        }
        Outcome::Stop(stop) => {
            body +=
                &format!("assert({ns}::forward(s) == {ns}::Stop::{stop}); assert(s == before);\n");
            if let Outcome::Stop(stop) = mir_run(checked, start, true, fuel, budget) {
                body += &format!(
                    "assert({ns}::backward(s) == {ns}::Stop::{stop}); assert(s == before);\n"
                );
            }
        }
    }
    body + "}\n"
}

pub(super) fn push_vectors(batch: &mut CppBatch) {
    for relative in COMMITTED {
        let file = examples_dir().join(relative);
        let src = std::fs::read_to_string(&file).unwrap();
        let (module, paths) = mir_module(&file);
        let checked = recant_mir::wf::check(&module).unwrap();
        let ns = batch.next_ns();
        let mut body = String::new();
        for run in runs(&src).unwrap() {
            body += &vector_case(
                &ns,
                &checked,
                &paths,
                &run.start,
                run.fuel,
                run.budget,
                Some(&run.want),
            );
        }
        batch.push(bindgen_ok(&file, "cpp", &ns, &[]), &body);
    }
    for ty in ["i32", "i64"] {
        let unsigned = if ty == "i64" { "u64" } else { "u32" };
        let division = if ty == "i32" {
            "quotient += a /$ b; remainder += a %$ b;"
        } else {
            "quotient += a + b; remainder -= a - b;"
        };
        let src = format!(
            "edition \"2027\"\na: {ty}\nb: {ty}\ncount: {unsigned}\nquotient: {ty}\n\
             remainder: {ty}\nleft: {ty}\nright: {unsigned}\nsigned_right: {ty}\n\
             wrapping: {ty}\nrotated: {ty}\n\
             fn main() {{ {division} left ^= a << count; right ^= (a as {unsigned}) >> count; \
             signed_right ^= a >>$ count; wrapping += a * b + (0 - b); rotated rotl= count }}"
        );
        let file = Temp::with("cpp-arithmetic.rc", &src);
        let (module, paths) = mir_module(file.path());
        let checked = recant_mir::wf::check(&module).unwrap();
        let ns = batch.next_ns();
        let min = if ty == "i64" {
            i64::MIN
        } else {
            i32::MIN as i64
        };
        let mut body = String::new();
        for (a, b, count) in [
            (-7, 2, 0),
            (7, -2, 1),
            (-7, -2, 31),
            (min, 1, 32),
            (min, 2, 33),
            (-1, 2, 63),
            (-1, 2, 64),
            (-1, 2, 65),
            (-1, 2, -1),
            (7, 0, 0),
            (min, -1, 0),
        ] {
            let mut start: Vec<u32> = [a, b, count, 0, 0, 0, 0, 0, 0, -1]
                .into_iter()
                .flat_map(|v| {
                    if ty == "i64" {
                        vec![v as u32, ((v as u64) >> 32) as u32]
                    } else {
                        vec![v as u32]
                    }
                })
                .collect();
            start.resize(module.vars.len(), 0);
            body += &vector_case(&ns, &checked, &paths, &start, 200_000, 200_000, None);
        }
        batch.push(bindgen_ok(file.path(), "cpp", &ns, &[]), &body);
    }
    let wide = "edition \"2027\"\na: u64\nb: u64\ncount: u64\nsum: u64\ndifference: u64\n\
                product: u64\nleft: u64\nright: u64\n\
                fn main() { sum += a + b; difference -= a - b; product ^= a * b; \
                left ^= a << count; right ^= a >> count }";
    let file = Temp::with("cpp-wide-wrap.rc", wide);
    let (module, paths) = mir_module(file.path());
    let checked = recant_mir::wf::check(&module).unwrap();
    let ns = batch.next_ns();
    let mut body = String::new();
    for count in [0, 1, 31, 32, 63, 64, 65, 0x1_0000_0001] {
        let mut start: Vec<u32> = [u64::MAX, 2, count, 0, 0, 0, 0, 0]
            .into_iter()
            .flat_map(|v| [v as u32, (v >> 32) as u32])
            .collect();
        start.resize(module.vars.len(), 0);
        body += &vector_case(&ns, &checked, &paths, &start, 200_000, 200_000, None);
    }
    batch.push(bindgen_ok(file.path(), "cpp", &ns, &[]), &body);
}

pub(super) fn push_showcases_and_consts(batch: &mut CppBatch) {
    for (name, expected, forbidden) in [
        (
            "const_fn_arrays_match",
            68,
            &[
                "fib_table",
                "invert_perm",
                "matmul2",
                "classify",
                "PERM",
                "FIB",
                "INV",
                "PROD",
            ][..],
        ),
        ("sort_showcase", 5, &["INPUT", "SIGNED", "VALUES"][..]),
    ] {
        let path = examples_dir().join(format!("../ed2027/{name}.rc"));
        let test = recant(&["test", path.to_str().unwrap()]);
        assert_eq!(test.code, Exit::Ok, "{test:?}");
        let ns = batch.next_ns();
        let header = bindgen_ok(&path, "cpp", &ns, &[]);
        for item in forbidden {
            assert!(!header.contains(item), "leaked {item}");
        }
        batch.push(
            header,
            &format!(
                "{ns}::State s; const auto before = s; assert({ns}::ok({ns}::forward(s))); \
                 assert(s.out == {expected}); assert({ns}::ok({ns}::backward(s)) && s == before);"
            ),
        );
    }
    let library = Temp::with(
        "cpp-library.rc",
        "edition \"2027\"\nstruct Packet { value: i64 }\n\
         fn bump(p: &mut Packet) { p.value += 1 }",
    );
    batch.source(
        &format!(
            "edition \"2027\"\nimport \"{}\" as lib\np: lib::Packet\n\
             fn main() {{ cant lib::bump(&mut p) }}",
            library.path().file_name().unwrap().to_str().unwrap()
        ),
        "kernel::State s; s.p.value = INT64_MAX; const auto before = s; \
         assert(kernel::ok(kernel::forward(s)) && s.p.value == INT64_MIN); \
         assert(kernel::ok(kernel::backward(s)) && s == before);",
    );
    let order = Temp::with(
        "cpp-order.rc",
        "edition \"2027\"\nstruct Zebra { x: i32 }\nstruct Alpha { item: Zebra }\n\
         struct Beta { Alpha: Alpha }\nstate: Beta\nfn main() { state.Alpha.item.x -= 1 }",
    );
    let order_ns = batch.next_ns();
    let order_h = bindgen_ok(order.path(), "cpp", &order_ns, &[]);
    assert!(order_h.find("struct Zebra").unwrap() < order_h.find("struct Alpha").unwrap());
    assert!(order_h.find("struct Alpha").unwrap() < order_h.find("struct Beta").unwrap());
    batch.push(
        order_h,
        &format!(
            "{order_ns}::State s; const auto before = s; \
             assert({order_ns}::ok({order_ns}::forward(s)) && s.state.Alpha.item.x == -1); \
             assert({order_ns}::ok({order_ns}::backward(s)) && s == before);"
        ),
    );

    let dir = Dir::new("cpp-consts");
    let (plain, opt) = opt_consts_pair(&dir, "cpp", "optplain", "optk", false);
    assert!(
        opt.contains("inline constexpr std::array<std::uint8_t, 4> SBOX = { 1u, 2u, 5u, 10u };")
    );
    batch.push(plain, "");
    let mut opt_body = String::from(
        "static_assert(optk::ROUNDS == 16u && optk::LOW == -128);\n\
         static_assert(optk::NEG == std::numeric_limits<std::int32_t>::min());\n\
         static_assert(optk::WIDE == std::numeric_limits<std::uint64_t>::max());\n\
         static_assert(optk::MOST == std::numeric_limits<std::int64_t>::min());\n\
         static_assert(optk::ON && !optk::OFF && optk::ONE.size() == 1 && optk::ONE[0] == 7u);\n\
         static_assert(optk::SBOX == std::array<std::uint8_t, 4>{1, 2, 5, 10});\n\
         static_assert(optk::TAG[0] == 'O' && optk::TAG[1] == 'K' && optk::const_forward == 5u);\n",
    );
    for v in OPT_CONSTS_VECTORS {
        opt_body += &format!(
            "{{ optplain::State p{{}}; optk::State o{{}};\n\
             p.x = o.x = {}u; p.y = o.y = {}u; p.a = o.a = {}u;\n\
             assert(optplain::ok(optplain::forward(p)) && optk::ok(optk::forward(o)));\n\
             assert(p.x == o.x && p.y == o.y && p.a == o.a && o.x == {}u && o.y == {}u);\n\
             assert(optplain::ok(optplain::backward(p)) && optk::ok(optk::backward(o)));\n\
             assert(o.x == {}u && o.y == {}u && p.x == o.x && p.y == o.y); }}\n",
            v[0], v[1], v[2], v[3], v[4], v[0], v[1]
        );
    }
    batch.push(opt, &opt_body);

    let comp_rc = dir.write("comp.rc", &comp_consts_src(true));
    let comp_h = bindgen_ok(&comp_rc, "cpp", "comp", &["--consts"]);
    for line in [
        "inline constexpr std::array<std::array<std::int16_t, 3>, 2> G2 = \
         { { { { 1, -2, 3 } }, { { -4, 5, -6 } } } };\n",
        "inline constexpr std::array<std::array<std::uint32_t, 1>, 1> ONE = \
         { { { { 42u } } } };\n",
        "inline constexpr std::uint32_t C = 1u;\n",
        "inline constexpr std::array<std::uint32_t, 3> CS = { 0u, 2u, 1u };\n",
    ] {
        assert!(comp_h.contains(line), "{line}\n{comp_h}");
    }
    assert!(
        comp_h.contains(" const_T = { 7u, -9LL, true };\n") && comp_h.contains(" const_forward = ")
    );
    batch.push(
        comp_h,
        "using namespace comp;\n\
         static_assert(G2.size() == 2 && G2[0].size() == 3 && G2[0][0] == 1 && \
         G2[0][1] == -2 && G2[0][2] == 3);\n\
         static_assert(G2[1][0] == -4 && G2[1][1] == 5 && G2[1][2] == -6);\n\
         constexpr auto g3 = []() { int n = 1; for (const auto& a : G3) \
         for (const auto& b : a) for (auto v : b) if (static_cast<int>(v) != n++) \
         return false; return n == 9; };\n\
         static_assert(g3());\nstatic_assert(ORIGIN.x == -3 && ORIGIN.y);\n\
         static_assert(BIG.a == std::numeric_limits<std::uint32_t>::max() && BIG.on && \
         BIG.w == std::numeric_limits<std::int64_t>::min());\n\
         static_assert(BIG.arr[0] == 9 && BIG.arr[1] == 8 && \
         BIG.p.x == std::numeric_limits<std::int16_t>::min() && !BIG.p.y);\n\
         static_assert(BIG.t._0 == 255 && BIG.t._1);\n\
         static_assert(PTS.size() == 2 && PTS[0].x == 1 && PTS[0].y && \
         PTS[1].x == -2 && !PTS[1].y);\n\
         static_assert(const_T._0 == 7u && const_T._1 == -9 && const_T._2);\n\
         static_assert(PAIRS[0]._0 == 1 && PAIRS[0]._1 == -1 && \
         PAIRS[1]._0 == 2 && PAIRS[1]._1 == -2);\n\
         static_assert(ONE.size() == 1 && ONE[0].size() == 1 && ONE[0][0] == 42u);\n\
         static_assert(const_forward[0][0] == std::numeric_limits<std::uint64_t>::max() && \
         const_forward[1][0] == 0u);\n\
         static_assert(C == 1u && CS[0] == 0u && CS[1] == 2u && CS[2] == 1u);\n\
         static_assert(TAGGED.size() == 1 && TAGGED[0].c == 2u && TAGGED[0].n == 9u);\n\
         State s{}; assert(ok(forward(s)) && s.x == 1 && ok(backward(s)) && s.x == 0);",
    );
}
