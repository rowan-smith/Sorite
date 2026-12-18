//! Symbol names for people: Rust (legacy and v0), Itanium C++ and MSVC
//! C++ mangling are demangled; anything else, and any name that does not
//! demangle, is shown as written.

/// Longest name demangled (hostile names are left as they are).
const MAX_MANGLED: usize = 4096;

/// msvc-demangler recurses once per nested pointer, template or function
/// type, without a limit of its own: about 200 levels overflow a 2 MiB
/// stack in a debug build. A name with more than this many of the bytes
/// that can open a level (`P Q R S ? $ Y`, also counted in plain
/// identifiers, so this over-counts) is shown as written.
const MSVC_MAX_NESTING: usize = 64;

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
    // MSVC decorated names start with `?`. Shown like the Itanium ones:
    // no calling convention, return type or `struct`/`class` keywords.
    if raw.starts_with('?')
        && raw.bytes().filter(|b| b"PQRS?$Y".contains(b)).count() <= MSVC_MAX_NESTING
        && let Ok(name) = msvc_demangler::demangle(raw, msvc_flags())
    {
        return name;
    }
    raw.to_owned()
}

fn msvc_flags() -> msvc_demangler::DemangleFlags {
    use msvc_demangler::DemangleFlags as F;
    F::COMPLETE
        | F::NO_FUNCTION_RETURNS
        | F::NO_MS_KEYWORDS
        | F::NO_CLASS_TYPE
        | F::NO_ACCESS_SPECIFIERS
        | F::NO_MEMBER_TYPE
        | F::HUG_TYPE
        | F::SPACE_AFTER_COMMA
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

    #[test]
    fn msvc_names_are_demangled() {
        assert_eq!(
            demangle("?area@shapes@@YAHAEBURect@1@@Z"),
            "shapes::area(shapes::Rect const&)"
        );
        assert_eq!(
            demangle("?classify@shapes@@YAHH@Z"),
            "shapes::classify(int)"
        );
        assert_eq!(
            demangle("?sum@shapes@@YAJPEBHH@Z"),
            "shapes::sum(int const*, int)"
        );
    }

    #[test]
    fn malformed_and_hostile_msvc_names_stay_as_written() {
        for raw in ["?", "?@", "?x@@YA", "??$"] {
            assert_eq!(demangle(raw), raw, "{raw:?}");
        }
        // Deep nesting: at the limit it demangles on a test thread's
        // stack; past it the name is not parsed (the parser would
        // overflow the stack around 200 levels).
        for unit in ["PEA", "V?$x@", "P6A", "$$A6", "PEAV?$x@"] {
            let opens = unit.bytes().filter(|b| b"PQRS?$Y".contains(b)).count();
            let fits = (super::MSVC_MAX_NESTING - 3) / opens;
            let raw = format!("?f@@YAX{}H@Z", unit.repeat(fits));
            let _ = demangle(&raw);
            let deep = format!("?f@@YAX{}H@Z", unit.repeat(1000));
            assert_eq!(demangle(&deep), deep, "{unit}");
        }
        // Over the length limit: not parsed at all.
        let long = format!("?f@@YAX{}H@Z", "x".repeat(5000));
        assert_eq!(demangle(&long), long);
    }
}
