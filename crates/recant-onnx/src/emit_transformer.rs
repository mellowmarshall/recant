//! Reuse the normalization and branch buffers across both streams and all blocks.

use crate::ImportError;
use crate::emit_multi_head::{Writer, layout};
use crate::rev_transformer::{Program, RevTransformer};

pub(crate) fn lower(net: &RevTransformer) -> Result<Program, ImportError> {
    let (writer, layout) = build(net, Writer::new())?;
    let (source, rom) = writer.finish(&layout)?;
    Ok(Program {
        source,
        rom,
        layout,
        net: net.clone(),
    })
}

pub(crate) fn build(
    net: &RevTransformer,
    mut writer: Writer,
) -> Result<(Writer, crate::emit::Layout), ImportError> {
    let workspace = net.validate()?;
    let (s, d) = (net.tokens, net.width);
    let layout = layout(2 * s * d, workspace, s, true, true);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for row in layout.vars[layout.input.clone()].chunks_exact(2 * d) {
        a.extend_from_slice(&row[..d]);
        b.extend_from_slice(&row[d..]);
    }
    let (norm, hidden) = layout.vars[layout.hidden.clone()].split_at(s * d);
    for (i, block) in net.blocks.iter().enumerate() {
        let f = format!("f{i}");
        let g = format!("g{i}");
        writer.normalize(&f, &block.norm1, &b, norm)?;
        writer.attention(&f, &block.attention, norm, &a, hidden, true)?;
        writer.steps.push(format!("uncall {f}_norm"));
        writer.normalize(&g, &block.norm2, &a, norm)?;
        let [up, down] = &block.ffn;
        let h = &hidden[..s * up.n];
        writer.projection(&format!("{g}up"), up, norm, h, false)?;
        writer.projection(&format!("{g}down"), down, h, &b, true)?;
        writer.steps.push(format!("uncall {g}up_proj"));
        writer.steps.push(format!("uncall {g}_norm"));
    }
    Ok((writer, layout))
}
