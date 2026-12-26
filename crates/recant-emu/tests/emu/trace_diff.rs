//! Integration tests for `recant_emu::trace_diff`: step-exact lockstep diffing,
//! endpoint architectural equivalence with reverse round-trip verification,
//! fast-VM vs reference parity, and strict RFC 8259 JSON / Markdown rendering.

use recant_emu::asm::assemble;
use recant_emu::machine::{Res, Trap};
use recant_emu::trace_diff::{
    DiffField, TRACE_DIFF_SCHEMA_VERSION, TraceDiffConfig, TraceDiffMode, diff_endpoints_programs,
    diff_fast_vs_reference, diff_lockstep_programs,
};

const LOOP_CALL_MEM_SRC: &str = "\
.mem 16
.data 1, 0x11112222, 0x33334444
.reg r1, 5
.reg r2, 7
.reg r3, 0
.reg r4, 6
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

fn assert_strict_json(input: &str) {
    struct P<'a> {
        b: &'a [u8],
        i: usize,
    }
    impl<'a> P<'a> {
        fn ws(&mut self) {
            while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.i += 1;
            }
        }
        fn lit(&mut self, s: &[u8]) -> Result<(), String> {
            if self.b[self.i..].starts_with(s) {
                self.i += s.len();
                Ok(())
            } else {
                Err(format!("bad literal at {}", self.i))
            }
        }
        fn str_val(&mut self) -> Result<(), String> {
            self.i += 1;
            while let Some(&c) = self.b.get(self.i) {
                self.i += 1;
                if c == b'"' {
                    return Ok(());
                }
                if c == b'\\' {
                    let e = self.b.get(self.i).copied().ok_or("eof")?;
                    self.i += 1;
                    if e == b'u' {
                        for _ in 0..4 {
                            if !self.b.get(self.i).is_some_and(u8::is_ascii_hexdigit) {
                                return Err("bad hex".to_string());
                            }
                            self.i += 1;
                        }
                    } else if !matches!(e, b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') {
                        return Err("bad escape".to_string());
                    }
                } else if c < 0x20 {
                    return Err("unescaped ctrl".to_string());
                }
            }
            Err("unterminated string".to_string())
        }
        fn num(&mut self) -> Result<(), String> {
            let start = self.i;
            if self.b.get(self.i) == Some(&b'-') {
                self.i += 1;
            }
            match self.b.get(self.i) {
                Some(b'0') => self.i += 1,
                Some(b'1'..=b'9') => {
                    while matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                        self.i += 1;
                    }
                }
                _ => return Err("bad number".to_string()),
            }
            if self.b.get(self.i) == Some(&b'.') {
                self.i += 1;
                if !matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                    return Err("bad fraction".to_string());
                }
                while matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                    self.i += 1;
                }
            }
            let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "utf8")?;
            let v: f64 = s.parse().map_err(|_| "f64")?;
            if !v.is_finite() {
                return Err("non-finite".to_string());
            }
            Ok(())
        }
        fn val(&mut self) -> Result<(), String> {
            self.ws();
            match self.b.get(self.i).copied() {
                Some(b'{') => self.seq(b'}', true),
                Some(b'[') => self.seq(b']', false),
                Some(b'"') => self.str_val(),
                Some(b't') => self.lit(b"true"),
                Some(b'f') => self.lit(b"false"),
                Some(b'n') => self.lit(b"null"),
                Some(b'-' | b'0'..=b'9') => self.num(),
                got => Err(format!("unexpected {got:?} at {}", self.i)),
            }
        }
        fn seq(&mut self, close: u8, is_obj: bool) -> Result<(), String> {
            self.i += 1;
            self.ws();
            if self.b.get(self.i) == Some(&close) {
                self.i += 1;
                return Ok(());
            }
            loop {
                self.ws();
                if is_obj {
                    if self.b.get(self.i) != Some(&b'"') {
                        return Err("expected key".to_string());
                    }
                    self.str_val()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return Err("expected colon".to_string());
                    }
                    self.i += 1;
                }
                self.val()?;
                self.ws();
                match self.b.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(&c) if c == close => {
                        self.i += 1;
                        return Ok(());
                    }
                    _ => return Err("bad delimiter".to_string()),
                }
            }
        }
    }
    let mut p = P {
        b: input.as_bytes(),
        i: 0,
    };
    p.val()
        .unwrap_or_else(|e| panic!("bad JSON ({e}): {input}"));
    p.ws();
    assert_eq!(p.i, p.b.len(), "trailing JSON: {input}");
}

#[test]
fn trace_diff_lockstep_pinpoints_exact_diverging_cycle_and_fields() {
    let base = assemble(
        "\
.mem 8
.reg r1, 10
.reg r2, 3
.reg r3, 2
        ADD  r1, r2
        XOR  r2, r1
        EXCH r1, [r3]
        PARK r2
        WAKE r2
        HALT
",
    )
    .expect("base");
    let cfg = TraceDiffConfig::default().with_step_limit(100);
    let same = diff_lockstep_programs(&base, &base, &cfg);
    assert!(same.equivalent);
    assert_eq!(same.mode, TraceDiffMode::Lockstep);
    assert_eq!(same.first_divergence, None);
    assert_eq!(same.left_trap, Some(Trap::THalt));
    assert_eq!(same.right_trap, Some(Trap::THalt));
    assert_strict_json(&same.to_json());

    let bad_reg = assemble(
        "\
.mem 8
.reg r1, 10
.reg r2, 3
.reg r3, 2
        ADD  r1, r2
        ADDI r2, 1
        EXCH r1, [r3]
        PARK r2
        WAKE r2
        HALT
",
    )
    .expect("bad_reg");
    let reg_diff = diff_lockstep_programs(&base, &bad_reg, &cfg);
    assert!(!reg_diff.equivalent);
    let div = reg_diff.first_divergence.as_ref().expect("div");
    assert_eq!(div.cycle, 2);
    assert_eq!(div.left_pc, 2);
    assert_eq!(div.right_pc, 2);
    assert!(div.fields.contains(&DiffField::Reg {
        index: 2,
        left: 3 ^ 13,
        right: 4,
    }));
    assert_strict_json(&reg_diff.to_json());
    assert!(reg_diff.to_markdown().contains("DIVERGED"));

    let bad_mem = assemble(
        "\
.mem 8
.reg r1, 10
.reg r2, 3
.reg r3, 2
        ADD  r1, r2
        XOR  r2, r1
        MXOR r1, [r3]
        PARK r2
        WAKE r2
        HALT
",
    )
    .expect("bad_mem");
    let mem_diff = diff_lockstep_programs(&base, &bad_mem, &cfg);
    assert!(!mem_diff.equivalent);
    let mdiv = mem_diff.first_divergence.as_ref().expect("mem div");
    assert_eq!(mdiv.cycle, 3);
    assert!(mdiv.fields.contains(&DiffField::Mem {
        addr: 2,
        left: 13,
        right: 0,
    }));

    let bad_park = assemble(
        "\
.mem 8
.reg r1, 10
.reg r2, 3
.reg r3, 2
        ADD   r1, r2
        XOR   r2, r1
        EXCH  r1, [r3]
        PARKZ r4
        WAKEZ r4
        HALT
",
    )
    .expect("bad_park");
    let park_diff = diff_lockstep_programs(&base, &bad_park, &cfg);
    assert!(!park_diff.equivalent);
    let pdiv = park_diff.first_divergence.as_ref().expect("park div");
    assert_eq!(pdiv.cycle, 4);
    assert!(
        pdiv.fields
            .iter()
            .any(|f| matches!(f, DiffField::Park { index: 2, .. }))
    );

    let bad_init = assemble(
        "\
.mem 8
.reg r1, 10
.reg r2, 3
.reg r3, 99
        ADD  r1, r2
        XOR  r2, r1
        EXCH r1, [r3]
        HALT
",
    )
    .expect("bad_init");
    let init_diff = diff_lockstep_programs(&base, &bad_init, &cfg);
    assert_eq!(
        init_diff.first_divergence.as_ref().expect("cycle 0").cycle,
        0
    );

    let oob_late = assemble(
        "\
.mem 8
.reg r1, 10
.reg r2, 3
.reg r3, 2
        ADD  r1, r2
        XOR  r2, r1
        EXCH r1, [r3]
        PARK r2
        ADD  r1, r2
        HALT
",
    )
    .expect("oob_late");
    let trap_diff = diff_lockstep_programs(&base, &oob_late, &cfg);
    let tdiv = trap_diff.first_divergence.as_ref().expect("trap div");
    assert_eq!(tdiv.cycle, 5);
    assert!(tdiv.fields.contains(&DiffField::Trap {
        left: None,
        right: Some(Trap::TPark),
    }));
}

#[test]
fn trace_diff_endpoints_fast_vm_parity_and_json_escaping() {
    let left = assemble(
        "\
.mem 8
.reg r1, 4
.reg r2, 9
        ADDI r1, 1
        ADDI r1, 1
        ADDI r1, 1
        ADD  r1, r2
        HALT
",
    )
    .expect("left");
    let right = assemble(
        "\
.mem 8
.reg r1, 4
.reg r2, 9
        ADDI r1, 3
        ADD  r1, r2
        HALT
",
    )
    .expect("right");

    let cfg = TraceDiffConfig::default()
        .with_step_limit(1_000)
        .with_reverse_roundtrip(true)
        .with_labels("left\"\\lbl\n\r\t\x07|pipe`tick", "right`opt\r");
    let ep = diff_endpoints_programs(&left, &right, &cfg);
    assert!(
        ep.equivalent,
        "diffs={:?}, rt={:?}",
        ep.endpoint_diffs, ep.reverse_roundtrip
    );
    assert_eq!(ep.schema_version, TRACE_DIFF_SCHEMA_VERSION);
    assert_eq!(ep.mode, TraceDiffMode::Endpoints);
    assert_eq!(ep.left_steps, 4);
    assert_eq!(ep.right_steps, 2);
    assert_eq!(ep.step_delta, -2);
    assert!((ep.speedup_ratio - 2.0).abs() < 1e-6);
    let rt = ep.reverse_roundtrip.as_ref().expect("roundtrip");
    assert!(rt.left_restored && rt.right_restored);

    let json = ep.to_json();
    assert_strict_json(&json);
    assert!(json.contains("\"schema_version\":\"1.0.0\""));
    println!("TRACE_DIFF_JSON={json}");
    assert!(json.contains("left\\\"\\\\lbl\\n\\r\\t\\u0007|pipe`tick"));
    assert!(json.contains("right`opt\\r"));
    assert!(!json.contains("NaN") && !json.contains("inf"));
    let md = ep.to_markdown();
    assert!(md.contains("EQUIVALENT"));
    assert!(!md.contains('\r'));
    assert!(md.contains("`left\"\\lbl  \t\x07\\|pipe'tick` vs `right'opt `"));
    assert!(!md.contains("pipe`tick") && !md.contains("right`opt"));

    let mut short_right = right.machine.clone();
    short_right.regs.truncate(2);
    short_right.park.truncate(2);
    let short_diff = recant_emu::trace_diff::diff_endpoints(
        left.machine.clone(),
        Some(left.code()),
        short_right,
        None,
        &TraceDiffConfig::default()
            .with_step_limit(0)
            .with_reverse_roundtrip(false)
            .with_arch_regs(vec![1, 3]),
    );
    assert!(!short_diff.equivalent);
    assert!(
        short_diff
            .endpoint_diffs
            .contains(&DiffField::RegLen { left: 32, right: 2 })
    );
    assert!(
        short_diff
            .endpoint_diffs
            .contains(&DiffField::ParkLen { left: 32, right: 2 })
    );
    let oob_idx_diff = diff_endpoints_programs(
        &left,
        &right,
        &TraceDiffConfig::default()
            .with_step_limit(1_000)
            .with_reverse_roundtrip(false)
            .with_arch_regs(vec![1, 99]),
    );
    assert!(!oob_idx_diff.equivalent);
    assert!(oob_idx_diff.endpoint_diffs.contains(&DiffField::RegLen {
        left: 32,
        right: 32,
    }));

    let loop_prog = assemble(LOOP_CALL_MEM_SRC).expect("loop");
    let vm_diff = diff_fast_vs_reference(&loop_prog, &TraceDiffConfig::default());
    assert!(vm_diff.equivalent);
    assert_eq!(vm_diff.left_steps, vm_diff.right_steps);
    assert_eq!(vm_diff.left_trap, Some(Trap::THalt));
    assert_eq!(vm_diff.right_trap, Some(Trap::THalt));
    assert_strict_json(&vm_diff.to_json());

    let horizon_prog = assemble(
        "\
.reg r1, 7
        BURN r1
        HALT
",
    )
    .expect("horizon");
    let h_ep = diff_endpoints_programs(
        &horizon_prog,
        &horizon_prog,
        &TraceDiffConfig::default().with_reverse_roundtrip(true),
    );
    assert!(!h_ep.equivalent);
    let h_rt = h_ep.reverse_roundtrip.as_ref().expect("rt");
    assert!(!h_rt.left_restored);
    assert_eq!(h_rt.left_backward_trap, Some(Trap::THorizon));
    assert_strict_json(&h_ep.to_json());
    assert_eq!(Res::Run(horizon_prog.machine.clone()).trap(), None);
}
