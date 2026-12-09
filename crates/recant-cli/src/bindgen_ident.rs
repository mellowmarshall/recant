use super::{cpp_layout, go_layout, js, js_layout, python_layout};
use recant_syntax::host_layout::{Field, Kind, Layout};

pub(super) fn rename_state_record(layout: &mut Layout) {
    if !layout.records.iter().any(|r| r.name == "State") {
        return;
    }
    let mut suffix = 1;
    while layout
        .records
        .iter()
        .any(|r| r.name == format!("State_{suffix}"))
    {
        suffix += 1;
    }
    let to = format!("State_{suffix}");
    let rename = |f: &mut Field| {
        if let Kind::Record(t) | Kind::RecordArray(_, t) = &mut f.kind
            && t == "State"
        {
            t.clone_from(&to);
        }
    };
    for r in &mut layout.records {
        if r.name == "State" {
            r.name.clone_from(&to);
        }
        r.fields.iter_mut().for_each(rename);
    }
    layout.globals.iter_mut().for_each(rename);
}

pub(super) fn is_c_std_macro(name: &str) -> bool {
    const EXACT: &str = "NULL offsetof SIZE_MAX PTRDIFF_MIN PTRDIFF_MAX SIG_ATOMIC_MIN SIG_ATOMIC_MAX WCHAR_MIN WCHAR_MAX WINT_MIN WINT_MAX INTPTR_MIN INTPTR_MAX UINTPTR_MAX INTMAX_MIN INTMAX_MAX UINTMAX_MAX INTMAX_C UINTMAX_C";
    if EXACT.split_whitespace().any(|s| s == name) {
        return true;
    }
    let Some(rest) = name
        .strip_prefix("UINT")
        .or_else(|| name.strip_prefix("INT"))
    else {
        return false;
    };
    let rest = rest
        .strip_prefix("_LEAST")
        .or_else(|| rest.strip_prefix("_FAST"))
        .unwrap_or(rest);
    let Some((digits, suffix)) = rest.split_once('_') else {
        return false;
    };
    !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && matches!(suffix, "MIN" | "MAX" | "C")
}

fn identifier(name: &str) -> Result<(), String> {
    const RESERVED: &str = "auto break case char const continue default do double else enum extern float for goto if inline int long register restrict return short signed sizeof static struct switch typedef union unsigned void volatile while alignas alignof bool complex imaginary noreturn static_assert thread_local as async await become box crate dyn false final fn gen impl in let loop macro match mod move mut override priv pub ref self Self super trait true try type typeof unsafe unsized use virtual where yield abstract RecantStop";
    if !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        || name.starts_with("recant_")
        || is_c_std_macro(name)
        || RESERVED.split_whitespace().any(|s| s == name)
    {
        Err(format!("unsupported host identifier `{name}`"))
    } else {
        Ok(())
    }
}

pub(super) fn host_identifier(name: &str, lang: &str) -> Result<(), String> {
    if matches!(lang, "python" | "py") {
        python_layout::identifier(name)
    } else if matches!(lang, "cpp" | "c++") {
        cpp_layout::identifier(name)
    } else if lang == "go" {
        go_layout::identifier(name)
    } else if js::language(lang) {
        js_layout::identifier(name)
    } else {
        identifier(name)
    }
}
