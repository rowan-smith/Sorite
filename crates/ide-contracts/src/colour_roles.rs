//! Colour role sequences that extensions own (ADR 0073, ADR 0074).
//!
//! A role sequence is a numbered family of theme colour roles, such as
//! `editor.bracketNesting.1` to `.6`. Themes define the roles (EM-005A);
//! until a theme does, the fallbacks here apply. The table is built in:
//! which extension owns a sequence is decided by the host, never by a
//! manifest, so a colour setting can bind only to roles its own extension
//! owns. User colours for these roles are ADR 0065 appearance overrides
//! (`[appearance.overrides.colours]`); there is no other colour store.
//!
//! `safety.*` roles are never in this table and can never be bound or
//! overridden by an extension setting.

/// Longest role sequence (and longest `colour_sequence` setting).
pub const MAX_SEQUENCE: usize = 12;
/// Shortest `colour_sequence` setting.
pub const MIN_SEQUENCE: usize = 2;

/// A numbered family of colour roles owned by one bundled extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoleSequence {
    /// `editor.bracketNesting`; the roles are `<prefix>.1` to `<prefix>.<len>`.
    pub prefix: &'static str,
    /// The extension whose settings may edit these roles.
    pub owner: &'static str,
    /// Fallback colours for dark themes, one per role.
    pub dark: &'static [&'static str],
    /// Fallback colours for light themes, one per role.
    pub light: &'static [&'static str],
}

impl RoleSequence {
    pub fn len(&self) -> usize {
        self.dark.len()
    }

    pub fn is_empty(&self) -> bool {
        self.dark.is_empty()
    }

    /// `<prefix>.<n>` for n from 1.
    pub fn roles(&self) -> impl Iterator<Item = String> + '_ {
        (1..=self.len()).map(|n| format!("{}.{n}", self.prefix))
    }

    /// Fallback colours for a dark or light theme.
    pub fn fallback(&self, dark: bool) -> &'static [&'static str] {
        if dark { self.dark } else { self.light }
    }
}

const NESTING_DARK: &[&str] = &[
    "#ffd700", "#da70d6", "#179fff", "#4ec9b0", "#f78c6c", "#c3e88d",
];
const NESTING_LIGHT: &[&str] = &[
    "#a37f00", "#a626a4", "#0b6bcb", "#098658", "#c4511a", "#4f7a00",
];

/// Every role sequence the host knows.
pub const ROLE_SEQUENCES: &[RoleSequence] = &[
    RoleSequence {
        prefix: "editor.bracketNesting",
        owner: "sorite.rainbow-brackets",
        dark: NESTING_DARK,
        light: NESTING_LIGHT,
    },
    RoleSequence {
        prefix: "editor.indentNesting",
        owner: "sorite.rainbow-indents",
        dark: NESTING_DARK,
        light: NESTING_LIGHT,
    },
];

/// The sequence with this prefix.
pub fn sequence(prefix: &str) -> Option<&'static RoleSequence> {
    ROLE_SEQUENCES.iter().find(|s| s.prefix == prefix)
}

/// The sequence and 1-based position of one role (`editor.bracketNesting.3`).
pub fn role(name: &str) -> Option<(&'static RoleSequence, usize)> {
    let (prefix, n) = name.rsplit_once('.')?;
    let n: usize = n.parse().ok()?;
    let sequence = sequence(prefix)?;
    (n >= 1 && n <= sequence.len() && n.to_string().len() == name.len() - prefix.len() - 1)
        .then_some((sequence, n))
}

/// Whether `name` is a role the host lets a user override.
pub fn is_overridable(name: &str) -> bool {
    !name.starts_with("safety.") && role(name).is_some()
}

/// The workbench colours a contributed colour theme may set (manifest
/// format 6, ADR 0065). Every other colour of the window comes from the
/// built-in theme of the same kind. There are no `safety.*` roles here:
/// what draws trust, permissions and approvals always uses the built-in
/// colours.
pub const WORKBENCH_ROLES: &[&str] = &[
    "panel",
    "toolbar",
    "rail",
    "status",
    "border",
    "text",
    "text_muted",
    "text_strong",
    "accent",
    "on_accent",
    "selection",
    "success",
    "warning",
    "error",
    "hover",
    "pressed",
    "focus_ring",
    "disabled",
    "badge",
    "input",
    "tone_green",
    "tone_blue",
    "tone_yellow",
    "tone_orange",
    "tone_purple",
    "tone_red",
    "tone_teal",
];

/// The role with this name, if a theme may set it.
pub fn workbench_role(name: &str) -> Option<&'static str> {
    WORKBENCH_ROLES.iter().copied().find(|r| *r == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequences_are_well_formed() {
        for s in ROLE_SEQUENCES {
            assert!(s.len() >= MIN_SEQUENCE && s.len() <= MAX_SEQUENCE);
            assert_eq!(s.dark.len(), s.light.len());
            assert!(!s.prefix.starts_with("safety."));
            assert_eq!(s.roles().count(), s.len());
        }
        assert_eq!(sequence("editor.bracketNesting").unwrap().len(), 6);
        assert_eq!(role("editor.indentNesting.6").unwrap().1, 6);
        assert!(role("editor.indentNesting.7").is_none());
        assert!(role("editor.indentNesting.0").is_none());
        assert!(role("editor.indentNesting.01").is_none());
        assert!(role("editor.indentNesting").is_none());
        assert!(!is_overridable("safety.trust"));
        assert!(is_overridable("editor.bracketNesting.1"));
    }
}
