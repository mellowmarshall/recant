pub(crate) const NO_IP: u32 = u32::MAX;
pub(crate) const MAX_FUSED_STEPS: u64 = 4;

pub(crate) mod op {
    pub(crate) const ADD: u8 = 0;
    pub(crate) const SUB: u8 = 1;
    pub(crate) const XOR: u8 = 2;
    pub(crate) const NEG: u8 = 3;
    pub(crate) const ADDI: u8 = 4;
    pub(crate) const XORI: u8 = 5;
    pub(crate) const ANDX: u8 = 6;
    pub(crate) const ORX: u8 = 7;
    pub(crate) const MAC: u8 = 8;
    pub(crate) const MAC_SUB: u8 = 9;
    pub(crate) const SLLX: u8 = 10;
    pub(crate) const SRLX: u8 = 11;
    pub(crate) const ROTL: u8 = 12;
    pub(crate) const ROTR: u8 = 13;
    pub(crate) const SLTUX: u8 = 14;
    pub(crate) const SWAP: u8 = 15;
    pub(crate) const CSWAP: u8 = 16;
    pub(crate) const EXCH: u8 = 17;
    pub(crate) const MXOR: u8 = 18;
    pub(crate) const XOR32: u8 = 19;
    pub(crate) const XOR_HI: u8 = 20;
    pub(crate) const NOT3: u8 = 21;
    pub(crate) const SUB_MAC3: u8 = 22;
    pub(crate) const ADD_MAC3: u8 = 23;
    pub(crate) const XORI_EXCH: u8 = 24;
    pub(crate) const EXCH_XORI: u8 = 25;
    pub(crate) const XORI_MXOR: u8 = 26;
    pub(crate) const ADDI_EXCH: u8 = 27;
    pub(crate) const EXCH_ADDI: u8 = 28;
    pub(crate) const XORI2: u8 = 29;
    pub(crate) const NOP: u8 = 30;
    pub(crate) const ADD_XOR_ROTL: u8 = 31;
    pub(crate) const ROTR_XOR_SUB: u8 = 32;
    pub(crate) const XOR_ROTL: u8 = 33;
    pub(crate) const ROTR_XOR: u8 = 34;
    pub(crate) const ROTL_XOR: u8 = 35;
    pub(crate) const ADD_ROTL: u8 = 36;
    pub(crate) const ADD_XOR: u8 = 37;
    pub(crate) const XOR_SUB: u8 = 38;
    pub(crate) const XORI_ANDX: u8 = 39;
    pub(crate) const ANDX_XORI: u8 = 40;
    pub(crate) const JUMP_DIRECT: u8 = 41;
    pub(crate) const BNZ_JUMP: u8 = 42;
    pub(crate) const BGTZ_JUMP: u8 = 43;
    pub(crate) const BNZ_CBNZ: u8 = 44;
    pub(crate) const BRA_CBNZ: u8 = 45;
    pub(crate) const BGTZ_CBGTZ: u8 = 46;
    pub(crate) const BRA_CBGTZ: u8 = 47;
    pub(crate) const CALL_SWAPBR: u8 = 48;
    pub(crate) const RET_SWAPBR: u8 = 49;
    pub(crate) const SWAPBR_FWD: u8 = 50;
    pub(crate) const SWAPBR_BWD: u8 = 51;
    pub(crate) const SLOW: u8 = 52;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub(crate) struct FastOp {
    pub(crate) op: u8,
    pub(crate) d: u8,
    pub(crate) a: u8,
    pub(crate) b: u8,
    pub(crate) imm: u32,
}

impl FastOp {
    #[inline(always)]
    pub(crate) const fn new(op: u8, d: u8, a: u8, b: u8, imm: u32) -> FastOp {
        FastOp { op, d, a, b, imm }
    }

    #[inline(always)]
    pub(crate) const fn slow() -> FastOp {
        FastOp::new(op::SLOW, 0, 0, 0, 0)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CompiledDir {
    pub(crate) ops: Vec<FastOp>,
    pub(crate) ip_to_pc: Vec<u32>,
    pub(crate) pc_to_ip: Vec<u32>,
    pub(crate) swapbr_reg: Vec<u8>,
}
