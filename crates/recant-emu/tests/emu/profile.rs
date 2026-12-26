//! Integration tests for `recant_emu::profile`: zero-drift parity, opcode
//! histograms, bounded top-K hotspots, memory/stack high-water marks,
//! forward-vs-reverse symmetry checks, and strict RFC 8259 JSON rendering.

use recant_emu::asm::assemble;
use recant_emu::machine::{Dir, Machine, PEAK, Res, Trap};
use recant_emu::profile::{
    OpcodeClass, ProcSpan, ProfileConfig, proc_spans_from_labels, profile_program,
    profile_program_round_trip, profile_round_trip, profile_run,
};
use recant_emu::step::{run, run_code_quiet, step};

fn ref_run(limit: u64, mut m: Machine) -> (Res, u64) {
    for i in 0..limit {
        if let Err(t) = step(&mut m) {
            return (Res::Stop(t, m), i + 1);
        }
    }
    (Res::Run(m), limit)
}

pub(super) struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    pub(super) fn parse_strict(input: &'a str) -> Result<(), String> {
        let mut p = JsonParser {
            bytes: input.as_bytes(),
            pos: 0,
        };
        p.skip_ws();
        p.value()?;
        p.skip_ws();
        if p.pos != p.bytes.len() {
            return Err(format!("trailing bytes at {}", p.pos));
        }
        Ok(())
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn expect(&mut self, want: u8) -> Result<(), String> {
        match self.peek() {
            Some(b) if b == want => {
                self.pos += 1;
                Ok(())
            }
            got => Err(format!(
                "expected {:?} at {}, got {:?}",
                want as char, self.pos, got
            )),
        }
    }

    fn value(&mut self) -> Result<(), String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string(),
            Some(b't') => self.literal(b"true"),
            Some(b'f') => self.literal(b"false"),
            Some(b'n') => self.literal(b"null"),
            Some(b'-' | b'0'..=b'9') => self.number(),
            other => Err(format!("unexpected byte {:?} at {}", other, self.pos)),
        }
    }

    fn literal(&mut self, lit: &[u8]) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(format!("invalid literal at {}", self.pos))
        }
    }

    fn string(&mut self) -> Result<(), String> {
        self.expect(b'"')?;
        while let Some(b) = self.peek() {
            self.pos += 1;
            match b {
                b'"' => return Ok(()),
                b'\\' => {
                    let esc = self
                        .peek()
                        .ok_or_else(|| "unterminated escape".to_string())?;
                    self.pos += 1;
                    match esc {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                        b'u' => {
                            for _ in 0..4 {
                                let h =
                                    self.peek().ok_or_else(|| "short \\u escape".to_string())?;
                                if !h.is_ascii_hexdigit() {
                                    return Err(format!("bad hex digit at {}", self.pos));
                                }
                                self.pos += 1;
                            }
                        }
                        _ => return Err(format!("bad escape byte {esc} at {}", self.pos)),
                    }
                }
                c if c < 0x20 => return Err(format!("unescaped control char {c} at {}", self.pos)),
                _ => {}
            }
        }
        Err("unterminated string".to_string())
    }

    fn number(&mut self) -> Result<(), String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("invalid number at {start}")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("missing fraction digits at {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("missing exponent digits at {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid utf8 in number".to_string())?;
        let parsed: f64 = slice
            .parse()
            .map_err(|_| format!("unparseable float `{slice}`"))?;
        if !parsed.is_finite() {
            return Err(format!("non-finite float `{slice}`"));
        }
        Ok(())
    }

    fn array(&mut self) -> Result<(), String> {
        self.expect(b'[')?;
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(());
        }
        loop {
            self.value()?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err(format!("expected ',' or ']' at {}", self.pos)),
            }
        }
    }

    fn object(&mut self) -> Result<(), String> {
        self.expect(b'{')?;
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(());
        }
        loop {
            self.skip_ws();
            self.string()?;
            self.skip_ws();
            self.expect(b':')?;
            self.value()?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err(format!("expected ',' or '}}' at {}", self.pos)),
            }
        }
    }
}

#[test]
fn profile_zero_drift_opcode_histogram_and_symmetry() {
    let src = "\
.mem 16
.data 1, 0x11112222, 0x33334444
.reg r1, 5
.reg r2, 7
.reg r3, 0
.reg r4, 4
.reg r5, 0
.reg r6, 1
.reg r7, 2
        ADDI   r30, 8
loop_c: CBNZ   r5, loop_b
        ADDI   r31, sub_entry - main_c0
main_c0: SWAPBR r31
        ADDI   r31, sub_exit - main_c0
        ADDI   r4, -1
        ADDI   r5, 1
loop_b: BNZ    r4, loop_c
        ADDI   r30, -8
        HALT
sub_entry: SWAPBR r31
        ADDI   r30, 1
        EXCH   r31, [r30]
        ADD    r1, r2
        XOR    r3, r1
        ROTL   r3, 5
        SWAP   r1, r2
        EXCH   r1, [r6]
        MXOR   r3, [r7]
        PARK   r7
        SUB    r2, r1
        WAKE   r7
        EXCH   r31, [r30]
        ADDI   r30, -1
        ADDI   r31, sub_exit - sub_entry
        NEG    r31
sub_exit: SWAPBR r31
";
    let prog = assemble(src).expect("assembles");
    let cfg = ProfileConfig::default()
        .with_step_limit(10_000)
        .with_top_k_pcs(8)
        .with_top_k_procs(4)
        .with_stack_base(8);

    let (ref_res, ref_steps) = ref_run(10_000, prog.machine.clone());
    let (prof_run, prof_work) = recant_meter::measure(|| profile_program(&prog, &cfg));
    let (quiet_res, quiet_work) = recant_meter::measure(|| {
        run_code_quiet(10_000, Res::Run(prog.machine.clone()), prog.code())
    });
    let run_res = run(10_000, Res::Run(prog.machine.clone()));

    assert_eq!(prof_run.result, ref_res);
    assert_eq!(prof_run.result, quiet_res);
    assert_eq!(prof_run.result, run_res);
    assert_eq!(prof_work.get(recant_meter::Unit::Emu), ref_steps);
    assert_eq!(quiet_work.get(recant_meter::Unit::Emu), ref_steps);
    assert_eq!(prof_run.report.attempted_steps, ref_steps);
    assert_eq!(prof_run.report.total_steps + 1, ref_steps);
    assert_eq!(prof_run.report.stop_trap, Some(Trap::THalt));

    let hist = &prof_run.report.histogram;
    assert_eq!(hist.total(), prof_run.report.total_steps);
    assert!(hist.get(OpcodeClass::Arith) > 0);
    assert!(hist.get(OpcodeClass::BitwiseXor) > 0);
    assert!(hist.get(OpcodeClass::Swap) == 4);
    assert!(hist.get(OpcodeClass::BranchControl) > 0);
    assert_eq!(hist.get(OpcodeClass::Memory), 16);
    assert_eq!(hist.get(OpcodeClass::CallUncall), 16);
    assert_eq!(hist.get(OpcodeClass::ParkWake), 8);
    assert_eq!(hist.get(OpcodeClass::Burn), 0);
    assert_eq!(hist.get(OpcodeClass::Io), 0);
    assert_eq!(hist.get(OpcodeClass::Other), 0);

    assert_eq!(prof_run.report.memory.exch_count, 12);
    assert_eq!(prof_run.report.memory.mxor_count, 4);
    assert_eq!(prof_run.report.memory.total_accesses, 16);
    assert_eq!(prof_run.report.memory.touched_words, 3);
    assert_eq!(prof_run.report.memory.written_words, 2);
    assert_eq!(prof_run.report.memory.max_address_accessed, Some(9));
    assert_eq!(prof_run.report.memory.stack_high_water, 9);
    assert_eq!(prof_run.report.memory.stack_depth_high_water, 1);
    assert_eq!(prof_run.report.peak_parked, 1);
    assert_eq!(prof_run.report.final_parked, 0);
    assert_eq!(prof_run.report.hot_pcs.len(), 8);
    assert!(prof_run.report.hot_pcs_truncated);
    assert_eq!(prof_run.report.hot_procs.len(), 2);
    assert_eq!(prof_run.report.hot_procs[0].name, "sub");
    assert_eq!(prof_run.report.hot_procs[1].name, "main");

    let sym = profile_program_round_trip(&prog, &cfg);
    assert!(sym.symmetric, "mismatches: {:?}", sym.mismatches);
    assert!(sym.steps_symmetric);
    assert!(sym.histogram_symmetric);
    assert!(sym.hot_pcs_symmetric);
    assert!(sym.regs_restored);
    assert!(sym.mem_restored);
    assert!(sym.park_restored);
    assert!(sym.pc_br_restored);
    assert!(sym.mismatches.is_empty());

    let report_json = prof_run.report.to_json();
    let sym_json = sym.to_json();
    JsonParser::parse_strict(&report_json).expect("valid RFC 8259 profile JSON");
    JsonParser::parse_strict(&sym_json).expect("valid RFC 8259 symmetry JSON");
    assert!(!report_json.contains("NaN") && !report_json.contains("inf"));
    assert!(!sym_json.contains("NaN") && !sym_json.contains("inf"));
    assert!(
        prof_run
            .report
            .to_markdown()
            .contains("## Opcode-Class Histogram")
    );
    assert!(sym.to_markdown().contains("(PASS)"));
}

#[test]
fn profile_detects_horizon_asymmetry_and_io_burn_classes() {
    let src = "\
.input 42
.reg r2, 9
        IN_EXCH r1
        OUT_COMMIT r1
        BURN r2
        HALT
";
    let prog = assemble(src).expect("assembles");
    let cfg = ProfileConfig::default().with_step_limit(100);
    let run_out = profile_program(&prog, &cfg);
    assert_eq!(run_out.report.total_steps, 3);
    assert_eq!(run_out.report.histogram.get(OpcodeClass::Io), 2);
    assert_eq!(run_out.report.histogram.get(OpcodeClass::Burn), 1);

    let sym = profile_program_round_trip(&prog, &cfg);
    assert!(!sym.symmetric);
    assert!(!sym.steps_symmetric);
    assert!(!sym.histogram_symmetric);
    assert!(!sym.regs_restored);
    assert_eq!(sym.backward.stop_trap, Some(Trap::THorizon));
    assert!(sym.mismatches.iter().any(|m| m.kind == "backward_stop"));
    assert!(sym.mismatches.iter().any(|m| m.kind == "step_count"));
    JsonParser::parse_strict(&sym.to_json()).expect("valid asymmetry JSON");
    assert!(sym.to_markdown().contains("(FAIL)"));
}

#[test]
fn profile_bounded_top_k_tie_breaking_escaping_and_slow_path_parity() {
    let src = "\
.regs 8
.mem 8
.reg r1, 3
.reg r2, 5
        ADD r1, r2
        XOR r2, r1
        SUB r1, r2
        XORI r3, 7
        SWAP r1, r3
        HALT
";
    let prog = assemble(src).expect("assembles");
    let mut cfg = ProfileConfig::default()
        .with_step_limit(100)
        .with_top_k_pcs(3)
        .with_top_k_procs(1);
    cfg.proc_spans = vec![ProcSpan::new("proc\"\\esc\n\t\x07", 0, 6)];

    let (ref_res, ref_steps) = ref_run(100, prog.machine.clone());
    let prof = profile_run(prog.machine.clone(), None, &cfg);
    assert_eq!(prof.result, ref_res);
    assert_eq!(prof.report.attempted_steps, ref_steps);
    assert_eq!(prof.report.hot_pcs.len(), 3);
    assert!(prof.report.hot_pcs_truncated);
    assert_eq!(prof.report.hot_pcs[0].pc, 0);
    assert_eq!(prof.report.hot_pcs[1].pc, 1);
    assert_eq!(prof.report.hot_pcs[2].pc, 2);

    let json = prof.report.to_json();
    JsonParser::parse_strict(&json).expect("strict RFC 8259 escaping");
    assert!(json.contains("proc\\\"\\\\esc\\n\\t\\u0007"));

    let empty = profile_run(
        prog.machine.clone(),
        None,
        &ProfileConfig::default().with_step_limit(0),
    );
    assert_eq!(empty.report.total_steps, 0);
    assert_eq!(empty.report.attempted_steps, 0);
    assert_eq!(empty.report.stop_trap, None);
    let empty_json = empty.report.to_json();
    JsonParser::parse_strict(&empty_json).expect("zero-step valid JSON");
    assert!(!empty_json.contains("NaN"));

    let mut parked_m = prog.machine.clone();
    parked_m.park[1] = PEAK;
    let sym = profile_round_trip(
        parked_m,
        None,
        &ProfileConfig::default().with_step_limit(100),
    );
    assert!(!sym.symmetric);
    assert_eq!(sym.forward.stop_trap, Some(Trap::TPark));
    assert!(proc_spans_from_labels(&prog.labels, 0).is_empty());

    let mut bwd_m = prog.machine.clone();
    bwd_m.dir = Dir::Backward;
    bwd_m.pc = 0;
    let bwd_only = profile_run(bwd_m, None, &ProfileConfig::default().with_step_limit(10));
    assert_eq!(bwd_only.report.stop_trap, Some(Trap::TPc));
    assert_eq!(bwd_only.report.total_steps, 0);

    let overlap_cfg = ProfileConfig::default()
        .with_step_limit(100)
        .with_top_k_pcs(10)
        .with_proc_spans(vec![
            ProcSpan::new("bad_inverted", 5, 2),
            ProcSpan::new("outer", 0, 6),
            ProcSpan::new("inner", 1, 3),
        ]);
    let overlap_run = profile_run(prog.machine.clone(), None, &overlap_cfg);
    let pc4 = overlap_run
        .report
        .hot_pcs
        .iter()
        .find(|h| h.pc == 4)
        .expect("pc 4 present");
    assert_eq!(pc4.proc_name.as_deref(), Some("outer"));
    assert!(
        overlap_run
            .report
            .hot_procs
            .iter()
            .all(|p| p.name != "bad_inverted")
    );
}
