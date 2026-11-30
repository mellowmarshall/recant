//! Baseline B's simulation testbench: CV32E40P ([`crate::cv32_wrap`]) on
//! a Harvard memory with the core's two OBI ports.
//!
//! One memory of `WORDS` words serves both ports. Each port grants every
//! request at once (`gnt` tied high) and answers it on the next cycle
//! (`rvalid` for one cycle, reads and writes alike), so a port takes one
//! request per cycle. The answer is driven `IN_DELAY` ps after the clock
//! edge, as in [`crate::sim`]. The run speaks [`crate::sim`]'s protocol,
//! and its log reads with [`crate::sim::SimRun`]: the `IMAGE` hash of the
//! loaded memory, the workload index from a load of `SELECT` (the
//! `+workload=N` argument), results stored to `RESULT + 4 i`, and the
//! store to `DONE`, which ends the run with the `DONE`, `RESULT` and
//! `WINDOW` lines and one `HASH` line over the whole run (`k=0`, from
//! reset release): the FNV-1a hash of every transaction, its cycle,
//! address, write enable, byte enables and written data, which a
//! gate-level run of the same image must reproduce. A fetch outside the
//! RAM (the trap vector, [`crate::cv32_wrap::TRAP`]) or an access the map
//! does not decode ends the run with an `ERROR` line.
//!
//! Retired instructions are counted from the core's `minstret` event
//! (`mhpmevent_minstret_i` of its CSR unit, one pulse per instruction
//! that leaves decode), by hierarchical name into the RTL netlist that
//! yosys-slang elaborates ([`elab_script`]): the RTL run only.
//!
//! The gate-level runs ([`crate::flow_gate_b`]) compile the same
//! testbench on the post-route netlist with [`crate::sim`]'s defines:
//! `NETLIST` (the netlist key, printed; no retired count, which comes
//! from the RTL run), `SDF` (annotate the post-route delays) and `VCD`
//! (dump the core's nets and its cells' pins, depth 2, from reset
//! release to the end). Their `HASH` line must equal the RTL run's.

use std::fmt::Write as _;
use std::path::Path;

/// The retired-instruction event, by its name in the elaborated netlist.
pub const MINSTRET: &str = r"\core_i.cs_registers_i.mhpmevent_minstret_i ";

/// The testbench source; [`testbench`] fills in the top module and the
/// event.
const TESTBENCH: &str = r#"`timescale 1ps/1ps
module tb;
  localparam integer PERIOD = `PERIOD;
  localparam integer WORDS = `WORDS;
  localparam integer RESULT_WORDS = `RESULT_WORDS;
  reg clk = 1'b0;
  reg resetn = 1'b0;
  always #(PERIOD/2) clk = ~clk;

  wire        instr_req, data_req, data_we;
  wire [31:0] instr_addr, data_addr, data_wdata;
  wire [3:0]  data_be;
  reg         instr_rvalid = 1'b0, data_rvalid = 1'b0;
  reg  [31:0] instr_rdata = 32'b0, data_rdata = 32'b0;

  @TOP@ dut (
    .clk(clk), .resetn(resetn),
    .instr_req(instr_req), .instr_gnt(1'b1), .instr_rvalid(instr_rvalid),
    .instr_addr(instr_addr), .instr_rdata(instr_rdata),
    .data_req(data_req), .data_gnt(1'b1), .data_rvalid(data_rvalid),
    .data_we(data_we), .data_be(data_be), .data_addr(data_addr),
    .data_wdata(data_wdata), .data_rdata(data_rdata));

`ifdef SDF
  initial $sdf_annotate(`SDF, dut);
`endif

  reg [31:0] mem [0:WORDS-1];
  reg [31:0] result [0:RESULT_WORDS-1];
  integer cycles = 0, fetches = 0, retired = 0, start_ps = 0, i;
  integer workload = -1;
  reg [31:0] done_n = 32'b0;
  reg running = 1'b0;
  reg [63:0] image_hash = 64'hcbf29ce484222325;
  reg [63:0] hash = 64'hcbf29ce484222325;

  initial begin
    for (i = 0; i < WORDS; i = i + 1) mem[i] = 32'b0;
    $readmemh(`IMAGE, mem);
    for (i = 0; i < WORDS; i = i + 1) image_hash = (image_hash ^ {32'b0, mem[i]}) * 64'h100000001b3;
    $display("IMAGE hash=%h", image_hash);
`ifdef NETLIST
    $display("NETLIST hash=%h", `NETLIST);
`endif
    if (!$value$plusargs("workload=%d", workload)) begin
      $display("ERROR no +workload=N argument");
      $finish;
    end
  end

  always @(posedge clk) begin
    instr_rvalid <= #(`IN_DELAY) 1'b0;
    data_rvalid <= #(`IN_DELAY) 1'b0;
    if (running) cycles <= cycles + 1;
`ifndef NETLIST
    if (running && dut.@MINSTRET@) retired <= retired + 1;
`endif
    if (resetn && instr_req) begin
      if (instr_addr >= 4*WORDS) begin
        $display("ERROR fetch outside the RAM at %08x, cycle %0d (a trap)", instr_addr, cycles);
        $finish;
      end
      instr_rvalid <= #(`IN_DELAY) 1'b1;
      instr_rdata <= #(`IN_DELAY) mem[instr_addr >> 2];
      fetches <= fetches + 1;
      hash = (hash ^ {cycles, instr_addr}) * 64'h100000001b3;
    end
    if (resetn && data_req) begin
      data_rvalid <= #(`IN_DELAY) 1'b1;
      hash = (hash ^ {cycles, data_addr}) * 64'h100000001b3;
      hash = (hash ^ {27'b0, data_we, data_be, (data_we ? data_wdata : 32'b0)}) * 64'h100000001b3;
      if (data_addr < 4*WORDS) begin
        data_rdata <= #(`IN_DELAY) mem[data_addr >> 2];
        if (data_we && data_be[0]) mem[data_addr >> 2][ 7: 0] <= data_wdata[ 7: 0];
        if (data_we && data_be[1]) mem[data_addr >> 2][15: 8] <= data_wdata[15: 8];
        if (data_we && data_be[2]) mem[data_addr >> 2][23:16] <= data_wdata[23:16];
        if (data_we && data_be[3]) mem[data_addr >> 2][31:24] <= data_wdata[31:24];
      end else if (data_we && data_be == 4'hf && data_addr >= `RESULT && data_addr < `RESULT + 4*RESULT_WORDS) begin
        result[(data_addr - `RESULT) >> 2] <= data_wdata;
      end else if (!data_we && data_addr == `SELECT) begin
        data_rdata <= #(`IN_DELAY) workload;
      end else if (data_we && data_be == 4'hf && data_addr == `DONE) begin
        running <= 1'b0;
        // the core moves on at this edge: keep the count it stored
        done_n = data_wdata;
        #1; // the counters' updates of this edge are done
        $display("DONE workload=%0d results=%0d cycles=%0d fetches=%0d retired=%0d", workload, done_n, cycles, fetches, retired);
        for (i = 0; i < done_n && i < RESULT_WORDS; i = i + 1) $display("RESULT %0d %08x", i, result[i]);
        $display("HASH k=0 start=0 cycles=%0d fetches=%0d hash=%h", cycles, fetches, hash);
        $display("WINDOW start_ps=%0d end_ps=%0d", start_ps, $time);
        $finish;
      end else begin
        $display("ERROR bad access addr=%08x we=%b be=%h", data_addr, data_we, data_be);
        $finish;
      end
    end
  end

  initial begin
    repeat (8) @(posedge clk);
    @(negedge clk);
    resetn = 1'b1;
    running = 1'b1;
    start_ps = $time;
`ifdef VCD
    $dumpfile(`VCD);
    $dumpvars(2, dut);
`endif
    repeat (`MAX_CYCLES) @(posedge clk);
    $display("ERROR timeout after %0d cycles", `MAX_CYCLES);
    $finish;
  end
endmodule
"#;

/// The testbench source, with the wrapper ([`crate::cv32_wrap::TOP`]) and
/// the event [`MINSTRET`].
pub fn testbench() -> String {
    TESTBENCH
        .replace("@TOP@", crate::cv32_wrap::TOP)
        .replace("@MINSTRET@", MINSTRET)
}

/// The yosys script that elaborates the RTL for simulation: the core and
/// the wrapper read with yosys-slang (the clock-gating cell from the flop
/// Liberty file `seq`, as a black box), processes made into flops and
/// latches, bit-wise multiplexers (`$bwmux`, which Icarus does not know)
/// made into gates, checked, and written as one flat Verilog module.
pub fn elab_script(rtl: &crate::synth::Rtl, seq: &Path, out: &Path) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "read_liberty -lib {}", seq.display());
    s.push_str(&crate::synth::front_end(rtl));
    s.push_str("proc\nbwmuxmap\nopt_clean\ncheck -assert\n");
    let _ = writeln!(s, "write_verilog -noattr {}", out.display());
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn testbench_instantiates_the_wrapper_and_counts_minstret() {
        let tb = testbench();
        assert!(tb.contains("cv32_top dut ("));
        assert!(tb.contains(r"dut.\core_i.cs_registers_i.mhpmevent_minstret_i ) retired"));
        assert!(!tb.contains("@TOP@") && !tb.contains("@MINSTRET@"));
    }
}
