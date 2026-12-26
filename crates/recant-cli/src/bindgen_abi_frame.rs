#![doc = "Little-endian co-processor wire framing and `no_std` Rust ABI emission for `recant bindgen`."]

use super::Kernel;
use super::abi::{ABI_MAGIC, ABI_VERSION, KernelAbi, Target};
use std::fmt::Write as _;

pub(super) fn emit_c_framing(k: &Kernel, abi: &KernelAbi) -> String {
    let p = &k.prefix;
    let state = k.state();
    let mut out = format!(
        "static inline void {p}_recant_put_le32(uint8_t *dst, size_t off, uint32_t v) {{\n\
         dst[off] = (uint8_t)(v & 0xffu);\n\
         dst[off + 1] = (uint8_t)((v >> 8) & 0xffu);\n\
         dst[off + 2] = (uint8_t)((v >> 16) & 0xffu);\n\
         dst[off + 3] = (uint8_t)((v >> 24) & 0xffu);\n\
         }}\n\
         static inline uint32_t {p}_recant_get_le32(const uint8_t *src, size_t off) {{\n\
         return (uint32_t)src[off] | ((uint32_t)src[off + 1] << 8) | ((uint32_t)src[off + 2] << 16) | ((uint32_t)src[off + 3] << 24);\n\
         }}\n"
    );
    let _ = writeln!(
        out,
        "static inline int {p}_pack_le(const {state} *s, uint8_t *buf, size_t len) {{"
    );
    let _ = writeln!(
        out,
        "if (s == NULL || buf == NULL || len < (size_t){p}_ABI_FRAME_BYTES) return 6;"
    );
    if k.words.is_empty() {
        out.push_str("if (s->recant_flags[0] > 2) return 6;\n");
    } else {
        for i in 0..k.words.len() {
            let _ = writeln!(out, "if (s->recant_flags[{i}] > 2) return 6;");
        }
    }
    let _ = writeln!(
        out,
        "{p}_recant_put_le32(buf, 0, (uint32_t){p}_ABI_MAGIC);\n\
         {p}_recant_put_le32(buf, 4, (uint32_t){p}_ABI_VERSION);\n\
         {p}_recant_put_le32(buf, 8, (uint32_t){p}_ABI_WORD_COUNT);\n\
         {p}_recant_put_le32(buf, 12, (uint32_t){p}_ABI_MEMORY_WORDS);"
    );
    for (i, cell) in k.words.iter().enumerate() {
        let off = 16 + i * 4;
        let _ = writeln!(out, "{p}_recant_put_le32(buf, {off}, {});", cell.load_c());
    }
    let flags_base = 16 + abi.word_count * 4;
    for i in 0..k.words.len() {
        let off = flags_base + i * 4;
        let _ = writeln!(
            out,
            "{p}_recant_put_le32(buf, {off}, s->recant_flags[{i}]);"
        );
    }
    let mem_base = flags_base + abi.word_count * 4;
    for (i, cell) in k.memory.iter().enumerate() {
        let off = mem_base + i * 4;
        let _ = writeln!(out, "{p}_recant_put_le32(buf, {off}, {});", cell.load_c());
    }
    out.push_str("return 0;\n}\n");

    let _ = writeln!(
        out,
        "static inline int {p}_unpack_le({state} *s, const uint8_t *buf, size_t len) {{"
    );
    let _ = writeln!(
        out,
        "if (s == NULL || buf == NULL || len < (size_t){p}_ABI_FRAME_BYTES) return 6;\n\
         if ({p}_recant_get_le32(buf, 0) != (uint32_t){p}_ABI_MAGIC) return 6;\n\
         if ({p}_recant_get_le32(buf, 4) != (uint32_t){p}_ABI_VERSION) return 6;\n\
         if ({p}_recant_get_le32(buf, 8) != (uint32_t){p}_ABI_WORD_COUNT) return 6;\n\
         if ({p}_recant_get_le32(buf, 12) != (uint32_t){p}_ABI_MEMORY_WORDS) return 6;"
    );
    let _ = writeln!(
        out,
        "uint32_t w[{}] = {{0}}, g[{}] = {{0}}, m[{}] = {{0}};\n(void)w; (void)g; (void)m;",
        k.words.len().max(1),
        k.words.len().max(1),
        k.memory.len().max(1)
    );
    for i in 0..k.words.len() {
        let off = 16 + i * 4;
        let fl_off = flags_base + i * 4;
        let _ = writeln!(
            out,
            "w[{i}] = {p}_recant_get_le32(buf, {off}); g[{i}] = {p}_recant_get_le32(buf, {fl_off}); if (g[{i}] > 2) return 6;"
        );
    }
    for i in 0..k.memory.len() {
        let off = mem_base + i * 4;
        let _ = writeln!(out, "m[{i}] = {p}_recant_get_le32(buf, {off});");
    }
    if k.words.is_empty() {
        out.push_str("s->recant_flags[0] = 0;\n");
    } else {
        for (i, cell) in k.words.iter().enumerate() {
            out += &cell.store_c("w", i);
            let _ = writeln!(out, "s->recant_flags[{i}] = g[{i}];");
        }
    }
    for (i, cell) in k.memory.iter().enumerate() {
        out += &cell.store_c("m", i);
    }
    out.push_str("return 0;\n}\n");
    out
}

pub(super) fn emit_rust_abi(k: &Kernel, abi: &KernelAbi, target: Target) -> String {
    let p = &k.prefix;
    let state = k.state();
    let mut out = format!(
        "#[allow(dead_code)]\npub const ABI_VERSION: u32 = {ABI_VERSION};\n\
         #[allow(dead_code)]\npub const ABI_MAGIC: u32 = 0x{ABI_MAGIC:08X};\n\
         #[allow(dead_code)]\npub const ABI_TARGET: &str = \"{}\";\n\
         #[allow(dead_code)]\npub const ABI_STATE_SIZE: usize = {};\n\
         #[allow(dead_code)]\npub const ABI_STATE_ALIGN: usize = {};\n\
         #[allow(dead_code)]\npub const ABI_WORD_COUNT: usize = {};\n\
         #[allow(dead_code)]\npub const ABI_MEMORY_WORDS: usize = {};\n\
         #[allow(dead_code)]\npub const ABI_FRAME_BYTES: usize = {};\n",
        target.name(),
        abi.state.size,
        abi.state.align,
        abi.word_count,
        abi.memory_words,
        abi.frame_bytes,
    );
    out.push_str(
        "const _: () = {\n\
         assert!(cfg!(target_endian = \"little\"));\n\
         assert!(core::mem::size_of::<u32>() == 4);\n\
         assert!(core::mem::size_of::<u64>() == 8);\n\
         assert!(core::mem::size_of::<i64>() == 8);\n\
         #[cfg(any(target_arch = \"aarch64\", target_arch = \"x86_64\", target_arch = \"arm\"))]\n\
         {\n",
    );
    for st in abi.records.iter().chain(std::iter::once(&abi.state)) {
        let ty = &st.name;
        let _ = writeln!(out, "assert!(core::mem::size_of::<{ty}>() == {});", st.size);
        let _ = writeln!(
            out,
            "assert!(core::mem::align_of::<{ty}>() == {});",
            st.align
        );
        for field in &st.fields {
            let _ = writeln!(
                out,
                "assert!(core::mem::offset_of!({ty}, {}) == {});",
                field.name, field.offset
            );
        }
    }
    out.push_str("}\n};\n");

    let _ = writeln!(
        out,
        "#[doc = \"Encode the kernel state into a portable little-endian co-processor frame.\"]\n\
         #[allow(dead_code, non_snake_case, unused_variables, unused_mut)]\n\
         pub fn {p}_pack_le(s: &{state}, buf: &mut [u8]) -> Result<usize, RecantStop> {{\n\
         if buf.len() < ABI_FRAME_BYTES {{ return Err(RecantStop::SCheck); }}\n\
         if s.recant_flags.iter().any(|f| *f > 2) {{ return Err(RecantStop::SCheck); }}\n\
         let put = |dst: &mut [u8], off: usize, v: u32| dst[off..off + 4].copy_from_slice(&v.to_le_bytes());\n\
         put(buf, 0, ABI_MAGIC);\n\
         put(buf, 4, ABI_VERSION);\n\
         put(buf, 8, ABI_WORD_COUNT as u32);\n\
         put(buf, 12, ABI_MEMORY_WORDS as u32);"
    );
    for (i, cell) in k.words.iter().enumerate() {
        let off = 16 + i * 4;
        let _ = writeln!(out, "put(buf, {off}, {});", cell.load_rust());
    }
    let flags_base = 16 + abi.word_count * 4;
    for i in 0..k.words.len() {
        let off = flags_base + i * 4;
        let _ = writeln!(out, "put(buf, {off}, s.recant_flags[{i}]);");
    }
    let mem_base = flags_base + abi.word_count * 4;
    for (i, cell) in k.memory.iter().enumerate() {
        let off = mem_base + i * 4;
        let _ = writeln!(out, "put(buf, {off}, {});", cell.load_rust());
    }
    out.push_str("Ok(ABI_FRAME_BYTES)\n}\n");

    let _ = writeln!(
        out,
        "#[doc = \"Decode a little-endian co-processor frame into state; errors leave state unchanged.\"]\n\
         #[allow(dead_code, non_snake_case, unused_variables, unused_mut, unused_assignments)]\n\
         pub fn {p}_unpack_le(s: &mut {state}, buf: &[u8]) -> Result<(), RecantStop> {{\n\
         if buf.len() < ABI_FRAME_BYTES {{ return Err(RecantStop::SCheck); }}\n\
         let get = |src: &[u8], off: usize| u32::from_le_bytes([src[off], src[off + 1], src[off + 2], src[off + 3]]);\n\
         if get(buf, 0) != ABI_MAGIC || get(buf, 4) != ABI_VERSION || get(buf, 8) != ABI_WORD_COUNT as u32 || get(buf, 12) != ABI_MEMORY_WORDS as u32 {{ return Err(RecantStop::SCheck); }}"
    );
    let _ = writeln!(
        out,
        "let mut w = [0u32; {}];\nlet mut g = [0u32; {}];\nlet mut m = [0u32; {}];",
        k.words.len().max(1),
        k.words.len().max(1),
        k.memory.len().max(1)
    );
    for i in 0..k.words.len() {
        let off = 16 + i * 4;
        let fl_off = flags_base + i * 4;
        let _ = writeln!(
            out,
            "w[{i}] = get(buf, {off}); g[{i}] = get(buf, {fl_off}); if g[{i}] > 2 {{ return Err(RecantStop::SCheck); }}"
        );
    }
    for i in 0..k.memory.len() {
        let off = mem_base + i * 4;
        let _ = writeln!(out, "m[{i}] = get(buf, {off});");
    }
    for (i, cell) in k.words.iter().enumerate() {
        out += &cell.store_rust("w", i);
    }
    for (i, cell) in k.memory.iter().enumerate() {
        out += &cell.store_rust("m", i);
    }
    out.push_str("s.recant_flags = g;\nOk(())\n}\n");
    out
}
