//! `std/spike.rc` (#2180): the spike sorter `spike_sort` and its kept form
//! `spike_sort_keep` against `recant_workloads::spike` (`sort`, with
//! `crossing`, `align`, `distances` and `nearest`) bit for bit on R-MIR and
//! PISA-T, forward and backward. The sizes: one sample; one window of 8
//! samples with one template at full scale of each sign and the threshold
//! 32768, so every Q15 sample crosses and the distance reaches its bound
//! `W 65535^2` with each sign; the app's shape (4 windows of 32 samples,
//! snippets of 8, 3 templates, `P = 2`, `S = 4`) with its templates; and 3
//! windows of 10 samples with `P = W - 1`, `S = 2` and two equal templates.
//! The inputs: zero, full scale of each sign, alternating signs, full-range
//! random, and on the app's shape a spike of each class, an alignment point
//! at each end of the alignment range, crossings only outside it, a span cut
//! at its end, a tie of two templates, the threshold itself and one below
//! it. Small sizes run as `// run:` lines; Tier 2 runs the app's shape on
//! all of these inputs and more random ones through `recant run`, both
//! forms with and without `--opt`, with round trips. The const references,
//! the stops on a sample or template word outside Q15 in both directions
//! and on `P = W`, docs, lint, format and zero erasure are checked too.

use crate::stdlib_fips::{Case, Program, erased, module};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::spike::{self, Shape, Spike};

/// A size: `M` windows of `N` samples, the shape, the threshold and `K`
/// templates.
struct Size {
    m: usize,
    n: usize,
    shape: Shape,
    thr: i32,
    tmpl: Vec<Vec<i16>>,
}

impl Size {
    fn k(&self) -> usize {
        self.tmpl.len()
    }

    fn w(&self) -> usize {
        self.shape.w
    }

    fn generics(&self) -> String {
        let s = self.shape;
        format!(
            "{}, {}, {}, {}, {}, {}",
            self.m,
            self.n,
            s.w,
            self.k(),
            s.pre,
            s.span
        )
    }
}

const APP_TEMPLATES: [[i16; 8]; 3] = [
    [-1500, -7000, -20000, -9000, 4000, 7000, 4000, 1000],
    [-500, -3500, -11000, -8000, -3000, 1500, 2500, 1000],
    [-3000, -9000, -14000, -12000, -6000, 5000, 10000, 6000],
];

fn app_size() -> Size {
    Size {
        m: 4,
        n: 32,
        shape: Shape {
            w: 8,
            pre: 2,
            span: 4,
        },
        thr: -8000,
        tmpl: APP_TEMPLATES.iter().map(|t| t.to_vec()).collect(),
    }
}

/// One sample; full scale of each sign against one template; the app's
/// shape; `P = W - 1` with two equal templates.
fn sizes() -> Vec<Size> {
    let full = |fill: i16| Size {
        m: 1,
        n: 8,
        shape: Shape {
            w: 8,
            pre: 0,
            span: 1,
        },
        thr: 32768,
        tmpl: vec![vec![fill; 8]],
    };
    vec![
        Size {
            m: 1,
            n: 1,
            shape: Shape {
                w: 1,
                pre: 0,
                span: 1,
            },
            thr: 0,
            tmpl: vec![vec![32767]],
        },
        full(i16::MAX),
        full(i16::MIN),
        app_size(),
        Size {
            m: 3,
            n: 10,
            shape: Shape {
                w: 4,
                pre: 3,
                span: 2,
            },
            thr: -100,
            tmpl: vec![vec![0, 0, -9000, 0], vec![5, -7, 3, 1], vec![5, -7, 3, 1]],
        },
    ]
}

/// The two ways a program sorts.
#[derive(Clone, Copy, Debug)]
enum Form {
    /// `spike_sort`.
    Plain,
    /// `spike_sort_keep` in a `with` setup whose body adds the results.
    Keep,
}

const FORMS: [Form; 2] = [Form::Plain, Form::Keep];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> i16 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 48) as u16 as i16
    }
}

/// `M` windows of `N` samples.
type Windows = Vec<Vec<i16>>;

fn random(m: usize, n: usize, seed: u64) -> Windows {
    let mut g = Lcg(seed);
    (0..m).map(|_| (0..n).map(|_| g.next()).collect()).collect()
}

/// The edge inputs, then one random input: zero, full scale with each sign,
/// alternating signs.
fn inputs(m: usize, n: usize) -> Vec<Windows> {
    let alt: Windows = (0..m)
        .map(|k| {
            (0..n)
                .map(|t| if (k + t) % 2 == 0 { i16::MIN } else { i16::MAX })
                .collect()
        })
        .collect();
    vec![
        vec![vec![0; n]; m],
        vec![vec![i16::MIN; n]; m],
        vec![vec![i16::MAX; n]; m],
        alt,
        random(m, n, (m * 100 + n) as u64),
    ]
}

/// A window of quiet noise with `snippet` placed so that its sample `P` is
/// at `at`.
fn placed(seed: u64, snippet: &[i16], at: usize) -> Vec<i16> {
    let mut g = Lcg(seed);
    let mut x: Vec<i16> = (0..32).map(|_| g.next() >> 6).collect();
    for (t, &v) in snippet.iter().enumerate() {
        x[at - 2 + t] = v;
    }
    x
}

/// The crafted inputs of the app's shape (module docs): each class, the two
/// ends of the alignment range, crossings only outside it, a span cut at its
/// end, a tie of templates 0 and 1, and the threshold itself and one below.
fn crafted() -> Vec<Windows> {
    let t = APP_TEMPLATES;
    let mid: Vec<i16> = t[0].iter().zip(&t[1]).map(|(&a, &b)| (a + b) / 2).collect();
    let mut outside = vec![0i16; 32];
    outside[..2].copy_from_slice(&[-30000, -20000]);
    outside[27..].copy_from_slice(&[-20000; 5]);
    let mut cut = outside.clone();
    cut[26] = -9000;
    let mut at = vec![0i16; 32];
    at[10] = -8000;
    let mut below = at.clone();
    below[17] = -8001;
    vec![
        vec![
            placed(1, &t[0], 9),
            placed(2, &t[1], 14),
            placed(3, &t[2], 21),
            placed(4, &[0; 8], 9),
        ],
        vec![placed(5, &t[2], 2), placed(6, &t[0], 26), outside, cut],
        vec![placed(7, &mid, 12), at, below, placed(8, &t[1], 26)],
    ]
}

/// The spike of each window of one input, from `recant_workloads`.
fn expect(s: &Size, x: &Windows) -> Vec<Option<Spike>> {
    x.iter()
        .map(|w| spike::sort(w, s.thr, &s.tmpl, s.shape))
        .collect()
}

/// The alignment point, class and distance words of one input; a window
/// with no spike gives zeros.
fn result_words(s: &Size, x: &Windows) -> [Vec<u32>; 3] {
    let mut out: [Vec<u32>; 3] = Default::default();
    for r in expect(s, x) {
        let r = r.unwrap_or(Spike {
            align: 0,
            class: 0,
            dist: 0,
        });
        out[0].push(r.align as u32);
        out[1].push(r.class as u32);
        out[2].extend([r.dist as u32, (r.dist >> 32) as u32]);
    }
    out
}

fn flags(s: &Size, x: &Windows) -> Vec<u32> {
    expect(s, x)
        .iter()
        .map(|r| u32::from(r.is_some()))
        .collect()
}

fn flat(x: &Windows) -> Vec<u32> {
    x.iter().flatten().map(|&v| i32::from(v) as u32).collect()
}

fn flat_tmpl(s: &Size) -> Vec<u32> {
    s.tmpl
        .iter()
        .flatten()
        .map(|&v| i32::from(v) as u32)
        .collect()
}

/// `main` on the inputs `u` in `0..count`, one after another: each is
/// swapped from `xs` into `x` with its zero results from `fs`, `as_`, `cs`
/// and `ds`, sorted in the form `form`, and swapped back.
fn program(s: &Size, count: usize, form: Form) -> Program {
    let (m, mn, k) = (s.m, s.m * s.n, s.k());
    let g = s.generics();
    let swap = format!(
        "      for i in 0..{mn} {{\n        x[i] <=> xs[u * {mn} + (i as u32)]\n      }}\n      for i in 0..{m} {{\n        f[i] <=> fs[u * {m} + (i as u32)]\n        a[i] <=> als[u * {m} + (i as u32)]\n        c[i] <=> cs[u * {m} + (i as u32)]\n        d[i] <=> ds[u * {m} + (i as u32)]\n      }}\n"
    );
    let call = match form {
        Form::Plain => format!(
            "      cant lib::spike_sort::<{g}>(&x, &thr[0], &tm, &mut f, &mut a, &mut c, &mut d)\n"
        ),
        Form::Keep => format!(
            "      with {{\n        let w: lib::SpikeWork<{m}, {k}, {span}>\n        cant lib::spike_sort_keep::<{g}>(&x, &thr[0], &tm, &mut w)\n      }} do {{\n        for i in 0..{m} {{\n          if w.cross[i] != 0 {{\n            f[i] += 1\n          }}\n          a[i] += w.align[i]\n          c[i] += w.class[i]\n          d[i] += w.d[(i as u32) * {k} + w.class[i]]\n        }}\n      }}\n",
            span = s.shape.span
        ),
    };
    let body = format!(
        "  for t in 0..{count} {{\n    with {{\n      let u: u32 = t as u32\n    }} do {{\n{swap}{call}{swap}    }}\n  }}"
    );
    Program::new(
        "spike.rc",
        &[
            ("tm", "i32", k * s.w()),
            ("thr", "i32", 1),
            ("xs", "i32", count * mn),
            ("fs", "u32", count * m),
            ("als", "u32", count * m),
            ("cs", "u32", count * m),
            ("ds", "u64", count * m),
            ("x", "i32", mn),
            ("f", "u32", m),
            ("a", "u32", m),
            ("c", "u32", m),
            ("d", "u64", m),
        ],
        &body,
    )
}

/// The arrays of `program(s, xs.len(), _)` before and after `main`.
fn case(s: &Size, xs: &[Windows]) -> Case {
    let head = vec![flat_tmpl(s), vec![s.thr as u32]];
    let (mut before, mut after) = (head.clone(), head);
    for a in 0..5 {
        before.push(Vec::new());
        after.push(Vec::new());
        for x in xs {
            let words = match a {
                0 => flat(x),
                1 => flags(s, x),
                k => result_words(s, x)[k - 2].clone(),
            };
            let zero = if a == 0 {
                words.clone()
            } else {
                vec![0; words.len()]
            };
            before[2 + a].extend(zero);
            after[2 + a].extend(words);
        }
    }
    for len in [s.m * s.n, s.m, s.m, s.m, 2 * s.m] {
        before.push(vec![0; len]);
        after.push(vec![0; len]);
    }
    (before, after)
}

/// The distance bound of the module docs, `W 65535^2`, is reached with each
/// sign by the full-scale sizes, and the crafted inputs reach what they are
/// meant to.
fn reaches_its_cases() {
    let all = sizes();
    for (s, fill) in [(&all[1], i16::MIN), (&all[2], i16::MAX)] {
        let r = expect(s, &vec![vec![fill; 8]]);
        assert_eq!(
            r,
            [Some(Spike {
                align: 0,
                class: 0,
                dist: 8 * 65535 * 65535
            })]
        );
    }
    let s = app_size();
    let got: Vec<Vec<Option<(usize, usize)>>> = crafted()
        .iter()
        .map(|x| {
            expect(&s, x)
                .iter()
                .map(|r| r.map(|r| (r.align, r.class)))
                .collect()
        })
        .collect();
    assert_eq!(
        got,
        [
            vec![Some((9, 0)), Some((14, 1)), Some((21, 2)), None],
            vec![Some((2, 2)), Some((26, 0)), None, Some((26, 1))],
            vec![Some((12, 0)), None, Some((17, 1)), Some((26, 1))],
        ]
    );
    let mid = &crafted()[2][0][10..18];
    let d = spike::distances(mid, &s.tmpl);
    assert_eq!(d[0], d[1], "the tie of templates 0 and 1");
    let odd = &sizes()[4];
    let tie = inputs(odd.m, odd.n).iter().any(|x| {
        x.iter()
            .any(|w| match spike::crossing(w, odd.thr, odd.shape) {
                Some(c) => {
                    let a = spike::align(w, c, odd.shape);
                    let snip = &w[a - odd.shape.pre..a - odd.shape.pre + odd.shape.w];
                    spike::nearest(&spike::distances(snip, &odd.tmpl)) == 1
                }
                None => false,
            })
    });
    assert!(
        tie,
        "an input ties the two equal templates 1 and 2 at class 1"
    );
}

fn all_inputs(s: &Size) -> Vec<Windows> {
    let mut xs = inputs(s.m, s.n);
    if s.m == 4 && s.n == 32 {
        xs.extend(crafted());
    }
    xs
}

/// One run line for each case of `cases` on `program`, then `recant test`
/// on both engines, forward and backward.
fn test_run_lines(mut program: Program, cases: &[Case], at: &str) {
    program.expect(cases);
    let result = recant(&["test", program.path(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{at}: {result:?}");
    let passed = format!("{n}/{n} vectors passed (0 failed)", n = cases.len());
    assert!(result.out.contains(&passed), "{at}: {result:?}");
}

#[test]
fn stdlib_spike_run_lines_match_recant_workloads_on_both_engines() {
    reaches_its_cases();
    for s in sizes() {
        let xs = all_inputs(&s);
        for form in FORMS {
            let cases: Vec<Case> = xs
                .iter()
                .map(|x| case(&s, std::slice::from_ref(x)))
                .collect();
            let at = format!("({}), {form:?}", s.generics());
            test_run_lines(program(&s, 1, form), &cases, &at);
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn stdlib_spike_matches_recant_workloads_with_and_without_opt() {
    reaches_its_cases();
    let s = app_size();
    let mut xs = all_inputs(&s);
    xs.extend((0..4).map(|t| random(s.m, s.n, 2180 + t)));
    let (before, after) = case(&s, &xs);
    for form in FORMS {
        let program = program(&s, xs.len(), form);
        for opt in [None, Some("--opt")] {
            let at = format!("{form:?}, {opt:?}");
            let want = format!("{:?}", program.store(&after));
            let mut flags = vec!["--round-trip"];
            flags.extend(opt);
            let result = program.run(&before, &flags);
            assert_eq!(result.code, Exit::Ok, "{at}: {}", result.err);
            for engine in ["mir", "emu"] {
                let line = format!("{engine}: {want}");
                assert!(result.out.lines().any(|l| l == line), "{at}, {engine}");
            }
            assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{at}");
            assert!(result.out.contains("engines: match"), "{at}");
        }
    }
}

#[test]
fn stdlib_spike_const_references_match_recant_workloads() {
    let mut source = "edition \"2027\"\nimport \"std/spike.rc\" as lib\n".to_owned();
    for s in sizes() {
        let (n, w, k, p, span) = (s.n, s.w(), s.k(), s.shape.pre, s.shape.span);
        for x in all_inputs(&s) {
            for win in &x {
                let xs: Vec<i32> = win.iter().map(|&v| i32::from(v)).collect();
                let cross = spike::crossing(win, s.thr, s.shape);
                let c = cross.map_or(0, |c| c + 1);
                source += &format!(
                    "const assert lib::spike_cross_ref::<{n}, {w}, {p}>({xs:?}, {}) == {c}\n",
                    s.thr
                );
                if let Some(c) = cross {
                    let a = spike::align(win, c, s.shape);
                    source += &format!(
                        "const assert lib::spike_align_ref::<{n}, {w}, {p}, {span}>({xs:?}, {}) == {a}\n",
                        c + 1
                    );
                    let snip: Vec<i32> = xs[a - p..a - p + w].to_vec();
                    let snip16: Vec<i16> = win[a - p..a - p + w].to_vec();
                    let d = spike::distances(&snip16, &s.tmpl);
                    source += &format!(
                        "const assert lib::spike_dist_ref::<{w}, {k}>({snip:?}, {:?}) == {d:?}\n",
                        flat_tmpl(&s).iter().map(|&v| v as i32).collect::<Vec<_>>()
                    );
                    source += &format!(
                        "const assert lib::spike_class_ref::<{k}>({d:?}) == {}\n",
                        spike::nearest(&d)
                    );
                }
            }
        }
    }
    source += "x: u32\nfn main() {\n  x ^= 1\n}\n";
    let file = Temp::with("std-spike-consts.rc", &source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn stdlib_spike_stops_on_a_word_outside_q15_or_p_equal_to_w() {
    let s = &sizes()[4];
    let x = crafted_small(s);
    let last_x = s.m * s.n - 1;
    let last_t = s.k() * s.w() - 1;
    for form in FORMS {
        let program = program(s, 1, form);
        let (start, end) = case(s, std::slice::from_ref(&x));
        program.round_trip(&start, &[]);
        for (array, at, word) in [
            (2, 0, 32768),
            (2, last_x, 0xFFFF_7FFF),
            (2, 3, 0x8000_0000),
            (0, 0, 32768),
            (0, last_t, 0xFFFF_7FFF),
        ] {
            let mut bad = start.clone();
            bad[array][at] = word;
            program.stops(&bad, &[], "SAssert");
            let mut bad = end.clone();
            bad[array][at] = word;
            program.stops(&bad, &["--backward"], "SAssert");
        }
    }
    let p_is_w = Size {
        m: 1,
        n: 6,
        shape: Shape {
            w: 3,
            pre: 3,
            span: 1,
        },
        thr: 0,
        tmpl: vec![vec![0; 3]],
    };
    let zero: Vec<Vec<u32>> = [3, 1, 6, 1, 1, 1, 2, 6, 1, 1, 1, 2]
        .iter()
        .map(|&n| vec![0; n])
        .collect();
    for form in FORMS {
        program(&p_is_w, 1, form).stops(&zero, &[], "SAssert");
    }
}

/// An input of the `P = W - 1` size with a spike in each window.
fn crafted_small(s: &Size) -> Windows {
    let x = random(s.m, s.n, 2180);
    assert!(expect(s, &x).iter().all(Option::is_some), "{x:?}");
    x
}

#[test]
fn stdlib_spike_is_canonical_lint_clean_documented_and_erases_nothing() {
    let path = module("spike.rc");
    for args in [
        vec!["doc", &path, "--check", "--deny-missing-docs"],
        vec!["lint", &path, "--json"],
        vec!["fmt", "--check", &path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let mut procedures = Vec::new();
    for form in FORMS {
        procedures.extend(erased(program(&sizes()[4], 1, form).path()));
    }
    for name in [
        "spike_check",
        "spike_cross",
        "spike_align",
        "spike_dist",
        "spike_argmin",
        "spike_sort_keep",
        "spike_sort",
    ] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}
