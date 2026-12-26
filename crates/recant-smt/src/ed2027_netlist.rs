use crate::cert::{CHECK_CLOSE, CHECK_OPEN, Certificate, Claim, two_checks};
use crate::ed2027_cert::start;
use crate::netlist_cert::{self, encode_graph, validate_shape, word_term};
use crate::rmir::{self, Target};
use crate::smtlib::{Script, Sort, app, eq, extract, lit, not};
use recant_ast::ast::{Expr, ExprKind, MemOp, Name, Program, Stmt, StmtKind, UpdateOp};
use recant_mir::ir::Dir;
use recant_mir::wf::{self, Checked};
use recant_netlist::netlist::{Netlist, generate};

/// A finite bank of input wires for literal SIMD lane addresses.
/// This conversion is outside the trust boundary. The gate certificate
/// below compares against the original, array-based R-MIR.
fn wires(body: &mut [Stmt], lanes: &[Name]) -> Result<(), String> {
    for stmt in body {
        match &mut stmt.kind {
            StmtKind::Mem { op, x, e } => {
                let ExprKind::Lit(i) = e.kind else {
                    return Err("netlist needs constant lane addresses".into());
                };
                let y = lanes.get(i as usize).ok_or("lane outside memory")?.clone();
                stmt.kind = match op {
                    MemOp::Exch => StmtKind::Swap(x.clone(), y),
                    MemOp::Xor => StmtKind::Update {
                        op: UpdateOp::Xor,
                        x: x.clone(),
                        e: Expr {
                            kind: ExprKind::Var(y),
                            span: e.span,
                        },
                    },
                };
            }
            StmtKind::If { t, f, .. } | StmtKind::Loop { b: t, r: f, .. } => {
                wires(t, lanes)?;
                wires(f, lanes)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Emit full-width gates. Only the specified scratch slots begin at zero.
/// All lane inputs remain unconstrained. The gate adapter accepts up to
/// 256 words of memory and requires constant lane addresses.
pub fn emit_netlist(
    p: &Program,
    c: &Checked,
    msize: u32,
    zero: &[usize],
) -> Result<Netlist, String> {
    let m = c.module();
    if zero.iter().any(|&i| i >= c.module().vars.len()) {
        return Err("invalid scratch slot".into());
    }
    if !m.uses_memory() {
        return generate(m, 32, zero);
    }
    if msize > 256 {
        return Err("lane netlist exceeds 256 words".into());
    }
    let mut flat = p.clone();
    let lanes: Vec<_> = (0..msize)
        .map(|i| Name {
            text: format!("$wire{i}"),
            span: p.span,
        })
        .collect();
    for proc in &mut flat.procs {
        wires(&mut proc.body, &lanes)?;
    }
    flat.vars.extend(lanes);
    let lowered = recant_mir::lower::lower(&flat).map_err(|e| format!("{e:?}"))?;
    wf::check(&lowered).map_err(|e| format!("{e:?}"))?;
    generate(&lowered, 32, zero)
}

/// Compare the actual forward and reverse graph outputs with R-MIR,
/// including the entire memory and restoration of the starting state.
pub fn netlist(
    c: &Checked,
    net: &Netlist,
    msize: u32,
    zero: &[usize],
) -> Result<Certificate, String> {
    if net.width != 32 {
        return Err("expected 32-bit netlist words".into());
    }
    if zero.iter().any(|&i| i >= c.module().vars.len()) {
        return Err("invalid scratch slot".into());
    }
    if !c.module().uses_memory() {
        return netlist_cert::certificate(c, net, zero, "Edition 2027").map_err(|e| e.to_string());
    }
    let n = c.module().vars.len();
    validate_shape(n + msize as usize, net, zero).map_err(|e| e.to_string())?;
    let mut s = Script::new();
    let mut init = start(&mut s, c, msize, "x");
    let mut x = init.words.clone();
    for &z in zero {
        s.assert(&eq(&x[z], &lit(32, 0)));
    }
    for i in 0..msize {
        let v = s.declare(&format!("lane{i}"), Sort::Bv(32));
        init.mem.array = s.define(
            "arr",
            Sort::Mem,
            &app("store", &[&init.mem.array, &lit(32, u64::from(i)), &v]),
        );
        x.push(v);
    }
    let mut state = init.clone();
    let nodes = encode_graph(&mut s, net, &x).map_err(|e| e.to_string())?;
    let mut claims = Vec::new();
    for (dir, outputs) in [
        (None, &net.start),
        (Some(Dir::Forward), &net.mid),
        (Some(Dir::Backward), &net.end),
    ] {
        if let Some(dir) = dir {
            let r = rmir::encode_machine(&mut s, c, Target::Main, dir, &state)
                .map_err(|e| e.to_string())?;
            claims.push(r.ok);
            claims.extend(r.parks.iter().zip(&init.parks).map(|(a, b)| eq(a, b)));
            state.words = r.store;
            state.parks = r.parks;
            state.mem.array = r.mem.ok_or("missing memory")?;
        }
        for (i, bits) in outputs.iter().enumerate() {
            let actual = word_term(&mut s, bits, &nodes, 32).map_err(|e| e.to_string())?;
            if dir.is_some() {
                if i < n {
                    claims.push(eq(&actual, &state.words[i]));
                } else {
                    let expected = app("select", &[&state.mem.array, &lit(32, (i - n) as u64)]);
                    compare_lane(&mut claims, &actual, &expected);
                }
            }
            if dir != Some(Dir::Forward) {
                if i < n {
                    claims.push(eq(&actual, &x[i]));
                } else {
                    compare_lane(&mut claims, &actual, &x[i]);
                }
            }
        }
    }
    let premises = s.clone();
    for claim in claims {
        s.raw(&format!("{CHECK_OPEN}{claim}{CHECK_CLOSE}"));
        s.assert(&claim);
    }
    s.assert(&not(&eq(&state.mem.array, &init.mem.array)));
    Ok(Certificate {
        claim: Claim::Netlist,
        name: "L11 SIMD gates".into(),
        inputs: x,
        query: two_checks(&premises, &s),
        lemmas: vec![],
        refine: None,
    })
}

/// Prove low bytes first so Z3 can reuse carry facts in the reverse
/// adder. Each assertion follows its own proof obligation. Every check
/// after the feasibility check must be unsatisfiable.
fn compare_lane(claims: &mut Vec<String>, actual: &str, expected: &str) {
    for lo in [0, 8, 16, 24] {
        claims.push(eq(
            &extract(lo + 7, lo, actual),
            &extract(lo + 7, lo, expected),
        ));
    }
}
