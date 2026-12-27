#![doc = "Executable Bend 2 ring cases. Each constructor fixes head and occupancy, hence tail."]
#![doc = "The fields carry every physical slot, the send register and the receive register."]

use super::check_capacity;
use crate::Generated;
use std::fmt::Write;

const CHANNELS: &str = "
type Channels is Data:
  Channels{left: Ring, right: Ring}

def send_left(pair: Channels) -> Channels:
  match pair:
    case Channels{a, b}:
      Channels{send(a), b}

def recv_right(pair: Channels) -> Channels:
  match pair:
    case Channels{a, b}:
      Channels{a, recv(b)}
";

fn state(head: usize, len: usize, fields: &[String]) -> String {
    format!("H{head}L{len}{{{}}}", fields.join(", "))
}

fn operation(out: &mut String, n: usize, fields: &[String], name: &str) {
    writeln!(out, "\ndef {name}(q: Ring) -> Ring:\n  match q:").unwrap();
    for h in 0..n {
        for k in 0..=n {
            let before = state(h, k, fields);
            writeln!(out, "    case {before}:").unwrap();
            let t = (h + k) % n;
            let prev = (h + n - 1) % n;
            let (head, len, cell, port) = match name {
                "send" if k < n => (h, k + 1, t, n),
                "unsend" if k > 0 => (h, k - 1, (t + n - 1) % n, n),
                "recv" if k > 0 => ((h + 1) % n, k - 1, h, n + 1),
                "unrecv" if k < n => (prev, k + 1, prev, n + 1),
                _ => {
                    writeln!(out, "      {before}").unwrap();
                    continue;
                }
            };
            let mut next = fields.to_vec();
            next.swap(cell, port);
            if len > k {
                next[port] = "0n".into();
                writeln!(out, "      {}", state(head, len, &next)).unwrap();
            } else {
                next[cell] = "0n".into();
                let mut blocked = fields.to_vec();
                blocked[port] = "1n+p".into();
                writeln!(out, "      match {}:", fields[port]).unwrap();
                writeln!(
                    out,
                    "        case 0n:\n          {}",
                    state(head, len, &next)
                )
                .unwrap();
                writeln!(
                    out,
                    "        case 1n+p:\n          {}",
                    state(h, k, &blocked)
                )
                .unwrap();
            }
        }
    }
}

fn equation(g: &mut Generated, name: &str, args: &[String], ty: &str, lhs: &str, rhs: &str) {
    writeln!(g.laws, "\nlaw {name}:").unwrap();
    for arg in args {
        writeln!(
            g.laws,
            "  for +{arg}: {}",
            if ty == "Ring" { "Nat" } else { "Ring" }
        )
        .unwrap();
    }
    writeln!(g.laws, "  {{{lhs} == {rhs} : {ty}}}").unwrap();
    writeln!(
        g.proofs,
        "\ndef Laws.{name}({}):\n  {{==}}",
        args.join(", ")
    )
    .unwrap();
    g.count += 1;
}

/// Emit self-contained LAWS.bend and PROOF.bend. Payloads are symbolic
/// naturals. The equations require zero vacant slots and clean pop targets.
/// Enumerate every legal head and length, including the wrapping cases.
pub fn generate_spatial_l13_bend_laws(cap: usize) -> Result<Generated, String> {
    check_capacity(cap)?;
    let mut g = Generated {
        laws: "import Base\n\ntype Ring is Data:\n".into(),
        proofs: "import Base\nimport ./LAWS.bend as Laws\n".into(),
        count: 0,
    };
    let mut fields: Vec<_> = (0..cap).map(|i| format!("b{i}")).collect();
    fields.extend(["src".into(), "dst".into()]);
    let typed: Vec<_> = fields.iter().map(|field| format!("{field}: Nat")).collect();
    for h in 0..cap {
        for k in 0..=cap {
            writeln!(g.laws, "  {}", state(h, k, &typed)).unwrap();
        }
    }
    for name in ["send", "unsend", "recv", "unrecv"] {
        operation(&mut g.laws, cap, &fields, name);
    }
    g.laws.push_str(CHANNELS);
    equation(
        &mut g,
        "l13_kahn_disjoint_commute",
        &["a".into(), "b".into()],
        "Channels",
        "recv_right(send_left(Channels{a, b}))",
        "send_left(recv_right(Channels{a, b}))",
    );
    for h in 0..cap {
        for k in 0..=cap {
            let mut terms = fields.clone();
            for i in k..cap {
                terms[(h + i) % cap] = "0n".into();
            }
            for (first, second) in [
                ("send", "unsend"),
                ("unsend", "send"),
                ("recv", "unrecv"),
                ("unrecv", "recv"),
            ] {
                let push = matches!(first, "send" | "unrecv");
                if (push && k == cap) || (!push && k == 0) {
                    continue;
                }
                let mut initial = terms.clone();
                if first == "recv" {
                    initial[cap + 1] = "0n".into();
                }
                if first == "unsend" {
                    initial[cap] = "0n".into();
                }
                let args: Vec<_> = initial.iter().filter(|s| *s != "0n").cloned().collect();
                let q = state(h, k, &initial);
                equation(
                    &mut g,
                    &format!("l13_{first}_{second}_h{h}_l{k}"),
                    &args,
                    "Ring",
                    &format!("{second}({first}({q}))"),
                    &q,
                );
            }
            if k > 0 && k < cap {
                terms[cap + 1] = "0n".into();
                let args: Vec<_> = terms.iter().filter(|s| *s != "0n").cloned().collect();
                let q = state(h, k, &terms);
                equation(
                    &mut g,
                    &format!("l13_kahn_same_chan_h{h}_l{k}"),
                    &args,
                    "Ring",
                    &format!("recv(send({q}))"),
                    &format!("send(recv({q}))"),
                );
            }
        }
    }
    Ok(g)
}
