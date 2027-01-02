//! What WAI-ARIA 1.2 defines, with the drafts of 1.3 for braille and
//! descriptions: roles, attributes, what their values can be, and which
//! attributes a role needs. <https://www.w3.org/TR/wai-aria-1.2/>

/// What an attribute can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Values {
    /// `true` or `false`.
    Truth,
    /// `true`, `false` or `undefined`.
    TruthOrNot,
    /// `true`, `false` or `mixed`.
    Three,
    Whole,
    Number,
    /// Any text, or names of elements.
    Text,
    One(&'static [&'static str]),
    Some(&'static [&'static str]),
}

use Values::{Number, One, Some as Several, Text, Three, Truth, TruthOrNot, Whole};

pub const ATTRIBUTES: [(&str, Values); 53] = [
    ("aria-activedescendant", Text),
    ("aria-atomic", Truth),
    (
        "aria-autocomplete",
        One(&["inline", "list", "both", "none"]),
    ),
    ("aria-braillelabel", Text),
    ("aria-brailleroledescription", Text),
    ("aria-busy", Truth),
    ("aria-checked", Three),
    ("aria-colcount", Whole),
    ("aria-colindex", Whole),
    ("aria-colindextext", Text),
    ("aria-colspan", Whole),
    ("aria-controls", Text),
    (
        "aria-current",
        One(&["page", "step", "location", "date", "time", "true", "false"]),
    ),
    ("aria-describedby", Text),
    ("aria-description", Text),
    ("aria-details", Text),
    ("aria-disabled", Truth),
    (
        "aria-dropeffect",
        Several(&["copy", "execute", "link", "move", "none", "popup"]),
    ),
    ("aria-errormessage", Text),
    ("aria-expanded", TruthOrNot),
    ("aria-flowto", Text),
    ("aria-grabbed", TruthOrNot),
    (
        "aria-haspopup",
        One(&["true", "false", "menu", "listbox", "tree", "grid", "dialog"]),
    ),
    ("aria-hidden", TruthOrNot),
    (
        "aria-invalid",
        One(&["grammar", "false", "spelling", "true"]),
    ),
    ("aria-keyshortcuts", Text),
    ("aria-label", Text),
    ("aria-labelledby", Text),
    ("aria-level", Whole),
    ("aria-live", One(&["assertive", "off", "polite"])),
    ("aria-modal", Truth),
    ("aria-multiline", Truth),
    ("aria-multiselectable", Truth),
    (
        "aria-orientation",
        One(&["horizontal", "vertical", "undefined"]),
    ),
    ("aria-owns", Text),
    ("aria-placeholder", Text),
    ("aria-posinset", Whole),
    ("aria-pressed", Three),
    ("aria-readonly", Truth),
    (
        "aria-relevant",
        Several(&["additions", "all", "removals", "text"]),
    ),
    ("aria-required", Truth),
    ("aria-roledescription", Text),
    ("aria-rowcount", Whole),
    ("aria-rowindex", Whole),
    ("aria-rowindextext", Text),
    ("aria-rowspan", Whole),
    ("aria-selected", TruthOrNot),
    ("aria-setsize", Whole),
    (
        "aria-sort",
        One(&["ascending", "descending", "none", "other"]),
    ),
    ("aria-valuemax", Number),
    ("aria-valuemin", Number),
    ("aria-valuenow", Number),
    ("aria-valuetext", Text),
];

/// Roles that can be written. Abstract ones, such as `widget`, cannot.
pub const ROLES: [&str; 93] = [
    "alert",
    "alertdialog",
    "application",
    "article",
    "banner",
    "blockquote",
    "button",
    "caption",
    "cell",
    "checkbox",
    "code",
    "columnheader",
    "combobox",
    "comment",
    "complementary",
    "contentinfo",
    "definition",
    "deletion",
    "dialog",
    "directory",
    "document",
    "emphasis",
    "feed",
    "figure",
    "form",
    "generic",
    "grid",
    "gridcell",
    "group",
    "heading",
    "image",
    "img",
    "insertion",
    "link",
    "list",
    "listbox",
    "listitem",
    "log",
    "main",
    "mark",
    "marquee",
    "math",
    "menu",
    "menubar",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "meter",
    "navigation",
    "none",
    "note",
    "option",
    "paragraph",
    "presentation",
    "progressbar",
    "radio",
    "radiogroup",
    "region",
    "row",
    "rowgroup",
    "rowheader",
    "scrollbar",
    "search",
    "searchbox",
    "sectionfooter",
    "sectionheader",
    "separator",
    "slider",
    "spinbutton",
    "status",
    "strong",
    "subscript",
    "suggestion",
    "superscript",
    "switch",
    "tab",
    "table",
    "tablist",
    "tabpanel",
    "term",
    "textbox",
    "time",
    "timer",
    "toolbar",
    "tooltip",
    "tree",
    "treegrid",
    "treeitem",
    "graphics-document",
    "graphics-object",
    "graphics-symbol",
    "text",
    "code",
];

/// Roles for digital books begin with this. All of them are taken.
pub const BOOKS: &str = "doc-";

/// Attributes that a role cannot do without.
pub fn needed(role: &str) -> &'static [&'static str] {
    match role {
        "checkbox" | "switch" | "radio" | "menuitemcheckbox" | "menuitemradio" => &["aria-checked"],
        "combobox" => &["aria-expanded"],
        "heading" => &["aria-level"],
        "meter" | "slider" => &["aria-valuenow"],
        "scrollbar" => &["aria-controls", "aria-valuenow"],
        _ => &[],
    }
}

/// Roles of what somebody can use with the keyboard.
pub const WIDGETS: [&str; 17] = [
    "button",
    "checkbox",
    "combobox",
    "link",
    "listbox",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "radio",
    "scrollbar",
    "searchbox",
    "slider",
    "spinbutton",
    "switch",
    "tab",
    "textbox",
];

/// Roles whose content is only shown, and not told as elements.
pub const ONE_THING: [&str; 14] = [
    "button",
    "checkbox",
    "img",
    "image",
    "menuitemcheckbox",
    "menuitemradio",
    "meter",
    "option",
    "progressbar",
    "radio",
    "scrollbar",
    "slider",
    "switch",
    "tab",
];

pub fn is_role(name: &str) -> bool {
    ROLES.contains(&name) || name.strip_prefix(BOOKS).is_some_and(|n| !n.is_empty())
}

/// Why a value is not one that the attribute can have.
pub fn wrong(values: Values, said: &str) -> Option<String> {
    let said = said.trim();
    let one_of = |all: &[&str]| {
        let named: Vec<String> = all.iter().map(|v| format!("“{v}”")).collect();
        match &named[..] {
            [first @ .., last] if !first.is_empty() => {
                format!("It can be {} or {last}", first.join(", "))
            }
            _ => named.join(""),
        }
    };
    let among = |all: &'static [&'static str]| {
        let found = all.iter().any(|v| v.eq_ignore_ascii_case(said));
        (!found).then(|| one_of(all))
    };
    match values {
        Text => None,
        Truth => among(&["true", "false"]),
        TruthOrNot => match said {
            "undefined" => None,
            _ => among(&["true", "false"]),
        },
        Three => match said {
            "undefined" => None,
            _ => among(&["true", "false", "mixed"]),
        },
        Whole => (said.parse::<i64>().is_err()).then(|| "It has to be a whole number".into()),
        Number => (said.parse::<f64>().is_err()).then(|| "It has to be a number".into()),
        One(all) => among(all),
        Several(all) => {
            let known = |w: &str| all.iter().any(|v| v.eq_ignore_ascii_case(w));
            (!said.split_whitespace().all(known)).then(|| one_of(all))
        }
    }
}

/// The attribute whose name is nearest, for one that is not known.
pub fn nearest(name: &str) -> Option<&'static str> {
    let near = ATTRIBUTES.iter().map(|(a, _)| (distance(name, a), *a));
    near.min().filter(|(d, _)| *d <= 2).map(|(_, a)| a)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let over = row[j + 1];
            row[j + 1] = (over + 1).min(row[j] + 1).min(last + usize::from(x != *y));
            last = over;
        }
    }
    row[b.len()]
}

/// Two letters that ISO 639-1 gives to a language.
pub const LANGUAGES: &str = " aa ab ae af ak am an ar as av ay az ba be bg bh bi bm bn bo br bs ca ce ch co cr cs cu cv cy da de dv dz ee el en eo es et eu fa ff fi fj fo fr fy ga gd gl gn gu gv ha he hi ho hr ht hu hy hz ia id ie ig ii ik in io is it iu iw ja ji jv jw ka kg ki kj kk kl km kn ko kr ks ku kv kw ky la lb lg li ln lo lt lu lv mg mh mi mk ml mn mo mr ms mt my na nb nd ne ng nl nn no nr nv ny oc oj om or os pa pi pl ps pt qu rm rn ro ru rw sa sc sd se sg sh si sk sl sm sn so sq sr ss st su sv sw ta te tg th ti tk tl tn to tr ts tt tw ty ug uk ur uz ve vi vo wa wo xh yi yo za zh zu ";

/// Three letters for a language that has two: only those may be written.
const LONGER: [&str; 36] = [
    "ara", "ces", "chi", "cze", "dan", "deu", "dut", "ell", "eng", "fin", "fra", "fre", "ger",
    "gre", "heb", "hin", "hun", "ind", "ita", "jpn", "kor", "nld", "nor", "pol", "por", "ron",
    "rum", "rus", "slk", "slo", "spa", "swe", "tur", "ukr", "vie", "zho",
];

/// Whether the first part of a language tag can name a language. Three
/// letters are not looked up.
pub fn is_language(tag: &str) -> bool {
    let first = tag
        .trim()
        .split('-')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match first.len() {
        2 => LANGUAGES.contains(&format!(" {first} ")),
        3 => first.bytes().all(|b| b.is_ascii_lowercase()) && !LONGER.contains(&first.as_str()),
        _ => false,
    }
}

/// What a browser fills in by itself.
pub const AUTOFILL: [&str; 53] = [
    "name",
    "honorific-prefix",
    "given-name",
    "additional-name",
    "family-name",
    "honorific-suffix",
    "nickname",
    "username",
    "new-password",
    "current-password",
    "one-time-code",
    "organization-title",
    "organization",
    "street-address",
    "address-line1",
    "address-line2",
    "address-line3",
    "address-level4",
    "address-level3",
    "address-level2",
    "address-level1",
    "country",
    "country-name",
    "postal-code",
    "cc-name",
    "cc-given-name",
    "cc-additional-name",
    "cc-family-name",
    "cc-number",
    "cc-exp",
    "cc-exp-month",
    "cc-exp-year",
    "cc-csc",
    "cc-type",
    "transaction-currency",
    "transaction-amount",
    "language",
    "bday",
    "bday-day",
    "bday-month",
    "bday-year",
    "sex",
    "url",
    "photo",
    "tel",
    "tel-country-code",
    "tel-national",
    "tel-area-code",
    "tel-local",
    "tel-local-prefix",
    "tel-local-suffix",
    "tel-extension",
    "email",
];
/// What can stand before those that reach a person.
pub const REACH: [&str; 5] = ["home", "work", "mobile", "fax", "pager"];
