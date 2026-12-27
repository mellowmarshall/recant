use super::{BridgeSim, BridgeSpec};
use crate::physical_spec::PhysicalTargetSpec;
use std::fmt::Write;

const SEND: u8 = 1;
const RECV: u8 = 2;
const UNSEND: u8 = 4;
const UNRECV: u8 = 8;
const COMMIT: u8 = 16;

fn harness(spec: &BridgeSpec) -> String {
    let commit = if spec.allow_commit_horizon {
        " .commit_en(req[4]),"
    } else {
        ""
    };
    format!(
        r#"/* {status} */
module recant_spsc_bridge_{name}_tb;
  parameter W = {width}, N = {capacity};
  reg clk, rst;
  reg [4:0] req;
  reg [W-1:0] d_t, d_c;
  wire [W-1:0] q_t, q_c;
  wire can_send, can_recv, can_unsend, can_unrecv, accepted;
  integer cycle;
  recant_spsc_bridge_{name} dut(
    .clk(clk), .rst(rst), .send_en(req[0]), .recv_en(req[1]),
    .unsend_en(req[2]), .unrecv_en(req[3]),{commit}
    .d_t(d_t), .d_c(d_c), .q_t(q_t), .q_c(q_c),
    .can_send(can_send), .can_recv(can_recv), .can_unsend(can_unsend),
    .can_unrecv(can_unrecv), .accepted(accepted)
  );

  task tick;
    input [4:0] enables;
    input [W-1:0] t, c;
    input accept;
    input [W-1:0] out_t, out_c;
    input integer h, p, n;
    input [2*W*N-1:0] slots;
    integer i;
    begin
      cycle = cycle + 1;
      req = enables;
      d_t = t;
      d_c = c;
      #1;
      if (accepted !== accept || q_t !== out_t || q_c !== out_c)
        $fatal(1, "transfer mismatch at cycle %d", cycle);
      if (accept && (req[0] || req[3]) && &(d_t ^ d_c) !== 1'b1)
        $fatal(1, "input rails at cycle %d", cycle);
      if (accept && (req[1] || req[2] || req[4]) && &(q_t ^ q_c) !== 1'b1)
        $fatal(1, "output rails at cycle %d", cycle);
      clk = 1;
      #1;
      if (dut.head !== h || dut.tail !== p || dut.count !== n)
        $fatal(1, "ring mismatch at cycle %d", cycle);
      if (can_send !== (n < N) || can_unrecv !== (n < N) ||
          can_recv !== (n > 0) || can_unsend !== (n > 0))
        $fatal(1, "credit mismatch at cycle %d", cycle);
      for (i = 0; i < N; i = i + 1)
        if ({{dut.slot_t[i], dut.slot_c[i]}} !== slots[2*W*i +: 2*W])
          $fatal(1, "slot %d mismatch at cycle %d", i, cycle);
      clk = 0;
      #1;
    end
  endtask

  initial begin
    cycle = 0;
    clk = 0;
    req = 0;
    d_t = 0;
    d_c = 0;
    rst = 1;
    #1 clk = 1;
    #1 clk = 0;
    rst = 0;
"#,
        status = PhysicalTargetSpec::PROVENANCE,
        name = spec.name,
        width = spec.word_bits,
        capacity = spec.capacity,
    )
}

struct Bench<'a> {
    spec: &'a BridgeSpec,
    sim: BridgeSim,
    text: String,
}

impl Bench<'_> {
    fn tick(&mut self, req: u8, t: u32, c: u32) -> Result<Option<u32>, &'static str> {
        let mask = self.spec.mask();
        let sim = &mut self.sim;
        let result = match req {
            SEND if t ^ c == mask => sim.send(t).map(|()| None),
            RECV => sim.recv().map(Some),
            UNSEND => sim.unsend().map(Some),
            UNRECV if t ^ c == mask => sim.unrecv(t).map(|()| None),
            COMMIT => sim.commit().map(Some),
            _ => Err("idle, collision or invalid rails"),
        };
        sim.check()?;
        let accepted = result.is_ok();
        let output = result.ok().flatten();
        self.emit_tick(req, t, c, accepted, output);
        Ok(output)
    }

    fn reset(&mut self, req: u8) -> Result<(), &'static str> {
        self.sim = BridgeSim::new(self.spec)?;
        self.text.push_str("    rst = 1;\n");
        self.emit_tick(req, self.spec.mask(), 0, false, None);
        self.text.push_str("    rst = 0;\n");
        Ok(())
    }

    fn emit_tick(&mut self, req: u8, t: u32, c: u32, accepted: bool, output: Option<u32>) {
        let sim = &self.sim;
        let width = self.spec.word_bits;
        let mask = self.spec.mask();
        let accept = u8::from(accepted);
        let (q_t, q_c) = output.map_or((0, 0), |x| (x, x ^ mask));
        let mut slots = String::new();
        for (a, b) in sim.slots().iter().rev() {
            let _ = write!(slots, "{a:0width$b}{b:0width$b}");
        }
        let _ = writeln!(
            self.text,
            "    tick(5'b{req:05b}, {width}'h{t:x}, {width}'h{c:x}, {accept}, {width}'h{q_t:x}, {width}'h{q_c:x}, {}, {}, {}, {}'b{slots});",
            sim.head(),
            sim.tail(),
            sim.count(),
            slots.len()
        );
    }

    fn request(&mut self, req: u8, word: u32) -> Result<Option<u32>, &'static str> {
        self.tick(req, word, word ^ self.spec.mask())
    }

    fn stream(&mut self, src_period: usize, dst_period: usize) -> Result<(), &'static str> {
        let n = self.spec.capacity;
        let mask = self.spec.mask();
        let mut words = vec![0, mask];
        words.extend((1..=3 * n as u32).map(|i| i.wrapping_mul(0x9e37_79b9) & mask));
        let mut undo = Vec::new();
        for &word in &words[..n] {
            self.request(SEND, word)?;
            undo.push((UNSEND, word));
        }
        self.request(SEND, mask)?;
        self.request(UNRECV, mask)?;
        self.request(RECV | UNSEND, 0)?;

        let mut sent = n;
        let mut received = 0;
        for time in 0..20 * words.len() {
            let send = sent < words.len() && time % src_period == 0;
            let recv = time % dst_period == 0;
            let req = (u8::from(send) * SEND) | (u8::from(recv) * RECV);
            let word = words.get(sent).copied().unwrap_or(0);
            let before = self.sim.count();
            let out = self.request(req, word)?;
            if self.sim.count() > before {
                undo.push((UNSEND, word));
                sent += 1;
            }
            if let Some(value) = out {
                if words.get(received) != Some(&value) {
                    return Err("forward stream mismatch");
                }
                undo.push((UNRECV, value));
                received += 1;
                if received == words.len() {
                    break;
                }
            }
        }
        if sent != words.len() || received != sent {
            return Err("stream did not drain");
        }
        self.request(RECV, 0)?;
        self.request(UNSEND, 0)?;
        for (op, word) in undo.into_iter().rev() {
            let out = self.request(op, word)?;
            if op == UNSEND {
                sent -= 1;
                if out != Some(words[sent]) {
                    return Err("reverse stream mismatch");
                }
            }
        }
        if sent != 0 || self.sim != BridgeSim::new(self.spec)? {
            return Err("residual bridge state");
        }
        Ok(())
    }
}

/// Differential vectors for independent endpoint periods of 2:5 and 5:3
/// bridge ticks. Coincident requests stall both sides. Replay each successful
/// trace in reverse, checking both rails of every slot after every edge.
pub fn emit_bridge_testbench(spec: &BridgeSpec) -> Result<String, &'static str> {
    let mut bench = Bench {
        sim: BridgeSim::new(spec)?,
        spec,
        text: harness(spec),
    };
    bench.tick(0, 0, 0)?;
    let mask = spec.mask();
    bench.reset(SEND)?;
    bench.request(SEND, mask >> 1)?;
    bench.reset(RECV)?;
    for req in [SEND, UNRECV] {
        bench.tick(req, 0, 0)?;
        bench.tick(req, mask, mask)?;
        if spec.word_bits > 1 {
            for bit in [1, 1 << (spec.word_bits - 1)] {
                bench.tick(req, 0, mask ^ bit)?;
                bench.tick(req, bit, mask)?;
            }
        }
    }
    for req in 1u8..if spec.allow_commit_horizon { 32 } else { 16 } {
        if req.count_ones() > 1 {
            bench.request(req, 0)?;
        }
    }
    if spec.allow_commit_horizon {
        bench.request(COMMIT, 0)?;
        for i in 0..spec.capacity {
            bench.request(SEND, i as u32 & spec.mask())?;
        }
        bench.request(COMMIT | RECV, 0)?;
        for i in 0..spec.capacity {
            if bench.request(COMMIT, 0)? != Some(i as u32 & spec.mask()) {
                return Err("commit mismatch");
            }
        }
    }
    bench.stream(2, 5)?;
    bench.stream(5, 3)?;
    bench.tick(0, 0, 0)?;
    bench.text.push_str(
        r#"    $display("PASS %d cycles", cycle);
    $finish;
  end
endmodule
"#,
    );
    Ok(bench.text)
}
