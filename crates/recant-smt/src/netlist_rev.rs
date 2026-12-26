#![doc = "Reversible gate-level (`NOT`, `CNOT`, `Toffoli`, `Fredkin`, `SWAP`) Bennett circuit synthesis and Z3 `QF_BV` translation-validation certificates proving forward equivalence, reverse equivalence, and zero-garbage ancilla restoration."]

use crate::cert::{self, Certificate, Claim, two_checks};
use crate::netlist_cert::{
    NetlistError, Outcome, bit_of_word, declare_inputs, low_bits, pack_bits,
};
use crate::netlist_rev_check::{apply_gates, validate_partition};
use crate::rmir::Target;
use crate::rmir_bounded::{BoundedOpts, MAX_LOOP_TRIPS, encode_bounded};
use crate::smtlib::{Script, Sort, and, eq, lit, not};
use crate::solver::Z3;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_netlist::gates::{Bit, Gate, Half};
use recant_netlist::netlist::Netlist;
use recant_spice::lal2_chain::Op;

#[doc = "A primitive self-inverse reversible Boolean gate."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevGate {
    #[doc = "Inverter (`NOT`): flips `target`."]
    Not {
        #[doc = "Target wire index."]
        target: usize,
    },
    #[doc = "Controlled-NOT (`CNOT`): flips `target` when `ctrl` is 1."]
    Cnot {
        #[doc = "Control wire index."]
        ctrl: usize,
        #[doc = "Target wire index."]
        target: usize,
    },
    #[doc = "Toffoli (`CCNOT`): flips `target` when both `ctrl1` and `ctrl2` are 1."]
    Toffoli {
        #[doc = "First control wire index."]
        ctrl1: usize,
        #[doc = "Second control wire index."]
        ctrl2: usize,
        #[doc = "Target wire index."]
        target: usize,
    },
    #[doc = "Fredkin (`CSWAP`): swaps `a` and `b` when `ctrl` is 1."]
    Fredkin {
        #[doc = "Control wire index."]
        ctrl: usize,
        #[doc = "First swap wire index."]
        a: usize,
        #[doc = "Second swap wire index."]
        b: usize,
    },
    #[doc = "Unconditional wire `SWAP` between `a` and `b`."]
    Swap {
        #[doc = "First wire index."]
        a: usize,
        #[doc = "Second wire index."]
        b: usize,
    },
}

#[doc = "A reversible gate netlist over Boolean wires with explicit ancilla wires."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevNetlist {
    #[doc = "Word width in bits (`1..=32`)."]
    pub width: usize,
    #[doc = "Number of R-MIR store variables."]
    pub vars: usize,
    #[doc = "Total number of Boolean wires in the circuit."]
    pub total_wires: usize,
    #[doc = "Input wire indices for each store variable (bit 0 first)."]
    pub var_wires: Vec<Vec<usize>>,
    #[doc = "Output wire indices for each store variable (equal to `var_wires` when in-place, or dedicated zero-initialized wires for out-of-place Bennett circuits)."]
    pub out_wires: Vec<Vec<usize>>,
    #[doc = "Ancilla wire indices that start at 0 and must be restored to 0 (zero garbage)."]
    pub ancilla_wires: Vec<usize>,
    #[doc = "Sequence of reversible gates."]
    pub gates: Vec<RevGate>,
}

#[doc = "Compile a `recant-netlist` forward gate graph into a Bennett compute-copy-uncompute `RevNetlist` over `NOT`, `CNOT`, `Toffoli`, `Fredkin`, and `SWAP` gates with zero-garbage ancilla restoration."]
pub fn from_netlist(net: &Netlist) -> Result<RevNetlist, NetlistError> {
    let vars = net.vars.len();
    let width = net.width;
    if width == 0 || width > 32 {
        return Err(NetlistError::Malformed(format!(
            "width {width} out of range"
        )));
    }
    let mut next_wire = 0usize;
    let mut alloc = || {
        let id = next_wire;
        next_wire += 1;
        id
    };
    let mut var_wires: Vec<Vec<usize>> = Vec::with_capacity(vars);
    for _ in 0..vars {
        var_wires.push((0..width).map(|_| alloc()).collect());
    }
    let mut out_wires: Vec<Vec<usize>> = Vec::with_capacity(vars);
    for _ in 0..vars {
        out_wires.push((0..width).map(|_| alloc()).collect());
    }
    let mut ancilla_wires = Vec::new();
    let mut node_wire: Vec<Option<usize>> = vec![None; net.graph.nodes.len()];
    let mut compute = Vec::new();

    let emit_copy = |b: Bit,
                     dst: usize,
                     nw: &[Option<usize>],
                     gs: &mut Vec<RevGate>|
     -> Result<(), NetlistError> {
        match b {
            Bit::Const(false) => Ok(()),
            Bit::Const(true) => {
                gs.push(RevGate::Not { target: dst });
                Ok(())
            }
            Bit::Node { id, inv } => {
                let src = nw.get(id).copied().flatten().ok_or_else(|| {
                    NetlistError::Malformed(format!("missing wire for node {id}"))
                })?;
                gs.push(RevGate::Cnot {
                    ctrl: src,
                    target: dst,
                });
                if inv {
                    gs.push(RevGate::Not { target: dst });
                }
                Ok(())
            }
        }
    };

    for (id, node) in net.graph.nodes.iter().enumerate() {
        if node.half != Half::Forward {
            continue;
        }
        match &node.gate {
            Gate::Input { var, bit } => {
                let w = var_wires
                    .get(*var)
                    .and_then(|v| v.get(*bit))
                    .copied()
                    .ok_or_else(|| {
                        NetlistError::Malformed(format!("input ({var}, {bit}) out of range"))
                    })?;
                node_wire[id] = Some(w);
            }
            Gate::Op { op, ins } => {
                let dst = alloc();
                ancilla_wires.push(dst);
                match (op, ins.as_slice()) {
                    (Op::Buf, [a]) => emit_copy(*a, dst, &node_wire, &mut compute)?,
                    (Op::Xor, [a, b]) => {
                        emit_copy(*a, dst, &node_wire, &mut compute)?;
                        emit_copy(*b, dst, &node_wire, &mut compute)?;
                    }
                    (Op::And, [a, b]) => {
                        let wa = resolve_ctrl(
                            *a,
                            &node_wire,
                            &mut alloc,
                            &mut ancilla_wires,
                            &mut compute,
                        )?;
                        let wb = resolve_ctrl(
                            *b,
                            &node_wire,
                            &mut alloc,
                            &mut ancilla_wires,
                            &mut compute,
                        )?;
                        if wa.0 == wb.0 {
                            if wa.1 == wb.1 {
                                compute.push(RevGate::Cnot {
                                    ctrl: wa.0,
                                    target: dst,
                                });
                                if wa.1 {
                                    compute.push(RevGate::Not { target: dst });
                                }
                            }
                        } else {
                            if wa.1 {
                                compute.push(RevGate::Not { target: wa.0 });
                            }
                            if wb.1 {
                                compute.push(RevGate::Not { target: wb.0 });
                            }
                            compute.push(RevGate::Toffoli {
                                ctrl1: wa.0,
                                ctrl2: wb.0,
                                target: dst,
                            });
                            if wb.1 {
                                compute.push(RevGate::Not { target: wb.0 });
                            }
                            if wa.1 {
                                compute.push(RevGate::Not { target: wa.0 });
                            }
                        }
                    }
                    (Op::Mux, [sel, x, y]) => {
                        let aux = alloc();
                        ancilla_wires.push(aux);
                        emit_copy(*y, dst, &node_wire, &mut compute)?;
                        emit_copy(*x, aux, &node_wire, &mut compute)?;
                        let ws = resolve_ctrl(
                            *sel,
                            &node_wire,
                            &mut alloc,
                            &mut ancilla_wires,
                            &mut compute,
                        )?;
                        if ws.1 {
                            compute.push(RevGate::Not { target: ws.0 });
                        }
                        compute.push(RevGate::Fredkin {
                            ctrl: ws.0,
                            a: dst,
                            b: aux,
                        });
                        if ws.1 {
                            compute.push(RevGate::Not { target: ws.0 });
                        }
                    }
                    (Op::Select(_), _) => {
                        return Err(NetlistError::Unsupported(
                            "Op::Select cannot be lowered to reversible gates".into(),
                        ));
                    }
                    _ => {
                        return Err(NetlistError::Malformed(format!(
                            "unexpected gate {op:?} with {} inputs",
                            ins.len()
                        )));
                    }
                }
                node_wire[id] = Some(dst);
            }
        }
    }

    let mut gates = compute.clone();
    for v in 0..vars {
        for b in 0..width {
            emit_copy(net.mid[v][b], out_wires[v][b], &node_wire, &mut gates)?;
        }
    }
    gates.extend(compute.into_iter().rev());

    Ok(RevNetlist {
        width,
        vars,
        total_wires: next_wire,
        var_wires,
        out_wires,
        ancilla_wires,
        gates,
    })
}

fn resolve_ctrl(
    b: Bit,
    nw: &[Option<usize>],
    alloc: &mut impl FnMut() -> usize,
    ancillas: &mut Vec<usize>,
    gates: &mut Vec<RevGate>,
) -> Result<(usize, bool), NetlistError> {
    match b {
        Bit::Node { id, inv } => {
            let w = nw
                .get(id)
                .copied()
                .flatten()
                .ok_or_else(|| NetlistError::Malformed(format!("missing control wire {id}")))?;
            Ok((w, inv))
        }
        Bit::Const(val) => {
            let w = alloc();
            ancillas.push(w);
            if val {
                gates.push(RevGate::Not { target: w });
            }
            Ok((w, false))
        }
    }
}

#[doc = "Build a `QF_BV` certificate proving a `RevNetlist` matches `c` forward and backward and restores every ancilla wire to zero."]
pub fn certificate(
    c: &Checked,
    rev: &RevNetlist,
    zero: &[usize],
    name: &str,
) -> Result<Certificate, NetlistError> {
    let m = c.module();
    let in_place = validate_partition(m.vars.len(), rev, zero)?;
    let w = rev.width as u32;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt reversible gate netlist certificate: {name}\n\
         claim: NOT/CNOT/Toffoli/Fredkin/SWAP netlist matches R-MIR forward/backward with zero-garbage ancilla restoration"
    ));
    let (x, start_consts) = declare_inputs(&mut s, m.vars.len(), w, zero);
    let r_fwd = encode_bounded(
        &mut s,
        c,
        BoundedOpts {
            target: Target::Main,
            dir: Dir::Forward,
            start_words: &x,
            start_consts: &start_consts,
            mem: None,
            machine: false,
            max_trips: MAX_LOOP_TRIPS,
        },
    )?;
    let no_consts = vec![None; m.vars.len()];
    let r_bwd = encode_bounded(
        &mut s,
        c,
        BoundedOpts {
            target: Target::Main,
            dir: Dir::Backward,
            start_words: &r_fwd.store,
            start_consts: &no_consts,
            mem: None,
            machine: false,
            max_trips: MAX_LOOP_TRIPS,
        },
    )?;

    let mut init = vec!["false".to_string(); rev.total_wires];
    for (v, wires) in rev.var_wires.iter().enumerate() {
        for (b, &wid) in wires.iter().enumerate() {
            init[wid] = s.define("ri", Sort::Bool, &bit_of_word(&x[v], b as u32));
        }
    }
    let fwd_wires = apply_gates(&mut s, &init, &rev.gates)?;
    let rev_gates: Vec<RevGate> = rev.gates.iter().rev().copied().collect();
    let back_wires = apply_gates(&mut s, &fwd_wires, &rev_gates)?;

    let mut claims = vec![r_fwd.ok.clone(), r_bwd.ok.clone()];
    claims.extend(r_fwd.loop_checks);
    claims.extend(r_bwd.loop_checks);
    for v in 0..rev.vars {
        let out_bits: Vec<String> = rev.out_wires[v]
            .iter()
            .map(|&i| fwd_wires[i].clone())
            .collect();
        let out_word = pack_bits(&mut s, &out_bits, w);
        claims.push(eq(&out_word, &low_bits(w, &r_fwd.store[v])));
        let back_bits: Vec<String> = rev.var_wires[v]
            .iter()
            .map(|&i| back_wires[i].clone())
            .collect();
        let back_word = pack_bits(&mut s, &back_bits, w);
        claims.push(eq(&back_word, &low_bits(w, &r_bwd.store[v])));
        claims.push(eq(&back_word, &low_bits(w, &x[v])));
        if !in_place {
            let orig_bits: Vec<String> = rev.var_wires[v]
                .iter()
                .map(|&i| fwd_wires[i].clone())
                .collect();
            let orig_word = pack_bits(&mut s, &orig_bits, w);
            claims.push(eq(&orig_word, &low_bits(w, &x[v])));
            let cleared_bits: Vec<String> = rev.out_wires[v]
                .iter()
                .map(|&i| back_wires[i].clone())
                .collect();
            let cleared_word = pack_bits(&mut s, &cleared_bits, w);
            claims.push(eq(&cleared_word, &lit(w, 0)));
        }
    }
    for &a in &rev.ancilla_wires {
        claims.push(eq(&fwd_wires[a], "false"));
        claims.push(eq(&back_wires[a], "false"));
    }
    let mut inputs = x;
    if inputs.is_empty() {
        inputs.push(s.declare("k0", Sort::Bv(1)));
    }
    let premises = s.clone();
    s.assert_named("rev_netlist_differs", &not(&and(&claims)));
    Ok(Certificate {
        claim: Claim::Netlist,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}

#[doc = "Verify `rev` against `c` in live Z3."]
pub fn verify(
    z3: &Z3,
    c: &Checked,
    rev: &RevNetlist,
    zero: &[usize],
    name: &str,
) -> Result<Outcome, String> {
    match certificate(c, rev, zero, name) {
        Ok(cert) => Ok(cert::prove(z3, &cert)?.outcome.into()),
        Err(NetlistError::Unsupported(why)) => Ok(Outcome::Unsupported(why)),
        Err(e) => Err(e.to_string()),
    }
}
