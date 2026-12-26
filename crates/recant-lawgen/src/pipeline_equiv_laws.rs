//! Executable Bend templates for a disjoint SWAP / EXCH bundle and an
//! idle context (#2538). Write the two strings as LAWS.bend and PROOF.bend
//! beside a copy of spec/isa/isa.bend.
//!
//! These laws describe drained boundaries. They quantify over operand
//! values and streams for a concrete Invariant 9 instruction pair. The
//! independent sequential side fetches and decodes the encoded program.
//! The bundled side samples both lanes before any write, then checks the
//! carried instruction words clear in WB. A sticky residue survives DIR
//! reversal. Parking covers an arbitrary ISA machine, including its flags.

use crate::Generated;

/// A legal three-register assignment for SWAP a,b and EXCH c,[r0].
/// The single memory port exchanges word zero. All live values are symbolic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipelineCase {
    /// Swap destinations followed by the register exchanged with memory.
    pub registers: [u8; 3],
    /// Positive number of idle clocks between release and restart.
    pub idle_cycles: u8,
}

impl Default for PipelineCase {
    fn default() -> Self {
        Self {
            registers: [1, 2, 3],
            idle_cycles: 12,
        }
    }
}

/// Emit the three laws and proofs. Reject register truncation, writes to
/// r0, aliases within a lane, and either direction of cross-lane overlap.
pub fn generate_pipeline_equiv_laws(case: PipelineCase) -> Result<Generated, String> {
    let [a, b, c] = case.registers;
    if !case.registers.into_iter().all(|r| (1..=31).contains(&r)) || a == b || a == c || b == c {
        return Err("expected three distinct destinations in r1..r31".into());
    }
    if case.idle_cycles == 0 {
        return Err("expected a positive idle interval".into());
    }
    let laws = TEMPLATE
        .replace("$a", &a.to_string())
        .replace("$b", &b.to_string())
        .replace("$c", &c.to_string())
        .replace("$ticks", &case.idle_cycles.to_string());
    Ok(Generated {
        laws,
        proofs: PROOFS.into(),
        count: 3,
    })
}

const TEMPLATE: &str = r#"import Base
import ./isa.bend as I

def program() -> I.WList:
  I.WCons{I.encode(I.ISwap{I.r($a), I.r($b)}),
  I.WCons{I.encode(I.IExch{I.r($c), I.r(0)}),
  I.WCons{I.encode(I.IHalt{}), I.WNil0{}}}}

def initial(+x: Word(32n), +y: Word(32n), +z: Word(32n), +d: Word(32n), +tail: I.WList, +inp: I.WList, +out: I.WList) -> I.Mach:
  I.Mach{I.lit(0), I.lit(0), False{}, I.set(I.set(I.set(I.zeros(32n), $an, x), $bn, y), $cn, z), I.zeros(32n), I.WCons{d, tail}, program(), inp, out}

type Pipe is Data:
  Drained{res: I.Res, residue: Bool}

type Slot is Data:
  Bundle{x: Word(32n), y: Word(32n), z: Word(32n), d: Word(32n), left: Word(32n), right: Word(32n)}

def issue(+m: I.Mach, +pc: Word(32n)) -> Slot:
  Bundle{I.reg(m, I.r($a)), I.reg(m, I.r($b)), I.reg(m, I.r($c)), I.mget(m, 0n),
    I.progword(m, pc), I.progword(m, Word.add(32n, pc, I.lit(1)))}

def uncleared(+bits: Word(32n), +op: I.Instr) -> Bool:
  I.nonzero(32n, Word.xor(32n, bits, I.encode(op)))

def retire(+m: I.Mach, slot: Slot, +pc: Word(32n), +residue: Bool) -> Pipe:
  match slot:
    case Bundle{x, y, z, d, left, right}:
      Drained{I.Run{I.setpc(I.setmem(I.setreg(I.setreg(I.setreg(m, I.r($a), y), I.r($b), x), I.r($c), d), 0n, z), pc)},
        Bool.or(residue, Bool.or(uncleared(left, I.ISwap{I.r($a), I.r($b)}), uncleared(right, I.IExch{I.r($c), I.r(0)})))}

def forward(+m: I.Mach) -> Pipe:
  retire(m, issue(m, I.pcof(m)), Word.add(32n, I.pcof(m), I.lit(2)), False{})

def flip(m: I.Mach) -> I.Mach:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      I.Mach{pc, br, Bool.not(dir), regs, pk, mem, prog, inp, out}

def undo(+m: I.Mach, +pc: Word(32n), residue: Bool) -> Pipe:
  retire(flip(m), issue(m, pc), pc, residue)

def backward(+p: Pipe) -> Pipe:
  match p:
    case Drained{res, residue}:
      match res:
        case I.Run{m}:
          undo(flip(m), Word.sub(32n, I.pcof(m), I.lit(2)), residue)
        case I.Stop{why, m}:
          Drained{I.Stop{why, m}, residue}

type Saved is Data:
  Saved{pc: Word(32n), br: Word(32n), dir: Bool, regs: I.WList, pk: I.WList, mem: I.WList, prog: I.WList, inp: I.WList, out: I.WList}

def park(m: I.Mach) -> Saved:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Saved{pc, br, dir, regs, pk, mem, prog, inp, out}

def idle(n: Nat, s: Saved) -> Saved:
  match n:
    case 0n:
      s
    case 1n+k:
      idle(k, s)

def restart(s: Saved) -> I.Mach:
  match s:
    case Saved{pc, br, dir, regs, pk, mem, prog, inp, out}:
      I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}

law single_issue_step_equiv_dual_issue:
  for +x: Word(32n)
  for +y: Word(32n)
  for +z: Word(32n)
  for +d: Word(32n)
  for +tail: I.WList
  for +inp: I.WList
  for +out: I.WList
  {forward(initial(x, y, z, d, tail, inp, out)) == Drained{I.run(2n, I.Run{initial(x, y, z, d, tail, inp, out)}), False{}} : Pipe}

law stop_park_state_invariance:
  for +m: I.Mach
  {restart(idle($ticksn, park(m))) == m : I.Mach}

law dual_issue_involution:
  for +x: Word(32n)
  for +y: Word(32n)
  for +z: Word(32n)
  for +d: Word(32n)
  for +tail: I.WList
  for +inp: I.WList
  for +out: I.WList
  {backward(forward(initial(x, y, z, d, tail, inp, out))) == Drained{I.Run{initial(x, y, z, d, tail, inp, out)}, False{}} : Pipe}
"#;

const PROOFS: &str = r#"import Base
import ./isa.bend as I
import ./LAWS.bend as Laws

def Laws.single_issue_step_equiv_dual_issue(x, y, z, d, tail, inp, out):
  {==}

def Laws.stop_park_state_invariance(m):
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def Laws.dual_issue_involution(x, y, z, d, tail, inp, out):
  {==}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn balanced(text: &str) {
        let mut stack = Vec::new();
        for c in text.chars() {
            match c {
                '(' => stack.push(')'),
                '{' => stack.push('}'),
                ')' | '}' => assert_eq!(stack.pop(), Some(c)),
                _ => {}
            }
        }
        assert!(stack.is_empty());
        assert!(!text.contains(['$', '?', '\r', '\t']));
        assert!(text.ends_with('\n'));
        assert!(text.lines().all(|s| s.trim_end() == s));
    }

    #[test]
    fn deterministic_laws_have_matching_proofs_and_binders() {
        let g = generate_pipeline_equiv_laws(PipelineCase::default()).unwrap();
        assert_eq!(
            g,
            generate_pipeline_equiv_laws(PipelineCase::default()).unwrap()
        );
        assert_eq!(g.count, 3);
        for text in [&g.laws, &g.proofs] {
            balanced(text);
            assert!(text.starts_with("import Base\nimport ./isa.bend as I\n"));
        }
        assert!(g.proofs.contains("import ./LAWS.bend as Laws\n"));
        assert_eq!(g.proofs.matches("{==}").count(), g.count);
        let mut names = Vec::new();
        for law in g.laws.split("\nlaw ").skip(1) {
            let mut lines = law.lines();
            let name = lines.next().unwrap().strip_suffix(':').unwrap();
            names.push(name);
            let mut args = Vec::new();
            for line in lines.by_ref() {
                if let Some(arg) = line.strip_prefix("  for +") {
                    args.push(arg.split_once(':').unwrap().0);
                } else {
                    assert!(
                        line.starts_with("  {") && line.contains(" == ") && line.ends_with('}')
                    );
                    break;
                }
            }
            let proof = format!("def Laws.{name}({}):", args.join(", "));
            assert_eq!(g.proofs.matches(&proof).count(), 1);
        }
        assert_eq!(
            names,
            [
                "single_issue_step_equiv_dual_issue",
                "stop_park_state_invariance",
                "dual_issue_involution",
            ]
        );
    }

    #[test]
    fn operand_assignment_changes_fetch_snapshot_and_writeback() {
        let case = PipelineCase {
            registers: [31, 6, 19],
            idle_cycles: 120,
        };
        let g = generate_pipeline_equiv_laws(case).unwrap();
        for term in [
            "I.encode(I.ISwap{I.r(31), I.r(6)})",
            "I.encode(I.IExch{I.r(19), I.r(0)})",
            "I.zeros(32n), 31n, x), 6n, y), 19n, z)",
            "Bundle{I.reg(m, I.r(31)), I.reg(m, I.r(6)), I.reg(m, I.r(19)), I.mget(m, 0n)",
            "I.setreg(m, I.r(31), y), I.r(6), x), I.r(19), d), 0n, z)",
            "I.run(2n, I.Run{initial(",
            "Bool.or(residue, Bool.or(uncleared(left,",
            "Word.sub(32n, I.pcof(m), I.lit(2))",
            "backward(forward(initial(",
            "restart(idle(120n, park(m)))",
            "I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}",
        ] {
            assert!(g.laws.contains(term), "{term}");
        }
        let short = generate_pipeline_equiv_laws(PipelineCase {
            idle_cycles: 1,
            ..case
        })
        .unwrap();
        assert_eq!(short.laws, g.laws.replace("idle(120n", "idle(1n"));
        assert_eq!(short.proofs, g.proofs);
        let swapped = generate_pipeline_equiv_laws(PipelineCase {
            registers: [6, 31, 19],
            ..case
        })
        .unwrap();
        assert_ne!(swapped.laws, g.laws);
        assert!(swapped.laws.contains("I.ISwap{I.r(6), I.r(31)}"));
    }

    #[test]
    fn refuses_aliases_zero_and_out_of_range_destinations() {
        for registers in [
            [1, 1, 2],
            [1, 2, 1],
            [1, 2, 2],
            [0, 2, 3],
            [1, 0, 3],
            [1, 2, 0],
            [32, 1, 2],
            [1, 2, 255],
        ] {
            let case = PipelineCase {
                registers,
                ..PipelineCase::default()
            };
            assert!(generate_pipeline_equiv_laws(case).is_err(), "{case:?}");
        }
        let case = PipelineCase {
            idle_cycles: 0,
            ..PipelineCase::default()
        };
        assert!(generate_pipeline_equiv_laws(case).is_err());
    }
}
