use super::BridgeSpec;
use crate::physical_spec::PhysicalTargetSpec;

/// Emit a synchronously reset ring with one register bank per slot. Requests
/// are sampled on the bridge clock after endpoint synchronization. The four
/// credit flags are independent of the request. Sample accepted and q_t/q_c
/// just before the rising edge. Only successful removals drive output rails.
pub fn emit_bridge_verilog(spec: &BridgeSpec) -> Result<String, &'static str> {
    spec.validate()?;
    let (port, commit) = if spec.allow_commit_horizon {
        ("input commit_en, ", "commit_en")
    } else {
        ("", "1'b0")
    };
    let name = &spec.name;
    let bits = spec.word_bits - 1;
    let last = spec.capacity - 1;
    let ptr = spec.pointer_bits() - 1;
    let cnt = spec.count_bits() - 1;
    Ok(format!(
        r#"/* {status} {src} to {dst} via {link} */
module recant_spsc_bridge_{name}(
  input clk, input rst,
  input send_en, input recv_en, input unsend_en, input unrecv_en,
  {port}input [{bits}:0] d_t, d_c,
  output can_send, can_recv, can_unsend, can_unrecv, accepted,
  output [{bits}:0] q_t, q_c
);
  reg [{ptr}:0] head, tail;
  reg [{cnt}:0] count;
  reg [{bits}:0] slot_t [0:{last}];
  reg [{bits}:0] slot_c [0:{last}];

  assign can_send = count < {capacity};
  assign can_recv = count != 0;
  assign can_unsend = can_recv;
  assign can_unrecv = can_send;

  wire [4:0] request = {{{commit}, unrecv_en, unsend_en, recv_en, send_en}};
  wire rails_ok = &(d_t ^ d_c);
  wire push = request == 5'b00001 && can_send && rails_ok;
  wire pop = request == 5'b00010 && can_recv;
  wire retreat = request == 5'b00100 && can_unsend;
  wire restore = request == 5'b01000 && can_unrecv && rails_ok;
  wire deliver = request == 5'b10000 && can_recv;
  wire insert_word = push || restore;
  wire remove_word = pop || retreat || deliver;
  assign accepted = !rst && (insert_word || remove_word);

  wire [{ptr}:0] prev_head = head == 0 ? {last} : head - 1'b1;
  wire [{ptr}:0] prev_tail = tail == 0 ? {last} : tail - 1'b1;
  wire [{ptr}:0] read_slot = retreat ? prev_tail : head;
  wire [{ptr}:0] write_slot = restore ? prev_head : tail;
  assign q_t = !rst && remove_word ? slot_t[read_slot] : 0;
  assign q_c = !rst && remove_word ? slot_c[read_slot] : 0;

  genvar i;
  generate
    for (i = 0; i < {capacity}; i = i + 1) begin : storage
      always @(posedge clk) begin
        if (rst || (remove_word && read_slot == i)) begin
          slot_t[i] <= 0;
          slot_c[i] <= 0;
        end else if (insert_word && write_slot == i) begin
          slot_t[i] <= d_t;
          slot_c[i] <= d_c;
        end
      end
    end
  endgenerate

  always @(posedge clk) begin
    if (rst) begin
      head <= 0;
      tail <= 0;
      count <= 0;
    end else if (accepted) begin
      if (push) tail <= tail == {last} ? 0 : tail + 1'b1;
      if (pop || deliver) head <= head == {last} ? 0 : head + 1'b1;
      if (retreat) tail <= prev_tail;
      if (restore) head <= prev_head;
      count <= insert_word ? count + 1'b1 : count - 1'b1;
    end
  end
endmodule
"#,
        status = PhysicalTargetSpec::PROVENANCE,
        src = spec.src_domain.as_str(),
        dst = spec.dst_domain.as_str(),
        link = spec.link.as_str(),
        capacity = spec.capacity,
    ))
}
