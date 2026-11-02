# Recant PISA-T instruction set, v0.1 (issues #28, #91): an executable
# definition.
#
# PISA-T is the reversible machine interface of the Recant-Core (#2, #3):
# the core semantics (spec/core) compiles to it, the emulator (#29) and the
# backend (#30) implement it. This file is normative: it defines each
# instruction's forward step (DIR = 0) and backward step (DIR = 1), the
# encoding, and the traps. LAWS.bend states the properties; PROOF.bend
# proves them for every machine state.
#
# Machine. W = 32-bit words; least significant bit first (as Bend's Word).
# - Registers r0..r31, a list of words; r0 always reads 0, and an
#   instruction that would write it traps (TZero).
# - PC (instruction index), BR (branch register, two's complement), DIR.
# - Harvard memories: program (encoded instruction words) and data, both
#   lists indexed by a 32-bit address; an address past the end traps (TPc,
#   TMem), so the physical size is the list length.
# - park flags (one word per register: 0 = live, 1 = parked at the peak
#   by PARK, 2 = NullZero by PARKZ; any other value fails every check), the
#   input stream and the output log.
#
# Step [R-STEP]. Forward: execute the instruction at PC, then
# PC := PC + delta(BR). Backward: PC := PC - delta(BR), then execute the
# backward form of the instruction at the new PC. delta(BR) = BR if BR is
# not zero, else 1 (#3 §3.1). A taken branch sets BR to its offset, so the
# next PC is its target; the come-from instruction at the target clears BR.
#
# Every instruction except the horizons, HALT and the illegal opcodes is a
# bijection on the machine state, and its backward form is its inverse. The
# horizons (BURN, IN_EXCH, OUT_COMMIT) run forward only: a backward step onto
# one traps (THorizon), so a program reverses up to its last horizon and no
# further. HALT and an illegal opcode stop in both directions.
#
# A step that stops, in either direction, returns the machine as it was
# before the step, so the host can resume in either direction.

import Base

# Words and lists
# ---------------

type WList is Data:
  WNil0{}
  WCons{head: Word(32n), tail: WList}

def lit(+x: U32) -> Word(32n):
  match x:
    case U32{w}:
      w

def nonzero(+n: Nat, +w: Word(n)) -> Bool:
  match n:
    case 0n:
      match w:
        case WNil{}:
          False{}
    case 1n+p:
      match w:
        case WCon{b, t}:
          Bool.or(b, nonzero(p, t))

# the most significant bit of a word
def msb(+n: Nat, +w: Word(n)) -> Bool:
  match n:
    case 0n:
      False{}
    case 1n+p:
      match p:
        case 0n:
          match w:
            case WCon{b, t}:
              b
        case 1n+q:
          match w:
            case WCon{b, t}:
              msb(1n+q, t)

# k copies of bit b
def rep(+k: Nat, +b: Bool) -> Word(k):
  match k:
    case 0n:
      WNil{}
    case 1n+p:
      WCon{b, rep(p, b)}

# w followed by k copies of b (more significant)
def wext(+n: Nat, +w: Word(n), +k: Nat, +b: Bool) -> Word(Nat.add(n, k)):
  match n:
    case 0n:
      match w:
        case WNil{}:
          rep(k, b)
    case 1n+p:
      match w:
        case WCon{h, t}:
          WCon{h, wext(p, t, k, b)}

# [R-IMM] sign and zero extension of 16- and 26-bit fields to 32 bits
def sext16(+w: Word(16n)) -> Word(32n):
  wext(16n, w, 16n, msb(16n, w))

def zext16(+w: Word(16n)) -> Word(32n):
  wext(16n, w, 16n, False{})

def sext26(+w: Word(26n)) -> Word(32n):
  wext(26n, w, 6n, msb(26n, w))

# a concatenated after b (b is the less significant part)
def wcat(+n: Nat, +b: Word(n), +m: Nat, +a: Word(m)) -> Word(Nat.add(n, m)):
  match n:
    case 0n:
      match b:
        case WNil{}:
          a
    case 1n+p:
      match b:
        case WCon{h, t}:
          WCon{h, wcat(p, t, m, a)}

# the low n bits and the high m bits of an (n + m)-bit word
def wlo(+n: Nat, +m: Nat, +w: Word(Nat.add(n, m))) -> Word(n):
  match n:
    case 0n:
      WNil{}
    case 1n+p:
      match w:
        case WCon{h, t}:
          WCon{h, wlo(p, m, t)}

def whi(+n: Nat, +m: Nat, +w: Word(Nat.add(n, m))) -> Word(m):
  match n:
    case 0n:
      w
    case 1n+p:
      match w:
        case WCon{h, t}:
          whi(p, m, t)

# shift left / right by k bits
def shlk(+k: Nat, +w: Word(32n)) -> Word(32n):
  match k:
    case 0n:
      w
    case 1n+p:
      shlk(p, Word.shl(32n, w))

def shrk(+k: Nat, +w: Word(32n)) -> Word(32n):
  match k:
    case 0n:
      w
    case 1n+p:
      shrk(p, Word.shr(32n, w))

# the most significant bit of a (1 + n)-bit word, and the word without it
def wlast(+n: Nat, +w: Word(1n+n)) -> Bool:
  match n:
    case 0n:
      match w:
        case WCon{b, t}:
          b
    case 1n+p:
      match w:
        case WCon{b, t}:
          wlast(p, t)

def winit(+n: Nat, +w: Word(1n+n)) -> Word(n):
  match n:
    case 0n:
      WNil{}
    case 1n+p:
      match w:
        case WCon{b, t}:
          WCon{b, winit(p, t)}

# w with bit b added as the new most significant bit
def wsnoc(+n: Nat, +w: Word(n), +b: Bool) -> Word(1n+n):
  match n:
    case 0n:
      match w:
        case WNil{}:
          WCon{b, WNil{}}
    case 1n+p:
      match w:
        case WCon{h, t}:
          WCon{h, wsnoc(p, t, b)}

# [R-ROT] rotate left / right by one bit: left moves bit i to bit i + 1 and
# bit 31 to bit 0; right is its inverse
def rotl1(+w: Word(32n)) -> Word(32n):
  WCon{wlast(31n, w), winit(31n, w)}

def rotr1(+w: Word(32n)) -> Word(32n):
  match w:
    case WCon{b, t}:
      wsnoc(31n, t, b)

# rotate left / right by k bits (k = 0 is the identity)
def rotlk(+k: Nat, +w: Word(32n)) -> Word(32n):
  match k:
    case 0n:
      w
    case 1n+p:
      rotl1(rotlk(p, w))

def rotrk(+k: Nat, +w: Word(32n)) -> Word(32n):
  match k:
    case 0n:
      w
    case 1n+p:
      rotrk(p, rotr1(w))

# 1 if b, else 0
def b2w(+b: Bool) -> Word(32n):
  match b:
    case True{}:
      lit(1)
    case False{}:
      Word.zero(32n)

# [R-LTU] unsigned a < b as a word (1 or 0), as core.bend's ELt
def ltu(+a: Word(32n), +b: Word(32n)) -> Word(32n):
  b2w(Cmp.is_lt(Word.cmp(32n, a, b)))

# Nat order and identity
def lt(+x: Nat, +n: Nat) -> Bool:
  match x n:
    case 0n 0n:
      False{}
    case 0n 1n+q:
      True{}
    case 1n+p 0n:
      False{}
    case 1n+p 1n+q:
      lt(p, q)

def same(+x: Nat, +y: Nat) -> Bool:
  match x y:
    case 0n 0n:
      True{}
    case 0n 1n+q:
      False{}
    case 1n+p 0n:
      False{}
    case 1n+p 1n+q:
      same(p, q)

def beq(+a: Bool, +b: Bool) -> Bool:
  Bool.not(Bool.xor(a, b))

# Word equality, bit by bit
def weq(+n: Nat, +a: Word(n), +b: Word(n)) -> Bool:
  match n:
    case 0n:
      True{}
    case 1n+p:
      match a b:
        case WCon{x, s} WCon{y, t}:
          Bool.and(beq(x, y), weq(p, s, t))

def len(+s: WList) -> Nat:
  match s:
    case WNil0{}:
      0n
    case WCons{h, t}:
      1n+len(t)

def get(+s: WList, +i: Nat) -> Word(32n):
  match s:
    case WNil0{}:
      Word.zero(32n)
    case WCons{h, t}:
      match i:
        case 0n:
          h
        case 1n+p:
          get(t, p)

def set(+s: WList, +i: Nat, +v: Word(32n)) -> WList:
  match s:
    case WNil0{}:
      WNil0{}
    case WCons{h, t}:
      match i:
        case 0n:
          WCons{v, t}
        case 1n+p:
          WCons{h, set(t, p, v)}

# Instructions
# ------------

# A 5-bit register field, a 16-bit immediate or offset, a 26-bit offset.
type Instr is Data:
  IHalt{}
  IAdd{d: Word(5n), s: Word(5n)}
  ISub{d: Word(5n), s: Word(5n)}
  IXor{d: Word(5n), s: Word(5n)}
  INeg{d: Word(5n)}
  IAddi{d: Word(5n), imm: Word(16n)}
  IXori{d: Word(5n), imm: Word(16n)}
  IAndx{d: Word(5n), a: Word(5n), b: Word(5n)}
  IOrx{d: Word(5n), a: Word(5n), b: Word(5n)}
  IMac{d: Word(5n), a: Word(5n), b: Word(5n)}
  ISllx{d: Word(5n), a: Word(5n), sh: Word(5n)}
  ISrlx{d: Word(5n), a: Word(5n), sh: Word(5n)}
  ISwap{a: Word(5n), b: Word(5n)}
  ICswap{c: Word(5n), a: Word(5n), b: Word(5n)}
  IExch{d: Word(5n), a: Word(5n)}
  IMxor{d: Word(5n), a: Word(5n)}
  IBnz{s: Word(5n), off: Word(16n)}
  ICbnz{s: Word(5n), off: Word(16n)}
  IBgtz{s: Word(5n), off: Word(16n)}
  ICbgtz{s: Word(5n), off: Word(16n)}
  IBra{off: Word(26n)}
  ICbra{off: Word(26n)}
  ISwapbr{d: Word(5n)}
  IPark{d: Word(5n)}
  IWake{d: Word(5n)}
  IParkz{d: Word(5n)}
  IWakez{d: Word(5n)}
  IBurn{d: Word(5n)}
  IIn{d: Word(5n)}
  IOut{s: Word(5n)}
  IRotl{d: Word(5n), sh: Word(5n)}
  IRotr{d: Word(5n), sh: Word(5n)}
  ISltux{d: Word(5n), a: Word(5n), b: Word(5n)}
  IIllegal{}

# Machine state
# -------------

type Mach is Data:
  Mach{pc: Word(32n), br: Word(32n), dir: Bool, regs: WList, pk: WList, mem: WList, prog: WList, inp: WList, out: WList}

# Why a machine stopped.
type Why is Data:
  THalt{}
  TPc{}
  TDecode{}
  TAlias{}
  TZero{}
  TReg{}
  TPark{}
  TMem{}
  TCome{}
  TNull{}
  TIn{}
  THorizon{}

type Res is Data:
  Run{m: Mach}
  Stop{why: Why, m: Mach}

# Register access [R-REG]
# -----------------------

def rn(+r: Word(5n)) -> Nat:
  Word.to_nat(5n, r)

# r0 reads 0
def rget(+s: WList, +i: Nat) -> Word(32n):
  match i:
    case 0n:
      Word.zero(32n)
    case 1n+p:
      get(s, 1n+p)

def reg(+m: Mach, +r: Word(5n)) -> Word(32n):
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      rget(regs, rn(r))

def setreg(+m: Mach, +r: Word(5n), +v: Word(32n)) -> Mach:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Mach{pc, br, dir, set(regs, rn(r), v), pk, mem, prog, inp, out}

def setbr(+m: Mach, +v: Word(32n)) -> Mach:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Mach{pc, v, dir, regs, pk, mem, prog, inp, out}

def setpc(+m: Mach, +v: Word(32n)) -> Mach:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Mach{v, br, dir, regs, pk, mem, prog, inp, out}

def setpk(+m: Mach, +r: Word(5n), +v: Word(32n)) -> Mach:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Mach{pc, br, dir, regs, set(pk, rn(r), v), mem, prog, inp, out}

def setmem(+m: Mach, +a: Nat, +v: Word(32n)) -> Mach:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Mach{pc, br, dir, regs, pk, set(mem, a, v), prog, inp, out}

def mget(+m: Mach, +a: Nat) -> Word(32n):
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      get(mem, a)

def mlen(+m: Mach) -> Nat:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      len(mem)

def brof(+m: Mach) -> Word(32n):
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      br

def pcof(+m: Mach) -> Word(32n):
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      pc

# Checks [R-CHK]
# --------------

# pass r on if ok, stop with why otherwise
def chk(+ok: Bool, +why: Why, +m: Mach, +r: Res) -> Res:
  match ok:
    case True{}:
      r
    case False{}:
      Stop{why, m}

# is register r in the register file, and is it (not) parked?
def rexists(+m: Mach, +r: Word(5n)) -> Bool:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Bool.and(lt(rn(r), len(regs)), lt(rn(r), len(pk)))

# is the park flag of r exactly v? (1: parked at the peak, 2: NullZero)
def parked(+m: Mach, +r: Word(5n), +v: Word(32n)) -> Bool:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      weq(32n, get(pk, rn(r)), v)

def unparked(+m: Mach, +r: Word(5n)) -> Bool:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Bool.not(nonzero(32n, get(pk, rn(r))))

def zero_reg(+r: Word(5n)) -> Bool:
  Bool.not(nonzero(5n, r))

def rsame(+a: Word(5n), +b: Word(5n)) -> Bool:
  same(rn(a), rn(b))

def isz(+w: Word(32n)) -> Bool:
  Bool.not(nonzero(32n, w))

def wsame(+a: Word(32n), +b: Word(32n)) -> Bool:
  weq(32n, a, b)

# The registers an instruction names, each of which must exist [TReg]
# and, except for WAKE and WAKEZ, must not be parked (flag exactly 0)
# [TPark].
type Regs is Data:
  RNil{}
  RCons{r: Word(5n), rest: Regs}

def operands(+i: Instr) -> Regs:
  match i:
    case IHalt{}:
      RNil{}
    case IAdd{d, s}:
      RCons{d, RCons{s, RNil{}}}
    case ISub{d, s}:
      RCons{d, RCons{s, RNil{}}}
    case IXor{d, s}:
      RCons{d, RCons{s, RNil{}}}
    case INeg{d}:
      RCons{d, RNil{}}
    case IAddi{d, imm}:
      RCons{d, RNil{}}
    case IXori{d, imm}:
      RCons{d, RNil{}}
    case IAndx{d, a, b}:
      RCons{d, RCons{a, RCons{b, RNil{}}}}
    case IOrx{d, a, b}:
      RCons{d, RCons{a, RCons{b, RNil{}}}}
    case IMac{d, a, b}:
      RCons{d, RCons{a, RCons{b, RNil{}}}}
    case ISllx{d, a, sh}:
      RCons{d, RCons{a, RNil{}}}
    case ISrlx{d, a, sh}:
      RCons{d, RCons{a, RNil{}}}
    case ISwap{a, b}:
      RCons{a, RCons{b, RNil{}}}
    case ICswap{c, a, b}:
      RCons{c, RCons{a, RCons{b, RNil{}}}}
    case IExch{d, a}:
      RCons{d, RCons{a, RNil{}}}
    case IMxor{d, a}:
      RCons{d, RCons{a, RNil{}}}
    case IBnz{s, off}:
      RCons{s, RNil{}}
    case ICbnz{s, off}:
      RCons{s, RNil{}}
    case IBgtz{s, off}:
      RCons{s, RNil{}}
    case ICbgtz{s, off}:
      RCons{s, RNil{}}
    case IBra{off}:
      RNil{}
    case ICbra{off}:
      RNil{}
    case ISwapbr{d}:
      RCons{d, RNil{}}
    case IPark{d}:
      RCons{d, RNil{}}
    case IWake{d}:
      RCons{d, RNil{}}
    case IParkz{d}:
      RCons{d, RNil{}}
    case IWakez{d}:
      RCons{d, RNil{}}
    case IBurn{d}:
      RCons{d, RNil{}}
    case IIn{d}:
      RCons{d, RNil{}}
    case IOut{s}:
      RCons{s, RNil{}}
    case IRotl{d, sh}:
      RCons{d, RNil{}}
    case IRotr{d, sh}:
      RCons{d, RNil{}}
    case ISltux{d, a, b}:
      RCons{d, RCons{a, RCons{b, RNil{}}}}
    case IIllegal{}:
      RNil{}

def all_exist(+m: Mach, +rs: Regs) -> Bool:
  match rs:
    case RNil{}:
      True{}
    case RCons{r, t}:
      Bool.and(rexists(m, r), all_exist(m, t))

def none_parked(+m: Mach, +rs: Regs) -> Bool:
  match rs:
    case RNil{}:
      True{}
    case RCons{r, t}:
      Bool.and(unparked(m, r), none_parked(m, t))

# WAKE and WAKEZ name a parked register; every other instruction requires
# its registers unparked.
def wakes(+i: Instr) -> Bool:
  match i:
    case IWake{d}:
      True{}
    case IWakez{d}:
      True{}
    case IHalt{}:
      False{}
    case IAdd{d, s}:
      False{}
    case ISub{d, s}:
      False{}
    case IXor{d, s}:
      False{}
    case INeg{d}:
      False{}
    case IAddi{d, imm}:
      False{}
    case IXori{d, imm}:
      False{}
    case IAndx{d, a, b}:
      False{}
    case IOrx{d, a, b}:
      False{}
    case IMac{d, a, b}:
      False{}
    case ISllx{d, a, sh}:
      False{}
    case ISrlx{d, a, sh}:
      False{}
    case ISwap{a, b}:
      False{}
    case ICswap{c, a, b}:
      False{}
    case IExch{d, a}:
      False{}
    case IMxor{d, a}:
      False{}
    case IBnz{s, off}:
      False{}
    case ICbnz{s, off}:
      False{}
    case IBgtz{s, off}:
      False{}
    case ICbgtz{s, off}:
      False{}
    case IBra{off}:
      False{}
    case ICbra{off}:
      False{}
    case ISwapbr{d}:
      False{}
    case IPark{d}:
      False{}
    case IParkz{d}:
      False{}
    case IBurn{d}:
      False{}
    case IIn{d}:
      False{}
    case IOut{s}:
      False{}
    case IRotl{d, sh}:
      False{}
    case IRotr{d, sh}:
      False{}
    case ISltux{d, a, b}:
      False{}
    case IIllegal{}:
      False{}

def park_ok(+m: Mach, +i: Instr) -> Bool:
  Bool.or(wakes(i), none_parked(m, operands(i)))

# The operand checks every instruction passes before its own [R-CHK]
def opchk(+m: Mach, +i: Instr, +r: Res) -> Res:
  chk(all_exist(m, operands(i)), TReg{}, m, chk(park_ok(m, i), TPark{}, m, r))

# a write target must not be r0 [TZero]
def dst(+m: Mach, +d: Word(5n), +r: Res) -> Res:
  chk(Bool.not(zero_reg(d)), TZero{}, m, r)

# BR must be zero except at a come-from or SWAPBR [TCome]
def brz(+m: Mach, +r: Res) -> Res:
  chk(isz(brof(m)), TCome{}, m, r)

# Forward semantics [R-FWD]
# -------------------------

def addv(+m: Mach, +d: Word(5n), +v: Word(32n)) -> Mach:
  setreg(m, d, Word.add(32n, reg(m, d), v))

def subv(+m: Mach, +d: Word(5n), +v: Word(32n)) -> Mach:
  setreg(m, d, Word.sub(32n, reg(m, d), v))

def xorv(+m: Mach, +d: Word(5n), +v: Word(32n)) -> Mach:
  setreg(m, d, Word.xor(32n, reg(m, d), v))

def swapregs(+m: Mach, +a: Word(5n), +b: Word(5n)) -> Mach:
  setreg(setreg(m, a, reg(m, b)), b, reg(m, a))

def cswap_sel(+c: Bool, +m: Mach, +a: Word(5n), +b: Word(5n)) -> Mach:
  match c:
    case True{}:
      swapregs(m, a, b)
    case False{}:
      m

# EXCH: swap register d with the memory word at the address in register a
def exch(+m: Mach, +d: Word(5n), +a: Word(5n)) -> Mach:
  setreg(setmem(m, Word.to_nat(32n, reg(m, a)), reg(m, d)), d, mget(m, Word.to_nat(32n, reg(m, a))))

def addr_ok(+m: Mach, +a: Word(5n)) -> Bool:
  lt(Word.to_nat(32n, reg(m, a)), mlen(m))

def gtz(+w: Word(32n)) -> Bool:
  Bool.and(nonzero(32n, w), Bool.not(msb(32n, w)))

# a branch from BR = 0: BR := off if taken [R-BR]
def br_from(+taken: Bool, +off: Word(32n), +m: Mach) -> Res:
  match taken:
    case True{}:
      brz(m, Run{setbr(m, off)})
    case False{}:
      brz(m, Run{m})

# a come-from: if taken, BR must equal off and becomes 0; otherwise BR must
# be 0 [R-COME]
def come_from(+taken: Bool, +off: Word(32n), +m: Mach) -> Res:
  match taken:
    case True{}:
      chk(wsame(brof(m), off), TCome{}, m, Run{setbr(m, Word.zero(32n))})
    case False{}:
      brz(m, Run{m})

def take_input(+m: Mach, +d: Word(5n)) -> Res:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      match inp:
        case WCons{x, rest}:
          Run{Mach{pc, br, dir, set(regs, rn(d), x), pk, mem, prog, rest, out}}
        case WNil0{}:
          Stop{TIn{}, Mach{pc, br, dir, regs, pk, mem, prog, WNil0{}, out}}

def emit(+m: Mach, +v: Word(32n)) -> Mach:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Mach{pc, br, dir, regs, pk, mem, prog, inp, WCons{v, out}}

# Plain instructions (ALU, rotations, compare, swaps, memory) check the
# same conditions in both directions; their backward effect undoes their
# forward effect.
type Chk is Data:
  Ok{}
  Bad{why: Why}

def first(ok: Bool, +why: Why, +rest: Chk) -> Chk:
  match ok:
    case True{}:
      rest
    case False{}:
      Bad{why}

def gate(+c: Chk, +m: Mach, +r: Res) -> Res:
  match c:
    case Ok{}:
      r
    case Bad{why}:
      Stop{why, m}

# BR = 0 [TCome], write targets not r0 [TZero], operands distinct [TAlias]
def g1(+m: Mach, +d: Word(5n), alias: Bool, +rest: Chk) -> Chk:
  first(isz(brof(m)), TCome{}, first(Bool.not(zero_reg(d)), TZero{}, first(Bool.not(alias), TAlias{}, rest)))

def guard(+i: Instr, +m: Mach) -> Chk:
  match i:
    case IAdd{d, s}:
      g1(m, d, rsame(d, s), Ok{})
    case ISub{d, s}:
      g1(m, d, rsame(d, s), Ok{})
    case IXor{d, s}:
      g1(m, d, rsame(d, s), Ok{})
    case INeg{d}:
      g1(m, d, False{}, Ok{})
    case IAddi{d, imm}:
      g1(m, d, False{}, Ok{})
    case IXori{d, imm}:
      g1(m, d, False{}, Ok{})
    case IAndx{d, a, b}:
      g1(m, d, Bool.or(rsame(d, a), rsame(d, b)), Ok{})
    case IOrx{d, a, b}:
      g1(m, d, Bool.or(rsame(d, a), rsame(d, b)), Ok{})
    case IMac{d, a, b}:
      g1(m, d, Bool.or(rsame(d, a), rsame(d, b)), Ok{})
    case ISllx{d, a, sh}:
      g1(m, d, rsame(d, a), Ok{})
    case ISrlx{d, a, sh}:
      g1(m, d, rsame(d, a), Ok{})
    case ISwap{a, b}:
      g1(m, a, rsame(a, b), first(Bool.not(zero_reg(b)), TZero{}, Ok{}))
    case ICswap{c, a, b}:
      g1(m, a, Bool.or(rsame(a, b), Bool.or(rsame(c, a), rsame(c, b))), first(Bool.not(zero_reg(b)), TZero{}, Ok{}))
    case IExch{d, a}:
      g1(m, d, rsame(d, a), first(addr_ok(m, a), TMem{}, Ok{}))
    case IMxor{d, a}:
      g1(m, d, rsame(d, a), first(addr_ok(m, a), TMem{}, Ok{}))
    case IRotl{d, sh}:
      g1(m, d, False{}, Ok{})
    case IRotr{d, sh}:
      g1(m, d, False{}, Ok{})
    case ISltux{d, a, b}:
      g1(m, d, Bool.or(rsame(d, a), rsame(d, b)), Ok{})
    case IHalt{}:
      Ok{}
    case IBnz{s, off}:
      Ok{}
    case ICbnz{s, off}:
      Ok{}
    case IBgtz{s, off}:
      Ok{}
    case ICbgtz{s, off}:
      Ok{}
    case IBra{off}:
      Ok{}
    case ICbra{off}:
      Ok{}
    case ISwapbr{d}:
      Ok{}
    case IPark{d}:
      Ok{}
    case IWake{d}:
      Ok{}
    case IParkz{d}:
      Ok{}
    case IWakez{d}:
      Ok{}
    case IBurn{d}:
      Ok{}
    case IIn{d}:
      Ok{}
    case IOut{s}:
      Ok{}
    case IIllegal{}:
      Ok{}

# the forward effect of a plain instruction
def apply(+i: Instr, +m: Mach) -> Mach:
  match i:
    case IAdd{d, s}:
      addv(m, d, reg(m, s))
    case ISub{d, s}:
      subv(m, d, reg(m, s))
    case IXor{d, s}:
      xorv(m, d, reg(m, s))
    case INeg{d}:
      setreg(m, d, Word.sub(32n, Word.zero(32n), reg(m, d)))
    case IAddi{d, imm}:
      addv(m, d, sext16(imm))
    case IXori{d, imm}:
      xorv(m, d, zext16(imm))
    case IAndx{d, a, b}:
      xorv(m, d, Word.and(32n, reg(m, a), reg(m, b)))
    case IOrx{d, a, b}:
      xorv(m, d, Word.or(32n, reg(m, a), reg(m, b)))
    case IMac{d, a, b}:
      addv(m, d, Word.mul(32n, reg(m, a), reg(m, b)))
    case ISllx{d, a, sh}:
      xorv(m, d, shlk(rn(sh), reg(m, a)))
    case ISrlx{d, a, sh}:
      xorv(m, d, shrk(rn(sh), reg(m, a)))
    case ISwap{a, b}:
      swapregs(m, a, b)
    case ICswap{c, a, b}:
      cswap_sel(nonzero(32n, reg(m, c)), m, a, b)
    case IExch{d, a}:
      exch(m, d, a)
    case IMxor{d, a}:
      xorv(m, d, mget(m, Word.to_nat(32n, reg(m, a))))
    case IRotl{d, sh}:
      setreg(m, d, rotlk(rn(sh), reg(m, d)))
    case IRotr{d, sh}:
      setreg(m, d, rotrk(rn(sh), reg(m, d)))
    case ISltux{d, a, b}:
      xorv(m, d, ltu(reg(m, a), reg(m, b)))
    case IHalt{}:
      m
    case IBnz{s, off}:
      m
    case ICbnz{s, off}:
      m
    case IBgtz{s, off}:
      m
    case ICbgtz{s, off}:
      m
    case IBra{off}:
      m
    case ICbra{off}:
      m
    case ISwapbr{d}:
      m
    case IPark{d}:
      m
    case IWake{d}:
      m
    case IParkz{d}:
      m
    case IWakez{d}:
      m
    case IBurn{d}:
      m
    case IIn{d}:
      m
    case IOut{s}:
      m
    case IIllegal{}:
      m

# the backward effect of a plain instruction
def unapply(+i: Instr, +m: Mach) -> Mach:
  match i:
    case IAdd{d, s}:
      subv(m, d, reg(m, s))
    case ISub{d, s}:
      addv(m, d, reg(m, s))
    case IAddi{d, imm}:
      subv(m, d, sext16(imm))
    case IMac{d, a, b}:
      subv(m, d, Word.mul(32n, reg(m, a), reg(m, b)))
    case IXor{d, s}:
      apply(IXor{d, s}, m)
    case INeg{d}:
      apply(INeg{d}, m)
    case IXori{d, imm}:
      apply(IXori{d, imm}, m)
    case IAndx{d, a, b}:
      apply(IAndx{d, a, b}, m)
    case IOrx{d, a, b}:
      apply(IOrx{d, a, b}, m)
    case ISllx{d, a, sh}:
      apply(ISllx{d, a, sh}, m)
    case ISrlx{d, a, sh}:
      apply(ISrlx{d, a, sh}, m)
    case ISwap{a, b}:
      apply(ISwap{a, b}, m)
    case ICswap{c, a, b}:
      apply(ICswap{c, a, b}, m)
    case IExch{d, a}:
      apply(IExch{d, a}, m)
    case IMxor{d, a}:
      apply(IMxor{d, a}, m)
    case IRotl{d, sh}:
      apply(IRotr{d, sh}, m)
    case IRotr{d, sh}:
      apply(IRotl{d, sh}, m)
    case ISltux{d, a, b}:
      apply(ISltux{d, a, b}, m)
    case IHalt{}:
      m
    case IBnz{s, off}:
      m
    case ICbnz{s, off}:
      m
    case IBgtz{s, off}:
      m
    case ICbgtz{s, off}:
      m
    case IBra{off}:
      m
    case ICbra{off}:
      m
    case ISwapbr{d}:
      m
    case IPark{d}:
      m
    case IWake{d}:
      m
    case IParkz{d}:
      m
    case IWakez{d}:
      m
    case IBurn{d}:
      m
    case IIn{d}:
      m
    case IOut{s}:
      m
    case IIllegal{}:
      m

def plain(+i: Instr, +m: Mach) -> Res:
  gate(guard(i, m), m, Run{apply(i, m)})

def unplain(+i: Instr, +m: Mach) -> Res:
  gate(guard(i, m), m, Run{unapply(i, m)})

# the forward effect of instruction i on m (PC is updated by fstep)
def fwd(+i: Instr, +m: Mach) -> Res:
  match i:
    case IHalt{}:
      Stop{THalt{}, m}
    case IAdd{d, s}:
      plain(IAdd{d, s}, m)
    case ISub{d, s}:
      plain(ISub{d, s}, m)
    case IXor{d, s}:
      plain(IXor{d, s}, m)
    case INeg{d}:
      plain(INeg{d}, m)
    case IAddi{d, imm}:
      plain(IAddi{d, imm}, m)
    case IXori{d, imm}:
      plain(IXori{d, imm}, m)
    case IAndx{d, a, b}:
      plain(IAndx{d, a, b}, m)
    case IOrx{d, a, b}:
      plain(IOrx{d, a, b}, m)
    case IMac{d, a, b}:
      plain(IMac{d, a, b}, m)
    case ISllx{d, a, sh}:
      plain(ISllx{d, a, sh}, m)
    case ISrlx{d, a, sh}:
      plain(ISrlx{d, a, sh}, m)
    case ISwap{a, b}:
      plain(ISwap{a, b}, m)
    case ICswap{c, a, b}:
      plain(ICswap{c, a, b}, m)
    case IExch{d, a}:
      plain(IExch{d, a}, m)
    case IMxor{d, a}:
      plain(IMxor{d, a}, m)
    case IRotl{d, sh}:
      plain(IRotl{d, sh}, m)
    case IRotr{d, sh}:
      plain(IRotr{d, sh}, m)
    case ISltux{d, a, b}:
      plain(ISltux{d, a, b}, m)
    case IBnz{s, off}:
      br_from(nonzero(32n, reg(m, s)), sext16(off), m)
    case ICbnz{s, off}:
      come_from(nonzero(32n, reg(m, s)), sext16(off), m)
    case IBgtz{s, off}:
      br_from(gtz(reg(m, s)), sext16(off), m)
    case ICbgtz{s, off}:
      come_from(gtz(reg(m, s)), sext16(off), m)
    case IBra{off}:
      br_from(True{}, sext26(off), m)
    case ICbra{off}:
      come_from(True{}, sext26(off), m)
    case ISwapbr{d}:
      dst(m, d, Run{setbr(setreg(m, d, brof(m)), reg(m, d))})
    case IPark{d}:
      brz(m, dst(m, d, Run{setpk(m, d, lit(1))}))
    case IWake{d}:
      brz(m, dst(m, d, chk(parked(m, d, lit(1)), TPark{}, m, Run{setpk(m, d, Word.zero(32n))})))
    case IParkz{d}:
      brz(m, dst(m, d, chk(isz(reg(m, d)), TNull{}, m, Run{setpk(m, d, lit(2))})))
    case IWakez{d}:
      brz(m, dst(m, d, chk(parked(m, d, lit(2)), TPark{}, m, chk(isz(reg(m, d)), TNull{}, m, Run{setpk(m, d, Word.zero(32n))}))))
    case IBurn{d}:
      brz(m, dst(m, d, Run{setreg(m, d, Word.zero(32n))}))
    case IIn{d}:
      brz(m, dst(m, d, chk(isz(reg(m, d)), TNull{}, m, take_input(m, d))))
    case IOut{s}:
      brz(m, Run{emit(m, reg(m, s))})
    case IIllegal{}:
      Stop{TDecode{}, m}

# Backward semantics [R-BWD]: the inverse of fwd, for every instruction
# that is not a horizon
# -----------------------------------------------------------------------

def bwd(+i: Instr, +m: Mach) -> Res:
  match i:
    case IHalt{}:
      Stop{THalt{}, m}
    case IAdd{d, s}:
      unplain(IAdd{d, s}, m)
    case ISub{d, s}:
      unplain(ISub{d, s}, m)
    case IXor{d, s}:
      unplain(IXor{d, s}, m)
    case INeg{d}:
      unplain(INeg{d}, m)
    case IAddi{d, imm}:
      unplain(IAddi{d, imm}, m)
    case IXori{d, imm}:
      unplain(IXori{d, imm}, m)
    case IAndx{d, a, b}:
      unplain(IAndx{d, a, b}, m)
    case IOrx{d, a, b}:
      unplain(IOrx{d, a, b}, m)
    case IMac{d, a, b}:
      unplain(IMac{d, a, b}, m)
    case ISllx{d, a, sh}:
      unplain(ISllx{d, a, sh}, m)
    case ISrlx{d, a, sh}:
      unplain(ISrlx{d, a, sh}, m)
    case ISwap{a, b}:
      unplain(ISwap{a, b}, m)
    case ICswap{c, a, b}:
      unplain(ICswap{c, a, b}, m)
    case IExch{d, a}:
      unplain(IExch{d, a}, m)
    case IMxor{d, a}:
      unplain(IMxor{d, a}, m)
    case IRotl{d, sh}:
      unplain(IRotl{d, sh}, m)
    case IRotr{d, sh}:
      unplain(IRotr{d, sh}, m)
    case ISltux{d, a, b}:
      unplain(ISltux{d, a, b}, m)
    case IBnz{s, off}:
      come_from(nonzero(32n, reg(m, s)), sext16(off), m)
    case ICbnz{s, off}:
      br_from(nonzero(32n, reg(m, s)), sext16(off), m)
    case IBgtz{s, off}:
      come_from(gtz(reg(m, s)), sext16(off), m)
    case ICbgtz{s, off}:
      br_from(gtz(reg(m, s)), sext16(off), m)
    case IBra{off}:
      come_from(True{}, sext26(off), m)
    case ICbra{off}:
      br_from(True{}, sext26(off), m)
    case ISwapbr{d}:
      dst(m, d, Run{setbr(setreg(m, d, brof(m)), reg(m, d))})
    case IPark{d}:
      brz(m, dst(m, d, chk(parked(m, d, lit(1)), TPark{}, m, Run{setpk(m, d, Word.zero(32n))})))
    case IWake{d}:
      brz(m, dst(m, d, Run{setpk(m, d, lit(1))}))
    case IParkz{d}:
      brz(m, dst(m, d, chk(parked(m, d, lit(2)), TPark{}, m, chk(isz(reg(m, d)), TNull{}, m, Run{setpk(m, d, Word.zero(32n))}))))
    case IWakez{d}:
      brz(m, dst(m, d, chk(isz(reg(m, d)), TNull{}, m, Run{setpk(m, d, lit(2))})))
    case IBurn{d}:
      Stop{THorizon{}, m}
    case IIn{d}:
      Stop{THorizon{}, m}
    case IOut{s}:
      Stop{THorizon{}, m}
    case IIllegal{}:
      Stop{TDecode{}, m}

# The backward form of PARK and WAKE swap roles, so the operand check for
# the backward step uses the backward roles.
def bwakes(+i: Instr) -> Bool:
  match i:
    case IPark{d}:
      True{}
    case IParkz{d}:
      True{}
    case IHalt{}:
      False{}
    case IAdd{d, s}:
      False{}
    case ISub{d, s}:
      False{}
    case IXor{d, s}:
      False{}
    case INeg{d}:
      False{}
    case IAddi{d, imm}:
      False{}
    case IXori{d, imm}:
      False{}
    case IAndx{d, a, b}:
      False{}
    case IOrx{d, a, b}:
      False{}
    case IMac{d, a, b}:
      False{}
    case ISllx{d, a, sh}:
      False{}
    case ISrlx{d, a, sh}:
      False{}
    case ISwap{a, b}:
      False{}
    case ICswap{c, a, b}:
      False{}
    case IExch{d, a}:
      False{}
    case IMxor{d, a}:
      False{}
    case IBnz{s, off}:
      False{}
    case ICbnz{s, off}:
      False{}
    case IBgtz{s, off}:
      False{}
    case ICbgtz{s, off}:
      False{}
    case IBra{off}:
      False{}
    case ICbra{off}:
      False{}
    case ISwapbr{d}:
      False{}
    case IWake{d}:
      False{}
    case IWakez{d}:
      False{}
    case IBurn{d}:
      False{}
    case IIn{d}:
      False{}
    case IOut{s}:
      False{}
    case IRotl{d, sh}:
      False{}
    case IRotr{d, sh}:
      False{}
    case ISltux{d, a, b}:
      False{}
    case IIllegal{}:
      False{}

def bpark_ok(+m: Mach, +i: Instr) -> Bool:
  Bool.or(bwakes(i), none_parked(m, operands(i)))

def bopchk(+m: Mach, +i: Instr, +r: Res) -> Res:
  chk(all_exist(m, operands(i)), TReg{}, m, chk(bpark_ok(m, i), TPark{}, m, r))

# Encoding [R-ENC]
# ----------------
#
# ROTL/ROTR (30, 31): d in 21..25, shift amount in 6..10, every other field
# bit 0. SLTUX (32): d, a, b as ANDX. Opcodes 33..63 are illegal.
#
# 32 bits, least significant first: fields, then the 6-bit opcode in bits
# 26..31. Register fields: d in 21..25 (also the s of branches and
# OUT_COMMIT), a in 16..20 (also the s of ADD, SUB, XOR), b in 11..15,
# shift amount in 6..10, imm16/off16 in 0..15, off26 in 0..25. Unused
# bits are reserved and written as 0; a word with a reserved bit set is not
# canonical and decodes as illegal (see `decode`).

def op(+k: U32) -> Word(6n):
  wlo(6n, 26n, lit(k))

def z(+n: Nat) -> Word(n):
  rep(n, False{})

# fields d, a, b
def f3(+d: Word(5n), +a: Word(5n), +b: Word(5n)) -> Word(26n):
  wcat(11n, z(11n), 15n, wcat(5n, b, 10n, wcat(5n, a, 5n, d)))

# fields d, a, shift amount
def fsh(+d: Word(5n), +a: Word(5n), +sh: Word(5n)) -> Word(26n):
  wcat(6n, z(6n), 20n, wcat(5n, sh, 15n, wcat(5n, z(5n), 10n, wcat(5n, a, 5n, d))))

# fields d, imm16
def fi(+d: Word(5n), +imm: Word(16n)) -> Word(26n):
  wcat(16n, imm, 10n, wcat(5n, z(5n), 5n, d))

def enc(+k: U32, +f: Word(26n)) -> Word(32n):
  wcat(26n, f, 6n, op(k))

def encode(+i: Instr) -> Word(32n):
  match i:
    case IHalt{}:
      enc(0, z(26n))
    case IAdd{d, s}:
      enc(1, f3(d, s, z(5n)))
    case ISub{d, s}:
      enc(2, f3(d, s, z(5n)))
    case IXor{d, s}:
      enc(3, f3(d, s, z(5n)))
    case INeg{d}:
      enc(4, f3(d, z(5n), z(5n)))
    case IAddi{d, imm}:
      enc(5, fi(d, imm))
    case IXori{d, imm}:
      enc(6, fi(d, imm))
    case IAndx{d, a, b}:
      enc(7, f3(d, a, b))
    case IOrx{d, a, b}:
      enc(8, f3(d, a, b))
    case IMac{d, a, b}:
      enc(9, f3(d, a, b))
    case ISllx{d, a, sh}:
      enc(10, fsh(d, a, sh))
    case ISrlx{d, a, sh}:
      enc(11, fsh(d, a, sh))
    case ISwap{a, b}:
      enc(12, f3(a, b, z(5n)))
    case ICswap{c, a, b}:
      enc(13, f3(c, a, b))
    case IExch{d, a}:
      enc(14, f3(d, a, z(5n)))
    case IMxor{d, a}:
      enc(15, f3(d, a, z(5n)))
    case IBnz{s, off}:
      enc(16, fi(s, off))
    case ICbnz{s, off}:
      enc(17, fi(s, off))
    case IBgtz{s, off}:
      enc(18, fi(s, off))
    case ICbgtz{s, off}:
      enc(19, fi(s, off))
    case IBra{off}:
      enc(20, off)
    case ICbra{off}:
      enc(21, off)
    case ISwapbr{d}:
      enc(22, f3(d, z(5n), z(5n)))
    case IPark{d}:
      enc(23, f3(d, z(5n), z(5n)))
    case IWake{d}:
      enc(24, f3(d, z(5n), z(5n)))
    case IParkz{d}:
      enc(25, f3(d, z(5n), z(5n)))
    case IWakez{d}:
      enc(26, f3(d, z(5n), z(5n)))
    case IBurn{d}:
      enc(27, f3(d, z(5n), z(5n)))
    case IIn{d}:
      enc(28, f3(d, z(5n), z(5n)))
    case IOut{s}:
      enc(29, f3(s, z(5n), z(5n)))
    case IRotl{d, sh}:
      enc(30, fsh(d, z(5n), sh))
    case IRotr{d, sh}:
      enc(31, fsh(d, z(5n), sh))
    case ISltux{d, a, b}:
      enc(32, f3(d, a, b))
    case IIllegal{}:
      enc(63, z(26n))

# the fields of a 26-bit field word
def fd(+f: Word(26n)) -> Word(5n):
  whi(21n, 5n, f)

def fa(+f: Word(26n)) -> Word(5n):
  wlo(5n, 5n, whi(16n, 10n, f))

def fb(+f: Word(26n)) -> Word(5n):
  wlo(5n, 10n, whi(11n, 15n, f))

def fshamt(+f: Word(26n)) -> Word(5n):
  wlo(5n, 15n, whi(6n, 20n, f))

def fimm(+f: Word(26n)) -> Word(16n):
  wlo(16n, 10n, f)

# decode by opcode number
def dec(+k: Nat, +f: Word(26n)) -> Instr:
  match k:
    case 0n:
      IHalt{}
    case 1n+k1:
      match k1:
        case 0n:
          IAdd{fd(f), fa(f)}
        case 1n+k2:
          match k2:
            case 0n:
              ISub{fd(f), fa(f)}
            case 1n+k3:
              match k3:
                case 0n:
                  IXor{fd(f), fa(f)}
                case 1n+k4:
                  match k4:
                    case 0n:
                      INeg{fd(f)}
                    case 1n+k5:
                      match k5:
                        case 0n:
                          IAddi{fd(f), fimm(f)}
                        case 1n+k6:
                          match k6:
                            case 0n:
                              IXori{fd(f), fimm(f)}
                            case 1n+k7:
                              match k7:
                                case 0n:
                                  IAndx{fd(f), fa(f), fb(f)}
                                case 1n+k8:
                                  match k8:
                                    case 0n:
                                      IOrx{fd(f), fa(f), fb(f)}
                                    case 1n+k9:
                                      match k9:
                                        case 0n:
                                          IMac{fd(f), fa(f), fb(f)}
                                        case 1n+k10:
                                          match k10:
                                            case 0n:
                                              ISllx{fd(f), fa(f), fshamt(f)}
                                            case 1n+k11:
                                              match k11:
                                                case 0n:
                                                  ISrlx{fd(f), fa(f), fshamt(f)}
                                                case 1n+k12:
                                                  match k12:
                                                    case 0n:
                                                      ISwap{fd(f), fa(f)}
                                                    case 1n+k13:
                                                      match k13:
                                                        case 0n:
                                                          ICswap{fd(f), fa(f), fb(f)}
                                                        case 1n+k14:
                                                          match k14:
                                                            case 0n:
                                                              IExch{fd(f), fa(f)}
                                                            case 1n+k15:
                                                              match k15:
                                                                case 0n:
                                                                  IMxor{fd(f), fa(f)}
                                                                case 1n+k16:
                                                                  match k16:
                                                                    case 0n:
                                                                      IBnz{fd(f), fimm(f)}
                                                                    case 1n+k17:
                                                                      match k17:
                                                                        case 0n:
                                                                          ICbnz{fd(f), fimm(f)}
                                                                        case 1n+k18:
                                                                          match k18:
                                                                            case 0n:
                                                                              IBgtz{fd(f), fimm(f)}
                                                                            case 1n+k19:
                                                                              match k19:
                                                                                case 0n:
                                                                                  ICbgtz{fd(f), fimm(f)}
                                                                                case 1n+k20:
                                                                                  match k20:
                                                                                    case 0n:
                                                                                      IBra{f}
                                                                                    case 1n+k21:
                                                                                      match k21:
                                                                                        case 0n:
                                                                                          ICbra{f}
                                                                                        case 1n+k22:
                                                                                          match k22:
                                                                                            case 0n:
                                                                                              ISwapbr{fd(f)}
                                                                                            case 1n+k23:
                                                                                              match k23:
                                                                                                case 0n:
                                                                                                  IPark{fd(f)}
                                                                                                case 1n+k24:
                                                                                                  match k24:
                                                                                                    case 0n:
                                                                                                      IWake{fd(f)}
                                                                                                    case 1n+k25:
                                                                                                      match k25:
                                                                                                        case 0n:
                                                                                                          IParkz{fd(f)}
                                                                                                        case 1n+k26:
                                                                                                          match k26:
                                                                                                            case 0n:
                                                                                                              IWakez{fd(f)}
                                                                                                            case 1n+k27:
                                                                                                              match k27:
                                                                                                                case 0n:
                                                                                                                  IBurn{fd(f)}
                                                                                                                case 1n+k28:
                                                                                                                  match k28:
                                                                                                                    case 0n:
                                                                                                                      IIn{fd(f)}
                                                                                                                    case 1n+k29:
                                                                                                                      match k29:
                                                                                                                        case 0n:
                                                                                                                          IOut{fd(f)}
                                                                                                                        case 1n+k30:
                                                                                                                          match k30:
                                                                                                                            case 0n:
                                                                                                                              IRotl{fd(f), fshamt(f)}
                                                                                                                            case 1n+k31:
                                                                                                                              match k31:
                                                                                                                                case 0n:
                                                                                                                                  IRotr{fd(f), fshamt(f)}
                                                                                                                                case 1n+k32:
                                                                                                                                  match k32:
                                                                                                                                    case 0n:
                                                                                                                                      ISltux{fd(f), fa(f), fb(f)}
                                                                                                                                    case 1n+k33:
                                                                                                                                      IIllegal{}

# the instruction an opcode and its fields name, before the canonical check
def decode_raw(+w: Word(32n)) -> Instr:
  dec(Word.to_nat(6n, whi(26n, 6n, w)), wlo(26n, 6n, w))

def canon(ok: Bool, +i: Instr) -> Instr:
  match ok:
    case True{}:
      i
    case False{}:
      IIllegal{}

# a word decodes only if it is the canonical encoding of its instruction:
# every reserved bit must be 0
def decode(+w: Word(32n)) -> Instr:
  canon(weq(32n, encode(decode_raw(w)), w), decode_raw(w))

# Steps [R-STEP]
# --------------

def dsel(+nz: Bool, +br: Word(32n)) -> Word(32n):
  match nz:
    case True{}:
      br
    case False{}:
      lit(1)

def delta(+br: Word(32n)) -> Word(32n):
  dsel(nonzero(32n, br), br)

def progword(+m: Mach, +pc: Word(32n)) -> Word(32n):
  match m:
    case Mach{pc0, br, dir, regs, pk, mem, prog, inp, out}:
      get(prog, Word.to_nat(32n, pc))

def pc_ok(+m: Mach, +pc: Word(32n)) -> Bool:
  match m:
    case Mach{pc0, br, dir, regs, pk, mem, prog, inp, out}:
      lt(Word.to_nat(32n, pc), len(prog))

def fetch(+m: Mach) -> Instr:
  decode(progword(m, pcof(m)))

def advance(+r: Res) -> Res:
  match r:
    case Run{m}:
      Run{setpc(m, Word.add(32n, pcof(m), delta(brof(m))))}
    case Stop{why, m}:
      Stop{why, m}

# one forward step
def fstep(+m: Mach) -> Res:
  chk(pc_ok(m, pcof(m)), TPc{}, m, opchk(m, fetch(m), advance(fwd(fetch(m), m))))

# a stop reports the machine before the step
def restop(+r: Res, +m: Mach) -> Res:
  match r:
    case Run{x}:
      Run{x}
    case Stop{why, x}:
      Stop{why, m}

def bstep_at(+m1: Mach, +m: Mach) -> Res:
  restop(chk(pc_ok(m1, pcof(m1)), TPc{}, m, bopchk(m1, fetch(m1), bwd(fetch(m1), m1))), m)

# one backward step
def bstep(+m: Mach) -> Res:
  bstep_at(setpc(m, Word.sub(32n, pcof(m), delta(brof(m)))), m)

# one step in the machine's direction
def step(+m: Mach) -> Res:
  match m:
    case Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      match dir:
        case False{}:
          fstep(Mach{pc, br, False{}, regs, pk, mem, prog, inp, out})
        case True{}:
          bstep(Mach{pc, br, True{}, regs, pk, mem, prog, inp, out})

# n steps; a stopped machine stays stopped
def run(+n: Nat, +r: Res) -> Res:
  match n:
    case 0n:
      r
    case 1n+k:
      match r:
        case Run{m}:
          run(k, step(m))
        case Stop{why, m}:
          Stop{why, m}

# Example
# -------
#
# A Janus-style loop from a come-from pair: r1 := 5, then r2 += r1 and
# r1 -= 1 until r1 is 0, so r2 = 5 + 4 + 3 + 2 + 1 = 15. The come-from at
# the loop top tests r2: it is 0 only on entry, so the machine knows (and
# checks) which way it arrived, forward and backward.
#
#   0: ADDI  r1, 5
#   1: CBNZ  r2, -3      ; loop top: came from 4 iff r2 != 0
#   2: ADD   r2, r1
#   3: ADDI  r1, -1
#   4: BNZ   r1, -3      ; back to 1 while r1 != 0
#   5: HALT
#
# 21 forward steps reach PC 5 with r1 = 0, r2 = 15; 21 backward steps from
# there give back the start.

def r(+k: U32) -> Word(5n):
  wlo(5n, 27n, lit(k))

def i16(+k: U32) -> Word(16n):
  wlo(16n, 16n, lit(k))

def zeros(+n: Nat) -> WList:
  match n:
    case 0n:
      WNil0{}
    case 1n+p:
      WCons{Word.zero(32n), zeros(p)}

def ex_prog() -> WList:
  WCons{encode(IAddi{r(1), i16(5)}),
  WCons{encode(ICbnz{r(2), i16(65533)}),
  WCons{encode(IAdd{r(2), r(1)}),
  WCons{encode(IAddi{r(1), i16(65535)}),
  WCons{encode(IBnz{r(1), i16(65533)}),
  WCons{encode(IHalt{}), WNil0{}}}}}}}

# the machine with its registers and park flags zero, 4 data words
def boot(+dir: Bool, +pc: Word(32n), +regs: WList) -> Mach:
  Mach{pc, Word.zero(32n), dir, regs, zeros(32n), zeros(4n), ex_prog(), WNil0{}, WNil0{}}

# registers with r1 = a and r2 = b
def regs12(+a: Word(32n), +b: Word(32n)) -> WList:
  WCons{Word.zero(32n), WCons{a, WCons{b, zeros(29n)}}}

# registers with r1 = a, r2 = b and r3 = c
def regs123(+a: Word(32n), +b: Word(32n), +c: Word(32n)) -> WList:
  WCons{Word.zero(32n), WCons{a, WCons{b, WCons{c, zeros(28n)}}}}

# Calling convention [R-CALL]. r31 is the link register and is 0 between
# calls. A call site p jumps to the procedure entry c with SWAPBR; the
# procedure saves the offset at entry and jumps back to p on exit e; the
# call site's SWAPBR runs a second time and stops the return jump:
#
#   caller:  ADDI r31, c - p   ; offset to the entry
#        p:  SWAPBR r31        ; call: BR = c - p, r31 = 0
#            ADDI r31, e - p   ; back from the return: r31 = 0 again
#   callee:
#        c:  SWAPBR r31        ; entry: BR = 0, r31 = c - p
#            ...               ; body (must not touch r31)
#            ADDI r31, e - c   ; r31 = e - p
#            NEG  r31          ; r31 = p - e
#        e:  SWAPBR r31        ; return: BR = p - e, r31 = 0
#
# The procedure is entered only by a jump: the code before c must not fall
# through into it. Each offset ADDI reaches ±32 K instructions.
#
# Nested calls and recursion: r30 is the stack pointer and the stack slots
# above it are 0. A body that calls saves its link in the next slot, which
# leaves r31 at 0 for the inner call, and takes it back afterwards:
#
#            ADDI r30, 1       ; next slot (it holds 0)
#            EXCH r31, [r30]   ; slot = link, r31 = 0
#            ...               ; the inner call, as above
#            EXCH r31, [r30]   ; r31 = link, slot = 0
#            ADDI r30, -1

# Example: main calls `r2 += r1` twice with r1 = 3, so
# r2 = 6. 19 forward steps reach the HALT at 7; 19 backward steps from
# there give back the start.
#
#   0: ADDI r1, 3        7: HALT
#   1: ADDI r31, 7       8: HALT
#   2: SWAPBR r31        9: SWAPBR r31      ; entry c = 9
#   3: ADDI r31, 11     10: ADD r2, r1
#   4: ADDI r31, 4      11: ADDI r31, 4
#   5: SWAPBR r31       12: NEG r31
#   6: ADDI r31, 8      13: SWAPBR r31      ; exit e = 13

def call_prog() -> WList:
  WCons{encode(IAddi{r(1), i16(3)}),
  WCons{encode(IAddi{r(31), i16(7)}),
  WCons{encode(ISwapbr{r(31)}),
  WCons{encode(IAddi{r(31), i16(11)}),
  WCons{encode(IAddi{r(31), i16(4)}),
  WCons{encode(ISwapbr{r(31)}),
  WCons{encode(IAddi{r(31), i16(8)}),
  WCons{encode(IHalt{}),
  WCons{encode(IHalt{}),
  WCons{encode(ISwapbr{r(31)}),
  WCons{encode(IAdd{r(2), r(1)}),
  WCons{encode(IAddi{r(31), i16(4)}),
  WCons{encode(INeg{r(31)}),
  WCons{encode(ISwapbr{r(31)}), WNil0{}}}}}}}}}}}}}}}

def call_boot(dir: Bool, +pc: Word(32n), +regs: WList) -> Mach:
  Mach{pc, Word.zero(32n), dir, regs, zeros(32n), zeros(4n), call_prog(), WNil0{}, WNil0{}}

# Nested-call example: main calls f, f saves its link and calls g. With
# r1 = 3: f does r2 += r1, g does r3 += r2. 23 forward steps reach the HALT
# at 4 with r1 = r2 = r3 = 3 and r30, r31 and the stack back at 0; 23
# backward steps from there give back the start.
#
#   0: ADDI r1, 3          9: ADDI r31, 7      ; g's entry is 17
#   1: ADDI r31, 3        10: SWAPBR r31       ; call g
#   2: SWAPBR r31         11: ADDI r31, 11
#   3: ADDI r31, 14       12: EXCH r31, [r30]  ; take the link back
#   4: HALT               13: ADDI r30, -1
#   5: SWAPBR r31  ; f    14: ADDI r31, 11
#   6: ADD r2, r1         15: NEG r31
#   7: ADDI r30, 1        16: SWAPBR r31       ; f's exit
#   8: EXCH r31, [r30]    17: SWAPBR r31  ; g
#                         18: ADD r3, r2
#                         19: ADDI r31, 4
#                         20: NEG r31
#                         21: SWAPBR r31       ; g's exit

def nest_prog() -> WList:
  WCons{encode(IAddi{r(1), i16(3)}),
  WCons{encode(IAddi{r(31), i16(3)}),
  WCons{encode(ISwapbr{r(31)}),
  WCons{encode(IAddi{r(31), i16(14)}),
  WCons{encode(IHalt{}),
  WCons{encode(ISwapbr{r(31)}),
  WCons{encode(IAdd{r(2), r(1)}),
  WCons{encode(IAddi{r(30), i16(1)}),
  WCons{encode(IExch{r(31), r(30)}),
  WCons{encode(IAddi{r(31), i16(7)}),
  WCons{encode(ISwapbr{r(31)}),
  WCons{encode(IAddi{r(31), i16(11)}),
  WCons{encode(IExch{r(31), r(30)}),
  WCons{encode(IAddi{r(30), i16(65535)}),
  WCons{encode(IAddi{r(31), i16(11)}),
  WCons{encode(INeg{r(31)}),
  WCons{encode(ISwapbr{r(31)}),
  WCons{encode(ISwapbr{r(31)}),
  WCons{encode(IAdd{r(3), r(2)}),
  WCons{encode(IAddi{r(31), i16(4)}),
  WCons{encode(INeg{r(31)}),
  WCons{encode(ISwapbr{r(31)}), WNil0{}}}}}}}}}}}}}}}}}}}}}}}

def nest_boot(dir: Bool, +pc: Word(32n), +regs: WList) -> Mach:
  Mach{pc, Word.zero(32n), dir, regs, zeros(32n), zeros(4n), nest_prog(), WNil0{}, WNil0{}}

def main() -> Res & Res:
  (run(23n, Run{nest_boot(False{}, Word.zero(32n), zeros(32n))}),
   run(23n, Run{nest_boot(True{}, lit(4), regs123(lit(3), lit(3), lit(3)))}))
