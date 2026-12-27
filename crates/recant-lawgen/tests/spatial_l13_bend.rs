#![doc = "Parse generated match trees with lawgen and reduce the symbolic ring equations independently."]

use recant_lawgen::{Generated, generate, spatial_l13_laws::generate_spatial_l13_bend_laws};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Term<'a> {
    head: usize,
    len: usize,
    fields: Vec<&'a str>,
}

fn ring(text: &str, n: usize) -> Term<'_> {
    let (tag, fields) = text.strip_suffix('}').unwrap().split_once('{').unwrap();
    let (h, l) = tag.strip_prefix('H').unwrap().split_once('L').unwrap();
    let term = Term {
        head: h.parse().unwrap(),
        len: l.parse().unwrap(),
        fields: fields.split(", ").collect(),
    };
    assert!(term.head < n && term.len <= n);
    assert_eq!(term.fields.len(), n + 2);
    term
}

fn call(text: &str) -> (&str, &str) {
    text.strip_suffix(')').unwrap().split_once('(').unwrap()
}

type Rules<'a> = BTreeMap<(&'a str, usize, usize), (Term<'a>, Term<'a>)>;

fn rules(text: &str, n: usize) -> Rules<'_> {
    let mut map = Rules::new();
    for row in text.lines() {
        let Some(eq) = row
            .trim()
            .trim_end_matches(" &")
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix(" : Ring}"))
        else {
            continue;
        };
        let (lhs, rhs) = eq.split_once(" == ").unwrap();
        let (op, arg) = call(lhs);
        let pat = ring(arg, n);
        let result = ring(rhs, n);
        if arg.contains("1n+") {
            assert_eq!(pat, result);
            continue;
        }
        let key = (op, pat.head, pat.len);
        assert!(map.insert(key, (pat, result)).is_none());
    }
    assert_eq!(map.len(), 4 * n * (n + 1));
    map
}

fn apply<'a>(rules: &Rules<'a>, op: &str, q: Term<'a>) -> Term<'a> {
    let (pattern, result) = &rules[&(op, q.head, q.len)];
    let mut vars = BTreeMap::from([("0n", "0n")]);
    for (&field, &value) in pattern.fields.iter().zip(&q.fields) {
        if field == "0n" {
            assert_eq!(value, "0n");
        } else {
            assert!(vars.insert(field, value).is_none());
        }
    }
    let mut out = result.clone();
    for value in &mut out.fields {
        *value = vars[value];
    }
    assert_ne!(out.len, q.len);
    assert_eq!(out.len.abs_diff(q.len), 1);
    out
}

fn check_equations(g: &Generated, n: usize) {
    let defs = generate(&g.laws, "R", "Defs", &[]).unwrap();
    assert_eq!(defs.count, 6);
    let clauses = defs.laws.replace("R.", "");
    assert!(clauses.contains("{send_left(Channels{a, b}) == Channels{send(a), b} : Channels}"));
    assert!(clauses.contains("{recv_right(Channels{a, b}) == Channels{a, recv(b)} : Channels}"));
    let rules = rules(&clauses, n);
    let mut names = BTreeSet::new();
    let mut proofs = g
        .proofs
        .strip_prefix("import Base\nimport ./LAWS.bend as Laws\n")
        .unwrap();
    for block in g.laws.split("\nlaw ").skip(1) {
        let mut lines = block.trim_end().lines();
        let name = lines.next().unwrap().strip_suffix(':').unwrap();
        assert!(names.insert(name));
        let eq = lines.next_back().unwrap();
        let disjoint = name == "l13_kahn_disjoint_commute";
        let args: Vec<_> = lines
            .map(|l| {
                l.strip_prefix("  for +")
                    .unwrap()
                    .strip_suffix(if disjoint { ": Ring" } else { ": Nat" })
                    .unwrap()
            })
            .collect();
        let signature = format!("\ndef Laws.{name}({}):\n  {{==}}\n", args.join(", "));
        proofs = proofs.strip_prefix(&signature).unwrap();
        if disjoint {
            assert_eq!(args, ["a", "b"]);
            assert_eq!(
                eq,
                "  {recv_right(send_left(Channels{a, b})) == send_left(recv_right(Channels{a, b})) : Channels}"
            );
            continue;
        }
        let (lhs, rhs) = eq
            .strip_prefix("  {")
            .unwrap()
            .strip_suffix(" : Ring}")
            .unwrap()
            .split_once(" == ")
            .unwrap();
        let (second, inner) = call(lhs);
        let (first, input) = call(inner);
        let q = ring(input, n);
        let mut fields = vec!["0n".to_owned(); n + 2];
        for i in 0..q.len {
            let at = (q.head + i) % n;
            fields[at] = format!("b{at}");
        }
        if first != "unsend" {
            fields[n] = "src".into();
        }
        if first != "recv" && rhs == input {
            fields[n + 1] = "dst".into();
        }
        assert_eq!(q.fields, fields);
        assert_eq!(
            args,
            fields.iter().filter(|s| *s != "0n").collect::<Vec<_>>()
        );
        let suffix = format!("h{}_l{}", q.head, q.len);
        let left = apply(&rules, second, apply(&rules, first, q.clone()));
        if rhs == input {
            assert!(matches!(
                (first, second),
                ("send", "unsend") | ("unsend", "send") | ("recv", "unrecv") | ("unrecv", "recv")
            ));
            assert_eq!(name, format!("l13_{first}_{second}_{suffix}"));
            assert_eq!(left, q);
        } else {
            assert!(q.len > 0 && q.len < n);
            assert_eq!(name, format!("l13_kahn_same_chan_{suffix}"));
            assert_eq!((first, second), ("send", "recv"));
            assert_eq!(rhs, format!("send(recv({input}))"));
            assert_eq!(left, apply(&rules, "send", apply(&rules, "recv", q)));
        }
    }
    assert!(proofs.is_empty());
    assert_eq!(names.len(), g.count);
    assert_eq!(g.count, 4 * n * n + n * (n - 1) + 1);
}

#[test]
fn match_trees_reduce_all_inverse_and_kahn_equations() {
    for n in 1..=4 {
        let g = generate_spatial_l13_bend_laws(n).unwrap();
        assert_eq!(g, generate_spatial_l13_bend_laws(n).unwrap());
        assert!(g.laws.starts_with("import Base\n\ntype Ring is Data:\n"));
        for text in [&g.laws, &g.proofs] {
            assert!(text.ends_with('\n'));
            assert!(text.lines().all(|line| line.trim_end() == line));
            assert!(!text.contains(['$', '?', '\r', '\t']));
        }
        check_equations(&g, n);
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2: Law L13 proof check"]
fn check_proofs_with_bend_when_installed() {
    use std::{fs, process::Command};
    for n in 1..=4 {
        let g = generate_spatial_l13_bend_laws(n).unwrap();
        let dir =
            std::env::temp_dir().join(format!("recant-lawgen-l13-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("LAWS.bend"), g.laws).unwrap();
        fs::write(dir.join("PROOF.bend"), g.proofs).unwrap();
        let output = Command::new("bend")
            .arg("PROOF.bend")
            .current_dir(&dir)
            .output();
        fs::remove_dir_all(dir).unwrap();
        if matches!(&output,Err(err) if err.kind()==std::io::ErrorKind::NotFound) {
            eprintln!("bend unavailable, only the structural checks ran");
            return;
        }
        let output = output.unwrap();
        assert!(output.status.success(), "N={n}: {output:?}");
    }
}
