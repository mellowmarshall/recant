# GENERATED from spec/isa/isa.bend by crates/recant-lawgen; do not edit
#
# Proofs of DEFS.bend: every equation holds by evaluation.

import Base
import ./isa.bend as I
import ./DEFS.bend as Defs

def Defs.lit_def(w):
  {==}

def Defs.nonzero_def(p_1, b_1, t_1):
  ({==}, {==})

def Defs.msb_def(w_0, b_1, t_1, q_2, b_2, t_2):
  ({==}, {==}, {==})

def Defs.rep_def(b_0, b_1, p_1):
  ({==}, {==})

def Defs.wext_def(k_0, b_0, k_1, b_1, p_1, h_1, t_1):
  ({==}, {==})

def Defs.sext16_def(w):
  {==}

def Defs.zext16_def(w):
  {==}

def Defs.sext26_def(w):
  {==}

def Defs.wcat_def(m_0, a_0, m_1, a_1, p_1, h_1, t_1):
  ({==}, {==})

def Defs.wlo_def(m_0, w_0, m_1, p_1, h_1, t_1):
  ({==}, {==})

def Defs.whi_def(m_0, w_0, m_1, p_1, h_1, t_1):
  ({==}, {==})

def Defs.shlk_def(w_0, w_1, p_1):
  ({==}, {==})

def Defs.shrk_def(w_0, w_1, p_1):
  ({==}, {==})

def Defs.wlast_def(b_0, t_0, p_1, b_1, t_1):
  ({==}, {==})

def Defs.winit_def(w_0, p_1, b_1, t_1):
  ({==}, {==})

def Defs.wsnoc_def(b_0, b_1, p_1, h_1, t_1):
  ({==}, {==})

def Defs.rotl1_def(w):
  {==}

def Defs.rotr1_def(b, t):
  {==}

def Defs.rotlk_def(w_0, w_1, p_1):
  ({==}, {==})

def Defs.rotrk_def(w_0, w_1, p_1):
  ({==}, {==})

def Defs.b2w_def():
  ({==}, {==})

def Defs.ltu_def(a, b):
  {==}

def Defs.lt_def(q_1, p_2, p_3, q_3):
  ({==}, {==}, {==}, {==})

def Defs.same_def(q_1, p_2, p_3, q_3):
  ({==}, {==}, {==}, {==})

def Defs.beq_def(a, b):
  {==}

def Defs.weq_def(a_0, b_0, p_1, x_1, s_1, y_1, t_1):
  ({==}, {==})

def Defs.len_def(h_1, t_1):
  ({==}, {==})

def Defs.get_def(i_0, h_1, t_1, h_2, t_2, p_2):
  ({==}, {==}, {==})

def Defs.set_def(i_0, v_0, v_1, h_1, t_1, v_2, h_2, t_2, p_2):
  ({==}, {==}, {==})

def Defs.rn_def(r):
  {==}

def Defs.rget_def(s_0, s_1, p_1):
  ({==}, {==})

def Defs.reg_def(r, pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.setreg_def(r, v, pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.setbr_def(v, pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.setpc_def(v, pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.setpk_def(r, v, pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.setmem_def(a, v, pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.mget_def(a, pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.mlen_def(pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.brof_def(pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.pcof_def(pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.chk_def(why_0, m_0, r_0, why_1, m_1, r_1):
  ({==}, {==})

def Defs.rexists_def(r, pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.parked_def(r, v, pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.unparked_def(r, pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.zero_reg_def(r):
  {==}

def Defs.rsame_def(a, b):
  {==}

def Defs.isz_def(w):
  {==}

def Defs.wsame_def(a, b):
  {==}

def Defs.operands_def(d_1, s_1, d_2, s_2, d_3, s_3, d_4, d_5, imm_5, d_6, imm_6, d_7, a_7, b_7, d_8, a_8, b_8, d_9, a_9, b_9, d_10, a_10, sh_10, d_11, a_11, sh_11, a_12, b_12, c_13, a_13, b_13, d_14, a_14, d_15, a_15, s_16, off_16, s_17, off_17, s_18, off_18, s_19, off_19, off_20, off_21, d_22, d_23, d_24, d_25, d_26, d_27, d_28, s_29, d_30, sh_30, d_31, sh_31, d_32, a_32, b_32):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Defs.all_exist_def(m_0, m_1, r_1, t_1):
  ({==}, {==})

def Defs.none_parked_def(m_0, m_1, r_1, t_1):
  ({==}, {==})

def Defs.wakes_def(d_0, d_1, d_3, s_3, d_4, s_4, d_5, s_5, d_6, d_7, imm_7, d_8, imm_8, d_9, a_9, b_9, d_10, a_10, b_10, d_11, a_11, b_11, d_12, a_12, sh_12, d_13, a_13, sh_13, a_14, b_14, c_15, a_15, b_15, d_16, a_16, d_17, a_17, s_18, off_18, s_19, off_19, s_20, off_20, s_21, off_21, off_22, off_23, d_24, d_25, d_26, d_27, d_28, s_29, d_30, sh_30, d_31, sh_31, d_32, a_32, b_32):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Defs.park_ok_def(m, i):
  {==}

def Defs.opchk_def(m, i, r):
  {==}

def Defs.dst_def(m, d, r):
  {==}

def Defs.brz_def(m, r):
  {==}

def Defs.addv_def(m, d, v):
  {==}

def Defs.subv_def(m, d, v):
  {==}

def Defs.xorv_def(m, d, v):
  {==}

def Defs.swapregs_def(m, a, b):
  {==}

def Defs.cswap_sel_def(m_0, a_0, b_0, m_1, a_1, b_1):
  ({==}, {==})

def Defs.exch_def(m, d, a):
  {==}

def Defs.addr_ok_def(m, a):
  {==}

def Defs.gtz_def(w):
  {==}

def Defs.br_from_def(off_0, m_0, off_1, m_1):
  ({==}, {==})

def Defs.come_from_def(off_0, m_0, off_1, m_1):
  ({==}, {==})

def Defs.take_input_def(d_0, pc_0, br_0, dir_0, regs_0, pk_0, mem_0, prog_0, out_0, x_0, rest_0, d_1, pc_1, br_1, dir_1, regs_1, pk_1, mem_1, prog_1, out_1):
  ({==}, {==})

def Defs.emit_def(v, pc, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.first_def(why_0, rest_0, why_1, rest_1):
  ({==}, {==})

def Defs.gate_def(m_0, r_0, m_1, r_1, why_1):
  ({==}, {==})

def Defs.g1_def(m, d, alias, rest):
  {==}

def Defs.guard_def(m_0, d_0, s_0, m_1, d_1, s_1, m_2, d_2, s_2, m_3, d_3, m_4, d_4, imm_4, m_5, d_5, imm_5, m_6, d_6, a_6, b_6, m_7, d_7, a_7, b_7, m_8, d_8, a_8, b_8, m_9, d_9, a_9, sh_9, m_10, d_10, a_10, sh_10, m_11, a_11, b_11, m_12, c_12, a_12, b_12, m_13, d_13, a_13, m_14, d_14, a_14, m_15, d_15, sh_15, m_16, d_16, sh_16, m_17, d_17, a_17, b_17, m_18, m_19, s_19, off_19, m_20, s_20, off_20, m_21, s_21, off_21, m_22, s_22, off_22, m_23, off_23, m_24, off_24, m_25, d_25, m_26, d_26, m_27, d_27, m_28, d_28, m_29, d_29, m_30, d_30, m_31, d_31, m_32, s_32, m_33):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Defs.apply_def(m_0, d_0, s_0, m_1, d_1, s_1, m_2, d_2, s_2, m_3, d_3, m_4, d_4, imm_4, m_5, d_5, imm_5, m_6, d_6, a_6, b_6, m_7, d_7, a_7, b_7, m_8, d_8, a_8, b_8, m_9, d_9, a_9, sh_9, m_10, d_10, a_10, sh_10, m_11, a_11, b_11, m_12, c_12, a_12, b_12, m_13, d_13, a_13, m_14, d_14, a_14, m_15, d_15, sh_15, m_16, d_16, sh_16, m_17, d_17, a_17, b_17, m_18, m_19, s_19, off_19, m_20, s_20, off_20, m_21, s_21, off_21, m_22, s_22, off_22, m_23, off_23, m_24, off_24, m_25, d_25, m_26, d_26, m_27, d_27, m_28, d_28, m_29, d_29, m_30, d_30, m_31, d_31, m_32, s_32, m_33):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Defs.unapply_def(m_0, d_0, s_0, m_1, d_1, s_1, m_2, d_2, imm_2, m_3, d_3, a_3, b_3, m_4, d_4, s_4, m_5, d_5, m_6, d_6, imm_6, m_7, d_7, a_7, b_7, m_8, d_8, a_8, b_8, m_9, d_9, a_9, sh_9, m_10, d_10, a_10, sh_10, m_11, a_11, b_11, m_12, c_12, a_12, b_12, m_13, d_13, a_13, m_14, d_14, a_14, m_15, d_15, sh_15, m_16, d_16, sh_16, m_17, d_17, a_17, b_17, m_18, m_19, s_19, off_19, m_20, s_20, off_20, m_21, s_21, off_21, m_22, s_22, off_22, m_23, off_23, m_24, off_24, m_25, d_25, m_26, d_26, m_27, d_27, m_28, d_28, m_29, d_29, m_30, d_30, m_31, d_31, m_32, s_32, m_33):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Defs.plain_def(i, m):
  {==}

def Defs.unplain_def(i, m):
  {==}

def Defs.fwd_def(m_0, m_1, d_1, s_1, m_2, d_2, s_2, m_3, d_3, s_3, m_4, d_4, m_5, d_5, imm_5, m_6, d_6, imm_6, m_7, d_7, a_7, b_7, m_8, d_8, a_8, b_8, m_9, d_9, a_9, b_9, m_10, d_10, a_10, sh_10, m_11, d_11, a_11, sh_11, m_12, a_12, b_12, m_13, c_13, a_13, b_13, m_14, d_14, a_14, m_15, d_15, a_15, m_16, d_16, sh_16, m_17, d_17, sh_17, m_18, d_18, a_18, b_18, m_19, s_19, off_19, m_20, s_20, off_20, m_21, s_21, off_21, m_22, s_22, off_22, m_23, off_23, m_24, off_24, m_25, d_25, m_26, d_26, m_27, d_27, m_28, d_28, m_29, d_29, m_30, d_30, m_31, d_31, m_32, s_32, m_33):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Defs.bwd_def(m_0, m_1, d_1, s_1, m_2, d_2, s_2, m_3, d_3, s_3, m_4, d_4, m_5, d_5, imm_5, m_6, d_6, imm_6, m_7, d_7, a_7, b_7, m_8, d_8, a_8, b_8, m_9, d_9, a_9, b_9, m_10, d_10, a_10, sh_10, m_11, d_11, a_11, sh_11, m_12, a_12, b_12, m_13, c_13, a_13, b_13, m_14, d_14, a_14, m_15, d_15, a_15, m_16, d_16, sh_16, m_17, d_17, sh_17, m_18, d_18, a_18, b_18, m_19, s_19, off_19, m_20, s_20, off_20, m_21, s_21, off_21, m_22, s_22, off_22, m_23, off_23, m_24, off_24, m_25, d_25, m_26, d_26, m_27, d_27, m_28, d_28, m_29, d_29, m_30, d_30, m_31, d_31, m_32, s_32, m_33):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Defs.bwakes_def(d_0, d_1, d_3, s_3, d_4, s_4, d_5, s_5, d_6, d_7, imm_7, d_8, imm_8, d_9, a_9, b_9, d_10, a_10, b_10, d_11, a_11, b_11, d_12, a_12, sh_12, d_13, a_13, sh_13, a_14, b_14, c_15, a_15, b_15, d_16, a_16, d_17, a_17, s_18, off_18, s_19, off_19, s_20, off_20, s_21, off_21, off_22, off_23, d_24, d_25, d_26, d_27, d_28, s_29, d_30, sh_30, d_31, sh_31, d_32, a_32, b_32):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Defs.bpark_ok_def(m, i):
  {==}

def Defs.bopchk_def(m, i, r):
  {==}

def Defs.op_def(k):
  {==}

def Defs.z_def(n):
  {==}

def Defs.f3_def(d, a, b):
  {==}

def Defs.fsh_def(d, a, sh):
  {==}

def Defs.fi_def(d, imm):
  {==}

def Defs.enc_def(k, f):
  {==}

def Defs.encode_def(d_1, s_1, d_2, s_2, d_3, s_3, d_4, d_5, imm_5, d_6, imm_6, d_7, a_7, b_7, d_8, a_8, b_8, d_9, a_9, b_9, d_10, a_10, sh_10, d_11, a_11, sh_11, a_12, b_12, c_13, a_13, b_13, d_14, a_14, d_15, a_15, s_16, off_16, s_17, off_17, s_18, off_18, s_19, off_19, off_20, off_21, d_22, d_23, d_24, d_25, d_26, d_27, d_28, s_29, d_30, sh_30, d_31, sh_31, d_32, a_32, b_32):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Defs.fd_def(f):
  {==}

def Defs.fa_def(f):
  {==}

def Defs.fb_def(f):
  {==}

def Defs.fshamt_def(f):
  {==}

def Defs.fimm_def(f):
  {==}

def Defs.dec_def(f_0, f_1, f_2, f_3, f_4, f_5, f_6, f_7, f_8, f_9, f_10, f_11, f_12, f_13, f_14, f_15, f_16, f_17, f_18, f_19, f_20, f_21, f_22, f_23, f_24, f_25, f_26, f_27, f_28, f_29, f_30, f_31, f_32, f_33, k33_33):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Defs.decode_raw_def(w):
  {==}

def Defs.canon_def(i_0, i_1):
  ({==}, {==})

def Defs.decode_def(w):
  {==}

def Defs.dsel_def(br_0, br_1):
  ({==}, {==})

def Defs.delta_def(br):
  {==}

def Defs.progword_def(pc, pc0, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.pc_ok_def(pc, pc0, br, dir, regs, pk, mem, prog, inp, out):
  {==}

def Defs.fetch_def(m):
  {==}

def Defs.advance_def(m_0, why_1, m_1):
  ({==}, {==})

def Defs.fstep_def(m):
  {==}

def Defs.restop_def(m_0, x_0, m_1, why_1, x_1):
  ({==}, {==})

def Defs.bstep_at_def(m1, m):
  {==}

def Defs.bstep_def(m):
  {==}

def Defs.step_def(pc_0, br_0, regs_0, pk_0, mem_0, prog_0, inp_0, out_0, pc_1, br_1, regs_1, pk_1, mem_1, prog_1, inp_1, out_1):
  ({==}, {==})

def Defs.run_def(r_0, k_1, m_1, k_2, why_2, m_2):
  ({==}, {==}, {==})

def Defs.r_def(k):
  {==}

def Defs.i16_def(k):
  {==}

def Defs.zeros_def(p_1):
  ({==}, {==})

def Defs.ex_prog_def():
  {==}

def Defs.boot_def(dir, pc, regs):
  {==}

def Defs.regs12_def(a, b):
  {==}

def Defs.regs123_def(a, b, c):
  {==}

def Defs.call_prog_def():
  {==}

def Defs.call_boot_def(dir, pc, regs):
  {==}

def Defs.nest_prog_def():
  {==}

def Defs.nest_boot_def(dir, pc, regs):
  {==}
