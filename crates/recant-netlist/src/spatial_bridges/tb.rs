use super::{BridgeFabric, BridgeSpec};

pub(super) fn emit(s: BridgeSpec) -> String {
    let name = s.name();
    let hi = s.word_bits - 1;
    let depth = s.depth;
    let src_period = s.ratio.dst_ticks;
    let dst_period = s.ratio.src_ticks;
    let rates = src_period
        .max(dst_period)
        .div_ceil(src_period.min(dst_period));
    let timeout = 2 * (2 * depth + 3) * (s.word_bits + 12) * (usize::from(rates) + 1);
    let last_fault = match s.fabric {
        BridgeFabric::HybridBond | BridgeFabric::Wdm => 6,
        _ => 5,
    };
    format!(
        r#"module {name}_tb;
  reg src_clk, dst_clk, rst, reverse, send_valid, recv_ready, commit_req;
  reg pad_esd_ok, lane_lock;
  reg [{hi}:0] d_t, d_f;
  reg [63:0] src_time, dst_time, stamp, previous;
  integer cycles, peak, round_trip, high_water;
  integer pushed, popped, tx_meta, tx_sync, rx_meta, rx_sync, rx_edge;
  integer before_push, before_pop, k, i;
  reg src, dst, tx, rx, push, pop, drained;
  {name} dut(.src_clk(src_clk), .dst_clk(dst_clk), .rst(rst), .reverse(reverse),
    .send_valid(send_valid), .recv_ready(recv_ready), .commit_req(commit_req),
    .pad_esd_ok(pad_esd_ok), .lane_lock(lane_lock), .d_t(d_t), .d_f(d_f));

  function [{hi}:0] word;
    input integer n;
    begin
      word = 64'h91e10da5c79e7b1d * (n + 1);
    end
  endfunction

  task reset;
    begin
      src_clk = 0; dst_clk = 0; rst = 1; reverse = 0;
      send_valid = 0; recv_ready = 0; commit_req = 0;
      pad_esd_ok = 1; lane_lock = 1; d_t = 0; d_f = 0;
      src_time = 0; dst_time = 0; cycles = 0; peak = 0;
      #1; src_clk = 1; dst_clk = 1; #1;
      if ({{dut.empty, dut.full, dut.locked, dut.fault}} !== 4'b1000) $fatal(1, "reset");
      src_clk = 0; dst_clk = 0; rst = 0; #1;
    end
  endtask

  task schedule;
    begin
      src = src_time <= dst_time;
      dst = dst_time <= src_time;
      stamp = src ? src_time : dst_time;
      if (cycles != 0) #((stamp - previous) * 4 - 3);
      previous = stamp;
      tx = reverse ? dst : src;
      rx = reverse ? src : dst;
      if (src) src_time = src_time + {src_period};
      if (dst) dst_time = dst_time + {dst_period};
    end
  endtask

  task pulse;
    begin
      src_clk = src; dst_clk = dst; #1;
      src_clk = 0; dst_clk = 0; #1;
      cycles = cycles + 1;
      if (cycles > {timeout}) $fatal(1, "timeout");
    end
  endtask

  task transfer;
    input integer n;
    input commit;
    begin
      pushed = 0; popped = 0; rx_edge = 0; drained = 0;
      tx_meta = 0; tx_sync = 0; rx_meta = 0; rx_sync = 0;
      while (!drained) begin
        schedule;
        send_valid = pushed < n;
        recv_ready = rx_edge % 5 != 0 && rx_edge % 5 != 1;
        commit_req = commit && popped == n-1;
        d_t = word(reverse ? n-1-pushed : pushed);
        d_f = ~d_t;
        #1;
        if (dut.full !== (pushed-rx_sync == {depth}) ||
            dut.empty !== (tx_sync == popped) || dut.credit !== !dut.full ||
            dut.sent !== (send_valid && !dut.full)) $fatal(1, "CDC flags %d", cycles);
        if (dut.bad !== 0 || dut.fault !== 0) $fatal(1, "unexpected fault");
        if (dut.accepted && (dut.empty || !recv_ready)) $fatal(1, "invalid receive");
        if (!dut.accepted && (dut.q_t !== 0 || dut.q_f !== 0)) $fatal(1, "idle rails");
        push = tx && dut.sent;
        pop = rx && dut.accepted;
        if (pop && (popped >= pushed || dut.q_t !== word(reverse ? n-1-popped : popped)
            || dut.q_f !== ~dut.q_t)) $fatal(1, "FIFO order %d", popped);
        drained = tx && popped == n && pushed == rx_sync;
        before_push = pushed; before_pop = popped;
        pulse;
        if (tx) begin rx_sync = rx_meta; rx_meta = before_pop; end
        if (rx) begin tx_sync = tx_meta; tx_meta = before_push; rx_edge = rx_edge+1; end
        if (push) pushed = pushed+1;
        if (pop) popped = popped+1;
        if (pushed-popped > peak) peak = pushed-popped;
        if (pushed-popped > {depth} || dut.locked !== (commit && popped == n))
          $fatal(1, "credit or lock");
      end
      send_valid = 0; recv_ready = 0; commit_req = 0;
    end
  endtask

  task corrupt;
    input integer kind;
    begin
      reset;
      send_valid = 1; d_t = 0; d_f = ~d_t;
      schedule; #1; pulse;
      send_valid = 0; recv_ready = 1; commit_req = kind == 5;
      while (!dut.accepted) begin
        schedule; #1;
        if (!dut.accepted) pulse;
      end
      if (kind == 1 || kind == 5) force dut.frame_f = 0;
      if (kind == 2) force dut.frame_t = 1;
      if (kind == 3) force dut.raw_p = 0;
      if (kind == 4) force dut.available = {overflow};
      if (kind == 6) begin pad_esd_ok = 0; lane_lock = 0; end
      #1;
      if ({{dut.accepted, dut.bad, dut.retire, dut.commit_now}} !== 4'b1100)
        $fatal(1, "fault gate %d", kind);
      src = 0; dst = 1; pulse;
      release dut.frame_f; release dut.frame_t; release dut.raw_p; release dut.available;
      pad_esd_ok = 1; lane_lock = 1; #1; pulse;
      if (dut.fault !== 1 || dut.locked !== 0 || dut.rbin !== 0 || dut.q_t !== 0 || dut.q_f !== 0)
        $fatal(1, "fault capture %d", kind);
    end
  endtask

  initial begin
    reset;
    transfer({count}, 0); reverse = 1;
    transfer({count}, 0);
    if (dut.wbin !== 0 || dut.rbin !== 0 || dut.w_sync !== 0 || dut.r_sync !== 0)
      $fatal(1, "inverse pointers");
    for (i = 0; i < {depth}; i = i+1)
      if (dut.outbound[i] !== 0 || dut.returning[i] !== 0) $fatal(1, "inverse rails");
    round_trip = cycles; high_water = peak;
    reset; transfer(1, 1);
    reverse = 1; send_valid = 1; recv_ready = 1;
    repeat (8) begin
      schedule; #1;
      if (dut.locked !== 1 || dut.sent !== 0 || dut.accepted !== 0) $fatal(1, "commit refusal");
      pulse;
    end
    for (k = 1; k <= {last_fault}; k = k+1) corrupt(k);
    $display("PASS %0d %0d", round_trip, high_water); $finish(0);
  end
endmodule
"#,
        count = 2 * depth + 3,
        overflow = depth + 1
    )
}
