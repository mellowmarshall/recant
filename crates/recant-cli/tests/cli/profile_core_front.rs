//! `#419` SPICE-measured front end in `recant profile --core` (#2235,
//! `recant-core-ledger/3`): exact numerical parity with
//! `recant_core_model::front_measured::MeasuredLedger` on TT 25 °C picks
//! (`stage2-10MHz`, `stage2-1MHz`), strict `null` / TT-only gating on non-TT
//! corner sets (`stage2-10MHz-SS125`, `stage2-10MHz-FFm40`), and composition
//! with `--opt` and `--opt-sched` on real `.rc` programs.

use crate::profile_core::path;
use crate::support::{csv, no_tools, recant, recant_tools};
use recant_ast::runs::runs;
use recant_cli::exit::Exit;
use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::events::Bits;
use recant_core_model::front_measured::{FrontPrices, MeasuredLedger, MeasuredLines};
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::report_front::MEASURED_FRONT_ASSUMPTIONS;
use recant_core_model::timing::Timing;
use recant_emu::machine::{Dir, Trap};
use recant_emu::step::DEFAULT_STEPS;
use recant_energy::calibrate::{Pair, TYPICAL};
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_syntax::render::string;

const UNAVAILABLE_NOTE: &str =
    "measured front end (#419): unavailable at this corner (lal2_front.tsv covers TT 25 °C only)";

fn pair(x: Pair) -> String {
    format!("[{:e},{:e}]", x.0, x.1)
}

fn pj(x: Pair) -> String {
    format!("{:.3}..{:.3}", x.0 * 1e12, x.1 * 1e12)
}

fn measured_entries(f: &MeasuredLines) -> [(&'static str, Pair); 12] {
    [
        ("id", f.id),
        ("eq", f.eq),
        ("pc_add", f.pc_add),
        ("decoders", f.decoders),
        ("thread_select", f.thread_select),
        ("columns", f.columns),
        ("reads", f.reads),
        ("sense", f.sense),
        ("ring_delta", f.ring_delta),
        ("control", f.control),
        ("lane2", f.lane2),
        ("lane2_proxy", f.lane2_proxy),
    ]
}

fn measured_lines_json(f: &MeasuredLines) -> String {
    let body: Vec<String> = measured_entries(f)
        .iter()
        .map(|(k, v)| format!("\"{k}\":{}", pair(*v)))
        .collect();
    format!("{{{}}}", body.join(","))
}

fn measured_lines_text(f: &MeasuredLines) -> String {
    let body: Vec<String> = measured_entries(f)
        .iter()
        .map(|(k, v)| format!("{k} {}", pj(*v)))
        .collect();
    format!(
        "  measured front (#419): added {}, {}\n",
        pj(f.added()),
        body.join(", ")
    )
}

struct JsonCheck<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonCheck<'a> {
    fn skip_ws(&mut self) {
        while self
            .bytes
            .get(self.pos)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn eat(&mut self, want: u8) -> Result<(), String> {
        match self.peek() {
            Some(b) if b == want => {
                self.pos += 1;
                Ok(())
            }
            got => Err(format!(
                "at {}: expected {:?}, got {got:?}",
                self.pos, want as char
            )),
        }
    }

    fn string(&mut self) -> Result<(), String> {
        self.eat(b'"')?;
        while let Some(b) = self.peek() {
            self.pos += 1;
            match b {
                b'"' => return Ok(()),
                b'\\' => {
                    let esc = self.peek().ok_or("unterminated escape")?;
                    self.pos += 1;
                    if esc == b'u' {
                        for _ in 0..4 {
                            let h = self.peek().ok_or("short unicode escape")?;
                            if !h.is_ascii_hexdigit() {
                                return Err(format!("bad hex escape at {}", self.pos));
                            }
                            self.pos += 1;
                        }
                    } else if !matches!(esc, b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't')
                    {
                        return Err(format!("bad escape at {}", self.pos));
                    }
                }
                0x00..=0x1f => return Err(format!("control byte in string at {}", self.pos)),
                _ => {}
            }
        }
        Err("unterminated string".into())
    }

    fn number(&mut self) -> Result<(), String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("bad number at {start}")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err(format!("missing fraction digits at {}", self.pos));
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err(format!("missing exponent digits at {}", self.pos));
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        Ok(())
    }

    fn value(&mut self) -> Result<(), String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.skip_ws();
                    self.string()?;
                    self.skip_ws();
                    self.eat(b':')?;
                    self.value()?;
                    self.skip_ws();
                    if self.peek() == Some(b',') {
                        self.pos += 1;
                    } else {
                        self.eat(b'}')?;
                        return Ok(());
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.value()?;
                    self.skip_ws();
                    if self.peek() == Some(b',') {
                        self.pos += 1;
                    } else {
                        self.eat(b']')?;
                        return Ok(());
                    }
                }
            }
            Some(b'"') => self.string(),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => {
                for lit in [b"true".as_slice(), b"false".as_slice(), b"null".as_slice()] {
                    if self.bytes[self.pos..].starts_with(lit) {
                        self.pos += lit.len();
                        return Ok(());
                    }
                }
                Err(format!("unexpected token at {}", self.pos))
            }
        }
    }
}

fn assert_valid_json(text: &str) {
    let mut c = JsonCheck {
        bytes: text.as_bytes(),
        pos: 0,
    };
    c.value()
        .unwrap_or_else(|e| panic!("invalid JSON ({e}):\n{text}"));
    c.skip_ws();
    assert_eq!(c.pos, c.bytes.len(), "trailing bytes after JSON:\n{text}");
}

struct Fixture {
    file: String,
    store: String,
    fuel: String,
    budget: String,
    start: Vec<u32>,
    nvars: usize,
}

fn load_fixture(rel: &str) -> Fixture {
    let file = path(rel);
    let src = std::fs::read_to_string(&file).expect("example source");
    let parsed = recant_syntax::parse_checked(&src).expect("parses");
    let nvars = lower(&parsed).expect("lowers").vars.len();
    let run = runs(&src).expect("run lines").swap_remove(0);
    let (vars, mem) = run.start.split_at(nvars);
    let store = if mem.is_empty() {
        csv(vars)
    } else {
        format!("{} m {}", csv(vars), csv(mem))
    };
    Fixture {
        file,
        store,
        fuel: run.fuel.to_string(),
        budget: run.budget.to_string(),
        start: run.start,
        nvars,
    }
}

fn run_core_reference(f: &Fixture, hz: f64) -> (recant_core_model::events::Events, Bits) {
    let src = std::fs::read_to_string(&f.file).expect("example source");
    let parsed = recant_syntax::parse_checked(&src).expect("parses");
    let module = lower(&parsed).expect("lowers");
    let checked = wf::check(&module).expect("well formed");
    let msize = (f.start.len() - f.nvars) as u32;
    let m = recant_backend::compile_mem(&checked, msize)
        .expect("compiles")
        .load(&f.start, Dir::Forward);
    let t = Timing::at(hz).expect("timing");
    let mut core = Core::new(t, UnFetch::Carried, vec![m.clone()]);
    core.run(DEFAULT_STEPS, |_, _| {}).expect("core runs");
    assert_eq!(core.outcome(0).trap(), Some(Trap::THalt));
    let bits = Bits::of(&t, m.regs.len(), &[core.threads[0].touched], m.prog.len());
    (core.events, bits)
}

fn core_args<'a>(
    fx: &'a Fixture,
    json: bool,
    params: Option<&'a str>,
    extra: &[&'a str],
) -> Vec<&'a str> {
    let mut args = vec![
        "profile", &fx.file, "--core", "--store", &fx.store, "--fuel", &fx.fuel, "--budget",
        &fx.budget,
    ];
    if json {
        args.push("--json");
    }
    if let Some(pf) = params {
        args.extend(["--params", pf]);
    }
    args.extend_from_slice(extra);
    args
}

#[test]
fn profile_core_reports_measured_front_end_on_tt_picks_matching_core_model() {
    let tables = Tables::committed().expect("committed tables");
    let picks = [
        (10e6, "stage2-10MHz", None),
        (
            1e6,
            "stage2-1MHz",
            Some(path("crates/recant-energy/params/stage2_1mhz.params")),
        ),
    ];
    for rel in [
        "spec/lang/examples/scoped/fir_array.rc",
        "spec/lang/examples/scoped/crc32_byte.rc",
    ] {
        let fx = load_fixture(rel);
        for (hz, set_name, params) in &picks {
            let p = Prices::at(&tables, *hz, TYPICAL, set_name).expect("prices");
            let fp = FrontPrices::at(&tables, &p).expect("front prices");
            let (ev, bits) = run_core_reference(&fx, *hz);

            let jr = recant(&core_args(&fx, true, params.as_deref(), &[]));
            assert_eq!(jr.code, Exit::Ok, "{rel} {set_name}: {}", jr.err);
            assert_valid_json(&jr.out);
            assert!(
                jr.out.starts_with("{\"schema\":\"recant-core-ledger/3\""),
                "{}",
                jr.out
            );
            assert!(
                !jr.out.contains("\"measured\":null"),
                "TT pick must populate measured front: {}",
                jr.out
            );
            for (name, source) in MEASURED_FRONT_ASSUMPTIONS {
                let entry = format!(
                    "{{\"name\":{},\"source\":{}}}",
                    string(name),
                    string(source)
                );
                assert!(jr.out.contains(&entry), "missing {name} in {}", jr.out);
            }

            let tr = recant(&core_args(&fx, false, params.as_deref(), &[]));
            assert_eq!(tr.code, Exit::Ok, "{rel} {set_name}: {}", tr.err);
            assert!(
                tr.out
                    .contains("measured front end (#419, TT 25 °C) assumptions:\n"),
                "{}",
                tr.out
            );
            assert!(!tr.out.contains(UNAVAILABLE_NOTE), "{}", tr.out);
            for (name, source) in MEASURED_FRONT_ASSUMPTIONS {
                let line = format!("  {name:<22} {source}\n");
                assert!(tr.out.contains(&line), "missing {name} in {}", tr.out);
            }

            for (hold_name, hold_text, hold) in [
                ("all", "all contexts held", Hold::All),
                ("stopped", "idle contexts stopped (#301)", Hold::Stopped),
            ] {
                for &eta in p.etas() {
                    let base = Ledger::of(&ev, &bits, &p, eta, Gating::Clocked, hold);
                    let ml = MeasuredLedger::of(&ev, &bits, (&p, &fp), eta, Gating::Clocked, hold)
                        .expect("measured ledger");
                    assert_eq!(ml.base, base);
                    let row_head = format!(
                        "{{\"hold\":\"{hold_name}\",\"eta\":{eta},\"core\":{},\"restated\":{},",
                        pair(base.core()),
                        pair(base.core_restated())
                    );
                    assert!(jr.out.contains(&row_head), "{row_head}\n{}", jr.out);
                    let measured_obj = format!(
                        "\"measured\":{{\"core\":{},\"added\":{},\"lines\":{}}}}}",
                        pair(ml.core()),
                        pair(ml.front.added()),
                        measured_lines_json(&ml.front)
                    );
                    assert!(jr.out.contains(&measured_obj), "{measured_obj}\n{}", jr.out);

                    let text_head = format!(
                        "{hold_text}, eta {eta}: core {}, restated {}, measured #419 {}\n",
                        pj(base.core()),
                        pj(base.core_restated()),
                        pj(ml.core())
                    );
                    assert!(tr.out.contains(&text_head), "{text_head}\n{}", tr.out);
                    let text_lines = measured_lines_text(&ml.front);
                    assert!(tr.out.contains(&text_lines), "{text_lines}\n{}", tr.out);
                }
            }
        }
    }
}

#[test]
fn profile_core_omits_measured_front_end_on_non_tt_corner_sets() {
    let corners = [
        path("crates/recant-energy/params/stage2_10mhz_ss125.params"),
        path("crates/recant-energy/params/stage2_10mhz_ff_m40.params"),
    ];
    for rel in [
        "spec/lang/examples/scoped/fir_array.rc",
        "spec/lang/examples/scoped/crc32_byte.rc",
    ] {
        let fx = load_fixture(rel);
        for pf in &corners {
            let jr = recant(&core_args(&fx, true, Some(pf.as_str()), &[]));
            assert_eq!(jr.code, Exit::Ok, "{rel} {pf}: {}", jr.err);
            assert_valid_json(&jr.out);
            assert!(
                jr.out.starts_with("{\"schema\":\"recant-core-ledger/3\""),
                "{}",
                jr.out
            );
            assert!(
                jr.out.contains("\"measured_front_assumed\":[],"),
                "corner set must have empty measured_front_assumed: {}",
                jr.out
            );
            assert_eq!(
                jr.out.matches("\"measured\":null").count(),
                6,
                "every corner row must emit measured:null: {}",
                jr.out
            );

            let tr = recant(&core_args(&fx, false, Some(pf.as_str()), &[]));
            assert_eq!(tr.code, Exit::Ok, "{rel} {pf}: {}", tr.err);
            assert!(tr.out.contains(UNAVAILABLE_NOTE), "{}", tr.out);
            assert!(!tr.out.contains("measured #419"), "{}", tr.out);
            assert!(
                !tr.out.contains("measured front (#419): added"),
                "{}",
                tr.out
            );
        }
    }
}

#[test]
fn profile_core_measured_front_end_composes_with_opt_and_opt_sched() {
    let empty_tools = no_tools();
    let ss125 = path("crates/recant-energy/params/stage2_10mhz_ss125.params");
    for rel in [
        "spec/lang/examples/scoped/fir_array.rc",
        "spec/lang/examples/scoped/pid_struct.rc",
    ] {
        let fx = load_fixture(rel);
        for extra in [
            ["--opt"].as_slice(),
            ["--opt-sched"].as_slice(),
            ["--opt", "--opt-sched"].as_slice(),
        ] {
            let r = recant_tools(&core_args(&fx, true, None, extra), &empty_tools);
            assert_eq!(r.code, Exit::Ok, "{rel} {extra:?}: {}", r.err);
            assert_valid_json(&r.out);
            assert!(
                r.out.starts_with("{\"schema\":\"recant-core-ledger/3\""),
                "{}",
                r.out
            );
            assert!(
                !r.out.contains("\"measured\":null"),
                "{rel} {extra:?}: {}",
                r.out
            );
            assert_eq!(
                r.out.matches("\"measured\":{\"core\":[").count(),
                6,
                "{rel} {extra:?}: {}",
                r.out
            );
        }

        let r_ss = recant(&core_args(&fx, true, Some(&ss125), &["--opt-sched"]));
        assert_eq!(r_ss.code, Exit::Ok, "{rel} ss125 --opt-sched: {}", r_ss.err);
        assert_valid_json(&r_ss.out);
        assert!(
            r_ss.out.contains("\"measured_front_assumed\":[],"),
            "{}",
            r_ss.out
        );
        assert_eq!(
            r_ss.out.matches("\"measured\":null").count(),
            6,
            "{}",
            r_ss.out
        );
    }
}
