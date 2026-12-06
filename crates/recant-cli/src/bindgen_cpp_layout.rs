use super::{Cell, Kernel};
use recant_syntax::host_layout::{Field, Kind, Layout};
use std::collections::BTreeSet;

pub(super) fn guard(prefix: &str) -> String {
    format!("{prefix}_RECANT_BINDINGS_HPP")
}

pub(super) fn validate_guard(layout: &Layout, prefix: &str) -> Result<(), String> {
    let guard = guard(prefix);
    let names = layout.globals.iter().map(|f| &f.name).chain(
        layout
            .records
            .iter()
            .flat_map(|r| std::iter::once(&r.name).chain(r.fields.iter().map(|f| &f.name))),
    );
    if names.into_iter().any(|name| *name == guard) {
        Err(format!(
            "host identifier conflicts with the C++ include guard {guard}"
        ))
    } else {
        Ok(())
    }
}

pub(super) fn identifier(name: &str) -> Result<(), String> {
    const RESERVED: &str = "alignas alignof and and_eq asm atomic_cancel atomic_commit atomic_noexcept auto bitand bitor bool break case catch char char8_t char16_t char32_t class compl concept const consteval constexpr constinit const_cast continue co_await co_return co_yield decltype default delete do double dynamic_cast else enum explicit export extern false float for friend goto if inline int long mutable namespace new noexcept not not_eq nullptr operator or or_eq private protected public reflexpr register reinterpret_cast requires return short signed sizeof static static_assert static_cast struct switch synchronized template this thread_local throw true try typedef typeid typename union unsigned using virtual void volatile wchar_t while xor xor_eq final override import module State Stop detail forward backward ok recant_slots recant_flags recant_empty";
    const STD_MACROS: &str = "EOF BUFSIZ FILENAME_MAX FOPEN_MAX L_tmpnam TMP_MAX SEEK_SET SEEK_CUR SEEK_END stdin stdout stderr EXIT_SUCCESS EXIT_FAILURE RAND_MAX MB_CUR_MAX CHAR_BIT SCHAR_MIN SCHAR_MAX UCHAR_MAX CHAR_MIN CHAR_MAX MB_LEN_MAX SHRT_MIN SHRT_MAX USHRT_MAX INT_MIN INT_MAX UINT_MAX LONG_MIN LONG_MAX ULONG_MAX LLONG_MIN LLONG_MAX ULLONG_MAX HUGE_VAL HUGE_VALF HUGE_VALL INFINITY NAN FP_INFINITE FP_NAN FP_NORMAL FP_SUBNORMAL FP_ZERO MATH_ERRNO MATH_ERREXCEPT errno assert NDEBUG SIG_DFL SIG_ERR SIG_IGN SIGINT SIGILL SIGABRT SIGFPE SIGSEGV SIGTERM CLOCKS_PER_SEC va_start va_arg va_end va_copy";
    if !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        || name.contains("__")
        || name.starts_with("recant_")
        || super::ident::is_c_std_macro(name)
        || STD_MACROS.split_whitespace().any(|s| s == name)
        || RESERVED.split_whitespace().any(|s| s == name)
    {
        Err(format!("unsupported host identifier `{name}`"))
    } else {
        Ok(())
    }
}

fn scalar(ty: &str) -> &'static str {
    match ty {
        "bool" => "bool",
        "i8" => "::std::int8_t",
        "u8" => "::std::uint8_t",
        "i16" => "::std::int16_t",
        "u16" => "::std::uint16_t",
        "i32" => "::std::int32_t",
        "i64" => "::std::int64_t",
        "u64" => "::std::uint64_t",
        _ => "::std::uint32_t",
    }
}

fn declaration(f: &Field, k: &Kernel) -> String {
    let ty = match &f.kind {
        Kind::Word(t) => scalar(t).into(),
        Kind::Array(n, t) => format!("::std::array<{}, {n}>", scalar(t)),
        Kind::MultiArray(dims, t) => dims
            .iter()
            .rev()
            .fold(scalar(t).into(), |ty, n| format!("::std::array<{ty}, {n}>")),
        Kind::Record(t) => format!("::{}::{t}", k.prefix),
        Kind::RecordArray(n, t) => format!("::std::array<::{}::{t}, {n}>", k.prefix),
    };
    format!("{ty} {} = {{}};\n", f.name)
}

fn record(name: &str, fields: &[Field], k: &Kernel, extras: &str) -> String {
    let mut out = format!("struct {name} {{\n");
    for f in fields {
        out += &declaration(f, k);
    }
    if fields.is_empty() && extras.is_empty() {
        out += "::std::uint32_t recant_empty = {};\n";
    }
    out + extras + &format!("bool operator==(const {name}&) const = default;\n}};\n")
}

pub(super) fn records(k: &Kernel) -> String {
    let mut out = String::new();
    let mut emitted = BTreeSet::new();
    for r in &k.layout.records {
        emit_record(&r.name, k, &mut emitted, &mut out);
    }
    let extras = format!(
        "::std::array<::std::uint32_t, {}> recant_slots = {{}};\n::std::array<::std::uint32_t, {}> recant_flags = {{}};\n",
        k.slots.max(1),
        k.words.len().max(1)
    );
    out + &record("State", &k.layout.globals, k, &extras)
}

fn emit_record(name: &str, k: &Kernel, emitted: &mut BTreeSet<String>, out: &mut String) {
    if !emitted.insert(name.to_owned()) {
        return;
    }
    let r = k
        .layout
        .records
        .iter()
        .find(|r| r.name == name)
        .expect("host record");
    for field in &r.fields {
        if let Kind::Record(t) | Kind::RecordArray(_, t) = &field.kind {
            emit_record(t, k, emitted, out);
        }
    }
    *out += &record(&r.name, &r.fields, k, "");
}

pub(super) fn load(cell: &Cell) -> String {
    match cell {
        Cell::Zero => "0u".into(),
        Cell::Word(p) | Cell::Low(p) => format!("static_cast<::std::uint32_t>(state.{p})"),
        Cell::High { path, .. } => format!(
            "static_cast<::std::uint32_t>(static_cast<::std::uint64_t>(state.{path}) >> 32)"
        ),
    }
}

pub(super) fn store(cell: &Cell, bank: &str, i: usize) -> String {
    let (path, value) = match cell {
        Cell::Zero | Cell::Low(_) => return String::new(),
        Cell::Word(p) => (p, format!("{bank}[{i}]")),
        Cell::High { path, .. } => (
            path,
            format!(
                "(static_cast<::std::uint64_t>({bank}[{}]) | (static_cast<::std::uint64_t>({bank}[{i}]) << 32))",
                i - 1
            ),
        ),
    };
    format!("detail::recant_store(state.{path}, {value});\n")
}
