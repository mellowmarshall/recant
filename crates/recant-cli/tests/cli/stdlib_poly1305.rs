//! `std/poly1305.rc` and `std/aead.rc` (#2055): Poly1305 and
//! AEAD_CHACHA20_POLY1305 (RFC 8439) on a secret key. Tier 1: the run lines
//! of the modules (sections 2.5.2 and 2.8.2, Appendix A.3 and A.5, and a
//! changed tag bit) on R-MIR, with the RFC tags in them; a secret key
//! checks with no R-SEC diagnostic and leak mutants are refused with their
//! R-SEC code; long texts, nonzero outputs (`ct`, `tag`, `pt`, `ok`) and a
//! nonzero history stop; format and zero erasure. Tier 2, on R-MIR and
//! PISA-T, against `recant_workloads::poly1305` and
//! `recant_workloads::aead`: every run line without and with `--opt`,
//! random messages with garbage past their length, the all-ones key
//! with the all-ones message (the largest limb sums), random sealed and
//! opened texts with a changed bit in each tag word, the one-time keys of
//! section 2.6.2 and Appendix A.4, the stops on both engines, lint and
//! docs.

use crate::stdlib_fips::{Program, erased, module};
use crate::support::{Temp, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn words(bytes: &[u8], n: usize) -> Vec<u32> {
    let mut padded = bytes.to_vec();
    padded.resize(4 * n, 0);
    padded
        .chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

/// Whether the words `part` are in `store`, in order and next to each other.
fn holds(store: &[u32], part: &[u32]) -> bool {
    store.windows(part.len()).any(|w| w == part)
}

#[test]
fn stdlib_poly1305_and_aead_rfc_8439_run_lines_on_r_mir() {
    let tags = [
        ("poly1305.rc", 12, "a8061dc1305136c6c22b8baf0c0127a9"),
        ("aead.rc", 5, "1ae10b594f09e26a7e902ecbd0600691"),
    ];
    for (name, n, tag) in tags {
        let path = module(name);
        let result = recant(&["test", &path]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let passed = format!("{n}/{n} vectors passed (0 failed)");
        assert!(result.out.contains(&passed), "{result:?}");
        let lines = runs(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(lines.len(), n);
        let Outcome::Ok(end) = &lines[0].want else {
            panic!("{name}: {:?}", lines[0])
        };
        assert!(holds(end, &words(&hex(tag), 4)), "{name}");
    }
}

/// Append one run line to `program` for each store of `starts` that stops
/// with SAssert, and check them all with one `recant test` on `engine`.
fn stops_with_sassert(program: &Program, starts: &[Vec<Vec<u32>>], engine: &str) {
    let mut source = std::fs::read_to_string(program.path()).unwrap();
    for start in starts {
        source += &format!(
            "// run: {:?} -> stop SAssert with fuel 4000000 with budget 4000000\n",
            program.store(start)
        );
    }
    std::fs::write(program.path(), source).unwrap();
    let result = recant(&["test", program.path(), "--engine", engine]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let n = starts.len();
    let passed = format!("{n}/{n} vectors passed (0 failed)");
    assert!(result.out.contains(&passed), "{result:?}");
}

/// The stops on `engine`: a seal and then an open with a long AAD or text,
/// a dirty `ct` or `tag` (seal), or a nonzero `ok` or `back` (open), and
/// `poly1305_absorb` with a long message or a nonzero history row.
fn long_texts_dirty_outputs_and_a_nonzero_history_stop(engine: &str) {
    let program = Program::new(
        "aead.rc",
        &[
            ("secret key", "u32", 8),
            ("nonce", "u32", 3),
            ("aad", "u32", 4),
            ("aad_len", "u32", 1),
            ("secret pt", "u32", 4),
            ("len", "u32", 1),
            ("ct", "u32", 4),
            ("tag", "u32", 4),
            ("secret back", "u32", 4),
            ("ok", "u32", 1),
        ],
        "  cant lib::aead_seal::<4, 4>(&key, &nonce, &aad, &aad_len[0], &pt, &len[0], &mut ct, &mut tag)
  cant lib::aead_open::<4, 4>(&key, &nonce, &aad, &aad_len[0], &ct, &len[0], &tag, &mut back, &mut ok[0])",
    );
    let zero = |n: usize| vec![0; n];
    let start = |array: usize, word: usize, value: u32| {
        let mut s = vec![
            zero(8),
            zero(3),
            zero(4),
            vec![0],
            zero(4),
            vec![16],
            zero(4),
            zero(4),
            zero(4),
            vec![0],
        ];
        s[array][word] = value;
        s
    };
    let starts = [
        start(3, 0, 17),
        start(5, 0, 17),
        start(6, 0, 1),
        start(6, 3, 1),
        start(7, 1, 1),
        start(8, 2, 1),
        start(9, 0, 1),
    ];
    stops_with_sassert(&program, &starts, engine);
    let program = Program::new(
        "poly1305.rc",
        &[
            ("secret key", "u32", 8),
            ("msg", "u32", 8),
            ("len", "u32", 1),
            ("secret acc", "u32", 15),
        ],
        "  cant lib::poly1305_absorb::<8, 15>(&mut acc, &key, &msg, &len[0])",
    );
    let mut starts: Vec<Vec<Vec<u32>>> = [2, 7, 12]
        .map(|row| {
            let mut acc = zero(15);
            acc[row] = 1;
            vec![zero(8), zero(8), vec![32], acc]
        })
        .to_vec();
    starts.push(vec![zero(8), zero(8), vec![33], zero(15)]);
    stops_with_sassert(&program, &starts, engine);
}

#[test]
fn stdlib_poly1305_and_aead_stop_on_r_mir_on_a_long_text_a_dirty_output_or_a_nonzero_history() {
    long_texts_dirty_outputs_and_a_nonzero_history_stop("mir");
}

#[test]
fn stdlib_poly1305_and_aead_are_canonical_and_erase_nothing() {
    let (poly, aead) = (module("poly1305.rc"), module("aead.rc"));
    let result = recant(&["fmt", "--check", &poly, &aead]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for path in [&poly, &aead] {
        let costs = erased(path);
        assert!(costs.len() > 10, "{costs:?}");
        for (name, bits) in costs {
            assert_eq!(bits, 0, "{name}");
        }
    }
}

fn codes(name: &str, source: &str) -> Vec<String> {
    let file = Temp::with(name, source);
    let result = recant(&["check", file.path().to_str().unwrap(), "--json"]);
    result
        .out
        .split("\"code\":\"")
        .skip(1)
        .map(|tail| tail.split('"').next().unwrap().to_owned())
        .collect()
}

fn mutant(name: &str, from: &str, to: &str) -> String {
    let source = std::fs::read_to_string(module(name)).unwrap();
    assert_eq!(source.matches(from).count(), 1, "{from}");
    source.replace(from, to)
}

#[test]
fn stdlib_aead_secret_key_and_text_check_and_leak_mutants_are_refused() {
    let program = |q: &str| {
        format!(
            "edition \"2027\"\nimport \"std/aead.rc\" as lib\n{q}key: [u32; 8]\nnonce: [u32; 3]\naad: [u32; 4]\naad_len: u32\nsecret pt: [u32; 20]\nlen: u32\nct: [u32; 20]\ntag: [u32; 4]\nsecret back: [u32; 20]\nok: u32\nfn main() {{\n  cant lib::aead_seal::<4, 20>(&key, &nonce, &aad, &aad_len, &pt, &len, &mut ct, &mut tag)\n  cant lib::aead_open::<4, 20>(&key, &nonce, &aad, &aad_len, &ct, &len, &tag, &mut back, &mut ok)\n}}\n"
        )
    };
    assert_eq!(
        codes("secret_aead.rc", &program("secret ")),
        Vec::<String>::new()
    );
    assert_eq!(
        codes("public_aead.rc", &program("")),
        ["R-SEC-004", "R-SEC-004"]
    );
    let early_exit = mutant(
        "aead.rc",
        "    ok ^= declassify((diff == 0) as u32)",
        "    if diff == 0 {\n      ok ^= 1\n    }",
    );
    assert_eq!(codes("aead.rc", &early_exit), ["R-SEC-001"]);
    let raw_tag = mutant(
        "aead.rc",
        "      tag[k] ^= declassify(t[k])",
        "      tag[k] ^= t[k]",
    );
    assert_eq!(codes("aead.rc", &raw_tag), ["R-SEC-004"]);
    let branchy = mutant(
        "poly1305.rc",
        "    tag[3] ^= w3\n",
        "    tag[3] ^= w3\n    if (g4 >> 26) == 1 {\n      tag[0] ^= 1\n    }\n",
    );
    assert_eq!(codes("poly1305.rc", &branchy), ["R-SEC-001"]);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_poly1305_and_aead_match_recant_workloads_on_both_engines_with_and_without_opt() {
    use crate::stdlib_fips::{Case, LIMITS, named};
    use crate::support::csv;
    use recant_workloads::{aead, poly1305};

    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 32) as u32
        }

        fn words(&mut self, n: usize) -> Vec<u32> {
            (0..n).map(|_| self.next()).collect()
        }
    }

    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// The named end store of each run line of the std module `name`, from
    /// `recant run` on R-MIR from the line's start store. The inputs stay in
    /// the end store, so it names the inputs and the results.
    fn run_line_ends(name: &str) -> Vec<String> {
        let path = module(name);
        let src = std::fs::read_to_string(&path).unwrap();
        runs(&src)
            .unwrap()
            .iter()
            .map(|run| {
                let store = csv(&run.start);
                let mut args = vec!["run", &path, "--store", &store, "--named"];
                args.extend(&LIMITS[..4]);
                let result = recant(&args);
                assert_eq!(result.code, Exit::Ok, "{result:?}");
                result.out
            })
            .collect()
    }

    /// The scalar line `name = W` that `recant run --named` prints in `out`.
    fn scalar(out: &str, name: &str) -> u32 {
        let value = out
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{name} = ")))
            .unwrap_or_else(|| panic!("{name} in {out}"));
        match value {
            "true" => 1,
            "false" => 0,
            v => v.parse().unwrap(),
        }
    }

    /// `recant test` on R-MIR and PISA-T, without `--opt`: every one of the
    /// `n` run lines of `program` passes.
    fn verify_without_opt(program: &Program, n: usize) {
        let result = recant(&["test", program.path(), "--engine", "both"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let passed = format!("{n}/{n} vectors passed (0 failed)");
        assert!(result.out.contains(&passed), "{result:?}");
    }

    /// Every run line of both modules on R-MIR and PISA-T, without and with
    /// `--opt`, and each run again on R-MIR with `recant run --named` against
    /// `recant_workloads`.
    fn rfc_run_lines_on_both_engines_match_recant_workloads() {
        for (name, n) in [("poly1305.rc", 12), ("aead.rc", 5)] {
            let path = module(name);
            for opt in [None, Some("--opt")] {
                let mut args = vec!["test", &path, "--engine", "both"];
                args.extend(opt);
                let result = recant(&args);
                assert_eq!(result.code, Exit::Ok, "{result:?}");
                let passed = format!("{n}/{n} vectors passed (0 failed)");
                assert!(result.out.contains(&passed), "{result:?}");
            }
        }
        let ends = run_line_ends("poly1305.rc");
        assert_eq!(ends.len(), 12);
        for out in &ends {
            let key: [u8; 32] = bytes(&named(out, "mac_key")).try_into().unwrap();
            let len = scalar(out, "message_len") as usize;
            let tag = poly1305::mac(&key, &bytes(&named(out, "message"))[..len]);
            assert_eq!(named(out, "mac_tag"), words(&tag, 4), "{out}");
        }
        let first = bytes(&named(&ends[0], "mac_tag"));
        assert_eq!(first, hex("a8061dc1305136c6c22b8baf0c0127a9"));
        let ends = run_line_ends("aead.rc");
        let opened: Vec<u32> = ends.iter().map(|out| scalar(out, "tag_ok")).collect();
        assert_eq!(opened, [0, 1, 1, 0, 0]);
        for out in &ends {
            let key: [u8; 32] = bytes(&named(out, "aead_key")).try_into().unwrap();
            let nonce: [u8; 12] = bytes(&named(out, "aead_nonce")).try_into().unwrap();
            let aad = &bytes(&named(out, "extra"))[..scalar(out, "extra_len") as usize];
            let tag: [u8; 16] = bytes(&named(out, "aead_tag")).try_into().unwrap();
            let len = scalar(out, "text_len") as usize;
            let ct = &bytes(&named(out, "cipher"))[..len];
            if scalar(out, "decrypt") == 1 {
                let back = aead::open(&key, &nonce, aad, ct, &tag);
                assert_eq!(scalar(out, "tag_ok"), u32::from(back.is_some()));
                assert_eq!(named(out, "plain"), words(&back.unwrap_or_default(), 68));
            } else {
                let pt = &bytes(&named(out, "plain"))[..len];
                assert_eq!(aead::seal(&key, &nonce, aad, pt), (ct.to_vec(), tag));
                assert_eq!(named(out, "cipher"), words(ct, 68));
            }
        }
    }

    /// Random Poly1305 messages with garbage past their length, and the
    /// all-ones key with the all-ones message, against `poly1305::mac`.
    fn random_messages_with_garbage_past_their_length_match_recant_workloads() {
        let mut program = Program::new(
            "poly1305.rc",
            &[
                ("secret key", "u32", 8),
                ("msg", "u32", 96),
                ("len", "u32", 1),
                ("secret tag", "u32", 4),
            ],
            "  cant lib::poly1305_mac::<96>(&mut tag, &key, &msg, &len[0])",
        );
        let mut lcg = Lcg(2055);
        let mut inputs: Vec<(Vec<u32>, Vec<u32>, usize)> = Vec::new();
        for len in [0, 1, 2, 3, 4, 15, 16, 17, 33, 64, 127, 384] {
            let mut key = lcg.words(8);
            if len == 64 {
                key = vec![u32::MAX; 8];
            }
            let msg = if len == 127 {
                vec![u32::MAX; 96]
            } else {
                lcg.words(96)
            };
            inputs.push((key, msg, len));
        }
        for len in [1, 16, 47, 128, 384] {
            inputs.push((vec![u32::MAX; 8], vec![u32::MAX; 96], len));
        }
        let mut cases: Vec<Case> = Vec::new();
        for (key, msg, len) in inputs {
            let k: [u8; 32] = bytes(&key).try_into().unwrap();
            let tag = words(&poly1305::mac(&k, &bytes(&msg)[..len]), 4);
            let len = vec![len as u32];
            cases.push((
                vec![key.clone(), msg.clone(), len.clone(), vec![0; 4]],
                vec![key, msg, len, tag],
            ));
        }
        program.expect(&cases);
        program.verify();
    }

    /// Random AEAD texts sealed and opened, against `aead::seal` and
    /// `aead::open`; a changed bit in any tag word opens nothing. Without
    /// `--opt`: the RFC run lines of `aead.rc` run `aead_seal` and `aead_open`
    /// with it, and one `--opt` run of a program with both costs about 420
    /// million Compile units (the optimizer's checks).
    fn random_texts_seal_and_open_and_a_changed_bit_in_any_tag_word_opens_nothing() {
        let mut program = Program::new(
            "aead.rc",
            &[
                ("secret key", "u32", 8),
                ("nonce", "u32", 3),
                ("aad", "u32", 4),
                ("aad_len", "u32", 1),
                ("secret pt", "u32", 20),
                ("len", "u32", 1),
                ("ct", "u32", 20),
                ("tag", "u32", 4),
                ("flip", "u32", 4),
                ("secret back", "u32", 20),
                ("ok", "u32", 1),
            ],
            "  cant lib::aead_seal::<4, 20>(&key, &nonce, &aad, &aad_len[0], &pt, &len[0], &mut ct, &mut tag)
  for k in 0..4 {
    tag[k] ^= flip[k]
  }
  cant lib::aead_open::<4, 20>(&key, &nonce, &aad, &aad_len[0], &ct, &len[0], &tag, &mut back, &mut ok[0])",
        );
        let mut lcg = Lcg(8439);
        let mut cases: Vec<Case> = Vec::new();
        let tampered = |word: usize, bit: u32| {
            let mut flips = [0; 4];
            flips[word] = 1 << bit;
            flips
        };
        for (aad_len, len, flips) in [
            (0, 0, [0; 4]),
            (0, 1, [0; 4]),
            (1, 15, [0; 4]),
            (12, 16, [0; 4]),
            (16, 17, [0; 4]),
            (5, 63, [0; 4]),
            (13, 65, [0; 4]),
            (3, 80, [0; 4]),
            (12, 64, tampered(0, 0)),
            (4, 33, tampered(1, 13)),
            (0, 80, tampered(2, 22)),
            (12, 64, tampered(3, 31)),
        ] {
            let (key, nonce, aad, pt) = (lcg.words(8), lcg.words(3), lcg.words(4), lcg.words(20));
            let k: [u8; 32] = bytes(&key).try_into().unwrap();
            let n: [u8; 12] = bytes(&nonce).try_into().unwrap();
            let a = &bytes(&aad)[..aad_len];
            let (ct, t) = aead::seal(&k, &n, a, &bytes(&pt)[..len]);
            let sent: Vec<u32> = words(&t, 4).iter().zip(flips).map(|(w, f)| w ^ f).collect();
            let received: [u8; 16] = bytes(&sent).try_into().unwrap();
            let back = aead::open(&k, &n, a, &ct, &received);
            assert_eq!(back.is_some(), flips == [0; 4]);
            let fixed = |len: usize| vec![len as u32];
            let flips = flips.to_vec();
            let before = vec![key, nonce, aad, fixed(aad_len), pt, fixed(len)];
            let mut after = before.clone();
            let mut start = before;
            start.extend([vec![0; 20], vec![0; 4], flips.clone(), vec![0; 20], vec![0]]);
            after.extend([words(&ct, 20), sent, flips]);
            after.push(words(&back.clone().unwrap_or_default(), 20));
            after.push(vec![u32::from(back.is_some())]);
            cases.push((start, after));
        }
        program.expect(&cases);
        verify_without_opt(&program, cases.len());
    }

    /// The one-time keys of RFC 8439 section 2.6.2 and Appendix A.4 through
    /// `aead_otk`, against `poly1305::key_gen`.
    fn one_time_keys_of_rfc_8439_section_2_6_2_and_appendix_a4() {
        let mut program = Program::new(
            "aead.rc",
            &[
                ("secret key", "u32", 8),
                ("nonce", "u32", 3),
                ("secret otk", "u32", 8),
            ],
            "  cant lib::aead_otk(&mut otk, &key, &nonce)",
        );
        let section_2_6_2 = (
            "808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f",
            "000000000001020304050607",
        );
        let a4 = [
            (
                "0000000000000000000000000000000000000000000000000000000000000000",
                "000000000000000000000000",
            ),
            (
                "0000000000000000000000000000000000000000000000000000000000000001",
                "000000000000000000000002",
            ),
            (
                "1c9240a5eb55d38af333888604f6b5f0473917c1402b80099dca5cbc207075c0",
                "000000000000000000000002",
            ),
        ];
        let mut cases: Vec<Case> = Vec::new();
        for (key, nonce) in std::iter::once(section_2_6_2).chain(a4) {
            let (k, n): ([u8; 32], [u8; 12]) =
                (hex(key).try_into().unwrap(), hex(nonce).try_into().unwrap());
            let otk = poly1305::key_gen(&k, &n);
            let start = vec![words(&k, 8), words(&n, 3)];
            let mut end = start.clone();
            end.push(words(&otk, 8));
            cases.push(([start, vec![vec![0; 8]]].concat(), end));
        }
        let rfc = hex("8ad5a08b905f81cc815040274ab29471a833b637e3fd0da508dbb8e2fdd1a646");
        assert_eq!(cases[0].1[2], words(&rfc, 8));
        program.expect(&cases);
        program.verify();
    }

    /// Both modules are lint clean, and `recant doc` names every procedure.
    fn lint_clean_and_documented() {
        let (poly, aead) = (module("poly1305.rc"), module("aead.rc"));
        let result = recant(&["lint", &poly, &aead]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(
            result.out.contains("2 files, 0 unfixed lints"),
            "{result:?}"
        );
        let procedures: [(&str, &[&str]); 2] = [
            (
                &poly,
                &[
                    "poly1305_split",
                    "poly1305_block",
                    "poly1305_carry",
                    "poly1305_finish",
                    "poly1305_word",
                    "poly1305_load",
                    "poly1305_step",
                    "poly1305_absorb",
                    "poly1305_tag",
                    "poly1305_mac",
                ],
            ),
            (
                &aead,
                &[
                    "chacha_init",
                    "chacha_diagonalize",
                    "chacha_double_round",
                    "chacha20_block",
                    "aead_otk",
                    "aead_seal_word",
                    "aead_open_word",
                    "aead_encrypt",
                    "aead_decrypt",
                    "aead_pad",
                    "aead_mac",
                    "aead_seal",
                    "aead_open",
                ],
            ),
        ];
        for (path, names) in procedures {
            let docs = recant(&["doc", path, "--json"]);
            assert_eq!(docs.code, Exit::Ok, "{docs:?}");
            for name in names {
                assert!(docs.out.contains(&format!("\"{name}\"")), "{name} missing");
            }
        }
    }

    rfc_run_lines_on_both_engines_match_recant_workloads();
    random_messages_with_garbage_past_their_length_match_recant_workloads();
    random_texts_seal_and_open_and_a_changed_bit_in_any_tag_word_opens_nothing();
    one_time_keys_of_rfc_8439_section_2_6_2_and_appendix_a4();
    long_texts_dirty_outputs_and_a_nonzero_history_stop("both");
    lint_clean_and_documented();
}
