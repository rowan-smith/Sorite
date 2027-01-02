//! The crate or namespace that a symbol's name begins with.

/// For names without one: C and assembly, and C++ outside of a namespace.
pub const NO_GROUP: &str = "(no crate or namespace)";

/// What a compiler numbers by itself: texts and tables in the code.
pub(super) const CONSTANTS: &str = "(constants without a name)";
/// The one name of all of them. Their numbers differ from build to build.
pub(super) const CONSTANT: &str = "constant without a name";

/// Whether the compiler made up this name.
pub(super) fn is_constant(raw: &str) -> bool {
    if raw.starts_with(".L__unnamed_") {
        return true;
    }
    let rest = raw.strip_prefix("anon.").or(raw.strip_prefix("alloc_"));
    let Some(rest) = rest.and_then(|r| r.as_bytes().split_at_checked(32)) else {
        return false;
    };
    rest.0.iter().all(u8::is_ascii_hexdigit) && matches!(rest.1.first(), None | Some(b'.'))
}

/// The group of a symbol by its `raw` name and its demangled `name`.
pub(super) fn of(raw: &str, name: &str) -> String {
    if raw == name {
        return NO_GROUP.to_owned();
    }
    let rust = rustc_demangle::try_demangle(raw).is_ok();
    let found = if rust {
        crate_of(name)
    } else {
        namespace(name)
    };
    found.unwrap_or(NO_GROUP).to_owned()
}

/// The crate in `core::fmt::write` or `<alloc::vec::Vec<T> as Drop>::drop`.
/// An implementation for a type of the language itself is its trait's.
fn crate_of(name: &str) -> Option<&str> {
    let Some(inner) = name.strip_prefix('<') else {
        return first(name);
    };
    let end = closing(inner)?;
    let inner = &inner[..end];
    let (of, as_trait) = match split_as(inner) {
        Some((of, t)) => (of, Some(t)),
        None => (inner, None),
    };
    let of = of.trim_start_matches(['&', '*', '[', '(', ' ']);
    let of = ["mut ", "const ", "dyn "]
        .iter()
        .fold(of, |o, word| o.strip_prefix(word).unwrap_or(o));
    if of.starts_with('<') {
        return crate_of(of);
    }
    match first(of) {
        Some(found) if of[found.len()..].starts_with("::") => Some(found),
        // `u8`, `str`, a tuple, a function.
        _ => as_trait.and_then(first).or(Some("core")),
    }
}

/// The first word of a path.
fn first(path: &str) -> Option<&str> {
    let end = path
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(path.len());
    (end > 0).then(|| &path[..end])
}

/// Where the `>` is that ends `text`, which began after its `<`.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0;
    let mut before = ' ';
    for (i, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' if before == '-' => {}
            '>' if depth == 0 => return Some(i),
            '>' => depth -= 1,
            _ => {}
        }
        before = c;
    }
    None
}

/// `X as Trait` outside of brackets.
fn split_as(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ' ' if depth <= 0 && text[i..].starts_with(" as ") => {
                return Some((&text[..i], &text[i + 4..]));
            }
            _ => {}
        }
    }
    None
}

/// What a compiler writes before the name it is about.
const ABOUT: &[&str] = &[
    "vtable for ",
    "typeinfo for ",
    "typeinfo name for ",
    "VTT for ",
    "guard variable for ",
    "reference temporary for ",
    "construction vtable for ",
    "non-virtual thunk to ",
    "virtual thunk to ",
    "covariant return thunk to ",
    "TLS init function for ",
    "TLS wrapper function for ",
];
const ANONYMOUS: &str = "(anonymous namespace)";

/// The outer namespace (or class) in `void std::sort<int*>(int*, int*)`.
fn namespace(name: &str) -> Option<&str> {
    let name = ABOUT
        .iter()
        .find_map(|about| name.strip_prefix(about))
        .unwrap_or(name);
    // Where the words before the arguments begin; the last has the name.
    let (mut start, mut depth, mut i) = (0, 0, 0);
    while i < name.len() {
        let rest = &name[i..];
        if depth == 0 && rest.starts_with(ANONYMOUS) {
            i += ANONYMOUS.len();
            continue;
        }
        if depth == 0 && rest.starts_with("operator") {
            break;
        }
        let c = rest.chars().next()?;
        match c {
            '(' if depth == 0 => break,
            '<' | '(' | '{' | '[' => depth += 1,
            '>' | ')' | '}' | ']' => depth -= 1,
            ' ' if depth == 0 => start = i + 1,
            _ => {}
        }
        i += c.len_utf8();
    }
    let name = name[start..].trim_start_matches(['&', '*']);
    if let Some(rest) = name.strip_prefix(ANONYMOUS) {
        return rest.starts_with("::").then_some(ANONYMOUS);
    }
    let found = first(name)?;
    let mut rest = &name[found.len()..];
    if let Some(inner) = rest.strip_prefix('<') {
        rest = &inner[closing(inner)? + 1..];
    }
    rest.starts_with("::").then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rust_name_says_its_crate() {
        for (name, of) in [
            ("core::fmt::write", "core"),
            ("main", "main"),
            (
                "<alloc::vec::Vec<T> as core::ops::drop::Drop>::drop",
                "alloc",
            ),
            ("<sorite::App>::run", "sorite"),
            ("<&mut dyn egui::Widget as core::fmt::Debug>::fmt", "egui"),
            ("<[u8] as core::fmt::Debug>::fmt", "core"),
            ("<(A, B) as serde::ser::Serialize>::serialize", "serde"),
            ("<fn(u8) -> u8 as tower::Service<X>>::call", "tower"),
            ("<<a_b::X as c::Y>::Z as d::W>::go", "a_b"),
            ("<str>::len", "core"),
            ("std::rt::lang_start::<()>::{closure#0}", "std"),
        ] {
            assert_eq!(crate_of(name), Some(of), "{name}");
        }
    }

    #[test]
    fn numbered_constants_are_told_from_names() {
        for (raw, is) in [
            ("anon.0123456789abcdef0123456789abcdef.12.llvm.345", true),
            ("alloc_0123456789abcdef0123456789abcdef", true),
            (".L__unnamed_7", true),
            ("alloc_table", false),
            ("anon.short.1", false),
            ("alloc_0123456789abcdef0123456789abcdef_more", false),
            ("anon.é123456789abcdef0123456789abcdef", false),
        ] {
            assert_eq!(is_constant(raw), is, "{raw}");
        }
    }

    #[test]
    fn a_cpp_name_says_its_namespace() {
        for (name, of) in [
            ("shapes::area(shapes::Rect const&)", Some("shapes")),
            ("void std::sort<int*>(int*, int*)", Some("std")),
            ("std::vector<a::B, c::D>::push_back(a::B)", Some("std")),
            ("vtable for shapes::Rect", Some("shapes")),
            ("Widget<a::B>::paint() const", Some("Widget")),
            ("(anonymous namespace)::helper(int)", Some(ANONYMOUS)),
            (
                "std::ostream& std::operator<< <char>(std::ostream&)",
                Some("std"),
            ),
            ("operator new(unsigned long)", None),
            ("area(shapes::Rect const&)", None),
            ("a::B<(c::D)1> e::f<int>()", Some("e")),
        ] {
            assert_eq!(namespace(name), of, "{name}");
        }
    }

    #[test]
    fn odd_names_do_not_end_the_work() {
        for name in [
            "",
            "<",
            "<>",
            "< as ",
            "<<<<",
            ">",
            "operator",
            "é<é",
            "<é as é",
            "(",
            "::",
        ] {
            let _ = (crate_of(name), namespace(name));
        }
        assert_eq!(of("memcpy", "memcpy"), NO_GROUP);
    }
}
