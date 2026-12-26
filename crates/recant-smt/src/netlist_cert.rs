#![doc = "Z3 `QF_BV` translation-validation certificates for `recant-netlist`: encodes bit-level gate graphs and scheduled 2LAL Bennett chains directly as Boolean/bit-vector constraints and proves forward equivalence, reverse equivalence, and zero-garbage ancilla restoration against source R-MIR."]

use crate::cert::{self, Certificate, Cex, Claim, Outcome as CertOutcome, two_checks};
use crate::netlist_chain;
use crate::rmir::{EncodeError, Target};
use crate::rmir_bounded::{BoundedError, BoundedOpts, MAX_LOOP_TRIPS, encode_bounded};
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, not};
use crate::solver::Z3;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_netlist::gates::{Bit, Gate};
use recant_netlist::netlist::Netlist;
use recant_netlist::schedule::Schedule;
use recant_spice::lal2_chain::Op;
use std::fmt;

#[doc = "Why a `recant-netlist` translation-validation certificate could not be built."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetlistError {
    #[doc = "The netlist or R-MIR uses a construct outside the modeled fragment."]
    Unsupported(String),
    #[doc = "The R-MIR encoder failed."]
    Rmir(EncodeError),
    #[doc = "The netlist structure does not match the R-MIR module."]
    Malformed(String),
}

impl fmt::Display for NetlistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NetlistError::Unsupported(why) => write!(f, "unsupported: {why}"),
            NetlistError::Rmir(e) => write!(f, "R-MIR: {e}"),
            NetlistError::Malformed(why) => write!(f, "malformed netlist: {why}"),
        }
    }
}

impl std::error::Error for NetlistError {}

impl From<BoundedError> for NetlistError {
    fn from(e: BoundedError) -> Self {
        match e {
            BoundedError::Encode(err) => NetlistError::Rmir(err),
            BoundedError::Unsupported(why) => NetlistError::Unsupported(why),
        }
    }
}

#[doc = "Verification verdict for a `recant-netlist` translation-validation query."]
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    #[doc = "Proved equivalent across all inputs by Z3."]
    Proved,
    #[doc = "Refuted by Z3 with a concrete counterexample."]
    Refuted(Cex),
    #[doc = "Premises were unsatisfiable (vacuous)."]
    Vacuous,
    #[doc = "Z3 did not decide the query within its resource limit."]
    Unknown(String),
    #[doc = "Sound refusal: netlist or R-MIR contains constructs outside the modeled fragment."]
    Unsupported(String),
}

impl From<CertOutcome> for Outcome {
    fn from(o: CertOutcome) -> Self {
        match o {
            CertOutcome::Proved => Outcome::Proved,
            CertOutcome::Refuted(c) => Outcome::Refuted(c),
            CertOutcome::Vacuous => Outcome::Vacuous,
            CertOutcome::Unknown(s) => Outcome::Unknown(s),
        }
    }
}

#[doc = "Build a `QF_BV` certificate proving `net` (forward half, reverse half, and zero-garbage ancilla restoration) matches `c` at `net.width` bits."]
pub fn certificate(
    c: &Checked,
    net: &Netlist,
    zero: &[usize],
    name: &str,
) -> Result<Certificate, NetlistError> {
    let m = c.module();
    validate_shape(m.vars.len(), net, zero)?;
    let w = net.width as u32;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt netlist translation-validation certificate: {name}\n\
         claim: netlist forward half matches R-MIR forward, reverse half restores inputs and R-MIR inverse, and all ancillas restore to zero"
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
    let node_terms = encode_graph(&mut s, net, &x)?;
    let mut claims = vec![r_fwd.ok.clone(), r_bwd.ok.clone()];
    claims.extend(r_fwd.loop_checks);
    claims.extend(r_bwd.loop_checks);
    for v in 0..m.vars.len() {
        let sw = word_term(&mut s, &net.start[v], &node_terms, w)?;
        let mw = word_term(&mut s, &net.mid[v], &node_terms, w)?;
        let ew = word_term(&mut s, &net.end[v], &node_terms, w)?;
        let xv = low_bits(w, &x[v]);
        let fv = low_bits(w, &r_fwd.store[v]);
        let bv = low_bits(w, &r_bwd.store[v]);
        claims.push(eq(&sw, &xv));
        claims.push(eq(&mw, &fv));
        claims.push(eq(&ew, &bv));
        claims.push(eq(&ew, &xv));
    }
    for &z in zero {
        let ew = word_term(&mut s, &net.end[z], &node_terms, w)?;
        claims.push(eq(&ew, &lit(w, 0)));
    }
    let mut inputs = x;
    if inputs.is_empty() {
        inputs.push(s.declare("k0", Sort::Bv(1)));
    }
    let premises = s.clone();
    s.assert_named("netlist_differs", &not(&and(&claims)));
    Ok(Certificate {
        claim: Claim::Netlist,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}

#[doc = "Build a `QF_BV` certificate validating the scheduled 2LAL Bennett chain (`fwd` and `rev` rails) of `net` against `c`."]
pub fn scheduled_certificate(
    c: &Checked,
    net: &Netlist,
    sched: &Schedule,
    zero: &[usize],
    name: &str,
) -> Result<Certificate, NetlistError> {
    netlist_chain::scheduled_certificate(c, net, sched, zero, name)
}

#[doc = "Verify `net` against `c` in live Z3, soundly returning `Outcome::Unsupported` outside the modeled fragment."]
pub fn verify(
    z3: &Z3,
    c: &Checked,
    net: &Netlist,
    zero: &[usize],
    name: &str,
) -> Result<Outcome, String> {
    match certificate(c, net, zero, name) {
        Ok(cert) => Ok(cert::prove(z3, &cert)?.outcome.into()),
        Err(NetlistError::Unsupported(why)) => Ok(Outcome::Unsupported(why)),
        Err(e) => Err(e.to_string()),
    }
}

#[doc = "Verify the scheduled 2LAL chain of `net` against `c` in live Z3."]
pub fn verify_scheduled(
    z3: &Z3,
    c: &Checked,
    net: &Netlist,
    sched: &Schedule,
    zero: &[usize],
    name: &str,
) -> Result<Outcome, String> {
    match scheduled_certificate(c, net, sched, zero, name) {
        Ok(cert) => Ok(cert::prove(z3, &cert)?.outcome.into()),
        Err(NetlistError::Unsupported(why)) => Ok(Outcome::Unsupported(why)),
        Err(e) => Err(e.to_string()),
    }
}

pub(crate) fn validate_shape(
    nvars: usize,
    net: &Netlist,
    zero: &[usize],
) -> Result<(), NetlistError> {
    if net.width == 0 || net.width > 32 {
        return Err(NetlistError::Malformed(format!(
            "width {} out of range 1..=32",
            net.width
        )));
    }
    if net.vars.len() != nvars
        || net.start.len() != nvars
        || net.mid.len() != nvars
        || net.end.len() != nvars
    {
        return Err(NetlistError::Malformed(format!(
            "netlist variable count mismatch against {nvars} R-MIR variables"
        )));
    }
    for &z in zero {
        if z >= nvars {
            return Err(NetlistError::Malformed(format!(
                "zero variable {z} out of range"
            )));
        }
    }
    for word in net.start.iter().chain(&net.mid).chain(&net.end) {
        if word.len() != net.width {
            return Err(NetlistError::Malformed(format!(
                "word width {} does not match netlist width {}",
                word.len(),
                net.width
            )));
        }
    }
    Ok(())
}

pub(crate) fn declare_inputs(
    s: &mut Script,
    nvars: usize,
    width: u32,
    zero: &[usize],
) -> (Vec<String>, Vec<Option<u32>>) {
    let x: Vec<String> = (0..nvars)
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let mut consts = vec![None; nvars];
    for (i, xi) in x.iter().enumerate() {
        if zero.contains(&i) {
            s.assert_named(&format!("zero_ancilla_{i}"), &eq(xi, &lit(32, 0)));
            consts[i] = Some(0);
        } else if width < 32 {
            let hi = extract(31, width, xi);
            s.assert_named(&format!("narrow_in_{i}"), &eq(&hi, &lit(32 - width, 0)));
        }
    }
    (x, consts)
}

pub(crate) fn low_bits(width: u32, word: &str) -> String {
    if width == 32 {
        word.to_string()
    } else {
        extract(width - 1, 0, word)
    }
}

pub(crate) fn bit_of_word(word: &str, bit: u32) -> String {
    eq(&extract(bit, bit, word), &lit(1, 1))
}

pub(crate) fn encode_op(op: Op, ins: &[String]) -> Result<String, NetlistError> {
    match (op, ins) {
        (Op::Buf, [a]) => Ok(a.clone()),
        (Op::And, [a, b]) => Ok(app("and", &[a, b])),
        (Op::Xor, [a, b]) => Ok(app("xor", &[a, b])),
        (Op::Mux, [s, x, y]) => Ok(ite(s, x, y)),
        (Op::Select(_), _) => Err(NetlistError::Unsupported(
            "Op::Select is outside the structural netlist fragment".into(),
        )),
        _ => Err(NetlistError::Malformed(format!(
            "gate {op:?} arity mismatch: got {} inputs",
            ins.len()
        ))),
    }
}

pub(crate) fn pack_bits(s: &mut Script, bits: &[String], width: u32) -> String {
    let mut bv_bits: Vec<String> = bits
        .iter()
        .rev()
        .map(|b| ite(b, &lit(1, 1), &lit(1, 0)))
        .collect();
    if bv_bits.len() == 1 {
        return s.define(
            "nw",
            Sort::Bv(1),
            &bv_bits.pop().unwrap_or_else(|| lit(1, 0)),
        );
    }
    let refs: Vec<&str> = bv_bits.iter().map(String::as_str).collect();
    s.define("nw", Sort::Bv(width), &app("concat", &refs))
}

fn eval_bit(b: Bit, nodes: &[String]) -> Result<String, NetlistError> {
    match b {
        Bit::Const(true) => Ok("true".to_string()),
        Bit::Const(false) => Ok("false".to_string()),
        Bit::Node { id, inv } => {
            let t = nodes
                .get(id)
                .ok_or_else(|| NetlistError::Malformed(format!("dangling node id {id}")))?;
            Ok(if inv { not(t) } else { t.clone() })
        }
    }
}

pub(crate) fn encode_graph(
    s: &mut Script,
    net: &Netlist,
    x: &[String],
) -> Result<Vec<String>, NetlistError> {
    let mut nodes = Vec::with_capacity(net.graph.nodes.len());
    for (id, node) in net.graph.nodes.iter().enumerate() {
        let term = match &node.gate {
            Gate::Input { var, bit } => {
                if *var >= x.len() || *bit >= net.width {
                    return Err(NetlistError::Malformed(format!(
                        "input gate ({var}, {bit}) out of bounds"
                    )));
                }
                bit_of_word(&x[*var], *bit as u32)
            }
            Gate::Op { op, ins } => {
                let mut args = Vec::with_capacity(ins.len());
                for &b in ins {
                    if let Bit::Node { id: src, .. } = b
                        && src >= id
                    {
                        return Err(NetlistError::Malformed(format!(
                            "cyclic gate reference {src} in node {id}"
                        )));
                    }
                    args.push(eval_bit(b, &nodes)?);
                }
                encode_op(*op, &args)?
            }
        };
        let def = s.define("nb", Sort::Bool, &term);
        nodes.push(def);
    }
    Ok(nodes)
}

pub(crate) fn word_term(
    s: &mut Script,
    word: &[Bit],
    nodes: &[String],
    width: u32,
) -> Result<String, NetlistError> {
    let bits = word
        .iter()
        .map(|&b| eval_bit(b, nodes))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(pack_bits(s, &bits, width))
}
