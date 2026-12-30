#![doc = "Pure-register, bit-width-parameterized silicon macro lowering from ONNX models."]

use std::ops::Range;

use crate::ImportError;
use crate::linear::LinearLayer;
use crate::proto;
use crate::qparams::refuse;
use crate::rev_transformer;
use crate::revnet::{self, RevNet};
use crate::silicon_emit;
use crate::silicon_eval::{eval_program_dir, width_mask};
use crate::silicon_revnet;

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
    #[doc = "Match a two-stream `RevNet` coupling graph first, then a quantized `Linear` chain."]
    #[default]
    Auto,
    #[doc = "Require a quantized `MatMul`/`Gemm`/`QLinearMatMul` chain."]
    Linear,
    #[doc = "Require a reversible two-stream `RevNet` coupling graph."]
    RevNet,
    #[doc = "Extract a named projection or FFN sub-block from a `RevTransformer` graph."]
    Transformer {
        #[doc = "Zero-based Transformer block index."]
        block: usize,
        #[doc = "Selected projection or FFN sub-block."]
        part: TransformerPart,
    },
}

#[doc = "Options controlling ONNX-to-silicon `.rc` lowering."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SiliconOptions {
    #[doc = "Target hardware register bit width (`1..=32`)."]
    pub width: usize,
    #[doc = "ONNX graph target selector."]
    pub target: SiliconTarget,
}

impl SiliconOptions {
    #[doc = "Default auto-detect options for a given register width."]
    pub const fn new(width: usize) -> Self {
        Self {
            width,
            target: SiliconTarget::Auto,
        }
    }
}

#[doc = "Folded weight specialization regime observed in the lowered ONNX macro."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightRegime {
    #[doc = "All folded weights are zero."]
    Zero,
    #[doc = "All nonzero folded weights are unit (`+1` / `-1`): zero shifts, zero multiplies."]
    TernaryW158,
    #[doc = "All nonzero folded weights are signed powers of two (`±2^k`) with at least one shift: zero multiplies."]
    ShiftAddW2,
    #[doc = "At least one folded weight requires general multiplication."]
    General,
}

impl WeightRegime {
    #[doc = "Stable short regime identifier."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::TernaryW158 => "W1.58",
            Self::ShiftAddW2 => "W2_pow2",
            Self::General => "general",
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
    #[doc = "Power-of-two taps lowered to in-place `+= x << k` / `-= x << k` without multiplies."]
    pub shift_taps: usize,
    #[doc = "General non-power-of-two taps lowered to `BinOp::Mul`."]
    pub mul_taps: usize,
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
            WeightRegime::General
        } else if self.shift_taps > 0 {
            WeightRegime::ShiftAddW2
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
    #[doc = "Primary output variable index range in `vars` (equals `input_vars` for in-place `RevNet`)."]
    pub output_vars: Range<usize>,
    #[doc = "Zero-initialized hidden and scratch variable names to pass via `--zero`."]
    pub zero_vars: Vec<String>,
    #[doc = "Target hardware register width (`1..=32`)."]
    pub width: usize,
    #[doc = "Folded-weight specialization statistics."]
    pub stats: SiliconStats,
    #[doc = "Parsed ONNX structure backing this silicon macro."]
    pub kind: SiliconKind,
}

impl SiliconProgram {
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

#[doc = "Emit a verified pure-register silicon `.rc` macro from quantized linear layers."]
pub fn emit_linear(layers: &[LinearLayer], width: usize) -> Result<SiliconProgram, ImportError> {
    silicon_emit::emit_linear(layers, width)
}

#[doc = "Emit a verified pure-register silicon `.rc` macro from a two-stream `RevNet`."]
pub fn emit_revnet(net: &RevNet, width: usize) -> Result<SiliconProgram, ImportError> {
    silicon_revnet::emit_revnet(net, width)
}

#[doc = "Import serialized ONNX protobuf bytes directly into a verified pure-register silicon `.rc` macro."]
pub fn import(bytes: &[u8], opts: SiliconOptions) -> Result<SiliconProgram, ImportError> {
    if opts.width == 0 || opts.width > 32 {
        return refuse(format!(
            "silicon register width {} is out of range 1..=32",
            opts.width
        ));
    }
    let model = proto::model(bytes)?;
    match opts.target {
        SiliconTarget::Linear => {
            let layers = crate::linear::parse(&model)?;
            emit_linear(&layers, opts.width)
        }
        SiliconTarget::RevNet => {
            let net = revnet::parse(&model)?;
            emit_revnet(&net, opts.width)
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
            emit_linear(&layers, opts.width)
        }
        SiliconTarget::Auto => {
            if let Ok(net) = revnet::parse(&model) {
                return emit_revnet(&net, opts.width);
            }
            match crate::linear::parse(&model) {
                Ok(layers) => emit_linear(&layers, opts.width),
                Err(linear_err) => {
                    if rev_transformer::parse(&model).is_ok() {
                        return refuse(
                            "full RevTransformer includes normalization and softmax; select a projection or FFN via SiliconTarget::Transformer".into(),
                        );
                    }
                    Err(linear_err)
                }
            }
        }
    }
}
