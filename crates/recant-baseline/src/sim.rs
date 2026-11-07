//! The simulation testbench and its output.
//!
//! One testbench serves the RTL run and the gate-level runs. It holds the
//! core with its memory (`WORDS` words, one-cycle reads and writes), loads the
//! firmware image, releases reset on a falling edge and counts cycles from
//! there. The memory drives the core's inputs `IN_DELAY` ps after the
//! clock edge (the SDC input delay), as the timing analysis assumed; at
//! the edge itself they would race the clock tree of the timed netlist.
//! A load from `SELECT` returns the workload index given as the run's
//! `+workload=N` argument, so one compiled simulation runs every workload;
//! a store to `RESULT + 4 i` records result `i` (`i < RESULT_WORDS`); a
//! store to `DONE` ends the run. The flow defines `WORDS`, `RESULT`,
//! `RESULT_WORDS`, `DONE` and `SELECT` from [`crate::memory_map`]. The VCD
//! holds the core's nets and the pins of its cells (depth 2): OpenSTA's
//! `read_vcd` annotates pins by name. Defines select the variant:
//!
//! - `PARAMS`: the core's parameter override (the RTL run; the netlist
//!   has them built in);
//! - `RISCV_FORMAL`: count retired instructions from PicoRV32's `rvfi_valid`
//!   (RTL only: the formal port is not synthesized), and histogram them by
//!   [`crate::mix::key`] (the key's fields come from [`crate::mix`]): the
//!   opcode, `funct3`, instruction bits 30 and 25, and whether the next PC
//!   is other than PC + 4 (`rvfi_pc_wdata`);
//!   printed as `INSN key count` lines (the testbench knows no instruction
//!   class: [`crate::mix`] classifies the keys);
//! - `SPAN_LO`, `SPAN_HI` (with `RISCV_FORMAL`): also count the retired
//!   instructions whose PC is in `[SPAN_LO, SPAN_HI)`, printed as
//!   `SPAN retired=N` (one function's code: [`crate::kernel`]);
//! - `MAX_CYCLES`: the run fails after this many cycles;
//! - `VCD`: dump to this file (relative to the run's directory), from
//!   reset release to the end;
//! - `SDF`: annotate the netlist with this SDF file;
//! - `CKPT` (RTL): take the checkpoints of [`crate::sample`] after the
//!   cycles listed in the `+ckpt=FILE` argument (`+ckpts=N` of them):
//!   `ckptK.mem` (the memory), `ckptK.state` (the PC, then x1 to x31), a
//!   `CKPT` line, and a `HASH` line over the next `WARMUP` + `WINDOW`
//!   cycles;
//! - `RESUME` (gate level): load checkpoint `+mem=`, `+state=`, serve the
//!   stub `+stub=` from the reset address and the registers from the
//!   `STATE` port, then hash the same span as the RTL run, dump the last
//!   `WINDOW` cycles to `VCD` and stop (a `HASH` and a `WINDOW` line).
//!
//! Every run first prints the FNV-1a hash of the memory it loaded (an
//! `IMAGE` line), which ties the run to a firmware image.
//!
//! The core fetches one instruction more than it retires for each taken
//! branch, so the retired count comes from the RTL run; the gate-level run
//! must then match the RTL run cycle for cycle and fetch for fetch.

use crate::{mix, sample};

/// The testbench source, with the instruction key's width, expression and
/// count still to fill in ([`testbench`]).
const TESTBENCH: &str = r#"`timescale 1ps/1ps
module tb;
  localparam integer PERIOD = `PERIOD;
  localparam integer WORDS = `WORDS;
  localparam integer RESULT_WORDS = `RESULT_WORDS;
  reg clk = 1'b0;
  reg resetn = 1'b0;
  always #(PERIOD/2) clk = ~clk;

  wire        mem_valid, mem_instr, mem_la_read, mem_la_write, trap, pcpi_valid;
  reg         mem_ready = 1'b0;
  wire [31:0] mem_addr, mem_wdata, mem_la_addr, mem_la_wdata;
  wire [31:0] pcpi_insn, pcpi_rs1, pcpi_rs2, eoi;
  wire [3:0]  mem_wstrb, mem_la_wstrb;
  reg  [31:0] mem_rdata = 32'b0;
`ifdef RISCV_FORMAL
  wire rvfi_valid;
  wire [31:0] rvfi_insn, rvfi_pc_rdata, rvfi_pc_wdata;
  // crate::mix::key: instruction fields and whether it did not fall
  // through to PC + 4
  wire [@KEY_BITS@-1:0] insn_key = @KEY_EXPR@;
  integer insn_count [0:@KEY_COUNT@-1];
  integer k;
  initial for (k = 0; k < @KEY_COUNT@; k = k + 1) insn_count[k] = 0;
`endif

  picorv32 `PARAMS dut (
    .clk(clk), .resetn(resetn), .trap(trap),
    .mem_valid(mem_valid), .mem_instr(mem_instr), .mem_ready(mem_ready),
    .mem_addr(mem_addr), .mem_wdata(mem_wdata), .mem_wstrb(mem_wstrb), .mem_rdata(mem_rdata),
    .mem_la_read(mem_la_read), .mem_la_write(mem_la_write), .mem_la_addr(mem_la_addr),
    .mem_la_wdata(mem_la_wdata), .mem_la_wstrb(mem_la_wstrb),
    .pcpi_valid(pcpi_valid), .pcpi_insn(pcpi_insn), .pcpi_rs1(pcpi_rs1), .pcpi_rs2(pcpi_rs2),
    .pcpi_wr(1'b0), .pcpi_rd(32'b0), .pcpi_wait(1'b0), .pcpi_ready(1'b0),
    .irq(32'b0), .eoi(eoi)
`ifdef RISCV_FORMAL
    , .rvfi_valid(rvfi_valid), .rvfi_insn(rvfi_insn), .rvfi_pc_rdata(rvfi_pc_rdata),
    .rvfi_pc_wdata(rvfi_pc_wdata)
`endif
  );

`ifdef SDF
  initial $sdf_annotate(`SDF, dut);
`endif

  reg [31:0] mem [0:WORDS-1];
  reg [31:0] result [0:RESULT_WORDS-1];
  integer cycles = 0, fetches = 0, retired = 0, start_ps = 0, i;
  integer workload = -1;
  reg running = 1'b0;
`ifdef SPAN_LO
  integer span = 0;
`endif
  // crate::sample: the transactions of a checkpoint's warm-up and window
  reg [63:0] image_hash = 64'hcbf29ce484222325;
  reg [63:0] hash = 64'hcbf29ce484222325;
  reg hashing = 1'b0;
  integer hash_k = 0, hash_start = 0, hash_fetches = 0;
  reg [8*1024-1:0] path;
`ifdef CKPT
  // checkpoint k at the first jump target fetched after cycle ckpt_at[k]
  // (the fetch after a jal or jalr: the core prefetches during other
  // instructions, but resolves a jump before the next fetch, as after the
  // resume stub's jal), written one cycle later (the jump's register
  // write is done), confirmed when the fetched instruction retires
  reg [63:0] ckpt_at [0:63];
  reg [31:0] ckpt_state [0:31];
  integer ckpts = 0, ck = 0;
  reg ck_armed = 1'b0, ck_write = 1'b0, after_jump = 1'b0;
  reg [31:0] ck_pc = 32'b0;
`endif
`ifdef RESUME
  // the checkpoint's PC and registers (state[0] is the PC) and the stub
  // that loads them from the STATE port and jumps to the PC
  reg [31:0] state [0:31];
  reg [31:0] stub [0:@STUB_WORDS@-1];
  reg in_stub = 1'b1, jal_fetched = 1'b0;
`endif

  initial begin
    for (i = 0; i < WORDS; i = i + 1) mem[i] = 32'b0;
`ifdef RESUME
    if (!$value$plusargs("mem=%s", path)) begin $display("ERROR no +mem="); $finish; end
    $readmemh(path, mem);
    if (!$value$plusargs("state=%s", path)) begin $display("ERROR no +state="); $finish; end
    $readmemh(path, state);
    if (!$value$plusargs("stub=%s", path)) begin $display("ERROR no +stub="); $finish; end
    $readmemh(path, stub);
`else
    $readmemh(`IMAGE, mem);
`endif
    for (i = 0; i < WORDS; i = i + 1) image_hash = (image_hash ^ {32'b0, mem[i]}) * 64'h100000001b3;
    $display("IMAGE hash=%h", image_hash);
`ifdef CKPT
    if ($value$plusargs("ckpts=%d", ckpts) && ckpts > 0) begin
      if (!$value$plusargs("ckpt=%s", path)) begin $display("ERROR no +ckpt="); $finish; end
      $readmemh(path, ckpt_at);
    end
`endif
    if (!$value$plusargs("workload=%d", workload)) begin
      $display("ERROR no +workload=N argument");
      $finish;
    end
  end

  always @(posedge clk) begin
    mem_ready <= #(`IN_DELAY) 1'b0;
    if (running) cycles <= cycles + 1;
    if (hashing && cycles - hash_start == `WARMUP) begin
`ifdef RESUME
      $dumpfile(`VCD);
      $dumpvars(2, dut);
`endif
    end
    if (hashing && cycles - hash_start == `WARMUP + `WINDOW) begin
      hashing = 1'b0;
      $display("HASH k=%0d start=%0d cycles=%0d fetches=%0d hash=%h", hash_k, hash_start, cycles - hash_start, hash_fetches, hash);
`ifdef RESUME
      #1;
      $display("WINDOW start_ps=%0d end_ps=%0d", start_ps, $time);
      $finish;
`endif
    end
`ifdef CKPT
    if (ck_write) begin
      ck_write <= 1'b0;
      for (i = 1; i < 32; i = i + 1) ckpt_state[i] = dut.cpuregs[i];
      ckpt_state[0] = ck_pc;
      $sformat(path, "ckpt%0d.state", ck);
      $writememh(path, ckpt_state);
      $sformat(path, "ckpt%0d.mem", ck);
      $writememh(path, mem);
    end
    if (ck_armed && rvfi_valid) begin
      if (rvfi_pc_rdata == ck_pc) begin
        $display("CKPT k=%0d cycle=%0d pc=%08x", ck, hash_start, ck_pc);
        ck_armed = 1'b0;
        ck = ck + 1;
      end else if (rvfi_pc_wdata != ck_pc) begin
        ck_armed = 1'b0;
        hashing = 1'b0;
      end
    end
`endif
    if (resetn && mem_valid && !mem_ready) begin
      mem_ready <= #(`IN_DELAY) 1'b1;
      if (mem_instr) fetches <= fetches + 1;
`ifdef CKPT
      if (ck < ckpts && !ck_armed && !hashing && mem_instr && after_jump && cycles >= ckpt_at[ck]) begin
        ck_armed = 1'b1;
        ck_pc = mem_addr;
        ck_write <= 1'b1;
        hashing = 1'b1;
        hash_k = ck;
        hash_start = cycles;
        hash_fetches = 0;
        hash = 64'hcbf29ce484222325;
      end
      // jal 1101111, jalr 1100111
      if (mem_instr) after_jump = mem_addr < 4*WORDS && mem[mem_addr >> 2][6:0] == 7'b1101111
                                  || mem_addr < 4*WORDS && mem[mem_addr >> 2][6:0] == 7'b1100111;
`endif
`ifdef RESUME
      if (in_stub && mem_instr && jal_fetched && mem_addr == state[0]) begin
        in_stub = 1'b0;
        hashing = 1'b1;
        hash_start = cycles;
        if (!$value$plusargs("k=%d", hash_k)) hash_k = -1;
      end
`endif
      if (hashing) begin
        hash = (hash ^ {cycles - hash_start, mem_addr}) * 64'h100000001b3;
        hash = (hash ^ {27'b0, mem_instr, mem_wstrb, (mem_wstrb != 4'b0 ? mem_wdata : 32'b0)}) * 64'h100000001b3;
        if (mem_instr) hash_fetches = hash_fetches + 1;
      end
      if (0) begin
`ifdef RESUME
      end else if (in_stub && mem_instr) begin
        mem_rdata <= #(`IN_DELAY) stub[mem_addr >> 2];
        if (mem_addr >> 2 == @STUB_WORDS@ - 1) jal_fetched = 1'b1;
      end else if (mem_wstrb == 4'h0 && mem_addr >= `STATE && mem_addr < `STATE + 128) begin
        mem_rdata <= #(`IN_DELAY) state[(mem_addr - `STATE) >> 2];
`endif
      end else if (mem_addr < 4*WORDS) begin
        mem_rdata <= #(`IN_DELAY) mem[mem_addr >> 2];
        if (mem_wstrb[0]) mem[mem_addr >> 2][ 7: 0] <= mem_wdata[ 7: 0];
        if (mem_wstrb[1]) mem[mem_addr >> 2][15: 8] <= mem_wdata[15: 8];
        if (mem_wstrb[2]) mem[mem_addr >> 2][23:16] <= mem_wdata[23:16];
        if (mem_wstrb[3]) mem[mem_addr >> 2][31:24] <= mem_wdata[31:24];
      end else if (mem_wstrb == 4'hf && mem_addr >= `RESULT && mem_addr < `RESULT + 4*RESULT_WORDS) begin
        result[(mem_addr - `RESULT) >> 2] <= mem_wdata;
      end else if (mem_wstrb == 4'h0 && mem_addr == `SELECT) begin
        mem_rdata <= #(`IN_DELAY) workload;
      end else if (mem_wstrb == 4'hf && mem_addr == `DONE) begin
`ifdef RESUME
        $display("ERROR the workload ended in window %0d", hash_k);
        $finish;
`endif
        running <= 1'b0;
        #1; // the counters' updates of this edge are done
        $display("DONE workload=%0d results=%0d cycles=%0d fetches=%0d retired=%0d", workload, mem_wdata, cycles, fetches, retired);
        for (i = 0; i < mem_wdata && i < RESULT_WORDS; i = i + 1) $display("RESULT %0d %08x", i, result[i]);
`ifdef RISCV_FORMAL
        for (i = 0; i < @KEY_COUNT@; i = i + 1) if (insn_count[i] != 0) $display("INSN %0d %0d", i, insn_count[i]);
`endif
`ifdef SPAN_LO
        $display("SPAN retired=%0d", span);
`endif
        $display("WINDOW start_ps=%0d end_ps=%0d", start_ps, $time);
        $finish;
      end else begin
        $display("ERROR bad access addr=%08x wstrb=%h", mem_addr, mem_wstrb);
        $finish;
      end
    end
    if (resetn && trap) begin
      $display("ERROR trap at cycle %0d", cycles);
      $finish;
    end
  end
`ifdef RISCV_FORMAL
  always @(posedge clk) if (rvfi_valid) begin
    retired <= retired + 1;
    insn_count[insn_key] <= insn_count[insn_key] + 1;
  end
`endif
`ifdef SPAN_LO
  always @(posedge clk)
    if (rvfi_valid && rvfi_pc_rdata >= `SPAN_LO && rvfi_pc_rdata < `SPAN_HI) span <= span + 1;
`endif

  initial begin
    repeat (8) @(posedge clk);
    @(negedge clk);
    resetn = 1'b1;
    running = 1'b1;
    start_ps = $time;
`ifdef VCD
`ifndef RESUME
    $dumpfile(`VCD);
    $dumpvars(2, dut);
`endif
`endif
    repeat (`MAX_CYCLES) @(posedge clk);
    $display("ERROR timeout after %0d cycles", `MAX_CYCLES);
    $finish;
  end
endmodule
"#;

/// The testbench source: [`TESTBENCH`] with the instruction key of
/// [`crate::mix`] ([`mix::KEY_FIELDS`]) filled in.
pub fn testbench() -> String {
    TESTBENCH
        .replace("@KEY_BITS@", &mix::KEY_BITS.to_string())
        .replace(
            "@KEY_EXPR@",
            &mix::key_verilog("rvfi_insn", "rvfi_pc_wdata != rvfi_pc_rdata + 32'd4"),
        )
        .replace("@KEY_COUNT@", &(1u32 << mix::KEY_BITS).to_string())
        .replace("@STUB_WORDS@", &sample::STUB_WORDS.to_string())
}

/// The defines every compile of the testbench takes: the clock, the
/// memory map, the image to load, the cycle limit, and the sampling
/// window ([`crate::sample`]).
pub fn base_defines(image: &std::path::Path, max_cycles: u64) -> Vec<String> {
    use crate::{design, memory_map};
    let in_delay = (design::IO_DELAY * f64::from(design::PERIOD_PS)).round();
    vec![
        format!("PERIOD={}", design::PERIOD_PS),
        format!("IN_DELAY={in_delay}"),
        format!("WORDS={}", memory_map::MEMORY_BYTES / 4),
        format!("RESULT=32'h{:08x}", memory_map::RESULT),
        format!("RESULT_WORDS={}", memory_map::RESULT_WORDS),
        format!("DONE=32'h{:08x}", memory_map::DONE),
        format!("SELECT=32'h{:08x}", memory_map::SELECT),
        format!("IMAGE=\"{}\"", image.display()),
        format!("MAX_CYCLES={max_cycles}"),
        format!("WARMUP={}", crate::sample::WARMUP_CYCLES),
        format!("WINDOW={}", crate::sample::WINDOW_CYCLES),
        format!("STATE=32'h{:08x}", crate::sample::STATE),
    ]
}

/// The RTL run's `PARAMS` define: the core's parameters
/// ([`crate::design::CORE_PARAMS`]).
pub fn rtl_params() -> String {
    let params: Vec<String> = crate::design::CORE_PARAMS
        .iter()
        .map(|(k, v)| format!(".{k}({v})"))
        .collect();
    format!("PARAMS=#({})", params.join(","))
}

/// What one simulation run reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimRun {
    /// The workload index the run selected; `None` in logs of slice 1,
    /// which ran one workload.
    pub workload: Option<u64>,
    /// Clock cycles from reset release to the done store, inclusive.
    pub cycles: u64,
    /// Instruction fetches the memory served.
    pub fetches: u64,
    /// Retired instructions (`rvfi_valid`); 0 when not counted.
    pub retired: u64,
    /// The stored results, in order.
    pub results: Vec<u32>,
    /// The measured window, in ps: reset release and the done store.
    pub window_ps: (u64, u64),
    /// The retired instructions by [`crate::mix::key`], ascending; empty
    /// when not counted (gate-level runs).
    pub insns: Vec<(u16, u64)>,
    /// The retired instructions in the `SPAN_LO`..`SPAN_HI` range, when
    /// the run counted them.
    pub span: Option<u64>,
}

fn field(line: &str, key: &str) -> Option<u64> {
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
}

impl SimRun {
    /// Read the testbench's output; an `ERROR` line or a missing `DONE` or
    /// `WINDOW` line is an error.
    pub fn parse(log: &str) -> Result<Self, String> {
        if let Some(e) = log.lines().find(|l| l.starts_with("ERROR")) {
            return Err(e.to_string());
        }
        let done = log
            .lines()
            .find(|l| l.starts_with("DONE "))
            .ok_or("no DONE line")?;
        let window = log
            .lines()
            .find(|l| l.starts_with("WINDOW "))
            .ok_or("no WINDOW line")?;
        let get = |l: &str, k: &str| field(l, k).ok_or(format!("no {k} in {l:?}"));
        let mut results = Vec::new();
        for l in log.lines().filter_map(|l| l.strip_prefix("RESULT ")) {
            let hex = l
                .split_whitespace()
                .nth(1)
                .ok_or("RESULT without a value")?;
            results.push(u32::from_str_radix(hex, 16).map_err(|e| format!("RESULT {hex}: {e}"))?);
        }
        if results.len() as u64 != get(done, "results")? {
            return Err(format!("{} RESULT lines for {done:?}", results.len()));
        }
        let mut insns = Vec::new();
        for l in log.lines().filter_map(|l| l.strip_prefix("INSN ")) {
            let bad = || format!("bad INSN line {l:?}");
            let (key, n) = l.split_once(' ').ok_or_else(bad)?;
            insns.push((
                key.parse().map_err(|_| bad())?,
                n.parse().map_err(|_| bad())?,
            ));
        }
        insns.sort_unstable();
        Ok(SimRun {
            workload: field(done, "workload"),
            cycles: get(done, "cycles")?,
            fetches: get(done, "fetches")?,
            retired: get(done, "retired")?,
            results,
            window_ps: (get(window, "start_ps")?, get(window, "end_ps")?),
            insns,
            span: log
                .lines()
                .find(|l| l.starts_with("SPAN "))
                .map(|l| get(l, "retired"))
                .transpose()?,
        })
    }
}

/// Icarus's SDF, VPI and other error or warning messages in a simulation
/// log (stdout and stderr), counted by message, in first-seen order. An
/// SDF message keeps its severity and drops its file position
/// (`SDF ERROR: f.sdf:17: text` counts as `SDF ERROR: text`); the
/// indented detail lines after a VPI error are not messages.
pub fn sdf_messages(log: &str) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for l in log.lines() {
        let msg = if let Some(k) = l.find("VPI error:") {
            l[k..].to_string()
        } else if let Some(rest) = l.strip_prefix("SDF ") {
            let (severity, text) = rest.split_once(": ").unwrap_or((rest, ""));
            format!(
                "SDF {severity}: {}",
                text.rsplit(": ").next().unwrap_or(text)
            )
        } else if ["Error", "ERROR:", "Warning", "WARNING:", "VPI"]
            .iter()
            .any(|p| l.starts_with(p))
        {
            l.to_string()
        } else {
            continue;
        };
        match out.iter_mut().find(|(m, _)| *m == msg) {
            Some((_, n)) => *n += 1,
            None => out.push((msg, 1)),
        }
    }
    out
}

/// The share of the SDF's `INTERCONNECT` delays Icarus may fail to attach
/// (nets of top-level ports, which Icarus cannot hold a delay on).
pub const MAX_INTERCONNECT_MISSES: f64 = 0.02;

/// The messages of an SDF-annotated run that are not on the allowlist, as
/// failure texts; `interconnects` is the SDF's `INTERCONNECT` count.
/// Allowed: at most two `Chosen value not defined` (the SDF header's
/// `VOLTAGE` and `TEMPERATURE` lines have no typical value), and the two
/// intermodpath messages each up to [`MAX_INTERCONNECT_MISSES`] of the
/// interconnects. Each missed interconnect is reported either with a VPI
/// insert error or, for a net Icarus has no handle on (a tie cell driving
/// an output port), with `Error: Could not find net`; that error is allowed
/// as often as it explains a miss (find misses minus insert errors), and a
/// stray one rejects the run. Anything else rejects the run.
pub fn sdf_rejects(messages: &[(String, usize)], interconnects: usize) -> Vec<String> {
    const FIND_MISS: &str = "SDF ERROR: Could not find intermodpath!";
    const INSERT_MISS: &str = "VPI error: Could not insert intermodpath!";
    const NET_MISS: &str = "Error: Could not find net. Did you run iverilog with '-ginterconnect'?";
    let limit = (MAX_INTERCONNECT_MISSES * interconnects as f64).floor() as usize;
    let count = |m: &str| messages.iter().find(|(k, _)| k == m).map_or(0, |&(_, n)| n);
    let net_misses = count(FIND_MISS).saturating_sub(count(INSERT_MISS));
    let mut out = Vec::new();
    for (msg, n) in messages {
        let allowed = match msg.as_str() {
            "SDF ERROR: Chosen value not defined." => 2,
            FIND_MISS | INSERT_MISS => limit,
            NET_MISS => net_misses,
            _ => 0,
        };
        if *n > allowed {
            out.push(format!("{n} x {msg:?} (allowed {allowed})"));
        }
    }
    out
}
