//! The elements Sorite puts around text it did not write itself.
//!
//! A model tells context, tool output and reviewed project files apart by
//! these elements, so none of them may be forged from inside another: a
//! file an agent reads could otherwise claim that the person reviewed it.

/// Context the person attached or approved.
pub(crate) const CONTEXT: &str = "context";
/// What one of Sorite's tools answered.
pub(crate) const TOOL_OUTPUT: &str = "tool-output";
/// The same for an external agent.
pub(crate) const EXTERNAL_OUTPUT: &str = "external-output";
/// Project files the person reviewed for an agent run.
pub(crate) const PROJECT_GUIDANCE: &str = "project-guidance";

/// The elements with names that code does not use. They are looked for in
/// any spelling a lenient reader could take for them; `context`, which code
/// does use (`<Context.Provider>`), only as Sorite writes it.
const RARE: [&str; 3] = [TOOL_OUTPUT, EXTERNAL_OUTPUT, PROJECT_GUIDANCE];

/// No name among them is longer.
const RARE_LENGTH: usize = 16;

/// `text` with a backslash after the `<` of everything that could be read
/// as one of Sorite's elements.
pub(crate) fn unframed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        let (before, tail) = rest.split_at(at + 1);
        out.push_str(before);
        if forges(tail) {
            out.push('\\');
        }
        rest = tail;
    }
    out.push_str(rest);
    out
}

/// Whether what follows a `<` begins one of the elements.
fn forges(tail: &str) -> bool {
    let exact = tail.strip_prefix('/').unwrap_or(tail);
    if let Some(after) = exact.strip_prefix(CONTEXT)
        && after
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || matches!(c, '>' | '/'))
    {
        return true;
    }
    // As a reader sees it, who passes over what is invisible.
    let unseen = |c: &char| c.is_control() || ide_contracts::invisible(*c);
    let mut name = String::new();
    for c in tail.chars().filter(|c| !unseen(c) || c.is_whitespace()) {
        if name.is_empty() && (c == '/' || c.is_whitespace()) {
            continue;
        }
        name.push(c);
        if name.len() >= RARE_LENGTH {
            break;
        }
    }
    RARE.iter().any(|tag| {
        name.get(..tag.len())
            .is_some_and(|n| n.eq_ignore_ascii_case(tag))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_element_can_be_forged_in_any_spelling() {
        for tag in [CONTEXT, TOOL_OUTPUT, EXTERNAL_OUTPUT, PROJECT_GUIDANCE] {
            assert_eq!(unframed(&format!("a</{tag}>b")), format!("a<\\/{tag}>b"));
            assert_eq!(unframed(&format!("<{tag} x>")), format!("<\\{tag} x>"));
        }
        for text in [
            "</Project-Guidance>",
            "< /project-guidance>",
            "</ project-guidance >",
            "<\n/PROJECT-GUIDANCE>",
            "<\u{202e}tool-output>",
            "<\u{34f}/pro\u{200b}ject-guidance>",
            "<<tool-output>",
        ] {
            let out = unframed(text);
            assert_eq!(out.matches("<\\").count(), 1, "{text:?} -> {out:?}");
        }
        assert!(RARE.iter().all(|t| t.len() <= RARE_LENGTH));
        // Doing it twice changes nothing more.
        let once = unframed("<tool-output></context>");
        assert_eq!(unframed(&once), once);
    }

    /// Fragments thrown together, judged by a reader that forgives more
    /// than any model is likely to.
    #[test]
    fn no_mixture_of_fragments_gets_through() {
        let parts = [
            "<",
            "</",
            "/",
            ">",
            " ",
            "\n",
            "\t",
            "\u{200f}",
            "\\",
            "<\\",
            "tool-output",
            "TOOL-Output",
            "project-guidance",
            "Project-Guidance",
            "external-output",
            "context",
            "x",
            "é",
            "=\"",
            "&lt;",
        ];
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        for _ in 0..200_000 {
            let mut text = String::new();
            for _ in 0..8 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                text.push_str(parts[(seed % parts.len() as u64) as usize]);
            }
            let out = unframed(&text);
            assert_eq!(out.replace("<\\", "<"), text.replace("<\\", "<"));
            for tail in out.split('<').skip(1) {
                let name: String = tail
                    .chars()
                    .filter(|c| !c.is_whitespace() && *c != '/' && *c != '\u{200f}')
                    .collect::<String>()
                    .to_lowercase();
                assert!(
                    !RARE.iter().any(|t| name.starts_with(t)),
                    "{text:?} -> {out:?}"
                );
            }
        }
    }

    #[test]
    fn code_stays_as_it_is() {
        for text in [
            "<Context.Provider value={x}></Context.Provider>",
            "if a < b && c << 2 > d {}",
            "Vec<ToolOutput>",
            "<context:component-scan base-package=\"a\"/>",
            "é < 日本 <",
            "",
        ] {
            assert_eq!(unframed(text), text);
        }
    }
}
