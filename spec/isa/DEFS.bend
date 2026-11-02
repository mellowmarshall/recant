# GENERATED from spec/isa/isa.bend by crates/recant-lawgen; do not edit
#
# The definition laws of isa.bend: one equation per case of every definition, so a
# change to isa.bend that changes what a definition does fails a law.

import Base
import ./isa.bend as I

# [def] lit
law lit_def:
  for +w: Word(32n)
  {I.lit(U32{w}) == w : Word(32n)}

# [def] nonzero
law nonzero_def:
  for +p_1: Nat
  for +b_1: Bool
  for +t_1: Word(p_1)
  {I.nonzero(0n, WNil{}) == False{} : Bool} &
    {I.nonzero(1n+p_1, WCon{b_1, t_1}) == Bool.or(b_1, I.nonzero(p_1, t_1)) : Bool}

# [def] msb
law msb_def:
  for +w_0: Word(0n)
  for +b_1: Bool
  for +t_1: Word(0n)
  for +q_2: Nat
  for +b_2: Bool
  for +t_2: Word(1n+q_2)
  {I.msb(0n, w_0) == False{} : Bool} &
    {I.msb(1n, WCon{b_1, t_1}) == b_1 : Bool} &
    {I.msb(2n+q_2, WCon{b_2, t_2}) == I.msb(1n+q_2, t_2) : Bool}

# [def] rep
law rep_def:
  for +b_0: Bool
  for +b_1: Bool
  for +p_1: Nat
  {I.rep(0n, b_0) == WNil{} : Word(0n)} &
    {I.rep(1n+p_1, b_1) == WCon{b_1, I.rep(p_1, b_1)} : Word(1n+p_1)}

# [def] wext
law wext_def:
  for +k_0: Nat
  for +b_0: Bool
  for +k_1: Nat
  for +b_1: Bool
  for +p_1: Nat
  for +h_1: Bool
  for +t_1: Word(p_1)
  {I.wext(0n, WNil{}, k_0, b_0) == I.rep(k_0, b_0) : Word(Nat.add(0n, k_0))} &
    {I.wext(1n+p_1, WCon{h_1, t_1}, k_1, b_1) == WCon{h_1, I.wext(p_1, t_1, k_1, b_1)} : Word(Nat.add(1n+p_1, k_1))}

# [def] sext16
law sext16_def:
  for +w: Word(16n)
  {I.sext16(w) == I.wext(16n, w, 16n, I.msb(16n, w)) : Word(32n)}

# [def] zext16
law zext16_def:
  for +w: Word(16n)
  {I.zext16(w) == I.wext(16n, w, 16n, False{}) : Word(32n)}

# [def] sext26
law sext26_def:
  for +w: Word(26n)
  {I.sext26(w) == I.wext(26n, w, 6n, I.msb(26n, w)) : Word(32n)}

# [def] wcat
law wcat_def:
  for +m_0: Nat
  for +a_0: Word(m_0)
  for +m_1: Nat
  for +a_1: Word(m_1)
  for +p_1: Nat
  for +h_1: Bool
  for +t_1: Word(p_1)
  {I.wcat(0n, WNil{}, m_0, a_0) == a_0 : Word(Nat.add(0n, m_0))} &
    {I.wcat(1n+p_1, WCon{h_1, t_1}, m_1, a_1) == WCon{h_1, I.wcat(p_1, t_1, m_1, a_1)} : Word(Nat.add(1n+p_1, m_1))}

# [def] wlo
law wlo_def:
  for +m_0: Nat
  for +w_0: Word(Nat.add(0n, m_0))
  for +m_1: Nat
  for +p_1: Nat
  for +h_1: Bool
  for +t_1: Word(Nat.add(p_1, m_1))
  {I.wlo(0n, m_0, w_0) == WNil{} : Word(0n)} &
    {I.wlo(1n+p_1, m_1, WCon{h_1, t_1}) == WCon{h_1, I.wlo(p_1, m_1, t_1)} : Word(1n+p_1)}

# [def] whi
law whi_def:
  for +m_0: Nat
  for +w_0: Word(Nat.add(0n, m_0))
  for +m_1: Nat
  for +p_1: Nat
  for +h_1: Bool
  for +t_1: Word(Nat.add(p_1, m_1))
  {I.whi(0n, m_0, w_0) == w_0 : Word(m_0)} &
    {I.whi(1n+p_1, m_1, WCon{h_1, t_1}) == I.whi(p_1, m_1, t_1) : Word(m_1)}

# [def] shlk
law shlk_def:
  for +w_0: Word(32n)
  for +w_1: Word(32n)
  for +p_1: Nat
  {I.shlk(0n, w_0) == w_0 : Word(32n)} &
    {I.shlk(1n+p_1, w_1) == I.shlk(p_1, Word.shl(32n, w_1)) : Word(32n)}

# [def] shrk
law shrk_def:
  for +w_0: Word(32n)
  for +w_1: Word(32n)
  for +p_1: Nat
  {I.shrk(0n, w_0) == w_0 : Word(32n)} &
    {I.shrk(1n+p_1, w_1) == I.shrk(p_1, Word.shr(32n, w_1)) : Word(32n)}

# [def] wlast
law wlast_def:
  for +b_0: Bool
  for +t_0: Word(0n)
  for +p_1: Nat
  for +b_1: Bool
  for +t_1: Word(1n+p_1)
  {I.wlast(0n, WCon{b_0, t_0}) == b_0 : Bool} &
    {I.wlast(1n+p_1, WCon{b_1, t_1}) == I.wlast(p_1, t_1) : Bool}

# [def] winit
law winit_def:
  for +w_0: Word(1n+0n)
  for +p_1: Nat
  for +b_1: Bool
  for +t_1: Word(1n+p_1)
  {I.winit(0n, w_0) == WNil{} : Word(0n)} &
    {I.winit(1n+p_1, WCon{b_1, t_1}) == WCon{b_1, I.winit(p_1, t_1)} : Word(1n+p_1)}

# [def] wsnoc
law wsnoc_def:
  for +b_0: Bool
  for +b_1: Bool
  for +p_1: Nat
  for +h_1: Bool
  for +t_1: Word(p_1)
  {I.wsnoc(0n, WNil{}, b_0) == WCon{b_0, WNil{}} : Word(1n+0n)} &
    {I.wsnoc(1n+p_1, WCon{h_1, t_1}, b_1) == WCon{h_1, I.wsnoc(p_1, t_1, b_1)} : Word(1n+1n+p_1)}

# [def] rotl1
law rotl1_def:
  for +w: Word(32n)
  {I.rotl1(w) == WCon{I.wlast(31n, w), I.winit(31n, w)} : Word(32n)}

# [def] rotr1
law rotr1_def:
  for +b: Bool
  for +t: Word(31n)
  {I.rotr1(WCon{b, t}) == I.wsnoc(31n, t, b) : Word(32n)}

# [def] rotlk
law rotlk_def:
  for +w_0: Word(32n)
  for +w_1: Word(32n)
  for +p_1: Nat
  {I.rotlk(0n, w_0) == w_0 : Word(32n)} &
    {I.rotlk(1n+p_1, w_1) == I.rotl1(I.rotlk(p_1, w_1)) : Word(32n)}

# [def] rotrk
law rotrk_def:
  for +w_0: Word(32n)
  for +w_1: Word(32n)
  for +p_1: Nat
  {I.rotrk(0n, w_0) == w_0 : Word(32n)} &
    {I.rotrk(1n+p_1, w_1) == I.rotrk(p_1, I.rotr1(w_1)) : Word(32n)}

# [def] b2w
law b2w_def:
  {I.b2w(True{}) == I.lit(1) : Word(32n)} &
    {I.b2w(False{}) == Word.zero(32n) : Word(32n)}

# [def] ltu
law ltu_def:
  for +a: Word(32n)
  for +b: Word(32n)
  {I.ltu(a, b) == I.b2w(Cmp.is_lt(Word.cmp(32n, a, b))) : Word(32n)}

# [def] lt
law lt_def:
  for +q_1: Nat
  for +p_2: Nat
  for +p_3: Nat
  for +q_3: Nat
  {I.lt(0n, 0n) == False{} : Bool} &
    {I.lt(0n, 1n+q_1) == True{} : Bool} &
    {I.lt(1n+p_2, 0n) == False{} : Bool} &
    {I.lt(1n+p_3, 1n+q_3) == I.lt(p_3, q_3) : Bool}

# [def] same
law same_def:
  for +q_1: Nat
  for +p_2: Nat
  for +p_3: Nat
  for +q_3: Nat
  {I.same(0n, 0n) == True{} : Bool} &
    {I.same(0n, 1n+q_1) == False{} : Bool} &
    {I.same(1n+p_2, 0n) == False{} : Bool} &
    {I.same(1n+p_3, 1n+q_3) == I.same(p_3, q_3) : Bool}

# [def] beq
law beq_def:
  for +a: Bool
  for +b: Bool
  {I.beq(a, b) == Bool.not(Bool.xor(a, b)) : Bool}

# [def] weq
law weq_def:
  for +a_0: Word(0n)
  for +b_0: Word(0n)
  for +p_1: Nat
  for +x_1: Bool
  for +s_1: Word(p_1)
  for +y_1: Bool
  for +t_1: Word(p_1)
  {I.weq(0n, a_0, b_0) == True{} : Bool} &
    {I.weq(1n+p_1, WCon{x_1, s_1}, WCon{y_1, t_1}) == Bool.and(I.beq(x_1, y_1), I.weq(p_1, s_1, t_1)) : Bool}

# [def] len
law len_def:
  for +h_1: Word(32n)
  for +t_1: I.WList
  {I.len(I.WNil0{}) == 0n : Nat} &
    {I.len(I.WCons{h_1, t_1}) == 1n+I.len(t_1) : Nat}

# [def] get
law get_def:
  for +i_0: Nat
  for +h_1: Word(32n)
  for +t_1: I.WList
  for +h_2: Word(32n)
  for +t_2: I.WList
  for +p_2: Nat
  {I.get(I.WNil0{}, i_0) == Word.zero(32n) : Word(32n)} &
    {I.get(I.WCons{h_1, t_1}, 0n) == h_1 : Word(32n)} &
    {I.get(I.WCons{h_2, t_2}, 1n+p_2) == I.get(t_2, p_2) : Word(32n)}

# [def] set
law set_def:
  for +i_0: Nat
  for +v_0: Word(32n)
  for +v_1: Word(32n)
  for +h_1: Word(32n)
  for +t_1: I.WList
  for +v_2: Word(32n)
  for +h_2: Word(32n)
  for +t_2: I.WList
  for +p_2: Nat
  {I.set(I.WNil0{}, i_0, v_0) == I.WNil0{} : I.WList} &
    {I.set(I.WCons{h_1, t_1}, 0n, v_1) == I.WCons{v_1, t_1} : I.WList} &
    {I.set(I.WCons{h_2, t_2}, 1n+p_2, v_2) == I.WCons{h_2, I.set(t_2, p_2, v_2)} : I.WList}

# [def] rn
law rn_def:
  for +r: Word(5n)
  {I.rn(r) == Word.to_nat(5n, r) : Nat}

# [def] rget
law rget_def:
  for +s_0: I.WList
  for +s_1: I.WList
  for +p_1: Nat
  {I.rget(s_0, 0n) == Word.zero(32n) : Word(32n)} &
    {I.rget(s_1, 1n+p_1) == I.get(s_1, 1n+p_1) : Word(32n)}

# [def] reg
law reg_def:
  for +r: Word(5n)
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.reg(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, r) == I.rget(regs, I.rn(r)) : Word(32n)}

# [def] setreg
law setreg_def:
  for +r: Word(5n)
  for +v: Word(32n)
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.setreg(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, r, v) == I.Mach{pc, br, dir, I.set(regs, I.rn(r), v), pk, mem, prog, inp, out} : I.Mach}

# [def] setbr
law setbr_def:
  for +v: Word(32n)
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.setbr(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, v) == I.Mach{pc, v, dir, regs, pk, mem, prog, inp, out} : I.Mach}

# [def] setpc
law setpc_def:
  for +v: Word(32n)
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.setpc(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, v) == I.Mach{v, br, dir, regs, pk, mem, prog, inp, out} : I.Mach}

# [def] setpk
law setpk_def:
  for +r: Word(5n)
  for +v: Word(32n)
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.setpk(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, r, v) == I.Mach{pc, br, dir, regs, I.set(pk, I.rn(r), v), mem, prog, inp, out} : I.Mach}

# [def] setmem
law setmem_def:
  for +a: Nat
  for +v: Word(32n)
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.setmem(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, a, v) == I.Mach{pc, br, dir, regs, pk, I.set(mem, a, v), prog, inp, out} : I.Mach}

# [def] mget
law mget_def:
  for +a: Nat
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.mget(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, a) == I.get(mem, a) : Word(32n)}

# [def] mlen
law mlen_def:
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.mlen(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}) == I.len(mem) : Nat}

# [def] brof
law brof_def:
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.brof(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}) == br : Word(32n)}

# [def] pcof
law pcof_def:
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.pcof(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}) == pc : Word(32n)}

# [def] chk
law chk_def:
  for +why_0: I.Why
  for +m_0: I.Mach
  for +r_0: I.Res
  for +why_1: I.Why
  for +m_1: I.Mach
  for +r_1: I.Res
  {I.chk(True{}, why_0, m_0, r_0) == r_0 : I.Res} &
    {I.chk(False{}, why_1, m_1, r_1) == I.Stop{why_1, m_1} : I.Res}

# [def] rexists
law rexists_def:
  for +r: Word(5n)
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.rexists(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, r) == Bool.and(I.lt(I.rn(r), I.len(regs)), I.lt(I.rn(r), I.len(pk))) : Bool}

# [def] parked
law parked_def:
  for +r: Word(5n)
  for +v: Word(32n)
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.parked(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, r, v) == I.weq(32n, I.get(pk, I.rn(r)), v) : Bool}

# [def] unparked
law unparked_def:
  for +r: Word(5n)
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.unparked(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, r) == Bool.not(I.nonzero(32n, I.get(pk, I.rn(r)))) : Bool}

# [def] zero_reg
law zero_reg_def:
  for +r: Word(5n)
  {I.zero_reg(r) == Bool.not(I.nonzero(5n, r)) : Bool}

# [def] rsame
law rsame_def:
  for +a: Word(5n)
  for +b: Word(5n)
  {I.rsame(a, b) == I.same(I.rn(a), I.rn(b)) : Bool}

# [def] isz
law isz_def:
  for +w: Word(32n)
  {I.isz(w) == Bool.not(I.nonzero(32n, w)) : Bool}

# [def] wsame
law wsame_def:
  for +a: Word(32n)
  for +b: Word(32n)
  {I.wsame(a, b) == I.weq(32n, a, b) : Bool}

# [def] operands
law operands_def:
  for +d_1: Word(5n)
  for +s_1: Word(5n)
  for +d_2: Word(5n)
  for +s_2: Word(5n)
  for +d_3: Word(5n)
  for +s_3: Word(5n)
  for +d_4: Word(5n)
  for +d_5: Word(5n)
  for +imm_5: Word(16n)
  for +d_6: Word(5n)
  for +imm_6: Word(16n)
  for +d_7: Word(5n)
  for +a_7: Word(5n)
  for +b_7: Word(5n)
  for +d_8: Word(5n)
  for +a_8: Word(5n)
  for +b_8: Word(5n)
  for +d_9: Word(5n)
  for +a_9: Word(5n)
  for +b_9: Word(5n)
  for +d_10: Word(5n)
  for +a_10: Word(5n)
  for +sh_10: Word(5n)
  for +d_11: Word(5n)
  for +a_11: Word(5n)
  for +sh_11: Word(5n)
  for +a_12: Word(5n)
  for +b_12: Word(5n)
  for +c_13: Word(5n)
  for +a_13: Word(5n)
  for +b_13: Word(5n)
  for +d_14: Word(5n)
  for +a_14: Word(5n)
  for +d_15: Word(5n)
  for +a_15: Word(5n)
  for +s_16: Word(5n)
  for +off_16: Word(16n)
  for +s_17: Word(5n)
  for +off_17: Word(16n)
  for +s_18: Word(5n)
  for +off_18: Word(16n)
  for +s_19: Word(5n)
  for +off_19: Word(16n)
  for +off_20: Word(26n)
  for +off_21: Word(26n)
  for +d_22: Word(5n)
  for +d_23: Word(5n)
  for +d_24: Word(5n)
  for +d_25: Word(5n)
  for +d_26: Word(5n)
  for +d_27: Word(5n)
  for +d_28: Word(5n)
  for +s_29: Word(5n)
  for +d_30: Word(5n)
  for +sh_30: Word(5n)
  for +d_31: Word(5n)
  for +sh_31: Word(5n)
  for +d_32: Word(5n)
  for +a_32: Word(5n)
  for +b_32: Word(5n)
  {I.operands(I.IHalt{}) == I.RNil{} : I.Regs} &
    {I.operands(I.IAdd{d_1, s_1}) == I.RCons{d_1, I.RCons{s_1, I.RNil{}}} : I.Regs} &
    {I.operands(I.ISub{d_2, s_2}) == I.RCons{d_2, I.RCons{s_2, I.RNil{}}} : I.Regs} &
    {I.operands(I.IXor{d_3, s_3}) == I.RCons{d_3, I.RCons{s_3, I.RNil{}}} : I.Regs} &
    {I.operands(I.INeg{d_4}) == I.RCons{d_4, I.RNil{}} : I.Regs} &
    {I.operands(I.IAddi{d_5, imm_5}) == I.RCons{d_5, I.RNil{}} : I.Regs} &
    {I.operands(I.IXori{d_6, imm_6}) == I.RCons{d_6, I.RNil{}} : I.Regs} &
    {I.operands(I.IAndx{d_7, a_7, b_7}) == I.RCons{d_7, I.RCons{a_7, I.RCons{b_7, I.RNil{}}}} : I.Regs} &
    {I.operands(I.IOrx{d_8, a_8, b_8}) == I.RCons{d_8, I.RCons{a_8, I.RCons{b_8, I.RNil{}}}} : I.Regs} &
    {I.operands(I.IMac{d_9, a_9, b_9}) == I.RCons{d_9, I.RCons{a_9, I.RCons{b_9, I.RNil{}}}} : I.Regs} &
    {I.operands(I.ISllx{d_10, a_10, sh_10}) == I.RCons{d_10, I.RCons{a_10, I.RNil{}}} : I.Regs} &
    {I.operands(I.ISrlx{d_11, a_11, sh_11}) == I.RCons{d_11, I.RCons{a_11, I.RNil{}}} : I.Regs} &
    {I.operands(I.ISwap{a_12, b_12}) == I.RCons{a_12, I.RCons{b_12, I.RNil{}}} : I.Regs} &
    {I.operands(I.ICswap{c_13, a_13, b_13}) == I.RCons{c_13, I.RCons{a_13, I.RCons{b_13, I.RNil{}}}} : I.Regs} &
    {I.operands(I.IExch{d_14, a_14}) == I.RCons{d_14, I.RCons{a_14, I.RNil{}}} : I.Regs} &
    {I.operands(I.IMxor{d_15, a_15}) == I.RCons{d_15, I.RCons{a_15, I.RNil{}}} : I.Regs} &
    {I.operands(I.IBnz{s_16, off_16}) == I.RCons{s_16, I.RNil{}} : I.Regs} &
    {I.operands(I.ICbnz{s_17, off_17}) == I.RCons{s_17, I.RNil{}} : I.Regs} &
    {I.operands(I.IBgtz{s_18, off_18}) == I.RCons{s_18, I.RNil{}} : I.Regs} &
    {I.operands(I.ICbgtz{s_19, off_19}) == I.RCons{s_19, I.RNil{}} : I.Regs} &
    {I.operands(I.IBra{off_20}) == I.RNil{} : I.Regs} &
    {I.operands(I.ICbra{off_21}) == I.RNil{} : I.Regs} &
    {I.operands(I.ISwapbr{d_22}) == I.RCons{d_22, I.RNil{}} : I.Regs} &
    {I.operands(I.IPark{d_23}) == I.RCons{d_23, I.RNil{}} : I.Regs} &
    {I.operands(I.IWake{d_24}) == I.RCons{d_24, I.RNil{}} : I.Regs} &
    {I.operands(I.IParkz{d_25}) == I.RCons{d_25, I.RNil{}} : I.Regs} &
    {I.operands(I.IWakez{d_26}) == I.RCons{d_26, I.RNil{}} : I.Regs} &
    {I.operands(I.IBurn{d_27}) == I.RCons{d_27, I.RNil{}} : I.Regs} &
    {I.operands(I.IIn{d_28}) == I.RCons{d_28, I.RNil{}} : I.Regs} &
    {I.operands(I.IOut{s_29}) == I.RCons{s_29, I.RNil{}} : I.Regs} &
    {I.operands(I.IRotl{d_30, sh_30}) == I.RCons{d_30, I.RNil{}} : I.Regs} &
    {I.operands(I.IRotr{d_31, sh_31}) == I.RCons{d_31, I.RNil{}} : I.Regs} &
    {I.operands(I.ISltux{d_32, a_32, b_32}) == I.RCons{d_32, I.RCons{a_32, I.RCons{b_32, I.RNil{}}}} : I.Regs} &
    {I.operands(I.IIllegal{}) == I.RNil{} : I.Regs}

# [def] all_exist
law all_exist_def:
  for +m_0: I.Mach
  for +m_1: I.Mach
  for +r_1: Word(5n)
  for +t_1: I.Regs
  {I.all_exist(m_0, I.RNil{}) == True{} : Bool} &
    {I.all_exist(m_1, I.RCons{r_1, t_1}) == Bool.and(I.rexists(m_1, r_1), I.all_exist(m_1, t_1)) : Bool}

# [def] none_parked
law none_parked_def:
  for +m_0: I.Mach
  for +m_1: I.Mach
  for +r_1: Word(5n)
  for +t_1: I.Regs
  {I.none_parked(m_0, I.RNil{}) == True{} : Bool} &
    {I.none_parked(m_1, I.RCons{r_1, t_1}) == Bool.and(I.unparked(m_1, r_1), I.none_parked(m_1, t_1)) : Bool}

# [def] wakes
law wakes_def:
  for +d_0: Word(5n)
  for +d_1: Word(5n)
  for +d_3: Word(5n)
  for +s_3: Word(5n)
  for +d_4: Word(5n)
  for +s_4: Word(5n)
  for +d_5: Word(5n)
  for +s_5: Word(5n)
  for +d_6: Word(5n)
  for +d_7: Word(5n)
  for +imm_7: Word(16n)
  for +d_8: Word(5n)
  for +imm_8: Word(16n)
  for +d_9: Word(5n)
  for +a_9: Word(5n)
  for +b_9: Word(5n)
  for +d_10: Word(5n)
  for +a_10: Word(5n)
  for +b_10: Word(5n)
  for +d_11: Word(5n)
  for +a_11: Word(5n)
  for +b_11: Word(5n)
  for +d_12: Word(5n)
  for +a_12: Word(5n)
  for +sh_12: Word(5n)
  for +d_13: Word(5n)
  for +a_13: Word(5n)
  for +sh_13: Word(5n)
  for +a_14: Word(5n)
  for +b_14: Word(5n)
  for +c_15: Word(5n)
  for +a_15: Word(5n)
  for +b_15: Word(5n)
  for +d_16: Word(5n)
  for +a_16: Word(5n)
  for +d_17: Word(5n)
  for +a_17: Word(5n)
  for +s_18: Word(5n)
  for +off_18: Word(16n)
  for +s_19: Word(5n)
  for +off_19: Word(16n)
  for +s_20: Word(5n)
  for +off_20: Word(16n)
  for +s_21: Word(5n)
  for +off_21: Word(16n)
  for +off_22: Word(26n)
  for +off_23: Word(26n)
  for +d_24: Word(5n)
  for +d_25: Word(5n)
  for +d_26: Word(5n)
  for +d_27: Word(5n)
  for +d_28: Word(5n)
  for +s_29: Word(5n)
  for +d_30: Word(5n)
  for +sh_30: Word(5n)
  for +d_31: Word(5n)
  for +sh_31: Word(5n)
  for +d_32: Word(5n)
  for +a_32: Word(5n)
  for +b_32: Word(5n)
  {I.wakes(I.IWake{d_0}) == True{} : Bool} &
    {I.wakes(I.IWakez{d_1}) == True{} : Bool} &
    {I.wakes(I.IHalt{}) == False{} : Bool} &
    {I.wakes(I.IAdd{d_3, s_3}) == False{} : Bool} &
    {I.wakes(I.ISub{d_4, s_4}) == False{} : Bool} &
    {I.wakes(I.IXor{d_5, s_5}) == False{} : Bool} &
    {I.wakes(I.INeg{d_6}) == False{} : Bool} &
    {I.wakes(I.IAddi{d_7, imm_7}) == False{} : Bool} &
    {I.wakes(I.IXori{d_8, imm_8}) == False{} : Bool} &
    {I.wakes(I.IAndx{d_9, a_9, b_9}) == False{} : Bool} &
    {I.wakes(I.IOrx{d_10, a_10, b_10}) == False{} : Bool} &
    {I.wakes(I.IMac{d_11, a_11, b_11}) == False{} : Bool} &
    {I.wakes(I.ISllx{d_12, a_12, sh_12}) == False{} : Bool} &
    {I.wakes(I.ISrlx{d_13, a_13, sh_13}) == False{} : Bool} &
    {I.wakes(I.ISwap{a_14, b_14}) == False{} : Bool} &
    {I.wakes(I.ICswap{c_15, a_15, b_15}) == False{} : Bool} &
    {I.wakes(I.IExch{d_16, a_16}) == False{} : Bool} &
    {I.wakes(I.IMxor{d_17, a_17}) == False{} : Bool} &
    {I.wakes(I.IBnz{s_18, off_18}) == False{} : Bool} &
    {I.wakes(I.ICbnz{s_19, off_19}) == False{} : Bool} &
    {I.wakes(I.IBgtz{s_20, off_20}) == False{} : Bool} &
    {I.wakes(I.ICbgtz{s_21, off_21}) == False{} : Bool} &
    {I.wakes(I.IBra{off_22}) == False{} : Bool} &
    {I.wakes(I.ICbra{off_23}) == False{} : Bool} &
    {I.wakes(I.ISwapbr{d_24}) == False{} : Bool} &
    {I.wakes(I.IPark{d_25}) == False{} : Bool} &
    {I.wakes(I.IParkz{d_26}) == False{} : Bool} &
    {I.wakes(I.IBurn{d_27}) == False{} : Bool} &
    {I.wakes(I.IIn{d_28}) == False{} : Bool} &
    {I.wakes(I.IOut{s_29}) == False{} : Bool} &
    {I.wakes(I.IRotl{d_30, sh_30}) == False{} : Bool} &
    {I.wakes(I.IRotr{d_31, sh_31}) == False{} : Bool} &
    {I.wakes(I.ISltux{d_32, a_32, b_32}) == False{} : Bool} &
    {I.wakes(I.IIllegal{}) == False{} : Bool}

# [def] park_ok
law park_ok_def:
  for +m: I.Mach
  for +i: I.Instr
  {I.park_ok(m, i) == Bool.or(I.wakes(i), I.none_parked(m, I.operands(i))) : Bool}

# [def] opchk
law opchk_def:
  for +m: I.Mach
  for +i: I.Instr
  for +r: I.Res
  {I.opchk(m, i, r) == I.chk(I.all_exist(m, I.operands(i)), I.TReg{}, m, I.chk(I.park_ok(m, i), I.TPark{}, m, r)) : I.Res}

# [def] dst
law dst_def:
  for +m: I.Mach
  for +d: Word(5n)
  for +r: I.Res
  {I.dst(m, d, r) == I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, m, r) : I.Res}

# [def] brz
law brz_def:
  for +m: I.Mach
  for +r: I.Res
  {I.brz(m, r) == I.chk(I.isz(I.brof(m)), I.TCome{}, m, r) : I.Res}

# [def] addv
law addv_def:
  for +m: I.Mach
  for +d: Word(5n)
  for +v: Word(32n)
  {I.addv(m, d, v) == I.setreg(m, d, Word.add(32n, I.reg(m, d), v)) : I.Mach}

# [def] subv
law subv_def:
  for +m: I.Mach
  for +d: Word(5n)
  for +v: Word(32n)
  {I.subv(m, d, v) == I.setreg(m, d, Word.sub(32n, I.reg(m, d), v)) : I.Mach}

# [def] xorv
law xorv_def:
  for +m: I.Mach
  for +d: Word(5n)
  for +v: Word(32n)
  {I.xorv(m, d, v) == I.setreg(m, d, Word.xor(32n, I.reg(m, d), v)) : I.Mach}

# [def] swapregs
law swapregs_def:
  for +m: I.Mach
  for +a: Word(5n)
  for +b: Word(5n)
  {I.swapregs(m, a, b) == I.setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)) : I.Mach}

# [def] cswap_sel
law cswap_sel_def:
  for +m_0: I.Mach
  for +a_0: Word(5n)
  for +b_0: Word(5n)
  for +m_1: I.Mach
  for +a_1: Word(5n)
  for +b_1: Word(5n)
  {I.cswap_sel(True{}, m_0, a_0, b_0) == I.swapregs(m_0, a_0, b_0) : I.Mach} &
    {I.cswap_sel(False{}, m_1, a_1, b_1) == m_1 : I.Mach}

# [def] exch
law exch_def:
  for +m: I.Mach
  for +d: Word(5n)
  for +a: Word(5n)
  {I.exch(m, d, a) == I.setreg(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), d, I.mget(m, Word.to_nat(32n, I.reg(m, a)))) : I.Mach}

# [def] addr_ok
law addr_ok_def:
  for +m: I.Mach
  for +a: Word(5n)
  {I.addr_ok(m, a) == I.lt(Word.to_nat(32n, I.reg(m, a)), I.mlen(m)) : Bool}

# [def] gtz
law gtz_def:
  for +w: Word(32n)
  {I.gtz(w) == Bool.and(I.nonzero(32n, w), Bool.not(I.msb(32n, w))) : Bool}

# [def] br_from
law br_from_def:
  for +off_0: Word(32n)
  for +m_0: I.Mach
  for +off_1: Word(32n)
  for +m_1: I.Mach
  {I.br_from(True{}, off_0, m_0) == I.brz(m_0, I.Run{I.setbr(m_0, off_0)}) : I.Res} &
    {I.br_from(False{}, off_1, m_1) == I.brz(m_1, I.Run{m_1}) : I.Res}

# [def] come_from
law come_from_def:
  for +off_0: Word(32n)
  for +m_0: I.Mach
  for +off_1: Word(32n)
  for +m_1: I.Mach
  {I.come_from(True{}, off_0, m_0) == I.chk(I.wsame(I.brof(m_0), off_0), I.TCome{}, m_0, I.Run{I.setbr(m_0, Word.zero(32n))}) : I.Res} &
    {I.come_from(False{}, off_1, m_1) == I.brz(m_1, I.Run{m_1}) : I.Res}

# [def] take_input
law take_input_def:
  for +d_0: Word(5n)
  for +pc_0: Word(32n)
  for +br_0: Word(32n)
  for +dir_0: Bool
  for +regs_0: I.WList
  for +pk_0: I.WList
  for +mem_0: I.WList
  for +prog_0: I.WList
  for +out_0: I.WList
  for +x_0: Word(32n)
  for +rest_0: I.WList
  for +d_1: Word(5n)
  for +pc_1: Word(32n)
  for +br_1: Word(32n)
  for +dir_1: Bool
  for +regs_1: I.WList
  for +pk_1: I.WList
  for +mem_1: I.WList
  for +prog_1: I.WList
  for +out_1: I.WList
  {I.take_input(I.Mach{pc_0, br_0, dir_0, regs_0, pk_0, mem_0, prog_0, I.WCons{x_0, rest_0}, out_0}, d_0) == I.Run{I.Mach{pc_0, br_0, dir_0, I.set(regs_0, I.rn(d_0), x_0), pk_0, mem_0, prog_0, rest_0, out_0}} : I.Res} &
    {I.take_input(I.Mach{pc_1, br_1, dir_1, regs_1, pk_1, mem_1, prog_1, I.WNil0{}, out_1}, d_1) == I.Stop{I.TIn{}, I.Mach{pc_1, br_1, dir_1, regs_1, pk_1, mem_1, prog_1, I.WNil0{}, out_1}} : I.Res}

# [def] emit
law emit_def:
  for +v: Word(32n)
  for +pc: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.emit(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, v) == I.Mach{pc, br, dir, regs, pk, mem, prog, inp, I.WCons{v, out}} : I.Mach}

# [def] first
law first_def:
  for +why_0: I.Why
  for +rest_0: I.Chk
  for +why_1: I.Why
  for +rest_1: I.Chk
  {I.first(True{}, why_0, rest_0) == rest_0 : I.Chk} &
    {I.first(False{}, why_1, rest_1) == I.Bad{why_1} : I.Chk}

# [def] gate
law gate_def:
  for +m_0: I.Mach
  for +r_0: I.Res
  for +m_1: I.Mach
  for +r_1: I.Res
  for +why_1: I.Why
  {I.gate(I.Ok{}, m_0, r_0) == r_0 : I.Res} &
    {I.gate(I.Bad{why_1}, m_1, r_1) == I.Stop{why_1, m_1} : I.Res}

# [def] g1
law g1_def:
  for +m: I.Mach
  for +d: Word(5n)
  for +alias: Bool
  for +rest: I.Chk
  {I.g1(m, d, alias, rest) == I.first(I.isz(I.brof(m)), I.TCome{}, I.first(Bool.not(I.zero_reg(d)), I.TZero{}, I.first(Bool.not(alias), I.TAlias{}, rest))) : I.Chk}

# [def] guard
law guard_def:
  for +m_0: I.Mach
  for +d_0: Word(5n)
  for +s_0: Word(5n)
  for +m_1: I.Mach
  for +d_1: Word(5n)
  for +s_1: Word(5n)
  for +m_2: I.Mach
  for +d_2: Word(5n)
  for +s_2: Word(5n)
  for +m_3: I.Mach
  for +d_3: Word(5n)
  for +m_4: I.Mach
  for +d_4: Word(5n)
  for +imm_4: Word(16n)
  for +m_5: I.Mach
  for +d_5: Word(5n)
  for +imm_5: Word(16n)
  for +m_6: I.Mach
  for +d_6: Word(5n)
  for +a_6: Word(5n)
  for +b_6: Word(5n)
  for +m_7: I.Mach
  for +d_7: Word(5n)
  for +a_7: Word(5n)
  for +b_7: Word(5n)
  for +m_8: I.Mach
  for +d_8: Word(5n)
  for +a_8: Word(5n)
  for +b_8: Word(5n)
  for +m_9: I.Mach
  for +d_9: Word(5n)
  for +a_9: Word(5n)
  for +sh_9: Word(5n)
  for +m_10: I.Mach
  for +d_10: Word(5n)
  for +a_10: Word(5n)
  for +sh_10: Word(5n)
  for +m_11: I.Mach
  for +a_11: Word(5n)
  for +b_11: Word(5n)
  for +m_12: I.Mach
  for +c_12: Word(5n)
  for +a_12: Word(5n)
  for +b_12: Word(5n)
  for +m_13: I.Mach
  for +d_13: Word(5n)
  for +a_13: Word(5n)
  for +m_14: I.Mach
  for +d_14: Word(5n)
  for +a_14: Word(5n)
  for +m_15: I.Mach
  for +d_15: Word(5n)
  for +sh_15: Word(5n)
  for +m_16: I.Mach
  for +d_16: Word(5n)
  for +sh_16: Word(5n)
  for +m_17: I.Mach
  for +d_17: Word(5n)
  for +a_17: Word(5n)
  for +b_17: Word(5n)
  for +m_18: I.Mach
  for +m_19: I.Mach
  for +s_19: Word(5n)
  for +off_19: Word(16n)
  for +m_20: I.Mach
  for +s_20: Word(5n)
  for +off_20: Word(16n)
  for +m_21: I.Mach
  for +s_21: Word(5n)
  for +off_21: Word(16n)
  for +m_22: I.Mach
  for +s_22: Word(5n)
  for +off_22: Word(16n)
  for +m_23: I.Mach
  for +off_23: Word(26n)
  for +m_24: I.Mach
  for +off_24: Word(26n)
  for +m_25: I.Mach
  for +d_25: Word(5n)
  for +m_26: I.Mach
  for +d_26: Word(5n)
  for +m_27: I.Mach
  for +d_27: Word(5n)
  for +m_28: I.Mach
  for +d_28: Word(5n)
  for +m_29: I.Mach
  for +d_29: Word(5n)
  for +m_30: I.Mach
  for +d_30: Word(5n)
  for +m_31: I.Mach
  for +d_31: Word(5n)
  for +m_32: I.Mach
  for +s_32: Word(5n)
  for +m_33: I.Mach
  {I.guard(I.IAdd{d_0, s_0}, m_0) == I.g1(m_0, d_0, I.rsame(d_0, s_0), I.Ok{}) : I.Chk} &
    {I.guard(I.ISub{d_1, s_1}, m_1) == I.g1(m_1, d_1, I.rsame(d_1, s_1), I.Ok{}) : I.Chk} &
    {I.guard(I.IXor{d_2, s_2}, m_2) == I.g1(m_2, d_2, I.rsame(d_2, s_2), I.Ok{}) : I.Chk} &
    {I.guard(I.INeg{d_3}, m_3) == I.g1(m_3, d_3, False{}, I.Ok{}) : I.Chk} &
    {I.guard(I.IAddi{d_4, imm_4}, m_4) == I.g1(m_4, d_4, False{}, I.Ok{}) : I.Chk} &
    {I.guard(I.IXori{d_5, imm_5}, m_5) == I.g1(m_5, d_5, False{}, I.Ok{}) : I.Chk} &
    {I.guard(I.IAndx{d_6, a_6, b_6}, m_6) == I.g1(m_6, d_6, Bool.or(I.rsame(d_6, a_6), I.rsame(d_6, b_6)), I.Ok{}) : I.Chk} &
    {I.guard(I.IOrx{d_7, a_7, b_7}, m_7) == I.g1(m_7, d_7, Bool.or(I.rsame(d_7, a_7), I.rsame(d_7, b_7)), I.Ok{}) : I.Chk} &
    {I.guard(I.IMac{d_8, a_8, b_8}, m_8) == I.g1(m_8, d_8, Bool.or(I.rsame(d_8, a_8), I.rsame(d_8, b_8)), I.Ok{}) : I.Chk} &
    {I.guard(I.ISllx{d_9, a_9, sh_9}, m_9) == I.g1(m_9, d_9, I.rsame(d_9, a_9), I.Ok{}) : I.Chk} &
    {I.guard(I.ISrlx{d_10, a_10, sh_10}, m_10) == I.g1(m_10, d_10, I.rsame(d_10, a_10), I.Ok{}) : I.Chk} &
    {I.guard(I.ISwap{a_11, b_11}, m_11) == I.g1(m_11, a_11, I.rsame(a_11, b_11), I.first(Bool.not(I.zero_reg(b_11)), I.TZero{}, I.Ok{})) : I.Chk} &
    {I.guard(I.ICswap{c_12, a_12, b_12}, m_12) == I.g1(m_12, a_12, Bool.or(I.rsame(a_12, b_12), Bool.or(I.rsame(c_12, a_12), I.rsame(c_12, b_12))), I.first(Bool.not(I.zero_reg(b_12)), I.TZero{}, I.Ok{})) : I.Chk} &
    {I.guard(I.IExch{d_13, a_13}, m_13) == I.g1(m_13, d_13, I.rsame(d_13, a_13), I.first(I.addr_ok(m_13, a_13), I.TMem{}, I.Ok{})) : I.Chk} &
    {I.guard(I.IMxor{d_14, a_14}, m_14) == I.g1(m_14, d_14, I.rsame(d_14, a_14), I.first(I.addr_ok(m_14, a_14), I.TMem{}, I.Ok{})) : I.Chk} &
    {I.guard(I.IRotl{d_15, sh_15}, m_15) == I.g1(m_15, d_15, False{}, I.Ok{}) : I.Chk} &
    {I.guard(I.IRotr{d_16, sh_16}, m_16) == I.g1(m_16, d_16, False{}, I.Ok{}) : I.Chk} &
    {I.guard(I.ISltux{d_17, a_17, b_17}, m_17) == I.g1(m_17, d_17, Bool.or(I.rsame(d_17, a_17), I.rsame(d_17, b_17)), I.Ok{}) : I.Chk} &
    {I.guard(I.IHalt{}, m_18) == I.Ok{} : I.Chk} &
    {I.guard(I.IBnz{s_19, off_19}, m_19) == I.Ok{} : I.Chk} &
    {I.guard(I.ICbnz{s_20, off_20}, m_20) == I.Ok{} : I.Chk} &
    {I.guard(I.IBgtz{s_21, off_21}, m_21) == I.Ok{} : I.Chk} &
    {I.guard(I.ICbgtz{s_22, off_22}, m_22) == I.Ok{} : I.Chk} &
    {I.guard(I.IBra{off_23}, m_23) == I.Ok{} : I.Chk} &
    {I.guard(I.ICbra{off_24}, m_24) == I.Ok{} : I.Chk} &
    {I.guard(I.ISwapbr{d_25}, m_25) == I.Ok{} : I.Chk} &
    {I.guard(I.IPark{d_26}, m_26) == I.Ok{} : I.Chk} &
    {I.guard(I.IWake{d_27}, m_27) == I.Ok{} : I.Chk} &
    {I.guard(I.IParkz{d_28}, m_28) == I.Ok{} : I.Chk} &
    {I.guard(I.IWakez{d_29}, m_29) == I.Ok{} : I.Chk} &
    {I.guard(I.IBurn{d_30}, m_30) == I.Ok{} : I.Chk} &
    {I.guard(I.IIn{d_31}, m_31) == I.Ok{} : I.Chk} &
    {I.guard(I.IOut{s_32}, m_32) == I.Ok{} : I.Chk} &
    {I.guard(I.IIllegal{}, m_33) == I.Ok{} : I.Chk}

# [def] apply
law apply_def:
  for +m_0: I.Mach
  for +d_0: Word(5n)
  for +s_0: Word(5n)
  for +m_1: I.Mach
  for +d_1: Word(5n)
  for +s_1: Word(5n)
  for +m_2: I.Mach
  for +d_2: Word(5n)
  for +s_2: Word(5n)
  for +m_3: I.Mach
  for +d_3: Word(5n)
  for +m_4: I.Mach
  for +d_4: Word(5n)
  for +imm_4: Word(16n)
  for +m_5: I.Mach
  for +d_5: Word(5n)
  for +imm_5: Word(16n)
  for +m_6: I.Mach
  for +d_6: Word(5n)
  for +a_6: Word(5n)
  for +b_6: Word(5n)
  for +m_7: I.Mach
  for +d_7: Word(5n)
  for +a_7: Word(5n)
  for +b_7: Word(5n)
  for +m_8: I.Mach
  for +d_8: Word(5n)
  for +a_8: Word(5n)
  for +b_8: Word(5n)
  for +m_9: I.Mach
  for +d_9: Word(5n)
  for +a_9: Word(5n)
  for +sh_9: Word(5n)
  for +m_10: I.Mach
  for +d_10: Word(5n)
  for +a_10: Word(5n)
  for +sh_10: Word(5n)
  for +m_11: I.Mach
  for +a_11: Word(5n)
  for +b_11: Word(5n)
  for +m_12: I.Mach
  for +c_12: Word(5n)
  for +a_12: Word(5n)
  for +b_12: Word(5n)
  for +m_13: I.Mach
  for +d_13: Word(5n)
  for +a_13: Word(5n)
  for +m_14: I.Mach
  for +d_14: Word(5n)
  for +a_14: Word(5n)
  for +m_15: I.Mach
  for +d_15: Word(5n)
  for +sh_15: Word(5n)
  for +m_16: I.Mach
  for +d_16: Word(5n)
  for +sh_16: Word(5n)
  for +m_17: I.Mach
  for +d_17: Word(5n)
  for +a_17: Word(5n)
  for +b_17: Word(5n)
  for +m_18: I.Mach
  for +m_19: I.Mach
  for +s_19: Word(5n)
  for +off_19: Word(16n)
  for +m_20: I.Mach
  for +s_20: Word(5n)
  for +off_20: Word(16n)
  for +m_21: I.Mach
  for +s_21: Word(5n)
  for +off_21: Word(16n)
  for +m_22: I.Mach
  for +s_22: Word(5n)
  for +off_22: Word(16n)
  for +m_23: I.Mach
  for +off_23: Word(26n)
  for +m_24: I.Mach
  for +off_24: Word(26n)
  for +m_25: I.Mach
  for +d_25: Word(5n)
  for +m_26: I.Mach
  for +d_26: Word(5n)
  for +m_27: I.Mach
  for +d_27: Word(5n)
  for +m_28: I.Mach
  for +d_28: Word(5n)
  for +m_29: I.Mach
  for +d_29: Word(5n)
  for +m_30: I.Mach
  for +d_30: Word(5n)
  for +m_31: I.Mach
  for +d_31: Word(5n)
  for +m_32: I.Mach
  for +s_32: Word(5n)
  for +m_33: I.Mach
  {I.apply(I.IAdd{d_0, s_0}, m_0) == I.addv(m_0, d_0, I.reg(m_0, s_0)) : I.Mach} &
    {I.apply(I.ISub{d_1, s_1}, m_1) == I.subv(m_1, d_1, I.reg(m_1, s_1)) : I.Mach} &
    {I.apply(I.IXor{d_2, s_2}, m_2) == I.xorv(m_2, d_2, I.reg(m_2, s_2)) : I.Mach} &
    {I.apply(I.INeg{d_3}, m_3) == I.setreg(m_3, d_3, Word.sub(32n, Word.zero(32n), I.reg(m_3, d_3))) : I.Mach} &
    {I.apply(I.IAddi{d_4, imm_4}, m_4) == I.addv(m_4, d_4, I.sext16(imm_4)) : I.Mach} &
    {I.apply(I.IXori{d_5, imm_5}, m_5) == I.xorv(m_5, d_5, I.zext16(imm_5)) : I.Mach} &
    {I.apply(I.IAndx{d_6, a_6, b_6}, m_6) == I.xorv(m_6, d_6, Word.and(32n, I.reg(m_6, a_6), I.reg(m_6, b_6))) : I.Mach} &
    {I.apply(I.IOrx{d_7, a_7, b_7}, m_7) == I.xorv(m_7, d_7, Word.or(32n, I.reg(m_7, a_7), I.reg(m_7, b_7))) : I.Mach} &
    {I.apply(I.IMac{d_8, a_8, b_8}, m_8) == I.addv(m_8, d_8, Word.mul(32n, I.reg(m_8, a_8), I.reg(m_8, b_8))) : I.Mach} &
    {I.apply(I.ISllx{d_9, a_9, sh_9}, m_9) == I.xorv(m_9, d_9, I.shlk(I.rn(sh_9), I.reg(m_9, a_9))) : I.Mach} &
    {I.apply(I.ISrlx{d_10, a_10, sh_10}, m_10) == I.xorv(m_10, d_10, I.shrk(I.rn(sh_10), I.reg(m_10, a_10))) : I.Mach} &
    {I.apply(I.ISwap{a_11, b_11}, m_11) == I.swapregs(m_11, a_11, b_11) : I.Mach} &
    {I.apply(I.ICswap{c_12, a_12, b_12}, m_12) == I.cswap_sel(I.nonzero(32n, I.reg(m_12, c_12)), m_12, a_12, b_12) : I.Mach} &
    {I.apply(I.IExch{d_13, a_13}, m_13) == I.exch(m_13, d_13, a_13) : I.Mach} &
    {I.apply(I.IMxor{d_14, a_14}, m_14) == I.xorv(m_14, d_14, I.mget(m_14, Word.to_nat(32n, I.reg(m_14, a_14)))) : I.Mach} &
    {I.apply(I.IRotl{d_15, sh_15}, m_15) == I.setreg(m_15, d_15, I.rotlk(I.rn(sh_15), I.reg(m_15, d_15))) : I.Mach} &
    {I.apply(I.IRotr{d_16, sh_16}, m_16) == I.setreg(m_16, d_16, I.rotrk(I.rn(sh_16), I.reg(m_16, d_16))) : I.Mach} &
    {I.apply(I.ISltux{d_17, a_17, b_17}, m_17) == I.xorv(m_17, d_17, I.ltu(I.reg(m_17, a_17), I.reg(m_17, b_17))) : I.Mach} &
    {I.apply(I.IHalt{}, m_18) == m_18 : I.Mach} &
    {I.apply(I.IBnz{s_19, off_19}, m_19) == m_19 : I.Mach} &
    {I.apply(I.ICbnz{s_20, off_20}, m_20) == m_20 : I.Mach} &
    {I.apply(I.IBgtz{s_21, off_21}, m_21) == m_21 : I.Mach} &
    {I.apply(I.ICbgtz{s_22, off_22}, m_22) == m_22 : I.Mach} &
    {I.apply(I.IBra{off_23}, m_23) == m_23 : I.Mach} &
    {I.apply(I.ICbra{off_24}, m_24) == m_24 : I.Mach} &
    {I.apply(I.ISwapbr{d_25}, m_25) == m_25 : I.Mach} &
    {I.apply(I.IPark{d_26}, m_26) == m_26 : I.Mach} &
    {I.apply(I.IWake{d_27}, m_27) == m_27 : I.Mach} &
    {I.apply(I.IParkz{d_28}, m_28) == m_28 : I.Mach} &
    {I.apply(I.IWakez{d_29}, m_29) == m_29 : I.Mach} &
    {I.apply(I.IBurn{d_30}, m_30) == m_30 : I.Mach} &
    {I.apply(I.IIn{d_31}, m_31) == m_31 : I.Mach} &
    {I.apply(I.IOut{s_32}, m_32) == m_32 : I.Mach} &
    {I.apply(I.IIllegal{}, m_33) == m_33 : I.Mach}

# [def] unapply
law unapply_def:
  for +m_0: I.Mach
  for +d_0: Word(5n)
  for +s_0: Word(5n)
  for +m_1: I.Mach
  for +d_1: Word(5n)
  for +s_1: Word(5n)
  for +m_2: I.Mach
  for +d_2: Word(5n)
  for +imm_2: Word(16n)
  for +m_3: I.Mach
  for +d_3: Word(5n)
  for +a_3: Word(5n)
  for +b_3: Word(5n)
  for +m_4: I.Mach
  for +d_4: Word(5n)
  for +s_4: Word(5n)
  for +m_5: I.Mach
  for +d_5: Word(5n)
  for +m_6: I.Mach
  for +d_6: Word(5n)
  for +imm_6: Word(16n)
  for +m_7: I.Mach
  for +d_7: Word(5n)
  for +a_7: Word(5n)
  for +b_7: Word(5n)
  for +m_8: I.Mach
  for +d_8: Word(5n)
  for +a_8: Word(5n)
  for +b_8: Word(5n)
  for +m_9: I.Mach
  for +d_9: Word(5n)
  for +a_9: Word(5n)
  for +sh_9: Word(5n)
  for +m_10: I.Mach
  for +d_10: Word(5n)
  for +a_10: Word(5n)
  for +sh_10: Word(5n)
  for +m_11: I.Mach
  for +a_11: Word(5n)
  for +b_11: Word(5n)
  for +m_12: I.Mach
  for +c_12: Word(5n)
  for +a_12: Word(5n)
  for +b_12: Word(5n)
  for +m_13: I.Mach
  for +d_13: Word(5n)
  for +a_13: Word(5n)
  for +m_14: I.Mach
  for +d_14: Word(5n)
  for +a_14: Word(5n)
  for +m_15: I.Mach
  for +d_15: Word(5n)
  for +sh_15: Word(5n)
  for +m_16: I.Mach
  for +d_16: Word(5n)
  for +sh_16: Word(5n)
  for +m_17: I.Mach
  for +d_17: Word(5n)
  for +a_17: Word(5n)
  for +b_17: Word(5n)
  for +m_18: I.Mach
  for +m_19: I.Mach
  for +s_19: Word(5n)
  for +off_19: Word(16n)
  for +m_20: I.Mach
  for +s_20: Word(5n)
  for +off_20: Word(16n)
  for +m_21: I.Mach
  for +s_21: Word(5n)
  for +off_21: Word(16n)
  for +m_22: I.Mach
  for +s_22: Word(5n)
  for +off_22: Word(16n)
  for +m_23: I.Mach
  for +off_23: Word(26n)
  for +m_24: I.Mach
  for +off_24: Word(26n)
  for +m_25: I.Mach
  for +d_25: Word(5n)
  for +m_26: I.Mach
  for +d_26: Word(5n)
  for +m_27: I.Mach
  for +d_27: Word(5n)
  for +m_28: I.Mach
  for +d_28: Word(5n)
  for +m_29: I.Mach
  for +d_29: Word(5n)
  for +m_30: I.Mach
  for +d_30: Word(5n)
  for +m_31: I.Mach
  for +d_31: Word(5n)
  for +m_32: I.Mach
  for +s_32: Word(5n)
  for +m_33: I.Mach
  {I.unapply(I.IAdd{d_0, s_0}, m_0) == I.subv(m_0, d_0, I.reg(m_0, s_0)) : I.Mach} &
    {I.unapply(I.ISub{d_1, s_1}, m_1) == I.addv(m_1, d_1, I.reg(m_1, s_1)) : I.Mach} &
    {I.unapply(I.IAddi{d_2, imm_2}, m_2) == I.subv(m_2, d_2, I.sext16(imm_2)) : I.Mach} &
    {I.unapply(I.IMac{d_3, a_3, b_3}, m_3) == I.subv(m_3, d_3, Word.mul(32n, I.reg(m_3, a_3), I.reg(m_3, b_3))) : I.Mach} &
    {I.unapply(I.IXor{d_4, s_4}, m_4) == I.apply(I.IXor{d_4, s_4}, m_4) : I.Mach} &
    {I.unapply(I.INeg{d_5}, m_5) == I.apply(I.INeg{d_5}, m_5) : I.Mach} &
    {I.unapply(I.IXori{d_6, imm_6}, m_6) == I.apply(I.IXori{d_6, imm_6}, m_6) : I.Mach} &
    {I.unapply(I.IAndx{d_7, a_7, b_7}, m_7) == I.apply(I.IAndx{d_7, a_7, b_7}, m_7) : I.Mach} &
    {I.unapply(I.IOrx{d_8, a_8, b_8}, m_8) == I.apply(I.IOrx{d_8, a_8, b_8}, m_8) : I.Mach} &
    {I.unapply(I.ISllx{d_9, a_9, sh_9}, m_9) == I.apply(I.ISllx{d_9, a_9, sh_9}, m_9) : I.Mach} &
    {I.unapply(I.ISrlx{d_10, a_10, sh_10}, m_10) == I.apply(I.ISrlx{d_10, a_10, sh_10}, m_10) : I.Mach} &
    {I.unapply(I.ISwap{a_11, b_11}, m_11) == I.apply(I.ISwap{a_11, b_11}, m_11) : I.Mach} &
    {I.unapply(I.ICswap{c_12, a_12, b_12}, m_12) == I.apply(I.ICswap{c_12, a_12, b_12}, m_12) : I.Mach} &
    {I.unapply(I.IExch{d_13, a_13}, m_13) == I.apply(I.IExch{d_13, a_13}, m_13) : I.Mach} &
    {I.unapply(I.IMxor{d_14, a_14}, m_14) == I.apply(I.IMxor{d_14, a_14}, m_14) : I.Mach} &
    {I.unapply(I.IRotl{d_15, sh_15}, m_15) == I.apply(I.IRotr{d_15, sh_15}, m_15) : I.Mach} &
    {I.unapply(I.IRotr{d_16, sh_16}, m_16) == I.apply(I.IRotl{d_16, sh_16}, m_16) : I.Mach} &
    {I.unapply(I.ISltux{d_17, a_17, b_17}, m_17) == I.apply(I.ISltux{d_17, a_17, b_17}, m_17) : I.Mach} &
    {I.unapply(I.IHalt{}, m_18) == m_18 : I.Mach} &
    {I.unapply(I.IBnz{s_19, off_19}, m_19) == m_19 : I.Mach} &
    {I.unapply(I.ICbnz{s_20, off_20}, m_20) == m_20 : I.Mach} &
    {I.unapply(I.IBgtz{s_21, off_21}, m_21) == m_21 : I.Mach} &
    {I.unapply(I.ICbgtz{s_22, off_22}, m_22) == m_22 : I.Mach} &
    {I.unapply(I.IBra{off_23}, m_23) == m_23 : I.Mach} &
    {I.unapply(I.ICbra{off_24}, m_24) == m_24 : I.Mach} &
    {I.unapply(I.ISwapbr{d_25}, m_25) == m_25 : I.Mach} &
    {I.unapply(I.IPark{d_26}, m_26) == m_26 : I.Mach} &
    {I.unapply(I.IWake{d_27}, m_27) == m_27 : I.Mach} &
    {I.unapply(I.IParkz{d_28}, m_28) == m_28 : I.Mach} &
    {I.unapply(I.IWakez{d_29}, m_29) == m_29 : I.Mach} &
    {I.unapply(I.IBurn{d_30}, m_30) == m_30 : I.Mach} &
    {I.unapply(I.IIn{d_31}, m_31) == m_31 : I.Mach} &
    {I.unapply(I.IOut{s_32}, m_32) == m_32 : I.Mach} &
    {I.unapply(I.IIllegal{}, m_33) == m_33 : I.Mach}

# [def] plain
law plain_def:
  for +i: I.Instr
  for +m: I.Mach
  {I.plain(i, m) == I.gate(I.guard(i, m), m, I.Run{I.apply(i, m)}) : I.Res}

# [def] unplain
law unplain_def:
  for +i: I.Instr
  for +m: I.Mach
  {I.unplain(i, m) == I.gate(I.guard(i, m), m, I.Run{I.unapply(i, m)}) : I.Res}

# [def] fwd
law fwd_def:
  for +m_0: I.Mach
  for +m_1: I.Mach
  for +d_1: Word(5n)
  for +s_1: Word(5n)
  for +m_2: I.Mach
  for +d_2: Word(5n)
  for +s_2: Word(5n)
  for +m_3: I.Mach
  for +d_3: Word(5n)
  for +s_3: Word(5n)
  for +m_4: I.Mach
  for +d_4: Word(5n)
  for +m_5: I.Mach
  for +d_5: Word(5n)
  for +imm_5: Word(16n)
  for +m_6: I.Mach
  for +d_6: Word(5n)
  for +imm_6: Word(16n)
  for +m_7: I.Mach
  for +d_7: Word(5n)
  for +a_7: Word(5n)
  for +b_7: Word(5n)
  for +m_8: I.Mach
  for +d_8: Word(5n)
  for +a_8: Word(5n)
  for +b_8: Word(5n)
  for +m_9: I.Mach
  for +d_9: Word(5n)
  for +a_9: Word(5n)
  for +b_9: Word(5n)
  for +m_10: I.Mach
  for +d_10: Word(5n)
  for +a_10: Word(5n)
  for +sh_10: Word(5n)
  for +m_11: I.Mach
  for +d_11: Word(5n)
  for +a_11: Word(5n)
  for +sh_11: Word(5n)
  for +m_12: I.Mach
  for +a_12: Word(5n)
  for +b_12: Word(5n)
  for +m_13: I.Mach
  for +c_13: Word(5n)
  for +a_13: Word(5n)
  for +b_13: Word(5n)
  for +m_14: I.Mach
  for +d_14: Word(5n)
  for +a_14: Word(5n)
  for +m_15: I.Mach
  for +d_15: Word(5n)
  for +a_15: Word(5n)
  for +m_16: I.Mach
  for +d_16: Word(5n)
  for +sh_16: Word(5n)
  for +m_17: I.Mach
  for +d_17: Word(5n)
  for +sh_17: Word(5n)
  for +m_18: I.Mach
  for +d_18: Word(5n)
  for +a_18: Word(5n)
  for +b_18: Word(5n)
  for +m_19: I.Mach
  for +s_19: Word(5n)
  for +off_19: Word(16n)
  for +m_20: I.Mach
  for +s_20: Word(5n)
  for +off_20: Word(16n)
  for +m_21: I.Mach
  for +s_21: Word(5n)
  for +off_21: Word(16n)
  for +m_22: I.Mach
  for +s_22: Word(5n)
  for +off_22: Word(16n)
  for +m_23: I.Mach
  for +off_23: Word(26n)
  for +m_24: I.Mach
  for +off_24: Word(26n)
  for +m_25: I.Mach
  for +d_25: Word(5n)
  for +m_26: I.Mach
  for +d_26: Word(5n)
  for +m_27: I.Mach
  for +d_27: Word(5n)
  for +m_28: I.Mach
  for +d_28: Word(5n)
  for +m_29: I.Mach
  for +d_29: Word(5n)
  for +m_30: I.Mach
  for +d_30: Word(5n)
  for +m_31: I.Mach
  for +d_31: Word(5n)
  for +m_32: I.Mach
  for +s_32: Word(5n)
  for +m_33: I.Mach
  {I.fwd(I.IHalt{}, m_0) == I.Stop{I.THalt{}, m_0} : I.Res} &
    {I.fwd(I.IAdd{d_1, s_1}, m_1) == I.plain(I.IAdd{d_1, s_1}, m_1) : I.Res} &
    {I.fwd(I.ISub{d_2, s_2}, m_2) == I.plain(I.ISub{d_2, s_2}, m_2) : I.Res} &
    {I.fwd(I.IXor{d_3, s_3}, m_3) == I.plain(I.IXor{d_3, s_3}, m_3) : I.Res} &
    {I.fwd(I.INeg{d_4}, m_4) == I.plain(I.INeg{d_4}, m_4) : I.Res} &
    {I.fwd(I.IAddi{d_5, imm_5}, m_5) == I.plain(I.IAddi{d_5, imm_5}, m_5) : I.Res} &
    {I.fwd(I.IXori{d_6, imm_6}, m_6) == I.plain(I.IXori{d_6, imm_6}, m_6) : I.Res} &
    {I.fwd(I.IAndx{d_7, a_7, b_7}, m_7) == I.plain(I.IAndx{d_7, a_7, b_7}, m_7) : I.Res} &
    {I.fwd(I.IOrx{d_8, a_8, b_8}, m_8) == I.plain(I.IOrx{d_8, a_8, b_8}, m_8) : I.Res} &
    {I.fwd(I.IMac{d_9, a_9, b_9}, m_9) == I.plain(I.IMac{d_9, a_9, b_9}, m_9) : I.Res} &
    {I.fwd(I.ISllx{d_10, a_10, sh_10}, m_10) == I.plain(I.ISllx{d_10, a_10, sh_10}, m_10) : I.Res} &
    {I.fwd(I.ISrlx{d_11, a_11, sh_11}, m_11) == I.plain(I.ISrlx{d_11, a_11, sh_11}, m_11) : I.Res} &
    {I.fwd(I.ISwap{a_12, b_12}, m_12) == I.plain(I.ISwap{a_12, b_12}, m_12) : I.Res} &
    {I.fwd(I.ICswap{c_13, a_13, b_13}, m_13) == I.plain(I.ICswap{c_13, a_13, b_13}, m_13) : I.Res} &
    {I.fwd(I.IExch{d_14, a_14}, m_14) == I.plain(I.IExch{d_14, a_14}, m_14) : I.Res} &
    {I.fwd(I.IMxor{d_15, a_15}, m_15) == I.plain(I.IMxor{d_15, a_15}, m_15) : I.Res} &
    {I.fwd(I.IRotl{d_16, sh_16}, m_16) == I.plain(I.IRotl{d_16, sh_16}, m_16) : I.Res} &
    {I.fwd(I.IRotr{d_17, sh_17}, m_17) == I.plain(I.IRotr{d_17, sh_17}, m_17) : I.Res} &
    {I.fwd(I.ISltux{d_18, a_18, b_18}, m_18) == I.plain(I.ISltux{d_18, a_18, b_18}, m_18) : I.Res} &
    {I.fwd(I.IBnz{s_19, off_19}, m_19) == I.br_from(I.nonzero(32n, I.reg(m_19, s_19)), I.sext16(off_19), m_19) : I.Res} &
    {I.fwd(I.ICbnz{s_20, off_20}, m_20) == I.come_from(I.nonzero(32n, I.reg(m_20, s_20)), I.sext16(off_20), m_20) : I.Res} &
    {I.fwd(I.IBgtz{s_21, off_21}, m_21) == I.br_from(I.gtz(I.reg(m_21, s_21)), I.sext16(off_21), m_21) : I.Res} &
    {I.fwd(I.ICbgtz{s_22, off_22}, m_22) == I.come_from(I.gtz(I.reg(m_22, s_22)), I.sext16(off_22), m_22) : I.Res} &
    {I.fwd(I.IBra{off_23}, m_23) == I.br_from(True{}, I.sext26(off_23), m_23) : I.Res} &
    {I.fwd(I.ICbra{off_24}, m_24) == I.come_from(True{}, I.sext26(off_24), m_24) : I.Res} &
    {I.fwd(I.ISwapbr{d_25}, m_25) == I.dst(m_25, d_25, I.Run{I.setbr(I.setreg(m_25, d_25, I.brof(m_25)), I.reg(m_25, d_25))}) : I.Res} &
    {I.fwd(I.IPark{d_26}, m_26) == I.brz(m_26, I.dst(m_26, d_26, I.Run{I.setpk(m_26, d_26, I.lit(1))})) : I.Res} &
    {I.fwd(I.IWake{d_27}, m_27) == I.brz(m_27, I.dst(m_27, d_27, I.chk(I.parked(m_27, d_27, I.lit(1)), I.TPark{}, m_27, I.Run{I.setpk(m_27, d_27, Word.zero(32n))}))) : I.Res} &
    {I.fwd(I.IParkz{d_28}, m_28) == I.brz(m_28, I.dst(m_28, d_28, I.chk(I.isz(I.reg(m_28, d_28)), I.TNull{}, m_28, I.Run{I.setpk(m_28, d_28, I.lit(2))}))) : I.Res} &
    {I.fwd(I.IWakez{d_29}, m_29) == I.brz(m_29, I.dst(m_29, d_29, I.chk(I.parked(m_29, d_29, I.lit(2)), I.TPark{}, m_29, I.chk(I.isz(I.reg(m_29, d_29)), I.TNull{}, m_29, I.Run{I.setpk(m_29, d_29, Word.zero(32n))})))) : I.Res} &
    {I.fwd(I.IBurn{d_30}, m_30) == I.brz(m_30, I.dst(m_30, d_30, I.Run{I.setreg(m_30, d_30, Word.zero(32n))})) : I.Res} &
    {I.fwd(I.IIn{d_31}, m_31) == I.brz(m_31, I.dst(m_31, d_31, I.chk(I.isz(I.reg(m_31, d_31)), I.TNull{}, m_31, I.take_input(m_31, d_31)))) : I.Res} &
    {I.fwd(I.IOut{s_32}, m_32) == I.brz(m_32, I.Run{I.emit(m_32, I.reg(m_32, s_32))}) : I.Res} &
    {I.fwd(I.IIllegal{}, m_33) == I.Stop{I.TDecode{}, m_33} : I.Res}

# [def] bwd
law bwd_def:
  for +m_0: I.Mach
  for +m_1: I.Mach
  for +d_1: Word(5n)
  for +s_1: Word(5n)
  for +m_2: I.Mach
  for +d_2: Word(5n)
  for +s_2: Word(5n)
  for +m_3: I.Mach
  for +d_3: Word(5n)
  for +s_3: Word(5n)
  for +m_4: I.Mach
  for +d_4: Word(5n)
  for +m_5: I.Mach
  for +d_5: Word(5n)
  for +imm_5: Word(16n)
  for +m_6: I.Mach
  for +d_6: Word(5n)
  for +imm_6: Word(16n)
  for +m_7: I.Mach
  for +d_7: Word(5n)
  for +a_7: Word(5n)
  for +b_7: Word(5n)
  for +m_8: I.Mach
  for +d_8: Word(5n)
  for +a_8: Word(5n)
  for +b_8: Word(5n)
  for +m_9: I.Mach
  for +d_9: Word(5n)
  for +a_9: Word(5n)
  for +b_9: Word(5n)
  for +m_10: I.Mach
  for +d_10: Word(5n)
  for +a_10: Word(5n)
  for +sh_10: Word(5n)
  for +m_11: I.Mach
  for +d_11: Word(5n)
  for +a_11: Word(5n)
  for +sh_11: Word(5n)
  for +m_12: I.Mach
  for +a_12: Word(5n)
  for +b_12: Word(5n)
  for +m_13: I.Mach
  for +c_13: Word(5n)
  for +a_13: Word(5n)
  for +b_13: Word(5n)
  for +m_14: I.Mach
  for +d_14: Word(5n)
  for +a_14: Word(5n)
  for +m_15: I.Mach
  for +d_15: Word(5n)
  for +a_15: Word(5n)
  for +m_16: I.Mach
  for +d_16: Word(5n)
  for +sh_16: Word(5n)
  for +m_17: I.Mach
  for +d_17: Word(5n)
  for +sh_17: Word(5n)
  for +m_18: I.Mach
  for +d_18: Word(5n)
  for +a_18: Word(5n)
  for +b_18: Word(5n)
  for +m_19: I.Mach
  for +s_19: Word(5n)
  for +off_19: Word(16n)
  for +m_20: I.Mach
  for +s_20: Word(5n)
  for +off_20: Word(16n)
  for +m_21: I.Mach
  for +s_21: Word(5n)
  for +off_21: Word(16n)
  for +m_22: I.Mach
  for +s_22: Word(5n)
  for +off_22: Word(16n)
  for +m_23: I.Mach
  for +off_23: Word(26n)
  for +m_24: I.Mach
  for +off_24: Word(26n)
  for +m_25: I.Mach
  for +d_25: Word(5n)
  for +m_26: I.Mach
  for +d_26: Word(5n)
  for +m_27: I.Mach
  for +d_27: Word(5n)
  for +m_28: I.Mach
  for +d_28: Word(5n)
  for +m_29: I.Mach
  for +d_29: Word(5n)
  for +m_30: I.Mach
  for +d_30: Word(5n)
  for +m_31: I.Mach
  for +d_31: Word(5n)
  for +m_32: I.Mach
  for +s_32: Word(5n)
  for +m_33: I.Mach
  {I.bwd(I.IHalt{}, m_0) == I.Stop{I.THalt{}, m_0} : I.Res} &
    {I.bwd(I.IAdd{d_1, s_1}, m_1) == I.unplain(I.IAdd{d_1, s_1}, m_1) : I.Res} &
    {I.bwd(I.ISub{d_2, s_2}, m_2) == I.unplain(I.ISub{d_2, s_2}, m_2) : I.Res} &
    {I.bwd(I.IXor{d_3, s_3}, m_3) == I.unplain(I.IXor{d_3, s_3}, m_3) : I.Res} &
    {I.bwd(I.INeg{d_4}, m_4) == I.unplain(I.INeg{d_4}, m_4) : I.Res} &
    {I.bwd(I.IAddi{d_5, imm_5}, m_5) == I.unplain(I.IAddi{d_5, imm_5}, m_5) : I.Res} &
    {I.bwd(I.IXori{d_6, imm_6}, m_6) == I.unplain(I.IXori{d_6, imm_6}, m_6) : I.Res} &
    {I.bwd(I.IAndx{d_7, a_7, b_7}, m_7) == I.unplain(I.IAndx{d_7, a_7, b_7}, m_7) : I.Res} &
    {I.bwd(I.IOrx{d_8, a_8, b_8}, m_8) == I.unplain(I.IOrx{d_8, a_8, b_8}, m_8) : I.Res} &
    {I.bwd(I.IMac{d_9, a_9, b_9}, m_9) == I.unplain(I.IMac{d_9, a_9, b_9}, m_9) : I.Res} &
    {I.bwd(I.ISllx{d_10, a_10, sh_10}, m_10) == I.unplain(I.ISllx{d_10, a_10, sh_10}, m_10) : I.Res} &
    {I.bwd(I.ISrlx{d_11, a_11, sh_11}, m_11) == I.unplain(I.ISrlx{d_11, a_11, sh_11}, m_11) : I.Res} &
    {I.bwd(I.ISwap{a_12, b_12}, m_12) == I.unplain(I.ISwap{a_12, b_12}, m_12) : I.Res} &
    {I.bwd(I.ICswap{c_13, a_13, b_13}, m_13) == I.unplain(I.ICswap{c_13, a_13, b_13}, m_13) : I.Res} &
    {I.bwd(I.IExch{d_14, a_14}, m_14) == I.unplain(I.IExch{d_14, a_14}, m_14) : I.Res} &
    {I.bwd(I.IMxor{d_15, a_15}, m_15) == I.unplain(I.IMxor{d_15, a_15}, m_15) : I.Res} &
    {I.bwd(I.IRotl{d_16, sh_16}, m_16) == I.unplain(I.IRotl{d_16, sh_16}, m_16) : I.Res} &
    {I.bwd(I.IRotr{d_17, sh_17}, m_17) == I.unplain(I.IRotr{d_17, sh_17}, m_17) : I.Res} &
    {I.bwd(I.ISltux{d_18, a_18, b_18}, m_18) == I.unplain(I.ISltux{d_18, a_18, b_18}, m_18) : I.Res} &
    {I.bwd(I.IBnz{s_19, off_19}, m_19) == I.come_from(I.nonzero(32n, I.reg(m_19, s_19)), I.sext16(off_19), m_19) : I.Res} &
    {I.bwd(I.ICbnz{s_20, off_20}, m_20) == I.br_from(I.nonzero(32n, I.reg(m_20, s_20)), I.sext16(off_20), m_20) : I.Res} &
    {I.bwd(I.IBgtz{s_21, off_21}, m_21) == I.come_from(I.gtz(I.reg(m_21, s_21)), I.sext16(off_21), m_21) : I.Res} &
    {I.bwd(I.ICbgtz{s_22, off_22}, m_22) == I.br_from(I.gtz(I.reg(m_22, s_22)), I.sext16(off_22), m_22) : I.Res} &
    {I.bwd(I.IBra{off_23}, m_23) == I.come_from(True{}, I.sext26(off_23), m_23) : I.Res} &
    {I.bwd(I.ICbra{off_24}, m_24) == I.br_from(True{}, I.sext26(off_24), m_24) : I.Res} &
    {I.bwd(I.ISwapbr{d_25}, m_25) == I.dst(m_25, d_25, I.Run{I.setbr(I.setreg(m_25, d_25, I.brof(m_25)), I.reg(m_25, d_25))}) : I.Res} &
    {I.bwd(I.IPark{d_26}, m_26) == I.brz(m_26, I.dst(m_26, d_26, I.chk(I.parked(m_26, d_26, I.lit(1)), I.TPark{}, m_26, I.Run{I.setpk(m_26, d_26, Word.zero(32n))}))) : I.Res} &
    {I.bwd(I.IWake{d_27}, m_27) == I.brz(m_27, I.dst(m_27, d_27, I.Run{I.setpk(m_27, d_27, I.lit(1))})) : I.Res} &
    {I.bwd(I.IParkz{d_28}, m_28) == I.brz(m_28, I.dst(m_28, d_28, I.chk(I.parked(m_28, d_28, I.lit(2)), I.TPark{}, m_28, I.chk(I.isz(I.reg(m_28, d_28)), I.TNull{}, m_28, I.Run{I.setpk(m_28, d_28, Word.zero(32n))})))) : I.Res} &
    {I.bwd(I.IWakez{d_29}, m_29) == I.brz(m_29, I.dst(m_29, d_29, I.chk(I.isz(I.reg(m_29, d_29)), I.TNull{}, m_29, I.Run{I.setpk(m_29, d_29, I.lit(2))}))) : I.Res} &
    {I.bwd(I.IBurn{d_30}, m_30) == I.Stop{I.THorizon{}, m_30} : I.Res} &
    {I.bwd(I.IIn{d_31}, m_31) == I.Stop{I.THorizon{}, m_31} : I.Res} &
    {I.bwd(I.IOut{s_32}, m_32) == I.Stop{I.THorizon{}, m_32} : I.Res} &
    {I.bwd(I.IIllegal{}, m_33) == I.Stop{I.TDecode{}, m_33} : I.Res}

# [def] bwakes
law bwakes_def:
  for +d_0: Word(5n)
  for +d_1: Word(5n)
  for +d_3: Word(5n)
  for +s_3: Word(5n)
  for +d_4: Word(5n)
  for +s_4: Word(5n)
  for +d_5: Word(5n)
  for +s_5: Word(5n)
  for +d_6: Word(5n)
  for +d_7: Word(5n)
  for +imm_7: Word(16n)
  for +d_8: Word(5n)
  for +imm_8: Word(16n)
  for +d_9: Word(5n)
  for +a_9: Word(5n)
  for +b_9: Word(5n)
  for +d_10: Word(5n)
  for +a_10: Word(5n)
  for +b_10: Word(5n)
  for +d_11: Word(5n)
  for +a_11: Word(5n)
  for +b_11: Word(5n)
  for +d_12: Word(5n)
  for +a_12: Word(5n)
  for +sh_12: Word(5n)
  for +d_13: Word(5n)
  for +a_13: Word(5n)
  for +sh_13: Word(5n)
  for +a_14: Word(5n)
  for +b_14: Word(5n)
  for +c_15: Word(5n)
  for +a_15: Word(5n)
  for +b_15: Word(5n)
  for +d_16: Word(5n)
  for +a_16: Word(5n)
  for +d_17: Word(5n)
  for +a_17: Word(5n)
  for +s_18: Word(5n)
  for +off_18: Word(16n)
  for +s_19: Word(5n)
  for +off_19: Word(16n)
  for +s_20: Word(5n)
  for +off_20: Word(16n)
  for +s_21: Word(5n)
  for +off_21: Word(16n)
  for +off_22: Word(26n)
  for +off_23: Word(26n)
  for +d_24: Word(5n)
  for +d_25: Word(5n)
  for +d_26: Word(5n)
  for +d_27: Word(5n)
  for +d_28: Word(5n)
  for +s_29: Word(5n)
  for +d_30: Word(5n)
  for +sh_30: Word(5n)
  for +d_31: Word(5n)
  for +sh_31: Word(5n)
  for +d_32: Word(5n)
  for +a_32: Word(5n)
  for +b_32: Word(5n)
  {I.bwakes(I.IPark{d_0}) == True{} : Bool} &
    {I.bwakes(I.IParkz{d_1}) == True{} : Bool} &
    {I.bwakes(I.IHalt{}) == False{} : Bool} &
    {I.bwakes(I.IAdd{d_3, s_3}) == False{} : Bool} &
    {I.bwakes(I.ISub{d_4, s_4}) == False{} : Bool} &
    {I.bwakes(I.IXor{d_5, s_5}) == False{} : Bool} &
    {I.bwakes(I.INeg{d_6}) == False{} : Bool} &
    {I.bwakes(I.IAddi{d_7, imm_7}) == False{} : Bool} &
    {I.bwakes(I.IXori{d_8, imm_8}) == False{} : Bool} &
    {I.bwakes(I.IAndx{d_9, a_9, b_9}) == False{} : Bool} &
    {I.bwakes(I.IOrx{d_10, a_10, b_10}) == False{} : Bool} &
    {I.bwakes(I.IMac{d_11, a_11, b_11}) == False{} : Bool} &
    {I.bwakes(I.ISllx{d_12, a_12, sh_12}) == False{} : Bool} &
    {I.bwakes(I.ISrlx{d_13, a_13, sh_13}) == False{} : Bool} &
    {I.bwakes(I.ISwap{a_14, b_14}) == False{} : Bool} &
    {I.bwakes(I.ICswap{c_15, a_15, b_15}) == False{} : Bool} &
    {I.bwakes(I.IExch{d_16, a_16}) == False{} : Bool} &
    {I.bwakes(I.IMxor{d_17, a_17}) == False{} : Bool} &
    {I.bwakes(I.IBnz{s_18, off_18}) == False{} : Bool} &
    {I.bwakes(I.ICbnz{s_19, off_19}) == False{} : Bool} &
    {I.bwakes(I.IBgtz{s_20, off_20}) == False{} : Bool} &
    {I.bwakes(I.ICbgtz{s_21, off_21}) == False{} : Bool} &
    {I.bwakes(I.IBra{off_22}) == False{} : Bool} &
    {I.bwakes(I.ICbra{off_23}) == False{} : Bool} &
    {I.bwakes(I.ISwapbr{d_24}) == False{} : Bool} &
    {I.bwakes(I.IWake{d_25}) == False{} : Bool} &
    {I.bwakes(I.IWakez{d_26}) == False{} : Bool} &
    {I.bwakes(I.IBurn{d_27}) == False{} : Bool} &
    {I.bwakes(I.IIn{d_28}) == False{} : Bool} &
    {I.bwakes(I.IOut{s_29}) == False{} : Bool} &
    {I.bwakes(I.IRotl{d_30, sh_30}) == False{} : Bool} &
    {I.bwakes(I.IRotr{d_31, sh_31}) == False{} : Bool} &
    {I.bwakes(I.ISltux{d_32, a_32, b_32}) == False{} : Bool} &
    {I.bwakes(I.IIllegal{}) == False{} : Bool}

# [def] bpark_ok
law bpark_ok_def:
  for +m: I.Mach
  for +i: I.Instr
  {I.bpark_ok(m, i) == Bool.or(I.bwakes(i), I.none_parked(m, I.operands(i))) : Bool}

# [def] bopchk
law bopchk_def:
  for +m: I.Mach
  for +i: I.Instr
  for +r: I.Res
  {I.bopchk(m, i, r) == I.chk(I.all_exist(m, I.operands(i)), I.TReg{}, m, I.chk(I.bpark_ok(m, i), I.TPark{}, m, r)) : I.Res}

# [def] op
law op_def:
  for +k: U32
  {I.op(k) == I.wlo(6n, 26n, I.lit(k)) : Word(6n)}

# [def] z
law z_def:
  for +n: Nat
  {I.z(n) == I.rep(n, False{}) : Word(n)}

# [def] f3
law f3_def:
  for +d: Word(5n)
  for +a: Word(5n)
  for +b: Word(5n)
  {I.f3(d, a, b) == I.wcat(11n, I.z(11n), 15n, I.wcat(5n, b, 10n, I.wcat(5n, a, 5n, d))) : Word(26n)}

# [def] fsh
law fsh_def:
  for +d: Word(5n)
  for +a: Word(5n)
  for +sh: Word(5n)
  {I.fsh(d, a, sh) == I.wcat(6n, I.z(6n), 20n, I.wcat(5n, sh, 15n, I.wcat(5n, I.z(5n), 10n, I.wcat(5n, a, 5n, d)))) : Word(26n)}

# [def] fi
law fi_def:
  for +d: Word(5n)
  for +imm: Word(16n)
  {I.fi(d, imm) == I.wcat(16n, imm, 10n, I.wcat(5n, I.z(5n), 5n, d)) : Word(26n)}

# [def] enc
law enc_def:
  for +k: U32
  for +f: Word(26n)
  {I.enc(k, f) == I.wcat(26n, f, 6n, I.op(k)) : Word(32n)}

# [def] encode
law encode_def:
  for +d_1: Word(5n)
  for +s_1: Word(5n)
  for +d_2: Word(5n)
  for +s_2: Word(5n)
  for +d_3: Word(5n)
  for +s_3: Word(5n)
  for +d_4: Word(5n)
  for +d_5: Word(5n)
  for +imm_5: Word(16n)
  for +d_6: Word(5n)
  for +imm_6: Word(16n)
  for +d_7: Word(5n)
  for +a_7: Word(5n)
  for +b_7: Word(5n)
  for +d_8: Word(5n)
  for +a_8: Word(5n)
  for +b_8: Word(5n)
  for +d_9: Word(5n)
  for +a_9: Word(5n)
  for +b_9: Word(5n)
  for +d_10: Word(5n)
  for +a_10: Word(5n)
  for +sh_10: Word(5n)
  for +d_11: Word(5n)
  for +a_11: Word(5n)
  for +sh_11: Word(5n)
  for +a_12: Word(5n)
  for +b_12: Word(5n)
  for +c_13: Word(5n)
  for +a_13: Word(5n)
  for +b_13: Word(5n)
  for +d_14: Word(5n)
  for +a_14: Word(5n)
  for +d_15: Word(5n)
  for +a_15: Word(5n)
  for +s_16: Word(5n)
  for +off_16: Word(16n)
  for +s_17: Word(5n)
  for +off_17: Word(16n)
  for +s_18: Word(5n)
  for +off_18: Word(16n)
  for +s_19: Word(5n)
  for +off_19: Word(16n)
  for +off_20: Word(26n)
  for +off_21: Word(26n)
  for +d_22: Word(5n)
  for +d_23: Word(5n)
  for +d_24: Word(5n)
  for +d_25: Word(5n)
  for +d_26: Word(5n)
  for +d_27: Word(5n)
  for +d_28: Word(5n)
  for +s_29: Word(5n)
  for +d_30: Word(5n)
  for +sh_30: Word(5n)
  for +d_31: Word(5n)
  for +sh_31: Word(5n)
  for +d_32: Word(5n)
  for +a_32: Word(5n)
  for +b_32: Word(5n)
  {I.encode(I.IHalt{}) == I.enc(0, I.z(26n)) : Word(32n)} &
    {I.encode(I.IAdd{d_1, s_1}) == I.enc(1, I.f3(d_1, s_1, I.z(5n))) : Word(32n)} &
    {I.encode(I.ISub{d_2, s_2}) == I.enc(2, I.f3(d_2, s_2, I.z(5n))) : Word(32n)} &
    {I.encode(I.IXor{d_3, s_3}) == I.enc(3, I.f3(d_3, s_3, I.z(5n))) : Word(32n)} &
    {I.encode(I.INeg{d_4}) == I.enc(4, I.f3(d_4, I.z(5n), I.z(5n))) : Word(32n)} &
    {I.encode(I.IAddi{d_5, imm_5}) == I.enc(5, I.fi(d_5, imm_5)) : Word(32n)} &
    {I.encode(I.IXori{d_6, imm_6}) == I.enc(6, I.fi(d_6, imm_6)) : Word(32n)} &
    {I.encode(I.IAndx{d_7, a_7, b_7}) == I.enc(7, I.f3(d_7, a_7, b_7)) : Word(32n)} &
    {I.encode(I.IOrx{d_8, a_8, b_8}) == I.enc(8, I.f3(d_8, a_8, b_8)) : Word(32n)} &
    {I.encode(I.IMac{d_9, a_9, b_9}) == I.enc(9, I.f3(d_9, a_9, b_9)) : Word(32n)} &
    {I.encode(I.ISllx{d_10, a_10, sh_10}) == I.enc(10, I.fsh(d_10, a_10, sh_10)) : Word(32n)} &
    {I.encode(I.ISrlx{d_11, a_11, sh_11}) == I.enc(11, I.fsh(d_11, a_11, sh_11)) : Word(32n)} &
    {I.encode(I.ISwap{a_12, b_12}) == I.enc(12, I.f3(a_12, b_12, I.z(5n))) : Word(32n)} &
    {I.encode(I.ICswap{c_13, a_13, b_13}) == I.enc(13, I.f3(c_13, a_13, b_13)) : Word(32n)} &
    {I.encode(I.IExch{d_14, a_14}) == I.enc(14, I.f3(d_14, a_14, I.z(5n))) : Word(32n)} &
    {I.encode(I.IMxor{d_15, a_15}) == I.enc(15, I.f3(d_15, a_15, I.z(5n))) : Word(32n)} &
    {I.encode(I.IBnz{s_16, off_16}) == I.enc(16, I.fi(s_16, off_16)) : Word(32n)} &
    {I.encode(I.ICbnz{s_17, off_17}) == I.enc(17, I.fi(s_17, off_17)) : Word(32n)} &
    {I.encode(I.IBgtz{s_18, off_18}) == I.enc(18, I.fi(s_18, off_18)) : Word(32n)} &
    {I.encode(I.ICbgtz{s_19, off_19}) == I.enc(19, I.fi(s_19, off_19)) : Word(32n)} &
    {I.encode(I.IBra{off_20}) == I.enc(20, off_20) : Word(32n)} &
    {I.encode(I.ICbra{off_21}) == I.enc(21, off_21) : Word(32n)} &
    {I.encode(I.ISwapbr{d_22}) == I.enc(22, I.f3(d_22, I.z(5n), I.z(5n))) : Word(32n)} &
    {I.encode(I.IPark{d_23}) == I.enc(23, I.f3(d_23, I.z(5n), I.z(5n))) : Word(32n)} &
    {I.encode(I.IWake{d_24}) == I.enc(24, I.f3(d_24, I.z(5n), I.z(5n))) : Word(32n)} &
    {I.encode(I.IParkz{d_25}) == I.enc(25, I.f3(d_25, I.z(5n), I.z(5n))) : Word(32n)} &
    {I.encode(I.IWakez{d_26}) == I.enc(26, I.f3(d_26, I.z(5n), I.z(5n))) : Word(32n)} &
    {I.encode(I.IBurn{d_27}) == I.enc(27, I.f3(d_27, I.z(5n), I.z(5n))) : Word(32n)} &
    {I.encode(I.IIn{d_28}) == I.enc(28, I.f3(d_28, I.z(5n), I.z(5n))) : Word(32n)} &
    {I.encode(I.IOut{s_29}) == I.enc(29, I.f3(s_29, I.z(5n), I.z(5n))) : Word(32n)} &
    {I.encode(I.IRotl{d_30, sh_30}) == I.enc(30, I.fsh(d_30, I.z(5n), sh_30)) : Word(32n)} &
    {I.encode(I.IRotr{d_31, sh_31}) == I.enc(31, I.fsh(d_31, I.z(5n), sh_31)) : Word(32n)} &
    {I.encode(I.ISltux{d_32, a_32, b_32}) == I.enc(32, I.f3(d_32, a_32, b_32)) : Word(32n)} &
    {I.encode(I.IIllegal{}) == I.enc(63, I.z(26n)) : Word(32n)}

# [def] fd
law fd_def:
  for +f: Word(26n)
  {I.fd(f) == I.whi(21n, 5n, f) : Word(5n)}

# [def] fa
law fa_def:
  for +f: Word(26n)
  {I.fa(f) == I.wlo(5n, 5n, I.whi(16n, 10n, f)) : Word(5n)}

# [def] fb
law fb_def:
  for +f: Word(26n)
  {I.fb(f) == I.wlo(5n, 10n, I.whi(11n, 15n, f)) : Word(5n)}

# [def] fshamt
law fshamt_def:
  for +f: Word(26n)
  {I.fshamt(f) == I.wlo(5n, 15n, I.whi(6n, 20n, f)) : Word(5n)}

# [def] fimm
law fimm_def:
  for +f: Word(26n)
  {I.fimm(f) == I.wlo(16n, 10n, f) : Word(16n)}

# [def] dec
law dec_def:
  for +f_0: Word(26n)
  for +f_1: Word(26n)
  for +f_2: Word(26n)
  for +f_3: Word(26n)
  for +f_4: Word(26n)
  for +f_5: Word(26n)
  for +f_6: Word(26n)
  for +f_7: Word(26n)
  for +f_8: Word(26n)
  for +f_9: Word(26n)
  for +f_10: Word(26n)
  for +f_11: Word(26n)
  for +f_12: Word(26n)
  for +f_13: Word(26n)
  for +f_14: Word(26n)
  for +f_15: Word(26n)
  for +f_16: Word(26n)
  for +f_17: Word(26n)
  for +f_18: Word(26n)
  for +f_19: Word(26n)
  for +f_20: Word(26n)
  for +f_21: Word(26n)
  for +f_22: Word(26n)
  for +f_23: Word(26n)
  for +f_24: Word(26n)
  for +f_25: Word(26n)
  for +f_26: Word(26n)
  for +f_27: Word(26n)
  for +f_28: Word(26n)
  for +f_29: Word(26n)
  for +f_30: Word(26n)
  for +f_31: Word(26n)
  for +f_32: Word(26n)
  for +f_33: Word(26n)
  for +k33_33: Nat
  {I.dec(0n, f_0) == I.IHalt{} : I.Instr} &
    {I.dec(1n, f_1) == I.IAdd{I.fd(f_1), I.fa(f_1)} : I.Instr} &
    {I.dec(2n, f_2) == I.ISub{I.fd(f_2), I.fa(f_2)} : I.Instr} &
    {I.dec(3n, f_3) == I.IXor{I.fd(f_3), I.fa(f_3)} : I.Instr} &
    {I.dec(4n, f_4) == I.INeg{I.fd(f_4)} : I.Instr} &
    {I.dec(5n, f_5) == I.IAddi{I.fd(f_5), I.fimm(f_5)} : I.Instr} &
    {I.dec(6n, f_6) == I.IXori{I.fd(f_6), I.fimm(f_6)} : I.Instr} &
    {I.dec(7n, f_7) == I.IAndx{I.fd(f_7), I.fa(f_7), I.fb(f_7)} : I.Instr} &
    {I.dec(8n, f_8) == I.IOrx{I.fd(f_8), I.fa(f_8), I.fb(f_8)} : I.Instr} &
    {I.dec(9n, f_9) == I.IMac{I.fd(f_9), I.fa(f_9), I.fb(f_9)} : I.Instr} &
    {I.dec(10n, f_10) == I.ISllx{I.fd(f_10), I.fa(f_10), I.fshamt(f_10)} : I.Instr} &
    {I.dec(11n, f_11) == I.ISrlx{I.fd(f_11), I.fa(f_11), I.fshamt(f_11)} : I.Instr} &
    {I.dec(12n, f_12) == I.ISwap{I.fd(f_12), I.fa(f_12)} : I.Instr} &
    {I.dec(13n, f_13) == I.ICswap{I.fd(f_13), I.fa(f_13), I.fb(f_13)} : I.Instr} &
    {I.dec(14n, f_14) == I.IExch{I.fd(f_14), I.fa(f_14)} : I.Instr} &
    {I.dec(15n, f_15) == I.IMxor{I.fd(f_15), I.fa(f_15)} : I.Instr} &
    {I.dec(16n, f_16) == I.IBnz{I.fd(f_16), I.fimm(f_16)} : I.Instr} &
    {I.dec(17n, f_17) == I.ICbnz{I.fd(f_17), I.fimm(f_17)} : I.Instr} &
    {I.dec(18n, f_18) == I.IBgtz{I.fd(f_18), I.fimm(f_18)} : I.Instr} &
    {I.dec(19n, f_19) == I.ICbgtz{I.fd(f_19), I.fimm(f_19)} : I.Instr} &
    {I.dec(20n, f_20) == I.IBra{f_20} : I.Instr} &
    {I.dec(21n, f_21) == I.ICbra{f_21} : I.Instr} &
    {I.dec(22n, f_22) == I.ISwapbr{I.fd(f_22)} : I.Instr} &
    {I.dec(23n, f_23) == I.IPark{I.fd(f_23)} : I.Instr} &
    {I.dec(24n, f_24) == I.IWake{I.fd(f_24)} : I.Instr} &
    {I.dec(25n, f_25) == I.IParkz{I.fd(f_25)} : I.Instr} &
    {I.dec(26n, f_26) == I.IWakez{I.fd(f_26)} : I.Instr} &
    {I.dec(27n, f_27) == I.IBurn{I.fd(f_27)} : I.Instr} &
    {I.dec(28n, f_28) == I.IIn{I.fd(f_28)} : I.Instr} &
    {I.dec(29n, f_29) == I.IOut{I.fd(f_29)} : I.Instr} &
    {I.dec(30n, f_30) == I.IRotl{I.fd(f_30), I.fshamt(f_30)} : I.Instr} &
    {I.dec(31n, f_31) == I.IRotr{I.fd(f_31), I.fshamt(f_31)} : I.Instr} &
    {I.dec(32n, f_32) == I.ISltux{I.fd(f_32), I.fa(f_32), I.fb(f_32)} : I.Instr} &
    {I.dec(33n+k33_33, f_33) == I.IIllegal{} : I.Instr}

# [def] decode_raw
law decode_raw_def:
  for +w: Word(32n)
  {I.decode_raw(w) == I.dec(Word.to_nat(6n, I.whi(26n, 6n, w)), I.wlo(26n, 6n, w)) : I.Instr}

# [def] canon
law canon_def:
  for +i_0: I.Instr
  for +i_1: I.Instr
  {I.canon(True{}, i_0) == i_0 : I.Instr} &
    {I.canon(False{}, i_1) == I.IIllegal{} : I.Instr}

# [def] decode
law decode_def:
  for +w: Word(32n)
  {I.decode(w) == I.canon(I.weq(32n, I.encode(I.decode_raw(w)), w), I.decode_raw(w)) : I.Instr}

# [def] dsel
law dsel_def:
  for +br_0: Word(32n)
  for +br_1: Word(32n)
  {I.dsel(True{}, br_0) == br_0 : Word(32n)} &
    {I.dsel(False{}, br_1) == I.lit(1) : Word(32n)}

# [def] delta
law delta_def:
  for +br: Word(32n)
  {I.delta(br) == I.dsel(I.nonzero(32n, br), br) : Word(32n)}

# [def] progword
law progword_def:
  for +pc: Word(32n)
  for +pc0: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.progword(I.Mach{pc0, br, dir, regs, pk, mem, prog, inp, out}, pc) == I.get(prog, Word.to_nat(32n, pc)) : Word(32n)}

# [def] pc_ok
law pc_ok_def:
  for +pc: Word(32n)
  for +pc0: Word(32n)
  for +br: Word(32n)
  for +dir: Bool
  for +regs: I.WList
  for +pk: I.WList
  for +mem: I.WList
  for +prog: I.WList
  for +inp: I.WList
  for +out: I.WList
  {I.pc_ok(I.Mach{pc0, br, dir, regs, pk, mem, prog, inp, out}, pc) == I.lt(Word.to_nat(32n, pc), I.len(prog)) : Bool}

# [def] fetch
law fetch_def:
  for +m: I.Mach
  {I.fetch(m) == I.decode(I.progword(m, I.pcof(m))) : I.Instr}

# [def] advance
law advance_def:
  for +m_0: I.Mach
  for +why_1: I.Why
  for +m_1: I.Mach
  {I.advance(I.Run{m_0}) == I.Run{I.setpc(m_0, Word.add(32n, I.pcof(m_0), I.delta(I.brof(m_0))))} : I.Res} &
    {I.advance(I.Stop{why_1, m_1}) == I.Stop{why_1, m_1} : I.Res}

# [def] fstep
law fstep_def:
  for +m: I.Mach
  {I.fstep(m) == I.chk(I.pc_ok(m, I.pcof(m)), I.TPc{}, m, I.opchk(m, I.fetch(m), I.advance(I.fwd(I.fetch(m), m)))) : I.Res}

# [def] restop
law restop_def:
  for +m_0: I.Mach
  for +x_0: I.Mach
  for +m_1: I.Mach
  for +why_1: I.Why
  for +x_1: I.Mach
  {I.restop(I.Run{x_0}, m_0) == I.Run{x_0} : I.Res} &
    {I.restop(I.Stop{why_1, x_1}, m_1) == I.Stop{why_1, m_1} : I.Res}

# [def] bstep_at
law bstep_at_def:
  for +m1: I.Mach
  for +m: I.Mach
  {I.bstep_at(m1, m) == I.restop(I.chk(I.pc_ok(m1, I.pcof(m1)), I.TPc{}, m, I.bopchk(m1, I.fetch(m1), I.bwd(I.fetch(m1), m1))), m) : I.Res}

# [def] bstep
law bstep_def:
  for +m: I.Mach
  {I.bstep(m) == I.bstep_at(I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m)))), m) : I.Res}

# [def] step
law step_def:
  for +pc_0: Word(32n)
  for +br_0: Word(32n)
  for +regs_0: I.WList
  for +pk_0: I.WList
  for +mem_0: I.WList
  for +prog_0: I.WList
  for +inp_0: I.WList
  for +out_0: I.WList
  for +pc_1: Word(32n)
  for +br_1: Word(32n)
  for +regs_1: I.WList
  for +pk_1: I.WList
  for +mem_1: I.WList
  for +prog_1: I.WList
  for +inp_1: I.WList
  for +out_1: I.WList
  {I.step(I.Mach{pc_0, br_0, False{}, regs_0, pk_0, mem_0, prog_0, inp_0, out_0}) == I.fstep(I.Mach{pc_0, br_0, False{}, regs_0, pk_0, mem_0, prog_0, inp_0, out_0}) : I.Res} &
    {I.step(I.Mach{pc_1, br_1, True{}, regs_1, pk_1, mem_1, prog_1, inp_1, out_1}) == I.bstep(I.Mach{pc_1, br_1, True{}, regs_1, pk_1, mem_1, prog_1, inp_1, out_1}) : I.Res}

# [def] run
law run_def:
  for +r_0: I.Res
  for +k_1: Nat
  for +m_1: I.Mach
  for +k_2: Nat
  for +why_2: I.Why
  for +m_2: I.Mach
  {I.run(0n, r_0) == r_0 : I.Res} &
    {I.run(1n+k_1, I.Run{m_1}) == I.run(k_1, I.step(m_1)) : I.Res} &
    {I.run(1n+k_2, I.Stop{why_2, m_2}) == I.Stop{why_2, m_2} : I.Res}

# [def] r
law r_def:
  for +k: U32
  {I.r(k) == I.wlo(5n, 27n, I.lit(k)) : Word(5n)}

# [def] i16
law i16_def:
  for +k: U32
  {I.i16(k) == I.wlo(16n, 16n, I.lit(k)) : Word(16n)}

# [def] zeros
law zeros_def:
  for +p_1: Nat
  {I.zeros(0n) == I.WNil0{} : I.WList} &
    {I.zeros(1n+p_1) == I.WCons{Word.zero(32n), I.zeros(p_1)} : I.WList}

# [def] ex_prog
law ex_prog_def:
  {I.ex_prog() == I.WCons{I.encode(I.IAddi{I.r(1), I.i16(5)}), I.WCons{I.encode(I.ICbnz{I.r(2), I.i16(65533)}), I.WCons{I.encode(I.IAdd{I.r(2), I.r(1)}), I.WCons{I.encode(I.IAddi{I.r(1), I.i16(65535)}), I.WCons{I.encode(I.IBnz{I.r(1), I.i16(65533)}), I.WCons{I.encode(I.IHalt{}), I.WNil0{}}}}}}} : I.WList}

# [def] boot
law boot_def:
  for +dir: Bool
  for +pc: Word(32n)
  for +regs: I.WList
  {I.boot(dir, pc, regs) == I.Mach{pc, Word.zero(32n), dir, regs, I.zeros(32n), I.zeros(4n), I.ex_prog(), I.WNil0{}, I.WNil0{}} : I.Mach}

# [def] regs12
law regs12_def:
  for +a: Word(32n)
  for +b: Word(32n)
  {I.regs12(a, b) == I.WCons{Word.zero(32n), I.WCons{a, I.WCons{b, I.zeros(29n)}}} : I.WList}

# [def] regs123
law regs123_def:
  for +a: Word(32n)
  for +b: Word(32n)
  for +c: Word(32n)
  {I.regs123(a, b, c) == I.WCons{Word.zero(32n), I.WCons{a, I.WCons{b, I.WCons{c, I.zeros(28n)}}}} : I.WList}

# [def] call_prog
law call_prog_def:
  {I.call_prog() == I.WCons{I.encode(I.IAddi{I.r(1), I.i16(3)}), I.WCons{I.encode(I.IAddi{I.r(31), I.i16(7)}), I.WCons{I.encode(I.ISwapbr{I.r(31)}), I.WCons{I.encode(I.IAddi{I.r(31), I.i16(11)}), I.WCons{I.encode(I.IAddi{I.r(31), I.i16(4)}), I.WCons{I.encode(I.ISwapbr{I.r(31)}), I.WCons{I.encode(I.IAddi{I.r(31), I.i16(8)}), I.WCons{I.encode(I.IHalt{}), I.WCons{I.encode(I.IHalt{}), I.WCons{I.encode(I.ISwapbr{I.r(31)}), I.WCons{I.encode(I.IAdd{I.r(2), I.r(1)}), I.WCons{I.encode(I.IAddi{I.r(31), I.i16(4)}), I.WCons{I.encode(I.INeg{I.r(31)}), I.WCons{I.encode(I.ISwapbr{I.r(31)}), I.WNil0{}}}}}}}}}}}}}}} : I.WList}

# [def] call_boot
law call_boot_def:
  for +dir: Bool
  for +pc: Word(32n)
  for +regs: I.WList
  {I.call_boot(dir, pc, regs) == I.Mach{pc, Word.zero(32n), dir, regs, I.zeros(32n), I.zeros(4n), I.call_prog(), I.WNil0{}, I.WNil0{}} : I.Mach}

# [def] nest_prog
law nest_prog_def:
  {I.nest_prog() == I.WCons{I.encode(I.IAddi{I.r(1), I.i16(3)}), I.WCons{I.encode(I.IAddi{I.r(31), I.i16(3)}), I.WCons{I.encode(I.ISwapbr{I.r(31)}), I.WCons{I.encode(I.IAddi{I.r(31), I.i16(14)}), I.WCons{I.encode(I.IHalt{}), I.WCons{I.encode(I.ISwapbr{I.r(31)}), I.WCons{I.encode(I.IAdd{I.r(2), I.r(1)}), I.WCons{I.encode(I.IAddi{I.r(30), I.i16(1)}), I.WCons{I.encode(I.IExch{I.r(31), I.r(30)}), I.WCons{I.encode(I.IAddi{I.r(31), I.i16(7)}), I.WCons{I.encode(I.ISwapbr{I.r(31)}), I.WCons{I.encode(I.IAddi{I.r(31), I.i16(11)}), I.WCons{I.encode(I.IExch{I.r(31), I.r(30)}), I.WCons{I.encode(I.IAddi{I.r(30), I.i16(65535)}), I.WCons{I.encode(I.IAddi{I.r(31), I.i16(11)}), I.WCons{I.encode(I.INeg{I.r(31)}), I.WCons{I.encode(I.ISwapbr{I.r(31)}), I.WCons{I.encode(I.ISwapbr{I.r(31)}), I.WCons{I.encode(I.IAdd{I.r(3), I.r(2)}), I.WCons{I.encode(I.IAddi{I.r(31), I.i16(4)}), I.WCons{I.encode(I.INeg{I.r(31)}), I.WCons{I.encode(I.ISwapbr{I.r(31)}), I.WNil0{}}}}}}}}}}}}}}}}}}}}}}} : I.WList}

# [def] nest_boot
law nest_boot_def:
  for +dir: Bool
  for +pc: Word(32n)
  for +regs: I.WList
  {I.nest_boot(dir, pc, regs) == I.Mach{pc, Word.zero(32n), dir, regs, I.zeros(32n), I.zeros(4n), I.nest_prog(), I.WNil0{}, I.WNil0{}} : I.Mach}
