//! The metamorphic oracle's mutation plans (#509's third review: joins,
//! splits, glue, re-spelled numbers and names, single-token edits of the
//! module lines a taken function depends on and of the body lines of four
//! kernels), drawn with a fixed seed from a module's lines, and the third
//! review's probes (h01, h05, h06, g01, i01, i02, `#03`), always in.

/// A mutant: its kind, and the module lines `at..at + n` replaced by `new`.
pub struct Mutant {
    pub kind: &'static str,
    pub at: usize,
    pub n: usize,
    pub new: String,
}

impl Mutant {
    /// The mutated module text.
    pub fn apply(&self, lines: &[&str]) -> String {
        let mut out: Vec<&str> = lines[..self.at].to_vec();
        out.push(&self.new);
        out.extend(&lines[self.at + self.n..]);
        out.join("\n")
    }
}

/// SplitMix64: a fixed stream of draws for a seed.
pub struct Draw(u64);

impl Draw {
    pub fn new(seed: u64) -> Self {
        Draw(seed)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A number below `n` (`n > 0`).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len())]
    }
}

const TOP: [&str; 24] = [
    "define",
    "declare",
    "target",
    "datalayout",
    "attributes",
    "module",
    "module asm \"\"",
    "uselistorder",
    "type",
    "comdat",
    "global",
    "constant",
    "private",
    "internal",
    "weak",
    "linkonce_odr",
    "thread_local",
    "addrspace(1)",
    "section \"x\"",
    "align 8",
    "unnamed_addr",
    "!guid !0",
    "noundef",
    "cold",
];
const PUNCT: [&str; 22] = [
    ";", "/* x */", "!", "! 1", "!{}", "#", "#0", "#99", "$x", "^0", "@x", "%x", "\"", "c\"\"",
    "=", "{", "}", "[", "(", ",", "...", "x:",
];
const BODY: [&str; 26] = [
    "add", "sub", "xor", "nuw", "nsw", "exact", "load", "store", "volatile", "atomic", "i8", "i16",
    "i32", "i64", "ptr", "zext", "trunc", "icmp", "select", "br", "ret", "call", "tail", "poison",
    "0", "-1",
];
const GLUE_TOP: [&str; 6] = [
    "define void @zz_h() { ret void }",
    "declare void @zz_d()",
    "attributes #9 = { cold }",
    "module asm \"nop\"",
    "!999 = !{}",
    "$zz = comdat any",
];
const GLUE_BODY: [&str; 5] = [
    "store i32 0, ptr %_0, align 4",
    "ret void",
    "unreachable",
    "atomicrmw xchg ptr %_0, i32 7 seq_cst",
    "fence seq_cst",
];

/// The token spans of `line` (a comment is one token): LLVM-like.
pub fn spans(line: &str) -> Vec<(usize, usize)> {
    let b = line.as_bytes();
    let name = |c: u8| c.is_ascii_alphanumeric() || b"-$._".contains(&c);
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let s = i;
        let quote_end = |from: usize| line[from..].find('"').map_or(b.len(), |e| from + e + 1);
        i = match b[i] {
            b' ' => {
                i += 1;
                continue;
            }
            b';' => b.len(),
            b'"' => quote_end(i + 1),
            b'c' if b.get(i + 1) == Some(&b'"') => quote_end(i + 2),
            b'@' | b'%' | b'!' | b'#' | b'$' | b'^' => {
                let e = i + 1 + b[i + 1..].iter().take_while(|c| name(**c)).count();
                if b.get(e) == Some(&b'"') {
                    quote_end(e + 1)
                } else {
                    e.max(i + 1)
                }
            }
            c if name(c) => {
                let e = i + b[i..].iter().take_while(|c| name(**c)).count();
                e + usize::from(b.get(e) == Some(&b':'))
            }
            _ => i + 1,
        };
        out.push((s, i));
    }
    out
}

/// About `total` mutants of the module `lines`: `taken` are the line
/// ranges of the functions both readers take, `deps` the module lines
/// they depend on, `focus` the ranges of five kernels.
pub fn plan(
    lines: &[&str],
    taken: &[(usize, usize)],
    deps: &[usize],
    focus: &[(usize, usize)],
    seed: u64,
    total: usize,
) -> Vec<Mutant> {
    let mut d = Draw::new(seed);
    let body: Vec<usize> = taken.iter().flat_map(|&(a, b)| a..=b).collect();
    let fbody: Vec<usize> = focus.iter().flat_map(|&(a, b)| a + 1..b).collect();
    let mut out = Vec::new();
    let m = |kind, at, n, new| Mutant { kind, at, n, new };
    while out.len() < total {
        match d.below(10) {
            0..=2 => {
                let i = d.below(lines.len() - 1);
                let (a, b) = (lines[i], lines[i + 1]);
                let (kind, new) = match d.below(3) {
                    0 => ("join", format!("{a} {}", b.trim_start())),
                    1 => ("join_nospace", format!("{a}{}", b.trim_start())),
                    _ => ("join_spaces", format!("{a}    {b}")),
                };
                out.push(m(kind, i, 2, new));
            }
            3 => {
                let i = *d.pick(&body);
                let sp = spans(lines[i]);
                if sp.len() > 1 {
                    let (s, _) = sp[1 + d.below(sp.len() - 1)];
                    let indent = *d.pick(&["", "  ", " "]);
                    let new = format!("{}\n{indent}{}", lines[i][..s].trim_end(), &lines[i][s..]);
                    out.push(m("split", i, 1, new));
                }
            }
            4 | 5 => {
                let i = *d.pick(deps);
                if let Some(new) = edit(&mut d, lines[i], &[&TOP[..], &PUNCT[..]].concat()) {
                    out.push(m("module_edit", i, 1, new));
                }
            }
            6 | 7 => {
                let i = *d.pick(&fbody);
                if let Some(new) = edit(&mut d, lines[i], &[&BODY[..], &PUNCT[..]].concat()) {
                    out.push(m("body_edit", i, 1, new));
                }
            }
            _ => {
                let all = [&body[..], deps].concat();
                let i = *d.pick(&all);
                let l = lines[i];
                let numbered: Vec<(usize, usize)> = spans(l)
                    .into_iter()
                    .filter(|&(s, _)| {
                        matches!(l.as_bytes()[s], b'0'..=b'9' | b'!' | b'#' | b'@' | b'%')
                    })
                    .collect();
                if !numbered.is_empty() {
                    let (s, e) = *d.pick(&numbered);
                    let g = if l.starts_with(' ') {
                        *d.pick(&GLUE_BODY)
                    } else {
                        *d.pick(&GLUE_TOP)
                    };
                    // a leading zero after the sigil (`!07`, `#01`, `%02`)
                    let at = s + usize::from(!l.as_bytes()[s].is_ascii_digit());
                    let spell = format!("{}0{}", &l[..at], &l[at..]);
                    let (kind, new) = match d.below(2) {
                        0 => ("glue", format!("{}{g}{}", &l[..e], &l[e..])),
                        _ => ("spelling", spell),
                    };
                    out.push(m(kind, i, 1, new));
                }
            }
        }
    }
    out
}

/// One single-token edit of `line` (drop, insert before or after, replace)
/// with a word of `vocab`.
fn edit(d: &mut Draw, line: &str, vocab: &[&str]) -> Option<String> {
    let sp = spans(line);
    if sp.is_empty() {
        return None;
    }
    let (s, e) = *d.pick(&sp);
    let v = *d.pick(vocab);
    Some(match d.below(4) {
        0 => format!("{}{}", &line[..s], &line[e..]),
        1 => format!("{}{v} {}", &line[..s], &line[s..]),
        2 => format!("{} {v}{}", &line[..e], &line[e..]),
        _ => format!("{}{v}{}", &line[..s], &line[e..]),
    })
}
