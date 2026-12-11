//! Symbol names for people: Rust (legacy and v0) and Itanium C++
//! mangling are demangled; anything else is shown as written.

/// Longest name demangled (hostile names are left as they are).
const MAX_MANGLED: usize = 4096;

pub fn demangle(raw: &str) -> String {
    if raw.len() > MAX_MANGLED {
        return raw.to_owned();
    }
    if let Ok(name) = rustc_demangle::try_demangle(raw) {
        // Without the hash suffix.
        return format!("{name:#}");
    }
    // Mach-O adds a leading underscore to every C-level name.
    let itanium = raw
        .strip_prefix('_')
        .filter(|r| r.starts_with("_Z"))
        .unwrap_or(raw);
    if itanium.starts_with("_Z")
        && let Ok(symbol) = cpp_demangle::Symbol::new(itanium.as_bytes())
        && let Ok(name) = symbol.demangle()
    {
        return name;
    }
    raw.to_owned()
}

#[cfg(test)]
mod tests {
    use super::demangle;

    #[test]
    fn rust_and_cpp_names_are_demangled() {
        assert_eq!(
            demangle("_ZN4core3fmt5write17h0123456789abcdefE"),
            "core::fmt::write"
        );
        assert_eq!(
            demangle("_ZN6shapes4areaERKNS_4RectE"),
            "shapes::area(shapes::Rect const&)"
        );
        assert_eq!(demangle("__ZN6shapes8classifyEi"), "shapes::classify(int)");
        assert_eq!(demangle("main"), "main");
        assert_eq!(demangle("_Zgarbage"), "_Zgarbage");
    }
}
