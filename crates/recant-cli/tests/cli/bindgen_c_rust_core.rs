use crate::bindgen_native::{NativeBatch, case, golden};
use crate::bindgen_vectors::{Dir, bindgen_ok};
use crate::support::{Temp, example, examples_dir, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;

fn capitalize(prefix: &str) -> String {
    let mut ty = prefix.to_string();
    ty[..1].make_ascii_uppercase();
    ty
}

fn named_case(
    prefix: &str,
    ty: &str,
    lang: &str,
    paths: &[String],
    words: &[u32],
    expected: &Outcome,
    backward: bool,
) -> String {
    case(lang, paths, words, expected, backward)
        .replace("KernelState", &format!("{ty}State"))
        .replace("kernel_", &format!("{prefix}_"))
}

fn paths(file: &str) -> Vec<String> {
    let (scalars, slots, arrays): (&[&str], usize, &[(&str, usize)]) = match file {
        "with_feistel" => (&["b.l", "b.r"], 7, &[("keys", 4)]),
        "typed_packet" => (
            &[
                "pkt.hdr.ver",
                "pkt.hdr.seq",
                "pkt.hdr.valid",
                "pkt.body.trim",
                "pkt.body.delta",
                "pkt.body.accum",
                "pkt.body.crc",
                "out_seq",
                "out_half",
                "alert",
            ],
            4,
            &[("pkt.body.raw", 2)],
        ),
        "frame_struct" => (
            &["f.hdr.id", "f.hdr.checksum", "f.done", "key"],
            3,
            &[("f.hdr.tag", 2), ("f.payload", 4)],
        ),
        _ => panic!("unknown kernel"),
    };
    scalars
        .iter()
        .map(|s| (*s).to_string())
        .chain((0..slots).map(|i| format!("recant_slots[{i}]")))
        .chain(
            arrays
                .iter()
                .flat_map(|(a, n)| (0..*n).map(move |i| format!("{a}[{i}]"))),
        )
        .collect()
}

fn layout_assertions(kernel: &str, lang: &str, ty: &str) -> String {
    let (size, fields): (usize, &[(&str, usize)]) = match kernel {
        "with_feistel" => (
            88,
            &[
                ("b", 0),
                ("keys", 8),
                ("recant_slots", 24),
                ("recant_flags", 52),
            ],
        ),
        "typed_packet" => (
            120,
            &[
                ("pkt", 0),
                ("out_seq", 36),
                ("out_half", 40),
                ("alert", 44),
                ("recant_slots", 48),
                ("recant_flags", 64),
            ],
        ),
        "frame_struct" => (
            80,
            &[
                ("f", 0),
                ("key", 36),
                ("recant_slots", 40),
                ("recant_flags", 52),
            ],
        ),
        _ => unreachable!(),
    };
    let mut out = if lang == "c" {
        format!("assert(sizeof({ty}State) == {size});\n")
    } else {
        format!("assert_eq!(std::mem::size_of::<{ty}State>(), {size});\n")
    };
    for (field, offset) in fields {
        out += &if lang == "c" {
            format!("assert(offsetof({ty}State, {field}) == {offset});\n")
        } else {
            format!("assert_eq!(std::mem::offset_of!({ty}State, {field}), {offset});\n")
        };
    }
    out
}

pub(super) fn push_committed_and_core(batch: &mut NativeBatch) {
    for (idx, kernel) in ["with_feistel", "typed_packet", "frame_struct"]
        .into_iter()
        .enumerate()
    {
        let path = examples_dir().join(format!("scoped/{kernel}.rc"));
        assert!(path.is_file());
        let path_str = path.to_str().expect("path");
        let src = example(&format!("scoped/{kernel}.rc"));
        let paths = paths(kernel);
        let prefix = format!("k{}", batch.next_id());
        let ty = capitalize(&prefix);
        let mut bodies = [
            layout_assertions(kernel, "c", &ty),
            layout_assertions(kernel, "rust", &ty),
        ];
        for run in runs(&src).expect("committed vectors") {
            let forward = golden(path_str, &run.start, false, run.fuel, run.budget);
            assert_eq!(forward, run.want, "{kernel}");
            let end = match &forward {
                Outcome::Ok(ws) => ws,
                Outcome::Stop(_) => &run.start,
            };
            let backward = golden(path_str, end, true, run.fuel, run.budget);
            if matches!(forward, Outcome::Ok(_)) {
                assert_eq!(backward, Outcome::Ok(run.start.clone()));
            }
            for (i, lang) in ["c", "rust"].into_iter().enumerate() {
                bodies[i] += &named_case(&prefix, &ty, lang, &paths, &run.start, &forward, false);
                bodies[i] += &named_case(&prefix, &ty, lang, &paths, end, &backward, true);
            }
        }
        let mut generated = [String::new(), String::new()];
        for (i, lang) in ["c", "rust"].into_iter().enumerate() {
            let args = ["bindgen", path_str, "--lang", lang, "--name", &prefix];
            let first = recant(&args);
            assert_eq!(first.code, Exit::Ok, "{first:?}");
            if idx == 0 {
                assert_eq!(recant(&args), first, "deterministic bindings");
                let output = Temp::new("bindings-out");
                let mut out_args = args.to_vec();
                out_args.extend(["--out", output.path().to_str().expect("path")]);
                let written = recant(&out_args);
                assert_eq!(
                    (written.code, written.out.as_str()),
                    (Exit::Ok, ""),
                    "{written:?}"
                );
                assert_eq!(
                    std::fs::read_to_string(output.path()).expect("output"),
                    first.out
                );
            }
            generated[i] = first.out;
        }
        batch.push(
            &prefix,
            &generated[0],
            &bodies[0],
            &generated[1],
            &bodies[1],
        );
    }

    for file in [
        "expressions.rc",
        "shift_rotate.rc",
        "call_swap.rc",
        "called_loop.rc",
        "dot_product.rc",
        "memory/burn.rc",
        "memory/park_wake.rc",
    ] {
        let path = examples_dir().join(file);
        let path_str = path.to_str().expect("path");
        let src = example(file);
        let paths: Vec<_> = recant_syntax::parse(&src)
            .expect("kernel")
            .vars
            .into_iter()
            .map(|v| v.text)
            .collect();
        let prefix = format!("k{}", batch.next_id());
        let ty = capitalize(&prefix);
        let mut bodies = [String::new(), String::new()];
        for run in runs(&src).expect("vectors") {
            let forward = golden(path_str, &run.start, false, run.fuel, run.budget);
            assert_eq!(forward, run.want, "{file}");
            let end = match &forward {
                Outcome::Ok(ws) => ws,
                Outcome::Stop(_) => &run.start,
            };
            let backward = golden(path_str, end, true, run.fuel, run.budget);
            for (i, lang) in ["c", "rust"].into_iter().enumerate() {
                bodies[i] += &named_case(&prefix, &ty, lang, &paths, &run.start, &forward, false);
                bodies[i] += &named_case(&prefix, &ty, lang, &paths, end, &backward, true);
            }
        }
        batch.push(
            &prefix,
            &bindgen_ok(&path, "c", &prefix, &[]),
            &bodies[0],
            &bindgen_ok(&path, "rust", &prefix, &[]),
            &bodies[1],
        );
    }

    let arith = Temp::with(
        "native-arithmetic.rc",
        "a b y out\nprocedure main\n  out += ((a /$ b) + (a %$ b)) >>$ y\n",
    );
    let arith_path = arith.path().to_str().unwrap();
    let arith_paths = ["a", "b", "y", "out"].map(str::to_string);
    let prefix = format!("k{}", batch.next_id());
    let ty = capitalize(&prefix);
    let mut arith_bodies = [String::new(), String::new()];
    for start in [
        [7, 2, 0, 9],
        [(-7i32) as u32, 3, 32, 7],
        [7, (-3i32) as u32, 1, 3],
        [0, 0, 1, 71],
        [0x8000_0000, u32::MAX, 0, 61],
    ] {
        let expected = golden(arith_path, &start, false, 100, 100);
        for (i, lang) in ["c", "rust"].into_iter().enumerate() {
            arith_bodies[i] +=
                &named_case(&prefix, &ty, lang, &arith_paths, &start, &expected, false);
            match &expected {
                Outcome::Ok(words) => {
                    arith_bodies[i] += &named_case(
                        &prefix,
                        &ty,
                        lang,
                        &arith_paths,
                        words,
                        &Outcome::Ok(start.to_vec()),
                        true,
                    );
                }
                Outcome::Stop(_) => {
                    arith_bodies[i] +=
                        &named_case(&prefix, &ty, lang, &arith_paths, &start, &expected, true);
                }
            }
        }
    }
    batch.push(
        &prefix,
        &bindgen_ok(arith.path(), "c", &prefix, &[]),
        &arith_bodies[0],
        &bindgen_ok(arith.path(), "rust", &prefix, &[]),
        &arith_bodies[1],
    );

    let dir = Dir::new("bindgen-collisions");
    for (label, src, c_body, rs_body) in [
        (
            "scalar_before",
            "struct S { b }\na__b\nstruct S a\nprocedure main\n  a.b += 10;\n  a__b += 20\n",
            "s.a.b = 1; s.a__b = 2;\nassert(k_forward(&s) == 0);\n\
             assert(s.a.b == 11 && s.a__b == 22 && s.recant_slots[0] == 0);\n\
             assert(k_backward(&s) == 0);\nassert(s.a.b == 1 && s.a__b == 2);\n",
            "s.a.b = 1; s.a__b = 2;\nassert_eq!(k_forward(&mut s), Ok(()));\n\
             assert_eq!((s.a.b, s.a__b, s.recant_slots[0]), (11, 22, 0));\n\
             assert_eq!(k_backward(&mut s), Ok(()));\nassert_eq!((s.a.b, s.a__b), (1, 2));\n",
        ),
        (
            "scalar_after",
            "struct S { b }\nstruct S a\na__b\nprocedure main\n  a.b += 10;\n  a__b += 20\n",
            "s.a.b = 1; s.a__b = 2;\nassert(k_forward(&s) == 0);\n\
             assert(s.a.b == 11 && s.a__b == 22 && s.recant_slots[0] == 0);\n\
             assert(k_backward(&s) == 0);\nassert(s.a.b == 1 && s.a__b == 2);\n",
            "s.a.b = 1; s.a__b = 2;\nassert_eq!(k_forward(&mut s), Ok(()));\n\
             assert_eq!((s.a.b, s.a__b, s.recant_slots[0]), (11, 22, 0));\n\
             assert_eq!(k_backward(&mut s), Ok(()));\nassert_eq!((s.a.b, s.a__b), (1, 2));\n",
        ),
        (
            "nested_collision",
            "struct Inner { c }\nstruct Outer { struct Inner b, b__c }\nstruct Outer a\n\
             procedure main\n  a.b.c += 11;\n  a.b__c += 22\n",
            "s.a.b.c = 1; s.a.b__c = 2;\nassert(k_forward(&s) == 0);\n\
             assert(s.a.b.c == 12 && s.a.b__c == 24 && s.recant_slots[0] == 0);\n\
             assert(k_backward(&s) == 0);\nassert(s.a.b.c == 1 && s.a.b__c == 2);\n",
            "s.a.b.c = 1; s.a.b__c = 2;\nassert_eq!(k_forward(&mut s), Ok(()));\n\
             assert_eq!((s.a.b.c, s.a.b__c, s.recant_slots[0]), (12, 24, 0));\n\
             assert_eq!(k_backward(&mut s), Ok(()));\nassert_eq!((s.a.b.c, s.a.b__c), (1, 2));\n",
        ),
        (
            "array_collision",
            "struct S { array b[2] }\nstruct S a\narray a__b[2]\nx y\n\
             procedure main\n  x ^= a.b[0];\n  y ^= a__b[1]\n",
            "s.a.b[0] = 7; s.a__b[1] = 9;\nassert(k_forward(&s) == 0);\n\
             assert(s.x == 7 && s.y == 9);\nassert(k_backward(&s) == 0);\n\
             assert(s.x == 0 && s.y == 0);\n",
            "s.a.b[0] = 7; s.a__b[1] = 9;\nassert_eq!(k_forward(&mut s), Ok(()));\n\
             assert_eq!((s.x, s.y), (7, 9));\nassert_eq!(k_backward(&mut s), Ok(()));\n\
             assert_eq!((s.x, s.y), (0, 0));\n",
        ),
        (
            "param_collision",
            "struct S { b }\nstruct S a\nprocedure f(a__b)\n  a__b += 1\n\
             procedure main\n  call f(a.b)\n",
            "s.a.b = 5;\nassert(k_forward(&s) == 0);\n\
             assert(s.a.b == 6 && s.recant_slots[0] == 0);\n\
             assert(k_backward(&s) == 0);\nassert(s.a.b == 5);\n",
            "s.a.b = 5;\nassert_eq!(k_forward(&mut s), Ok(()));\n\
             assert_eq!((s.a.b, s.recant_slots[0]), (6, 0));\n\
             assert_eq!(k_backward(&mut s), Ok(()));\nassert_eq!(s.a.b, 5);\n",
        ),
        (
            "param_local_collision",
            "struct S { b }\nstruct S a\nprocedure f(a__b)\n  a__b += 1\n\
             procedure main\n  local a__b = 0 do\n    a__b += 100\n\
               delocal a__b = 100;\n  a.b += 1\n",
            "s.a.b = 10;\nassert(k_forward(&s) == 0);\n\
             assert(s.a.b == 11 && s.recant_slots[0] == 0);\n\
             assert(k_backward(&s) == 0);\nassert(s.a.b == 10);\n",
            "s.a.b = 10;\nassert_eq!(k_forward(&mut s), Ok(()));\n\
             assert_eq!((s.a.b, s.recant_slots[0]), (11, 0));\n\
             assert_eq!(k_backward(&mut s), Ok(()));\nassert_eq!(s.a.b, 10);\n",
        ),
    ] {
        let rc = dir.write(&format!("{label}.rc"), src);
        let prefix = format!("k{}", batch.next_id());
        let ty = capitalize(&prefix);
        batch.push(
            &prefix,
            &bindgen_ok(&rc, "c", &prefix, &[]),
            &format!(
                "{{ {ty}State s = {{0}};\n{} }}\n",
                c_body.replace("k_", &format!("{prefix}_"))
            ),
            &bindgen_ok(&rc, "rust", &prefix, &[]),
            &format!(
                "{{ let mut s = {ty}State::default();\n{} }}\n",
                rs_body.replace("k_", &format!("{prefix}_"))
            ),
        );
    }

    let q16 = examples_dir().join("scoped/q16_import.rc");
    let prefix = format!("k{}", batch.next_id());
    let ty = capitalize(&prefix);
    let q16_c = named_case(&prefix, &ty, "c", &[], &[], &Outcome::Ok(vec![]), false)
        + &named_case(&prefix, &ty, "c", &[], &[], &Outcome::Ok(vec![]), true);
    let q16_rs = named_case(&prefix, &ty, "rust", &[], &[], &Outcome::Ok(vec![]), false)
        + &named_case(&prefix, &ty, "rust", &[], &[], &Outcome::Ok(vec![]), true);
    batch.push(
        &prefix,
        &bindgen_ok(&q16, "c", &prefix, &[]),
        &q16_c,
        &bindgen_ok(&q16, "rust", &prefix, &[]),
        &q16_rs,
    );
}
