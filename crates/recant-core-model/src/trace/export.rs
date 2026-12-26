//! Fixed field order. All strings come from the closed ISA, stage and label sets.

use std::fmt::Write;

use super::{Occupancy, Operation, Trace};
use crate::tank::TankBalance;
use crate::uop::Stage;
use recant_emu::machine::Dir;

fn direction(op: Operation) -> i8 {
    match op.dir {
        Dir::Forward => 1,
        Dir::Backward => -1,
    }
}

fn name(stage: Stage) -> String {
    match stage {
        Stage::If => "IF".into(),
        Stage::Id => "ID".into(),
        Stage::Ex(k) => format!("EX{k}"),
        Stage::Mem(k) => format!("MEM{k}"),
        Stage::Wb => "WB".into(),
    }
}

fn balance(out: &mut String, tank: TankBalance) {
    write!(
        out,
        concat!(
            r#"{{"cycle":{},"input_aj":{},"stored_aj":{},"recovered_aj":{},"#,
            r#""dissipated_aj":{},"zero_burn_aj":{},"burns":{}}}"#
        ),
        tank.cycle,
        tank.input_aj,
        tank.stored_aj,
        tank.recovered_aj,
        tank.dissipated_aj,
        tank.zero_burn_aj,
        tank.burns
    )
    .unwrap();
}

fn stage_json(out: &mut String, s: &Occupancy) {
    write!(
        out,
        r#"{{"stage":"{}","lanes":{},"energy_j":{:e},"tag":"{}","ops":["#,
        name(s.stage),
        s.lane_count(),
        s.energy.joules,
        s.energy.provenance.label()
    )
    .unwrap();
    for (k, &op) in s.lanes.iter().flatten().enumerate() {
        if k != 0 {
            out.push(',');
        }
        write!(
            out,
            r#"{{"thread":{},"dir":{},"pc":{},"kind":"{}"}}"#,
            op.thread,
            direction(op),
            op.pc,
            op.instr.mnemonic()
        )
        .unwrap();
    }
    out.push_str("]}");
}

impl Trace {
    /// Canonical compact JSON. The tank counters are absolute, including
    /// at the direction change, and the stage energies are per cycle.
    pub fn to_json(&self) -> String {
        let mut out = format!(
            r#"{{"family":"{}","total_cycles":{},"truncated":{},"opening":"#,
            self.family.name(),
            self.total_cycles(),
            self.truncated
        );
        balance(&mut out, self.opening);
        out.push_str(r#","closing":"#);
        balance(&mut out, self.closing);
        out.push_str(r#","cycles":["#);
        for (i, c) in self.cycles.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            write!(
                out,
                concat!(
                    r#"{{"cycle":{},"thread":{},"parked_peak":{},"stopped_threads":{},"#,
                    r#""stopped_contexts":{},"stall":{},"hazard":{},"tank":"#
                ),
                c.cycle,
                c.thread,
                c.parked_peak,
                c.stopped_threads,
                c.stopped_contexts,
                c.stall,
                c.hazard
            )
            .unwrap();
            balance(&mut out, c.tank);
            out.push_str(r#","stages":["#);
            for (k, stage) in c.stages.iter().enumerate() {
                if k != 0 {
                    out.push(',');
                }
                stage_json(&mut out, stage);
            }
            out.push_str(r#"],"phases":["#);
            for (k, phase) in c.phases.iter().enumerate() {
                if k != 0 {
                    out.push(',');
                }
                write!(
                    out,
                    r#"{{"phase":{},"active_se":{:e}}}"#,
                    phase.index, phase.active_se
                )
                .unwrap();
            }
            out.push_str("]}");
        }
        out.push_str("]}");
        out
    }

    /// A row per phase. Cycle fields repeat and must be counted only once.
    /// Stage operations are comma-separated thread:DIR:PC:mnemonic tuples.
    /// A final # record gives the full extent even for a zero-length cap.
    pub fn to_tsv(&self) -> String {
        let mut out = String::from(concat!(
            "cycle\tphase\tactive_se\tthread\tparked_peak\tstopped_threads\tstopped_contexts",
            "\tstall\thazard\tinput_aj\tstored_aj\trecovered_aj\tdissipated_aj\tzero_burn_aj\tburns"
        ));
        if let Some(first) = self.cycles.first() {
            for stage in &first.stages {
                let s = name(stage.stage);
                write!(out, "\t{s}_lanes\t{s}_ops\t{s}_j\t{s}_tag").unwrap();
            }
        }
        out.push('\n');
        for c in &self.cycles {
            let t = c.tank;
            let mut row = format!(
                "\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                c.thread,
                c.parked_peak,
                c.stopped_threads,
                c.stopped_contexts,
                c.stall,
                c.hazard,
                t.input_aj,
                t.stored_aj,
                t.recovered_aj,
                t.dissipated_aj,
                t.zero_burn_aj,
                t.burns
            );
            for s in &c.stages {
                write!(row, "\t{}\t", s.lane_count()).unwrap();
                for (k, &op) in s.lanes.iter().flatten().enumerate() {
                    if k != 0 {
                        row.push(',');
                    }
                    write!(
                        row,
                        "{}:{}:{}:{}",
                        op.thread,
                        direction(op),
                        op.pc,
                        op.instr.mnemonic()
                    )
                    .unwrap();
                }
                write!(
                    row,
                    "\t{:e}\t{}",
                    s.energy.joules,
                    s.energy.provenance.label()
                )
                .unwrap();
            }
            for phase in &c.phases {
                writeln!(
                    out,
                    "{}\t{}\t{:e}{row}",
                    c.cycle, phase.index, phase.active_se
                )
                .unwrap();
            }
        }
        write!(
            out,
            "#family={}\ttotal_cycles={}\ttruncated={}\topening=",
            self.family.name(),
            self.total_cycles(),
            self.truncated
        )
        .unwrap();
        balance(&mut out, self.opening);
        out.push_str("\tclosing=");
        balance(&mut out, self.closing);
        out.push('\n');
        out
    }
}
