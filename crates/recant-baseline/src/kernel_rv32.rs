//! RV32IM instruction verification for [`crate::kernel`].

use crate::elf::FuncSym;
use crate::kernel_sym::is_panic_callee;

/// Check that `code` (in `image`) neither calls nor leaves its bytes except
/// by its return or a diverging cold `core::panicking` call.
pub(crate) fn straight_in(image: &[u8], code: &FuncSym, funcs: &[FuncSym]) -> Result<(), String> {
    if !code.addr.is_multiple_of(4) || !code.size.is_multiple_of(4) {
        return Err(format!(
            "`{}` is not 4-byte aligned (addr {:#x}, size {:#x})",
            code.name, code.addr, code.size
        ));
    }
    let lo = code.addr;
    let hi = code
        .addr
        .checked_add(code.size)
        .ok_or("the function's code overflows the address space")?;
    let bytes = image
        .get(lo as usize..hi as usize)
        .ok_or("the function's code is outside the image")?;
    let named = |t: u32| {
        funcs
            .iter()
            .find(|f| f.addr == t)
            .map_or(format!("{t:#x}"), |f| f.name.clone())
    };
    let mut upper: Option<(u32, u32)> = None;
    for (k, w) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let w = u32::from_le_bytes(*w);
        let pc = lo + 4 * k as u32;
        let (op, rd, rs1) = (w & 0x7f, (w >> 7) & 0x1f, (w >> 15) & 0x1f);
        let via = upper.take().filter(|(r, _)| *r == rs1);
        if op == 0x17 && rd != 0 {
            upper = Some((rd, pc.wrapping_add(w & 0xffff_f000)));
        }
        let out = |off: i32| {
            let t = pc.wrapping_add(off as u32);
            (!(lo..hi).contains(&t)).then_some(t)
        };
        let why = match op {
            0x6f if rd != 0 => {
                let sym = named(pc.wrapping_add(jal(w) as u32));
                (!is_panic_callee(&sym)).then(|| format!("calls `{sym}`"))
            }
            0x6f => out(jal(w)).and_then(|t| {
                let sym = named(t);
                (!is_panic_callee(&sym)).then(|| format!("jumps out of its code to {t:#x}"))
            }),
            0x67 if rd != 0 => match via {
                Some((_, v)) => {
                    let sym = named(v.wrapping_add((w as i32 >> 20) as u32));
                    (!is_panic_callee(&sym)).then(|| format!("calls `{sym}`"))
                }
                None => Some("calls through a register".to_string()),
            },
            0x67 if via.is_some() => via
                .map(|(_, v)| v.wrapping_add((w as i32 >> 20) as u32))
                .filter(|t| !(lo..hi).contains(t))
                .and_then(|t| {
                    let sym = named(t);
                    (!is_panic_callee(&sym)).then(|| format!("jumps out of its code to `{sym}`"))
                }),
            0x67 if rs1 != 1 || (w as i32 >> 20) != 0 => Some("jumps indirectly".to_string()),
            0x63 => out(branch(w)).map(|t| format!("branches out of its code to {t:#x}")),
            0x73 => Some("runs a system instruction (`ecall`, `ebreak`, a CSR access)".to_string()),
            _ => None,
        };
        if let Some(why) = why {
            return Err(format!("`{}` {why} (at {pc:#x})", code.name));
        }
    }
    Ok(())
}

/// A `jal`'s offset.
fn jal(w: u32) -> i32 {
    let imm = ((w >> 31) & 1) << 20
        | ((w >> 12) & 0xff) << 12
        | ((w >> 20) & 1) << 11
        | ((w >> 21) & 0x3ff) << 1;
    ((imm << 11) as i32) >> 11
}

/// A conditional branch's offset.
fn branch(w: u32) -> i32 {
    let imm = ((w >> 31) & 1) << 12
        | ((w >> 7) & 1) << 11
        | ((w >> 25) & 0x3f) << 5
        | ((w >> 8) & 0xf) << 1;
    ((imm << 19) as i32) >> 19
}
