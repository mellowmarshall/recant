//! Shared procedures for projected heads and reversible stream updates.

use crate::ImportError;
use crate::attention::{AttnProgram, AttnSpec, MultiHeadAttention};
use crate::emit::{Layout, ProcWriter, Rom};
use crate::emit_attention::{
    emit_attn_core, emit_proj, finish_program, push_lut_rom, push_rows, push_scalars,
};
use crate::emit_linear::push_linear_rom;
use crate::linear::LinearLayer;
use crate::requant::{QMAX, QMIN};
use crate::transformer_parked_emit::WeightBank;
use recant_mir::ir::Module;

/// After adding q, the wrapped interval is exactly the first q signed
/// bytes for q positive or the last -q bytes for q negative. These exit
/// tests let the inverse recover the carry without saving a flag.
pub(crate) fn wrap_byte(pw: &mut ProcWriter<'_>, dst: &str) {
    pw.stmt(format_args!(
        "if ({dst} >$ 127) then {dst} -= 256 else skip fi ((q >$ 0) & ({dst} <$ (q - 128)))"
    ));
    pw.stmt(format_args!(
        "if ({dst} <$ -128) then {dst} += 256 else skip fi ((q <$ 0) & ({dst} >$ (127 + q)))"
    ));
}

pub(crate) struct Writer {
    pub rom: Rom,
    pub macs: String,
    pub procs: String,
    pub steps: Vec<String>,
    pub bank: Option<WeightBank>,
}

impl Writer {
    pub fn new() -> Self {
        Self {
            rom: Rom {
                words: vec![],
                stages: vec![],
                tables: vec![],
            },
            macs: String::new(),
            procs: String::new(),
            steps: vec![],
            bank: None,
        }
    }

    pub fn projection(
        &mut self,
        tag: &str,
        l: &LinearLayer,
        src: &[String],
        dst: &[String],
        residual: bool,
    ) -> Result<(), ImportError> {
        let b = push_linear_rom(l, (QMIN, QMAX), self.rom.stages.len(), &mut self.rom)?;
        emit_proj(
            &mut self.macs,
            &mut self.procs,
            tag,
            l,
            b,
            &self.rom,
            src,
            dst,
            residual,
            self.bank.as_mut(),
        );
        self.steps.push(format!("call {tag}_proj"));
        Ok(())
    }

    pub fn attention(
        &mut self,
        tag: &str,
        block: &MultiHeadAttention,
        src: &[String],
        dst: &[String],
        hidden: &[String],
        residual: bool,
    ) -> Result<(), ImportError> {
        let c = &block.attn;
        let d = block.wo.k;
        let n = d * c.seq_len;
        let buffers = hidden.chunks_exact(n).take(4).collect::<Vec<_>>();
        for (j, l) in block.qkv.iter().enumerate() {
            self.projection(&format!("{tag}p{j}"), l, src, buffers[j], false)?;
        }
        let base = push_lut_rom(c, &mut self.rom)?;
        let mut body = String::new();
        let mut run = ProcWriter::start(&mut body, format_args!("{tag}_heads"));
        for head in 0..block.num_heads {
            let name = format!("{tag}h{head}");
            let start = head * c.d_k;
            let view = |buf: &[String]| {
                (0..c.seq_len)
                    .flat_map(|t| {
                        let i = t * d + start;
                        buf[i..i + c.d_k].iter().cloned()
                    })
                    .collect::<Vec<_>>()
            };
            emit_attn_core(
                &mut self.macs,
                &mut self.procs,
                &name,
                c,
                base,
                &view(buffers[0]),
                &view(buffers[1]),
                &view(buffers[2]),
                &view(buffers[3]),
            );
            for i in 0..c.seq_len {
                run.stmt(format_args!("call {name}_score_{i}"));
                run.stmt(format_args!("call {name}_softmax"));
                run.stmt(format_args!("call {name}_val_{i}"));
                run.stmt(format_args!("uncall {name}_softmax"));
                run.stmt(format_args!("uncall {name}_score_{i}"));
            }
        }
        run.finish();
        self.procs.push_str(&body);
        self.steps.push(format!("call {tag}_heads"));
        self.projection(&format!("{tag}o"), &block.wo, buffers[3], dst, residual)?;
        self.steps.push(format!("uncall {tag}_heads"));
        for j in (0..3).rev() {
            self.steps.push(format!("uncall {tag}p{j}_proj"));
        }
        Ok(())
    }

    /// Only scalar temporaries need resident park flags. Tensor buffers
    /// can spill, with a reversible zero assertion on every word.
    pub fn finish(self, layout: &Layout) -> Result<(String, Rom), ImportError> {
        self.compile(layout).map(|(source, rom, _)| (source, rom))
    }

    /// Parked inference tracks every workspace cell with NullZero flags.
    /// The unparked path retains spillable tensor assertions.
    pub fn compile(mut self, layout: &Layout) -> Result<(String, Rom, Module), ImportError> {
        let loader = self
            .bank
            .as_ref()
            .map(|bank| bank.write_loader(&mut self.macs));
        let vars = layout.vars.len();
        let procedures = self.macs.matches("\nprocedure ").count()
            + self.procs.matches("\nprocedure ").count()
            + 2;
        for (what, count, limit) in [
            (
                "ROM and frame words",
                self.rom.words.len() + vars,
                i16::MAX as usize,
            ),
            ("store words", vars, 4096),
            (
                "procedure summary entries",
                vars.saturating_mul(procedures),
                1 << 22,
            ),
        ] {
            if count > limit {
                return Err(ImportError::TooMany { what, limit });
            }
        }
        let hidden = &layout.vars[layout.hidden.clone()];
        let mut parked = Vec::new();
        if self.bank.is_some() {
            parked.extend(hidden.iter().map(String::as_str));
        } else {
            for v in hidden {
                self.steps
                    .push(format!("if ({v} == 0) then skip else skip fi 1"));
            }
        }
        parked.extend(
            layout.vars[layout.scratch.clone()]
                .iter()
                .map(String::as_str),
        );
        let (source, module) = finish_program(
            &layout.vars,
            &self.macs,
            &self.procs,
            &self.steps,
            &parked,
            loader,
        )?;
        Ok((source, self.rom, module))
    }
}

pub(crate) fn layout(
    len: usize,
    workspace: usize,
    seq: usize,
    inplace: bool,
    norm: bool,
) -> Layout {
    let mut vars: Vec<_> = (0..len).map(|i| format!("x{i}")).collect();
    let input = 0..len;
    vars.extend((0..workspace).map(|i| format!("h{i}")));
    push_rows(&mut vars, seq);
    let hidden = len..vars.len();
    let output = if inplace {
        input.clone()
    } else {
        vars.extend((0..len).map(|i| format!("y{i}")));
        hidden.end..vars.len()
    };
    let start = vars.len();
    if seq > 0 {
        push_scalars(&mut vars, true);
    } else {
        vars.extend(["acc", "q", "t"].map(String::from));
    }
    if norm {
        vars.extend(["nsum", "nsq", "nvar", "nroot", "ninv"].map(String::from));
    }
    let scratch = start..vars.len();
    Layout {
        vars,
        input,
        hidden,
        output,
        scratch,
    }
}

pub(crate) fn lower(block: &MultiHeadAttention) -> Result<AttnProgram, ImportError> {
    let (writer, layout) = build(block, Writer::new())?;
    let (source, rom) = writer.finish(&layout)?;
    Ok(AttnProgram {
        source,
        rom,
        layout,
        spec: AttnSpec::MultiHead(Box::new(block.clone())),
    })
}

pub(crate) fn build(
    block: &MultiHeadAttention,
    mut writer: Writer,
) -> Result<(Writer, Layout), ImportError> {
    block.validate()?;
    let s = block.attn.seq_len;
    let len = s * block.wo.k;
    let layout = layout(len, 4 * len, s, false, false);
    writer.attention(
        "m",
        block,
        &layout.vars[layout.input.clone()],
        &layout.vars[layout.output.clone()],
        &layout.vars[layout.hidden.clone()],
        false,
    )?;
    Ok((writer, layout))
}
