#![doc = "Pure-register, bit-width-parameterized silicon macro lowering from ONNX models."]

use std::ops::Range;

use crate::ImportError;
use crate::linear::LinearLayer;
use crate::proto;
use crate::qparams::refuse;
use crate::requant::{QMAX, QMIN};
use crate::rev_transformer;
use crate::revnet::{self, RevNet};
use crate::silicon_attn::{SiliconRevAttention, SiliconRevTransformer};
use crate::silicon_attn_emit;
use crate::silicon_attn_parse;
use crate::silicon_emit;
use crate::silicon_eval::{eval_program_dir, width_mask};
use crate::silicon_revnet;
use crate::silicon_transformer_emit;
use crate::silicon_transformer_parse;
use crate::silicon_validate::{validate_exact_float_scales, validate_silicon_model};

pub use crate::silicon_attn::{eval_rev_attention_modular, eval_rev_transformer_modular};
pub use crate::silicon_eval::eval_chain_modular;

#[doc = "Fail-closed upper bound on store variables in a pure-register silicon macro."]
pub const MAX_SILICON_VARS: usize = 256;

#[doc = "Fail-closed upper bound on total matrix taps in a pure-register silicon macro."]
pub const MAX_SILICON_TAPS: usize = 4_096;

#[doc = "Fail-closed upper bound on linear layers in a single silicon macro."]
pub const MAX_SILICON_LAYERS: usize = 32;

#[doc = "Named projection or FFN sub-block extracted from a reversible Transformer ONNX graph."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransformerPart {
    #[doc = "Query projection `Q`."]
    Q,
    #[doc = "Key projection `K`."]
    K,
    #[doc = "Value projection `V`."]
    V,
    #[doc = "Attention output projection `Wo`."]
    Wo,
    #[doc = "Feed-forward expansion projection `ffn[0]`."]
    FfnUp,
    #[doc = "Feed-forward contraction projection `ffn[1]`."]
    FfnDown,
    #[doc = "Two-layer feed-forward chain `[ffn[0], ffn[1]]`."]
    Ffn,
}

impl TransformerPart {
    #[doc = "Parse a CLI/API part selector (`q`, `k`, `v`, `wo`, `ffn_up`, `ffn_down`, `ffn`)."]
    pub fn parse_name(name: &str) -> Option<Self> {
        match name {
            "q" => Some(Self::Q),
            "k" => Some(Self::K),
            "v" => Some(Self::V),
            "wo" => Some(Self::Wo),
            "ffn_up" => Some(Self::FfnUp),
            "ffn_down" => Some(Self::FfnDown),
            "ffn" => Some(Self::Ffn),
            _ => None,
        }
    }
}

#[doc = "Which ONNX graph structure to lower into a pure-register silicon macro."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SiliconTarget {
    #[doc = "Match `RevNet`, `RevTransformerBlock`, `RevAttention`, or a quantized `Linear` chain."]
    #[default]
    Auto,
    #[doc = "Require a quantized `MatMul`/`Gemm`/`QLinearMatMul` chain."]
    Linear,
    #[doc = "Require a reversible two-stream `RevNet` coupling graph."]
    RevNet,
    #[doc = "Require a pure-register quantized ReLU self-attention graph."]
    RevAttention,
    #[doc = "Require a pure-register two-stream reversible Transformer block (`RevAttention + RevFFN`)."]
    RevTransformerBlock,
    #[doc = "Extract a named projection or FFN sub-block from a `RevTransformer` graph."]
    Transformer {
        #[doc = "Zero-based Transformer block index."]
        block: usize,
        #[doc = "Selected projection or FFN sub-block."]
        part: TransformerPart,
    },
}

#[doc = "Constant-weight lowering strategy for non-power-of-two matrix taps."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SiliconLowering {
    #[doc = "Minimal Canonical Signed Digit (CSD) shift-add/sub lowering (zero multipliers)."]
    #[default]
    Csd,
    #[doc = "General modular multiplier (`BinOp::Mul`) baseline for non-power-of-two weights."]
    GeneralMul,
}

#[doc = "Arithmetic overflow contract for pure-register silicon lowering."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SiliconOverflow {
    #[doc = "Fail closed unless worst-case accumulators and quantized outputs fit without wrap or saturation."]
    #[default]
    Exact,
    #[doc = "Explicitly allow `mod 2^width` two's-complement wraparound for narrow hardware macros."]
    ModularWrap,
}

impl SiliconOverflow {
    #[doc = "Stable machine-readable arithmetic contract identifier."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact_no_overflow",
            Self::ModularWrap => "modular_wrap",
        }
    }
}

#[doc = "Options controlling ONNX-to-silicon `.rc` lowering."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SiliconOptions {
    #[doc = "Target hardware register bit width (`1..=32`)."]
    pub width: usize,
    #[doc = "ONNX graph target selector."]
    pub target: SiliconTarget,
    #[doc = "Constant-weight lowering strategy (`Csd` default, `GeneralMul` opt-in)."]
    pub lowering: SiliconLowering,
    #[doc = "Overflow contract (`Exact` default, `ModularWrap` opt-in)."]
    pub overflow: SiliconOverflow,
    #[doc = "Signed INT8 input domain `[lo, hi]` checked by `Exact` mode (default full INT8 `[-128, 127]`)."]
    pub input_range: (i32, i32),
}

impl SiliconOptions {
    #[doc = "Strict default options (`Auto`, `Csd`, `Exact`, full INT8 `[-128, 127]`) for a given register width."]
    pub const fn new(width: usize) -> Self {
        Self {
            width,
            target: SiliconTarget::Auto,
            lowering: SiliconLowering::Csd,
            overflow: SiliconOverflow::Exact,
            input_range: (QMIN, QMAX),
        }
    }

    #[doc = "Override the ONNX graph target selector."]
    pub const fn with_target(mut self, target: SiliconTarget) -> Self {
        self.target = target;
        self
    }

    #[doc = "Override the constant-weight lowering strategy."]
    pub const fn with_lowering(mut self, lowering: SiliconLowering) -> Self {
        self.lowering = lowering;
        self
    }

    #[doc = "Override the arithmetic overflow contract."]
    pub const fn with_overflow(mut self, overflow: SiliconOverflow) -> Self {
        self.overflow = overflow;
        self
    }

    #[doc = "Override the INT8 input domain `[lo, hi]` used by `Exact` range proving."]
    pub const fn with_input_range(mut self, lo: i32, hi: i32) -> Self {
        self.input_range = (lo, hi);
        self
    }

    pub(crate) fn validate(self) -> Result<(), ImportError> {
        if self.width == 0 || self.width > 32 {
            return refuse(format!(
                "silicon register width {} is out of range 1..=32",
                self.width
            ));
        }
        let (lo, hi) = self.input_range;
        if lo > hi || lo < QMIN || hi > QMAX {
            return refuse(format!(
                "silicon input range [{lo}, {hi}] must satisfy {QMIN} <= lo <= hi <= {QMAX}"
            ));
        }
        Ok(())
    }
}

#[doc = "Folded weight specialization regime observed in the lowered ONNX macro."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightRegime {
    #[doc = "All folded weights are zero modulo `2^width`."]
    Zero,
    #[doc = "All nonzero reduced weights are unit (`+1` / `-1`): zero shifts, zero multiplies."]
    TernaryW158,
    #[doc = "All nonzero reduced weights are single signed powers of two (`±2^k`) with at least one shift: zero multiplies."]
    ShiftAddPow2,
    #[doc = "At least one reduced weight required multi-term CSD shift-add/sub lowering: zero multiplies."]
    GeneralCsd,
    #[doc = "At least one reduced weight was lowered via general `BinOp::Mul`."]
    GeneralMul,
}

impl WeightRegime {
    #[doc = "Stable short regime identifier."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::TernaryW158 => "W1.58",
            Self::ShiftAddPow2 => "ShiftAdd-±2^k",
            Self::GeneralCsd => "General-CSD",
            Self::GeneralMul => "General-Mul",
        }
    }
}

#[doc = "Exact tap and operation specialization statistics of a lowered silicon macro."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SiliconStats {
    #[doc = "Total matrix taps inspected across all layers."]
    pub total_taps: usize,
    #[doc = "Taps skipped because the folded weight is zero modulo `2^width`."]
    pub zero_taps: usize,
    #[doc = "Unit taps lowered to direct `+=` / `-=` without shifts or multiplies."]
    pub unit_taps: usize,
    #[doc = "Power-of-two taps lowered to single in-place `+= x << k` / `-= x << k` without multiplies."]
    pub shift_taps: usize,
    #[doc = "Non-power-of-two taps lowered via minimal CSD shift-add/sub terms (zero multiplies)."]
    pub csd_taps: usize,
    #[doc = "Total signed shift-add/sub terms emitted across all `csd_taps`."]
    pub csd_terms: usize,
    #[doc = "General non-power-of-two taps lowered to `BinOp::Mul`."]
    pub mul_taps: usize,
    #[doc = "Dynamic bilinear `BinOp::Mul` updates emitted for `Q * K^T` and `A * V`."]
    pub dynamic_mul_ops: usize,
    #[doc = "Nonzero folded bias updates emitted."]
    pub bias_ops: usize,
    #[doc = "Branchless width-parameterized ReLU updates emitted."]
    pub relu_ops: usize,
    #[doc = "Classified folded-weight specialization regime."]
    pub regime: Option<WeightRegime>,
}

impl SiliconStats {
    #[doc = "Classify the folded-weight regime from tap counts."]
    pub const fn classify_regime(&self) -> WeightRegime {
        if self.mul_taps > 0 {
            WeightRegime::GeneralMul
        } else if self.csd_taps > 0 {
            WeightRegime::GeneralCsd
        } else if self.shift_taps > 0 {
            WeightRegime::ShiftAddPow2
        } else if self.unit_taps > 0 {
            WeightRegime::TernaryW158
        } else {
            WeightRegime::Zero
        }
    }
}

#[doc = "Parsed ONNX IR lowered into a pure-register silicon macro."]
#[derive(Clone, Debug, PartialEq)]
pub enum SiliconKind {
    #[doc = "Additive linear projection or chain `(x, y) -> (x, y + f(x))`."]
    Linear(Vec<LinearLayer>),
    #[doc = "In-place two-stream reversible coupling block `(a, b) -> (a', b')`."]
    RevNet(RevNet),
    #[doc = "Additive pure-register ReLU self-attention `(x, y) -> (x, y + RevReLUAttn(x))`."]
    RevAttention(Box<SiliconRevAttention>),
    #[doc = "In-place two-stream reversible Transformer block `(s1, s2) -> (s1', s2')`."]
    RevTransformer(Box<SiliconRevTransformer>),
}

#[doc = "Verified pure-register `.rc` silicon macro ready for `recant-rc2gds`."]
#[derive(Clone, Debug, PartialEq)]
pub struct SiliconProgram {
    #[doc = "Emitted pure-register `.rc` source (zero ROM, zero park flags, ZeroBurn verified)."]
    pub source: String,
    #[doc = "Store variable names in declaration order."]
    pub vars: Vec<String>,
    #[doc = "Primary input variable index range in `vars`."]
    pub input_vars: Range<usize>,
    #[doc = "Primary output variable index range in `vars` (equals `input_vars` for in-place `RevNet` and `RevTransformer`)."]
    pub output_vars: Range<usize>,
    #[doc = "Zero-initialized hidden and scratch variable names to pass via `--zero`."]
    pub zero_vars: Vec<String>,
    #[doc = "Target hardware register width (`1..=32`)."]
    pub width: usize,
    #[doc = "Arithmetic overflow contract applied during lowering."]
    pub overflow: SiliconOverflow,
    #[doc = "Input domain `[lo, hi]` checked by `Exact` mode."]
    pub input_range: (i32, i32),
    #[doc = "Folded-weight specialization statistics."]
    pub stats: SiliconStats,
    #[doc = "Parsed ONNX structure backing this silicon macro."]
    pub kind: SiliconKind,
}

impl SiliconProgram {
    #[doc = "Machine-readable arithmetic contract label distinguishing full-INT8 exact, bounded-input exact, and modular wrap."]
    pub const fn arithmetic_label(&self) -> &'static str {
        match self.overflow {
            SiliconOverflow::ModularWrap => "modular_wrap",
            SiliconOverflow::Exact => {
                if self.input_range.0 == QMIN && self.input_range.1 == QMAX {
                    "exact_no_overflow"
                } else {
                    "exact_bounded_input"
                }
            }
        }
    }
    #[doc = "Word bitmask covering the low `self.width` bits."]
    pub const fn mask(&self) -> u32 {
        width_mask(self.width)
    }

    #[doc = "Store indices of zero-initialized hidden and scratch variables."]
    pub fn zero_indices(&self) -> Vec<usize> {
        self.zero_vars
            .iter()
            .filter_map(|name| self.vars.iter().position(|v| v == name))
            .collect()
    }

    #[doc = "Evaluate the silicon macro forward on a full `self.width`-bit store."]
    pub fn eval_forward(&self, store: &[u32]) -> Result<Vec<u32>, ImportError> {
        eval_program_dir(self, store, false)
    }

    #[doc = "Evaluate the silicon macro backward on a full `self.width`-bit store."]
    pub fn eval_backward(&self, store: &[u32]) -> Result<Vec<u32>, ImportError> {
        eval_program_dir(self, store, true)
    }
}

#[doc = "Emit a verified pure-register silicon `.rc` macro from quantized linear layers with strict default options."]
pub fn emit_linear(layers: &[LinearLayer], width: usize) -> Result<SiliconProgram, ImportError> {
    emit_linear_with(layers, SiliconOptions::new(width))
}

#[doc = "Emit a verified pure-register silicon `.rc` macro from quantized linear layers with explicit options."]
pub fn emit_linear_with(
    layers: &[LinearLayer],
    opts: SiliconOptions,
) -> Result<SiliconProgram, ImportError> {
    silicon_emit::emit_linear(layers, opts)
}

#[doc = "Emit a verified pure-register silicon `.rc` macro from a two-stream `RevNet` with strict default options."]
pub fn emit_revnet(net: &RevNet, width: usize) -> Result<SiliconProgram, ImportError> {
    emit_revnet_with(net, SiliconOptions::new(width))
}

#[doc = "Emit a verified pure-register silicon `.rc` macro from a two-stream `RevNet` with explicit options."]
pub fn emit_revnet_with(net: &RevNet, opts: SiliconOptions) -> Result<SiliconProgram, ImportError> {
    silicon_revnet::emit_revnet(net, opts)
}

#[doc = "Emit a verified pure-register silicon `.rc` macro from a `SiliconRevAttention` with explicit options."]
pub fn emit_rev_attention_with(
    attn: &SiliconRevAttention,
    opts: SiliconOptions,
) -> Result<SiliconProgram, ImportError> {
    silicon_attn_emit::emit_rev_attention(attn, opts)
}

#[doc = "Emit a verified pure-register silicon `.rc` macro from a `SiliconRevTransformer` with explicit options."]
pub fn emit_rev_transformer_with(
    net: &SiliconRevTransformer,
    opts: SiliconOptions,
) -> Result<SiliconProgram, ImportError> {
    silicon_transformer_emit::emit_rev_transformer(net, opts)
}

fn entry_splits_two_streams(model: &proto::Model) -> bool {
    let g = &model.graph;
    let Some(inp) = g.inputs.first() else {
        return false;
    };
    let mut cur = inp.name.as_str();
    if let Some(q) = g
        .nodes
        .iter()
        .find(|n| n.op == "QuantizeLinear" && n.inputs.first().map(String::as_str) == Some(cur))
        && let Some(o) = q.outputs.first()
    {
        cur = o.as_str();
    }
    g.nodes
        .iter()
        .any(|n| n.op == "Split" && n.inputs.first().map(String::as_str) == Some(cur))
}

#[doc = "Import serialized ONNX protobuf bytes directly into a verified pure-register silicon `.rc` macro."]
pub fn import(bytes: &[u8], opts: SiliconOptions) -> Result<SiliconProgram, ImportError> {
    opts.validate()?;
    let model = proto::model(bytes)?;
    validate_silicon_model(&model)?;
    if opts.overflow == SiliconOverflow::Exact {
        validate_exact_float_scales(&model.graph)?;
    }
    match opts.target {
        SiliconTarget::Linear => {
            let layers = crate::linear::parse(&model)?;
            emit_linear_with(&layers, opts)
        }
        SiliconTarget::RevNet => {
            let net = revnet::parse(&model)?;
            emit_revnet_with(&net, opts)
        }
        SiliconTarget::RevAttention => {
            let attn = silicon_attn_parse::parse_rev_attention(&model)?;
            emit_rev_attention_with(&attn, opts)
        }
        SiliconTarget::RevTransformerBlock => {
            let net = silicon_transformer_parse::parse_rev_transformer_block(&model)?;
            emit_rev_transformer_with(&net, opts)
        }
        SiliconTarget::Transformer { block, part } => {
            let net = rev_transformer::parse(&model)?;
            let blk = net.blocks.get(block).ok_or_else(|| {
                ImportError::Graph(format!(
                    "transformer block {block} out of range (0..{})",
                    net.blocks.len()
                ))
            })?;
            let layers = match part {
                TransformerPart::Q => vec![blk.attention.qkv[0].clone()],
                TransformerPart::K => vec![blk.attention.qkv[1].clone()],
                TransformerPart::V => vec![blk.attention.qkv[2].clone()],
                TransformerPart::Wo => vec![blk.attention.wo.clone()],
                TransformerPart::FfnUp => vec![blk.ffn[0].clone()],
                TransformerPart::FfnDown => vec![blk.ffn[1].clone()],
                TransformerPart::Ffn => blk.ffn.to_vec(),
            };
            emit_linear_with(&layers, opts)
        }
        SiliconTarget::Auto => {
            let has_split = model.graph.nodes.iter().any(|n| n.op == "Split");
            let has_transpose = model.graph.nodes.iter().any(|n| n.op == "Transpose");
            if has_split {
                match revnet::parse(&model) {
                    Ok(net) => return emit_revnet_with(&net, opts),
                    Err(revnet_err) if !has_transpose => return Err(revnet_err),
                    Err(_) => {}
                }
                if entry_splits_two_streams(&model) {
                    match silicon_transformer_parse::parse_rev_transformer_block(&model) {
                        Ok(net) => return emit_rev_transformer_with(&net, opts),
                        Err(blk_err) => {
                            if rev_transformer::parse(&model).is_ok() {
                                return refuse(
                                    "full RevTransformer includes normalization and softmax; select a projection or FFN via SiliconTarget::Transformer".into(),
                                );
                            }
                            return Err(blk_err);
                        }
                    }
                }
                let attn = silicon_attn_parse::parse_rev_attention(&model)?;
                return emit_rev_attention_with(&attn, opts);
            }
            if has_transpose {
                let attn = silicon_attn_parse::parse_rev_attention(&model)?;
                return emit_rev_attention_with(&attn, opts);
            }
            let layers = crate::linear::parse(&model)?;
            emit_linear_with(&layers, opts)
        }
    }
}
