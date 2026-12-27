//! Symbolic Nat payloads make these permutation equations valid at every
//! word width. A tag fixes head, length, and horizon. Tail is determined.
//! A blocked operation stutters. Gates give the occupancy and horizon checks,
//! with clean transfer destinations checked by a nested pattern match.

use super::{oracle, validate};
use crate::Generated;
use std::fmt::Write;

fn ring(h: usize, k: usize, c: usize, fields: &[String]) -> String {
    format!("H{h}L{k}C{c}{{{}}}", fields.join(", "))
}

fn queue(words: &[String], c: usize, src: &str, dst: &str) -> String {
    let mut fields = words.to_vec();
    fields.extend([src.into(), dst.into()]);
    format!("Q{}C{c}{{{}}}", words.len(), fields.join(", "))
}

fn gates(push: bool, pop: bool, open: bool) -> String {
    let bits = [push, pop, pop && open, push && open, false].map(|b| if b { "1n" } else { "0n" });
    format!("Gate{{{}}}", bits.join(", "))
}

fn definitions(n: usize, vars: &[String]) -> String {
    let mut out = String::from("import Base\n\ntype Ring is Data:\n");
    let types = vars.iter().map(|v| format!("{v}: Nat")).collect::<Vec<_>>();
    let shapes = || (0..n).flat_map(|h| (0..=n).flat_map(move |k| (0..=1).map(move |c| (h, k, c))));
    for (h, k, c) in shapes() {
        writeln!(out, "  {}", ring(h, k, c, &types)).unwrap();
    }
    out.push_str("\ntype Queue is Data:\n");
    for k in 0..=n {
        for c in 0..=1 {
            writeln!(out, "  {}", queue(&types[..k], c, &types[n], &types[n + 1])).unwrap();
        }
    }
    out.push_str(
        "\ntype Gates is Data:\n  Gate{push: Nat, pop: Nat, back: Nat, front: Nat, undo: Nat}\n",
    );
    for (op, ty) in [
        ("alpha", "Queue"),
        ("gates", "Gates"),
        ("commit", "Ring"),
        ("send", "Ring"),
        ("recv", "Ring"),
        ("unsend", "Ring"),
        ("unrecv", "Ring"),
    ] {
        writeln!(out, "\ndef {op}(q: Ring) -> {ty}:\n  match q:").unwrap();
        for (h, k, c) in shapes() {
            let input = ring(h, k, c, vars);
            writeln!(out, "    case {input}:").unwrap();
            let body = match op {
                "alpha" => {
                    let seq = (0..k)
                        .map(|i| vars[(h + i) % n].clone())
                        .collect::<Vec<_>>();
                    queue(&seq, c, &vars[n], &vars[n + 1])
                }
                "gates" => gates(k < n, k > 0, c == 0),
                "commit" => ring(h, k, 1, vars),
                _ => transfer(op, h, k, c, vars),
            };
            writeln!(out, "      {body}").unwrap();
        }
    }
    for h in 0..n {
        writeln!(out, "\ndef rebuild{h}(q: Queue) -> Ring:\n  match q:").unwrap();
        for k in 0..=n {
            for c in 0..=1 {
                let input = queue(&vars[..k], c, &vars[n], &vars[n + 1]);
                let mut result = vars.to_vec();
                result[k..n].fill("0n".into());
                result[..n].rotate_right(h);
                writeln!(out, "    case {input}:\n      {}", ring(h, k, c, &result)).unwrap();
            }
        }
    }
    out
}

fn transfer(op: &str, h: usize, k: usize, c: usize, vars: &[String]) -> String {
    let n = vars.len() - 2;
    let t = (h + k) % n;
    let prev = (h + n - 1) % n;
    let (head, len, cell, port) = match op {
        "send" if k < n => (h, k + 1, t, n),
        "recv" if k > 0 => ((h + 1) % n, k - 1, h, n + 1),
        "unsend" if c == 0 && k > 0 => (h, k - 1, (t + n - 1) % n, n),
        "unrecv" if c == 0 && k < n => (prev, k + 1, prev, n + 1),
        _ => return ring(h, k, c, vars),
    };
    let mut next = vars.to_vec();
    next.swap(cell, port);
    if len > k {
        return ring(head, len, c, &next);
    }
    next[cell] = "0n".into();
    let mut blocked = vars.to_vec();
    blocked[port] = "1n+p".into();
    format!(
        "match {}:\n        case 0n:\n          {}\n        case 1n+p:\n          {}",
        vars[port],
        ring(head, len, c, &next),
        ring(h, k, c, &blocked)
    )
}

fn equations(g: &mut Generated, h: usize, k: usize, c: usize, w: usize, vars: &[String]) {
    let n = vars.len() - 2;
    let mut slots = vars.to_vec();
    slots[k..n].fill("0n".into());
    slots[..n].rotate_right(h);
    let seq = &vars[..k];
    let mut law = |name: &str, src: &str, dst: &str, ty: &str, lhs: &str, rhs: &str| {
        slots[n] = src.into();
        slots[n + 1] = dst.into();
        let q = ring(h, k, c, &slots);
        let args: Vec<_> = slots
            .iter()
            .map(|s| s.trim_start_matches("1n+"))
            .filter(|s| *s != "0n")
            .collect();
        let id = format!("lower_{name}_w{w}_h{h}_l{k}_c{c}");
        writeln!(g.laws, "\nlaw {id}:").unwrap();
        for arg in &args {
            writeln!(g.laws, "  for +{arg}: Nat").unwrap();
        }
        writeln!(
            g.laws,
            "  {{{} == {} : {ty}}}",
            lhs.replace('@', &q),
            rhs.replace('@', &q)
        )
        .unwrap();
        writeln!(g.proofs, "\ndef Laws.{id}({}):\n  {{==}}", args.join(", ")).unwrap();
        g.count += 1;
    };
    let a = queue(seq, c, "src", "dst");
    law(
        "project",
        "src",
        "dst",
        "Queue",
        &format!("alpha(rebuild{h}({a}))"),
        &a,
    );
    law("alpha", "src", "dst", "Queue", "alpha(@)", &a);
    law(
        "rebuild",
        "src",
        "dst",
        "Ring",
        &format!("rebuild{h}(alpha(@))"),
        "@",
    );
    law(
        "guards",
        "src",
        "dst",
        "Gates",
        "gates(@)",
        &gates(seq.len() != n, !seq.is_empty(), c == 0),
    );
    law(
        "horizon",
        "src",
        "dst",
        "Queue",
        "alpha(commit(@))",
        &queue(seq, 1, "src", "dst"),
    );
    law(
        "sealed",
        "src",
        "dst",
        "Gates",
        "gates(commit(@))",
        &gates(k < n, k > 0, false),
    );
    for op in ["unsend", "unrecv", "commit"] {
        law(
            &format!("sealed_{op}"),
            "0n",
            "dst",
            "Ring",
            &format!("{op}(commit(@))"),
            "commit(@)",
        );
    }
    if k < n {
        let mut pushed = seq.to_vec();
        pushed.push("src".into());
        law(
            "send",
            "src",
            "dst",
            "Queue",
            "alpha(send(@))",
            &queue(&pushed, c, "0n", "dst"),
        );
        if c == 0 {
            law("send_undo", "src", "dst", "Ring", "unsend(send(@))", "@");
            let mut front = seq.to_vec();
            front.insert(0, "dst".into());
            law(
                "unrecv",
                "src",
                "dst",
                "Queue",
                "alpha(unrecv(@))",
                &queue(&front, c, "src", "0n"),
            );
            law("unrecv_undo", "src", "dst", "Ring", "recv(unrecv(@))", "@");
        }
    }
    if k > 0 {
        law(
            "recv",
            "src",
            "0n",
            "Queue",
            "alpha(recv(@))",
            &queue(&seq[1..], c, "src", &seq[0]),
        );
        law(
            "output",
            "src",
            "0n",
            "Queue",
            "alpha(commit(recv(@)))",
            &queue(&seq[1..], 1, "src", &seq[0]),
        );
        law("target", "src", "1n+p", "Ring", "recv(@)", "@");
        if c == 0 {
            law("recv_undo", "src", "0n", "Ring", "unrecv(recv(@))", "@");
            law(
                "unsend",
                "0n",
                "dst",
                "Queue",
                "alpha(unsend(@))",
                &queue(&seq[..k - 1], 0, &seq[k - 1], "dst"),
            );
            law("unsend_undo", "0n", "dst", "Ring", "send(unsend(@))", "@");
        }
        if k < n {
            law(
                "commute",
                "src",
                "0n",
                "Ring",
                "recv(send(@))",
                "send(recv(@))",
            );
        }
    }
}

/// Generate Bend 2 match trees, equations and reflexivity proofs. Reduce
/// every emitted equation symbolically in Rust before returning the pair.
pub fn generate_spatial_l13_lower_bend_laws(n: usize, w: usize) -> Result<Generated, String> {
    validate(n, w)?;
    let mut vars: Vec<_> = (0..n).map(|i| format!("b{i}")).collect();
    vars.extend(["src".into(), "dst".into()]);
    let mut g = Generated {
        laws: definitions(n, &vars),
        proofs: "import Base\nimport ./LAWS.bend as Laws\n".into(),
        count: 0,
    };
    for h in 0..n {
        for k in 0..=n {
            for c in 0..=1 {
                equations(&mut g, h, k, c, w, &vars);
            }
        }
    }
    oracle::check(&g)?;
    Ok(g)
}
