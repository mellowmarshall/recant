use crate::cert::{Certificate, Claim, two_checks};
use crate::netlist_cert::{
    NetlistError, bit_of_word, declare_inputs, encode_op, low_bits, pack_bits, validate_shape,
};
use crate::rmir::Target;
use crate::rmir_bounded::{BoundedOpts, MAX_LOOP_TRIPS, encode_bounded};
use crate::smtlib::{Script, Sort, and, eq, lit, not};
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_netlist::gates::{Bit, Gate};
use recant_netlist::netlist::Netlist;
use recant_netlist::schedule::{Schedule, output_names, try_structural_chain};
use recant_spice::lal2_chain::{Chain, Kind, polarity};
use std::collections::HashMap;

pub(crate) fn scheduled_certificate(
    c: &Checked,
    net: &Netlist,
    sched: &Schedule,
    zero: &[usize],
    name: &str,
) -> Result<Certificate, NetlistError> {
    let m = c.module();
    validate_shape(m.vars.len(), net, zero)?;
    let n_nodes = net.graph.nodes.len();
    if sched.live.len() != n_nodes || sched.level.len() != n_nodes || sched.last.len() != n_nodes {
        return Err(NetlistError::Malformed(
            "schedule length does not match netlist node count".into(),
        ));
    }
    let ch = try_structural_chain(net, sched).map_err(NetlistError::Unsupported)?;
    let outs = output_names(net, sched, &net.outputs());
    recant_netlist::structural::check_chain(&ch, &outs).map_err(NetlistError::Malformed)?;
    let w = net.width as u32;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt scheduled 2LAL chain certificate: {name}\n\
         claim: every 2LAL stage computes identical forward and reverse Bennett rails and matches R-MIR forward/reverse outputs"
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
    let (sig_map, rail_claims) = encode_chain(&mut s, net, sched, &ch, &x)?;
    let mut claims = vec![r_fwd.ok.clone(), r_bwd.ok.clone()];
    claims.extend(r_fwd.loop_checks);
    claims.extend(r_bwd.loop_checks);
    claims.extend(rail_claims);
    for v in 0..m.vars.len() {
        let sw = chain_start_term(&mut s, net, sched, &net.start[v], &sig_map, &x, w)?;
        let mw = chain_word_term(&mut s, net, sched, &net.mid[v], &sig_map, w)?;
        let ew = chain_word_term(&mut s, net, sched, &net.end[v], &sig_map, w)?;
        let xv = low_bits(w, &x[v]);
        claims.push(eq(&sw, &xv));
        claims.push(eq(&mw, &low_bits(w, &r_fwd.store[v])));
        claims.push(eq(&ew, &low_bits(w, &r_bwd.store[v])));
        claims.push(eq(&ew, &xv));
    }
    for &z in zero {
        let ew = chain_word_term(&mut s, net, sched, &net.end[z], &sig_map, w)?;
        claims.push(eq(&ew, &lit(w, 0)));
    }
    let mut inputs = x;
    if inputs.is_empty() {
        inputs.push(s.declare("k0", Sort::Bv(1)));
    }
    let premises = s.clone();
    s.assert_named("scheduled_netlist_differs", &not(&and(&claims)));
    Ok(Certificate {
        claim: Claim::Netlist,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}

fn encode_chain(
    s: &mut Script,
    net: &Netlist,
    sched: &Schedule,
    ch: &Chain,
    x: &[String],
) -> Result<(HashMap<String, String>, Vec<String>), NetlistError> {
    let mut driven_of: HashMap<String, String> = HashMap::new();
    let mut end_copies: Vec<(String, String)> = Vec::new();
    for (n, node) in net.graph.nodes.iter().enumerate() {
        if !sched.live[n] {
            continue;
        }
        let own = recant_netlist::schedule::name(net, sched, n, sched.level[n]);
        if let Gate::Input { var, bit } = node.gate {
            if var >= x.len() || bit >= net.width {
                return Err(NetlistError::Malformed(format!(
                    "input gate ({var}, {bit}) out of bounds"
                )));
            }
            let def = s.define("cd", Sort::Bool, &bit_of_word(&x[var], bit as u32));
            driven_of.insert(own.clone(), def);
        }
        for (lvl, is_end) in sched.instances(n) {
            if is_end {
                let cname = recant_netlist::schedule::name(net, sched, n, lvl);
                end_copies.push((cname, own.clone()));
            }
        }
    }
    let mut order: Vec<usize> = (0..ch.signals.len()).collect();
    order.sort_by_key(|&i| ch.signals[i].level);
    let mut sig_val: HashMap<String, String> = HashMap::new();
    for &idx in &order {
        let sig = &ch.signals[idx];
        match &sig.kind {
            Kind::Driven => {
                if let Some(v) = driven_of.get(&sig.name) {
                    sig_val.insert(sig.name.clone(), v.clone());
                }
            }
            Kind::Stage { op, fwd, .. } => {
                let args = resolve_sigs(fwd, &sig_val)?;
                let term = encode_op(*op, &args)?;
                let def = s.define("cs", Sort::Bool, &term);
                sig_val.insert(sig.name.clone(), def);
            }
            Kind::Link { .. } => {
                return Err(NetlistError::Unsupported(
                    "Kind::Link is outside structural 2LAL validation".into(),
                ));
            }
        }
    }
    for (cname, src) in end_copies {
        let val = sig_val
            .get(&src)
            .cloned()
            .ok_or_else(|| NetlistError::Malformed(format!("missing end-copy source `{src}`")))?;
        sig_val.insert(cname, val);
    }
    let mut rail_claims = Vec::new();
    for sig in &ch.signals {
        if let Kind::Stage { op, rev, .. } = &sig.kind {
            let r_args = resolve_sigs(rev, &sig_val)?;
            let r_term = encode_op(*op, &r_args)?;
            let f_term = sig_val
                .get(&sig.name)
                .ok_or_else(|| NetlistError::Malformed(format!("missing stage `{}`", sig.name)))?;
            rail_claims.push(eq(f_term, &r_term));
        }
    }
    Ok((sig_val, rail_claims))
}

fn resolve_sigs(
    names: &[String],
    map: &HashMap<String, String>,
) -> Result<Vec<String>, NetlistError> {
    names
        .iter()
        .map(|raw| {
            let (base, inv) = polarity(raw);
            let t = map
                .get(base)
                .ok_or_else(|| NetlistError::Malformed(format!("missing chain signal `{base}`")))?;
            Ok(if inv { not(t) } else { t.clone() })
        })
        .collect()
}

fn chain_start_term(
    s: &mut Script,
    net: &Netlist,
    sched: &Schedule,
    word: &[Bit],
    sig_map: &HashMap<String, String>,
    x: &[String],
    width: u32,
) -> Result<String, NetlistError> {
    let mut bits = Vec::with_capacity(word.len());
    for &b in word {
        let term =
            match b {
                Bit::Const(true) => "true".to_string(),
                Bit::Const(false) => "false".to_string(),
                Bit::Node { id, inv } => {
                    let node = net.graph.nodes.get(id).ok_or_else(|| {
                        NetlistError::Malformed(format!("dangling start node {id}"))
                    })?;
                    let lvl = *sched
                        .level
                        .get(id)
                        .ok_or_else(|| NetlistError::Malformed(format!("dangling level {id}")))?;
                    let base = if sched.live.get(id).copied().unwrap_or(false) {
                        let nm = recant_netlist::schedule::name(net, sched, id, lvl);
                        sig_map.get(&nm).cloned().ok_or_else(|| {
                            NetlistError::Malformed(format!("missing signal `{nm}`"))
                        })?
                    } else if let Gate::Input { var, bit } = node.gate {
                        if var >= x.len() || bit >= net.width {
                            return Err(NetlistError::Malformed(format!(
                                "start input gate ({var}, {bit}) out of bounds"
                            )));
                        }
                        bit_of_word(&x[var], bit as u32)
                    } else {
                        return Err(NetlistError::Malformed(format!(
                            "start node {id} is not live in schedule"
                        )));
                    };
                    if inv { not(&base) } else { base }
                }
            };
        bits.push(term);
    }
    Ok(pack_bits(s, &bits, width))
}

fn chain_word_term(
    s: &mut Script,
    net: &Netlist,
    sched: &Schedule,
    word: &[Bit],
    sig_map: &HashMap<String, String>,
    width: u32,
) -> Result<String, NetlistError> {
    let mut bits = Vec::with_capacity(word.len());
    for &b in word {
        let term = match b {
            Bit::Const(true) => "true".to_string(),
            Bit::Const(false) => "false".to_string(),
            Bit::Node { id, inv } => {
                if id >= net.graph.nodes.len() {
                    return Err(NetlistError::Malformed(format!("dangling node id {id}")));
                }
                let lvl = *sched
                    .level
                    .get(id)
                    .ok_or_else(|| NetlistError::Malformed(format!("dangling level {id}")))?;
                let nm = recant_netlist::schedule::name(net, sched, id, lvl);
                let t = sig_map.get(&nm).ok_or_else(|| {
                    NetlistError::Malformed(format!("output signal `{nm}` missing from chain"))
                })?;
                if inv { not(t) } else { t.clone() }
            }
        };
        bits.push(term);
    }
    Ok(pack_bits(s, &bits, width))
}
