use super::{BridgeFabric, BridgeSpec};
use std::fmt::Write;

pub(super) fn flip_flops(s: BridgeSpec) -> usize {
    let pointers = 8 * (s.depth.ilog2() as usize + 1);
    let banks = 2 * s.depth * (2 * s.word_bits + 1);
    let serial = if s.fabric == BridgeFabric::SerDes {
        2 * (2 * s.word_bits + s.word_bits.ilog2() as usize + 1)
    } else {
        0
    };
    pointers + banks + serial + 9
}

fn sync(out: &mut String, clock: &str, name: &str, input: &str, width: usize) {
    let hi = width - 1;
    let _ = writeln!(
        out,
        "  reg [{hi}:0] {name}_meta;
  reg [{hi}:0] {name}_sync;
  always @(posedge {clock}_clk) {name}_meta <= rst ? 0 : {input};
  always @(posedge {clock}_clk) {name}_sync <= rst ? 0 : {name}_meta;"
    );
}

fn pointer(out: &mut String, p: &str, clock: &str, other: &str, hi: usize) {
    let _ = writeln!(
        out,
        "  reg [{hi}:0] {p}bin;
  reg [{hi}:0] {p}gray;"
    );
    sync(out, other, p, &format!("{p}gray"), hi + 1);
    let _ = writeln!(out, "  wire [{hi}:0] {p}_seen;");
    for bit in 0..=hi {
        let _ = writeln!(out, "  assign {p}_seen[{bit}] = ^{p}_sync[{hi}:{bit}];");
    }
    let advance = if p == "w" {
        "reverse ? retire : sent"
    } else {
        "reverse ? sent : retire"
    };
    let _ = writeln!(
        out,
        "  wire [{hi}:0] {p}_step = reverse ? {p}bin - 1'b1 : {p}bin + 1'b1;
  wire [{hi}:0] {p}_next = ({advance}) ? {p}_step : {p}bin;
  always @(posedge {clock}_clk) {p}bin <= rst ? 0 : {p}_next;
  always @(posedge {clock}_clk) {p}gray <= rst ? 0 : {p}_next ^ ({p}_next >> 1);"
    );
}

fn storage(out: &mut String, s: BridgeSpec, back: bool) {
    let (bank, clock, mode, write, read) = if back {
        ("returning", "dst", "reverse", "r_step", "w_step")
    } else {
        ("outbound", "src", "!reverse", "wbin", "rbin")
    };
    let last = s.depth - 1;
    let hi = 2 * s.word_bits;
    let _ = writeln!(
        out,
        "  reg [{hi}:0] {bank} [0:{last}];
  genvar {bank}_i;
  generate
    for ({bank}_i = 0; {bank}_i <= {last}; {bank}_i = {bank}_i + 1) begin : {bank}_slots
      always @(posedge {clock}_clk) begin
        if (rst) {bank}[{bank}_i] <= 0;
        else if ({mode} && sent && ({write} & {last}) == {bank}_i)
          {bank}[{bank}_i] <= {{~^d_t, d_t, d_f}};
        else if ({mode} && used == 0) {bank}[{bank}_i] <= 0;
      end
    end
  endgenerate
  wire [{hi}:0] {bank}_data = {bank}[{read} & {last}];"
    );
}

fn serial(out: &mut String, s: BridgeSpec, back: bool) {
    let (tag, clock, mode) = if back {
        ("rev", "src", "reverse")
    } else {
        ("fwd", "dst", "!reverse")
    };
    let bits = s.word_bits;
    let top = bits - 1;
    let index = bits.ilog2();
    let _ = writeln!(
        out,
        "  reg [{index}:0] {tag}_index;
  reg [{top}:0] {tag}_t;
  reg [{top}:0] {tag}_f;
  wire {tag}_last = {tag}_index == {bits};
  wire {tag}_lane_t = {tag}_last ? raw_p : raw_t[{tag}_index];
  wire {tag}_lane_f = {tag}_last ? !raw_p : raw_f[{tag}_index];
  always @(posedge {clock}_clk) begin
    if (rst || ({mode} && retire)) begin
      {tag}_index <= 0;
      {tag}_t <= 0;
      {tag}_f <= 0;
    end else if ({mode} && !empty && !{tag}_last && !fault) begin
      {tag}_t[{tag}_index] <= {tag}_lane_t;
      {tag}_f[{tag}_index] <= {tag}_lane_f;
      {tag}_index <= {tag}_index + 1'b1;
    end
  end"
    );
}

fn framing(out: &mut String, s: BridgeSpec) {
    let bits = s.word_bits;
    let top = bits - 1;
    let _ = writeln!(
        out,
        "  wire [{top}:0] raw_t, raw_f;
  wire raw_p;
  assign {{raw_p, raw_t, raw_f}} = reverse ? returning_data : outbound_data;
  wire [{top}:0] frame_t, frame_f;
  wire frame_p, complete, link_ok;"
    );
    match s.fabric {
        BridgeFabric::Wire => out.push_str(
            "  assign {frame_p, frame_t, frame_f} = {raw_p, raw_t, raw_f};
  assign link_ok = 1'b1;
",
        ),
        BridgeFabric::HybridBond => {
            let _ = writeln!(
                out,
                "  wire [{}:0] micro_bump = {{raw_p, raw_t, raw_f}};
  assign {{frame_p, frame_t, frame_f}} = pad_esd_ok ? micro_bump : 0;
  assign link_ok = pad_esd_ok;",
                2 * bits
            );
        }
        BridgeFabric::SerDes => {
            serial(out, s, false);
            serial(out, s, true);
            out.push_str(
                "  assign complete = reverse ? rev_last : fwd_last;
  assign frame_t = reverse ? rev_t : fwd_t;
  assign frame_f = reverse ? rev_f : fwd_f;
  assign frame_p = reverse ? rev_lane_t : fwd_lane_t;
  assign link_ok = frame_p ^ (reverse ? rev_lane_f : fwd_lane_f);
",
            );
            return;
        }
        BridgeFabric::Wdm => {
            let _ = writeln!(
                out,
                "  wire [{}:0] wavelength;
  assign wavelength[{}] = raw_p;
  assign frame_p = wavelength[{}];",
                2 * bits,
                2 * bits,
                2 * bits
            );
            for i in 0..bits {
                let low = 2 * i;
                let high = low + 1;
                let _ = writeln!(
                    out,
                    "  assign wavelength[{high}:{low}] = {{raw_t[{i}], raw_f[{i}]}};
  assign {{frame_t[{i}], frame_f[{i}]}} = wavelength[{high}:{low}];"
                );
            }
            out.push_str("  assign link_ok = lane_lock;\n");
        }
    }
    out.push_str("  assign complete = 1'b1;\n");
}

pub(super) fn emit(s: BridgeSpec) -> String {
    let top = s.word_bits - 1;
    let hi = s.depth.ilog2() as usize;
    let depth = s.depth;
    let mut out = format!(
        "`default_nettype none
module {}(
  input src_clk, input dst_clk, input rst, input reverse,
  input send_valid, input recv_ready, input commit_req,
  input pad_esd_ok, input lane_lock,
  input [{top}:0] d_t, input [{top}:0] d_f,
  output [{top}:0] q_t, output [{top}:0] q_f,
  output full, output empty, output credit, output sent,
  output accepted, output bad, output fault, output reg locked
);
  wire retire;
  reg src_fault;
  reg dst_fault;
",
        s.name()
    );
    pointer(&mut out, "w", "src", "dst", hi);
    pointer(&mut out, "r", "dst", "src", hi);
    sync(&mut out, "src", "lock", "locked", 1);
    sync(&mut out, "src", "stop_src", "dst_fault", 1);
    sync(&mut out, "dst", "stop_dst", "src_fault", 1);
    let _ = writeln!(
        out,
        "  wire [{hi}:0] src_count = wbin - r_seen;
  wire [{hi}:0] dst_count = w_seen - rbin;
  wire [{hi}:0] used = reverse ? dst_count : src_count;
  wire [{}:0] available = reverse ? src_count : dst_count;
  assign full = used >= {depth};
  assign empty = available == 0;
  wire src_halt = src_fault || stop_src_sync;
  wire dst_halt = dst_fault || stop_dst_sync;
  assign credit = !rst && !full && (reverse ? !locked && !dst_halt : !src_halt);
  assign sent = send_valid && credit;
  assign fault = reverse ? src_halt : dst_halt;",
        hi + 1
    );
    storage(&mut out, s, false);
    storage(&mut out, s, true);
    framing(&mut out, s);
    let _ = writeln!(
        out,
        "  wire valid = !rst && !empty && complete && !(reverse && lock_sync);
  wire rail_error = !(&(frame_t ^ frame_f));
  wire parity_error = !(^{{frame_t, frame_p}});
  assign bad = fault || available > {depth} || (valid && (rail_error || parity_error || !link_ok));
  assign accepted = valid && recv_ready && !fault;
  assign retire = accepted && !bad;
  assign q_t = retire ? frame_t : 0;
  assign q_f = retire ? frame_f : 0;
  wire commit_now = commit_req && accepted && !bad;
  always @(posedge dst_clk) locked <= rst ? 0 : locked || (!reverse && commit_now);
  always @(posedge dst_clk) dst_fault <= rst ? 0 : dst_fault || (!reverse && bad);
  always @(posedge src_clk) src_fault <= rst ? 0 : src_fault || (reverse && bad);
endmodule
`default_nettype wire"
    );
    out
}
