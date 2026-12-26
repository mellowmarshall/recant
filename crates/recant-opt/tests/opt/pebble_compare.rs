use super::contract::{samples, want};
use crate::pebble_fixtures::{
    self, ARX_HASH, DOT_PRODUCT, DOT_PRODUCT_ZERO, MULTI_CALL_PARK, MULTI_CALL_PARK_ZERO,
    NESTED_LOCALS, NESTED_LOCALS_ZERO, STEP_ZERO, lowered,
};
use recant_mir::interp::{State, run_state};
use recant_mir::ir::{Dir, Module, Value};
use recant_mir::{park, wf};
use recant_opt::pebble::compare::{
    COMPARISON_SCHEMA, checkpoint_depth, compare_architectures, compare_architectures_with_park,
    compare_architectures_with_park_schedules, compare_architectures_with_schedules,
};
use recant_opt::pebble::{PebbleCost, TargetArch, pebble};
use recant_workloads::crc32::POLY;
use std::sync::Arc;

fn multi_stage_kernel() -> (Module, Vec<u32>) {
    let deep_body = (1..=36u32)
        .map(|k| format!("d ^= x + {k}"))
        .collect::<Vec<_>>()
        .join("; ");
    let swaps = "c <=> w0; w0 <=> c; ".repeat(9);
    let src = format!(
        "x a b c d out
procedure nl_stage
  b += x * 3; b += x * 5; b += x * 7; b += x * 11; b += x * 13
procedure swap_stage
  local w0 = 0 do c ^= x; {swaps}c ^= x << 1 delocal w0 = 0
procedure deep_stage
  {deep_body}
procedure main
  a ^= x ^ 5; out ^= a; a ^= x ^ 5;
  call nl_stage; out ^= b; uncall nl_stage;
  call swap_stage; out ^= c; uncall swap_stage;
  call deep_stage; out ^= d; uncall deep_stage
"
    );
    let zero = vec![0, u32::MAX, u32::MAX, u32::MAX, u32::MAX, 0, 0];
    (lowered(&src), zero)
}

fn assert_json_valid(raw: &str) {
    struct JsonParser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> JsonParser<'a> {
        fn skip_ws(&mut self) {
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
        }

        fn parse_value(&mut self) -> Result<(), String> {
            self.skip_ws();
            if self.pos >= self.bytes.len() {
                return Err("unexpected eof".into());
            }
            match self.bytes[self.pos] {
                b'{' => self.parse_object(),
                b'[' => self.parse_array(),
                b'"' => self.parse_string(),
                b't' => self.expect_lit(b"true"),
                b'f' => self.expect_lit(b"false"),
                b'n' => self.expect_lit(b"null"),
                b'-' | b'0'..=b'9' => self.parse_number(),
                ch => Err(format!("unexpected byte {} at {}", ch as char, self.pos)),
            }
        }

        fn expect_lit(&mut self, lit: &[u8]) -> Result<(), String> {
            if self.bytes[self.pos..].starts_with(lit) {
                self.pos += lit.len();
                Ok(())
            } else {
                Err(format!("expected literal at {}", self.pos))
            }
        }

        fn parse_string(&mut self) -> Result<(), String> {
            self.pos += 1;
            while self.pos < self.bytes.len() {
                let b = self.bytes[self.pos];
                self.pos += 1;
                if b == b'"' {
                    return Ok(());
                }
                if b == b'\\' {
                    if self.pos >= self.bytes.len() {
                        return Err("dangling escape".into());
                    }
                    let esc = self.bytes[self.pos];
                    self.pos += 1;
                    match esc {
                        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                        b'u' => {
                            if self.pos + 4 > self.bytes.len()
                                || !self.bytes[self.pos..self.pos + 4]
                                    .iter()
                                    .all(|c| c.is_ascii_hexdigit())
                            {
                                return Err("bad unicode escape".into());
                            }
                            self.pos += 4;
                        }
                        _ => return Err(format!("bad escape {}", esc as char)),
                    }
                } else if b < 0x20 {
                    return Err(format!("unescaped control byte {b:#x}"));
                }
            }
            Err("unterminated string".into())
        }

        fn parse_number(&mut self) -> Result<(), String> {
            if self.bytes[self.pos] == b'-' {
                self.pos += 1;
            }
            let start = self.pos;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
            if self.pos == start {
                return Err("empty number".into());
            }
            if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
                self.pos += 1;
                let frac = self.pos;
                while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
                if self.pos == frac {
                    return Err("empty fraction".into());
                }
            }
            Ok(())
        }

        fn parse_array(&mut self) -> Result<(), String> {
            self.pos += 1;
            self.skip_ws();
            if self.pos < self.bytes.len() && self.bytes[self.pos] == b']' {
                self.pos += 1;
                return Ok(());
            }
            loop {
                self.parse_value()?;
                self.skip_ws();
                if self.pos >= self.bytes.len() {
                    return Err("unterminated array".into());
                }
                match self.bytes[self.pos] {
                    b',' => self.pos += 1,
                    b']' => {
                        self.pos += 1;
                        return Ok(());
                    }
                    ch => return Err(format!("expected , or ] got {}", ch as char)),
                }
            }
        }

        fn parse_object(&mut self) -> Result<(), String> {
            self.pos += 1;
            self.skip_ws();
            if self.pos < self.bytes.len() && self.bytes[self.pos] == b'}' {
                self.pos += 1;
                return Ok(());
            }
            loop {
                self.skip_ws();
                if self.pos >= self.bytes.len() || self.bytes[self.pos] != b'"' {
                    return Err("expected object key".into());
                }
                self.parse_string()?;
                self.skip_ws();
                if self.pos >= self.bytes.len() || self.bytes[self.pos] != b':' {
                    return Err("expected colon".into());
                }
                self.pos += 1;
                self.parse_value()?;
                self.skip_ws();
                if self.pos >= self.bytes.len() {
                    return Err("unterminated object".into());
                }
                match self.bytes[self.pos] {
                    b',' => self.pos += 1,
                    b'}' => {
                        self.pos += 1;
                        return Ok(());
                    }
                    ch => return Err(format!("expected , or }} got {}", ch as char)),
                }
            }
        }
    }

    let mut p = JsonParser {
        bytes: raw.as_bytes(),
        pos: 0,
    };
    p.parse_value().unwrap_or_else(|e| panic!("{e}: {raw}"));
    p.skip_ws();
    assert_eq!(p.pos, raw.len(), "trailing bytes after JSON");
}

#[test]
fn multi_stage_kernel_produces_four_distinct_arch_reports_and_exact_semantics() {
    let (m, zero) = multi_stage_kernel();
    let (report, evaluated) = compare_architectures_with_schedules("multi_stage", &m, &zero);
    let report2 = compare_architectures("multi_stage", &m, &zero);
    assert_eq!(report, report2);
    assert_eq!(report.to_json(), report2.to_json());
    assert_eq!(report.render_table(), report2.render_table());

    assert_eq!(report.entries.len(), 4);
    assert_eq!(
        report.entries.iter().map(|e| e.arch).collect::<Vec<_>>(),
        TargetArch::ALL.to_vec()
    );
    assert!(report.input_wf_valid);
    assert!(report.all_valid());
    assert_eq!(report.zero_ancilla_count, 4);
    assert_eq!(report.input_checkpoint_depth, 1);

    let pisa = report.entry(TargetArch::PisaT).expect("pisa-t");
    let lal = report.entry(TargetArch::Adiabatic2Lal).expect("2lal");
    let mzi = report.entry(TargetArch::OpticalMzi).expect("optical-mzi");
    let host = report.entry(TargetArch::NativeHost).expect("native-host");

    assert_eq!(
        (
            pisa.burn_count,
            pisa.uncompute_count,
            pisa.uncall_count,
            pisa.checkpoint_depth
        ),
        (1, 3, 2, 1)
    );
    assert_eq!(
        (
            lal.burn_count,
            lal.uncompute_count,
            lal.uncall_count,
            lal.checkpoint_depth
        ),
        (2, 2, 1, 1)
    );
    assert_eq!(
        (
            mzi.burn_count,
            mzi.uncompute_count,
            mzi.uncall_count,
            mzi.checkpoint_depth
        ),
        (2, 2, 1, 1)
    );
    assert_eq!(
        (
            host.burn_count,
            host.uncompute_count,
            host.uncall_count,
            host.checkpoint_depth
        ),
        (4, 0, 0, 0)
    );
    assert_eq!(report.distinct_profiles(), 4);

    for i in 0..evaluated.len() {
        let e = &evaluated[i];
        assert!(e.metrics.wf_valid && e.metrics.park_valid);
        assert!(
            e.metrics.total_cost <= e.metrics.all_recant_cost.min(e.metrics.all_burn_cost),
            "{:?}",
            e.metrics
        );
        assert_eq!(
            e.metrics.cost_savings,
            e.metrics.all_recant_cost - e.metrics.total_cost
        );
        for j in (i + 1)..evaluated.len() {
            assert_ne!(
                evaluated[i].module, evaluated[j].module,
                "architectures {:?} and {:?} must produce distinct schedules",
                evaluated[i].metrics.arch, evaluated[j].metrics.arch
            );
        }
    }

    let co = wf::check(&m).expect("orig wf");
    let starts = [
        vec![0, 0, 0, 0, 0, 0, 0],
        vec![5, 0, 0, 0, 0, 99, 0],
        vec![0xdead_beef, 0, 0, 0, 0, 0x1234_5678, 0],
    ];
    for ev in &evaluated {
        let cp = wf::check(&ev.module).expect("sched wf");
        park::check(&cp).expect("sched park");
        for st in &starts {
            let s0 = State::flat(m.vars.len(), st).expect("state");
            let orig = run_state(&co, Dir::Forward, 8, 8, s0.clone());
            let got = run_state(&cp, Dir::Forward, 8, 8, s0);
            assert_eq!(got, orig, "arch {:?}", ev.metrics.arch);
        }
    }

    let json = report.to_json();
    assert_json_valid(&json);
    assert!(json.contains(COMPARISON_SCHEMA));
    for arch in TargetArch::ALL {
        assert!(json.contains(arch.name()));
    }
    let table = report.render_table();
    assert!(table.contains("pisa-t"));
    assert!(table.contains("adiabatic-2lal"));
    assert!(table.contains("optical-mzi"));
    assert!(table.contains("native-host"));
}

#[test]
fn real_corpus_kernels_checkpoint_depth_park_and_pisa_t_zero_drift() {
    let step_mod = recant_mir::parse::parse(&pebble_fixtures::step(POLY)).expect("parses");
    assert_eq!(checkpoint_depth(&step_mod, &STEP_ZERO), 7);
    let (step_rep, step_evals) =
        compare_architectures_with_schedules("crc32_step", &step_mod, &STEP_ZERO);
    assert!(step_rep.all_valid());
    assert_eq!(step_rep.input_checkpoint_depth, 7);
    for arch in [
        TargetArch::PisaT,
        TargetArch::Adiabatic2Lal,
        TargetArch::OpticalMzi,
    ] {
        let e = step_rep.entry(arch).expect("entry");
        assert_eq!(
            (e.burn_count, e.uncompute_count, e.checkpoint_depth),
            (0, 7, 7)
        );
    }
    let host = step_rep.entry(TargetArch::NativeHost).expect("host");
    assert_eq!(
        (host.burn_count, host.uncompute_count, host.checkpoint_depth),
        (7, 0, 0)
    );
    assert!(host.cost_savings > 0);
    let step_co = wf::check(&step_mod).expect("wf");
    for ev in &step_evals {
        let cp = wf::check(&ev.module).expect("wf");
        for [c, w] in samples().into_iter().take(4) {
            let mut st = vec![0; 10];
            (st[0], st[1]) = (c, w & 0xff);
            let s0 = State::flat(10, &st).expect("state");
            let out_orig = run_state(&step_co, Dir::Forward, 4, 4, s0.clone()).expect("orig");
            let out_opt = run_state(&cp, Dir::Forward, 4, 4, s0).expect("opt");
            assert_eq!(out_opt.words(), out_orig.words());
            assert_eq!(out_opt.words()[2], want(c, w & 0xff));
        }
    }

    let multi = lowered(MULTI_CALL_PARK);
    let (park_rep, park_evals) =
        compare_architectures_with_park_schedules("multi_call_park", &multi, &MULTI_CALL_PARK_ZERO);
    assert_eq!(
        park_rep,
        compare_architectures_with_park("multi_call_park", &multi, &MULTI_CALL_PARK_ZERO)
    );
    assert!(park_rep.with_park);
    assert!(park_rep.all_valid());
    assert_eq!(park_rep.input_checkpoint_depth, 2);
    let p_pisa = park_rep.entry(TargetArch::PisaT).expect("pisa");
    let p_2lal = park_rep.entry(TargetArch::Adiabatic2Lal).expect("2lal");
    let p_mzi = park_rep.entry(TargetArch::OpticalMzi).expect("mzi");
    let p_host = park_rep.entry(TargetArch::NativeHost).expect("host");
    assert_eq!(
        (
            p_pisa.burn_count,
            p_pisa.peak_parks + p_pisa.zero_parks,
            p_pisa.checkpoint_depth
        ),
        (0, 0, 2)
    );
    assert!(p_2lal.peak_parks + p_2lal.zero_parks > 0);
    assert!(p_2lal.total_cost < p_2lal.cost_without_park);
    assert!(p_mzi.peak_parks + p_mzi.zero_parks > 0);
    assert!(p_mzi.total_cost < p_mzi.cost_without_park);
    assert_eq!((p_host.burn_count, p_host.checkpoint_depth), (2, 0));
    assert_json_valid(&park_rep.to_json());
    for ev in &park_evals {
        let cp = wf::check(&ev.module).expect("wf");
        park::check(&cp).expect("park");
    }

    for (name, m, zero) in [
        (
            "dot_product",
            lowered(DOT_PRODUCT),
            DOT_PRODUCT_ZERO.to_vec(),
        ),
        (
            "nested_locals",
            lowered(NESTED_LOCALS),
            NESTED_LOCALS_ZERO.to_vec(),
        ),
        ("arx_hash", lowered(ARX_HASH), vec![u32::MAX; 4]),
    ] {
        let (legacy_mod, legacy_rep) = pebble(&m, &zero, &PebbleCost::default());
        let (cmp_rep, cmp_evals) = compare_architectures_with_schedules(name, &m, &zero);
        assert!(cmp_rep.all_valid(), "{name}");
        assert!(cmp_rep.distinct_profiles() >= 2, "{name}");
        let pisa_eval = &cmp_evals[0];
        assert_eq!(pisa_eval.metrics.arch, TargetArch::PisaT);
        assert_eq!(pisa_eval.module, legacy_mod, "{name}: PisaT module drift");
        assert_eq!(pisa_eval.metrics.total_cost, legacy_rep.cost);
        assert_eq!(pisa_eval.metrics.all_recant_cost, legacy_rep.all_recant);
        assert_eq!(pisa_eval.metrics.all_burn_cost, legacy_rep.all_burn);
        assert_eq!(pisa_eval.metrics.burns_added, legacy_rep.burns);
        assert_eq!(pisa_eval.metrics.removed_ops, legacy_rep.removed);
        assert_json_valid(&cmp_rep.to_json());
    }
}

#[test]
fn json_escaping_and_ill_formed_input_fail_closed() {
    let dot = lowered(DOT_PRODUCT);
    let hostile = "dot\"<script>&\\line\n\t\x01";
    let rep = compare_architectures(hostile, &dot, &DOT_PRODUCT_ZERO);
    let json = rep.to_json();
    assert_json_valid(&json);
    assert!(!json.contains("<script>"));
    assert!(json.contains("\\u003cscript\\u003e"));
    assert!(json.contains("\\u0026"));
    assert!(json.contains("\\\""));
    assert!(json.contains("\\n\\t\\u0001"));

    let mut broken = dot.clone();
    let blk = Arc::make_mut(&mut broken.main.blocks[0]);
    if let recant_mir::ir::Instr::Update { src, .. } = &mut blk.body[0] {
        *src = Value(999_999);
    } else if let recant_mir::ir::Instr::Call { args, .. } = &mut blk.body[0] {
        args.rename(|_| Value(999_999));
    }
    assert!(wf::check(&broken).is_err());
    let bad_rep = compare_architectures("broken_mir", &broken, &DOT_PRODUCT_ZERO);
    assert!(!bad_rep.input_wf_valid);
    assert!(!bad_rep.all_valid());
    assert_eq!(bad_rep.input_checkpoint_depth, 0);
    for e in &bad_rep.entries {
        assert!(!e.wf_valid);
        assert!(!e.park_valid);
        assert_eq!(e.burns_added, 0);
    }
    assert_json_valid(&bad_rep.to_json());
}
