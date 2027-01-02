//! Accessibility of what a file writes (P4E-046): rules over its elements
//! ([`Markup`]), decided from the source alone.
//!
//! A rule says something only when the source is enough to know it. What an
//! expression, a component or a template gives is not known, and then
//! nothing is said. [`Finding::sure`] tells what is wrong from what has to
//! be looked at by a person.
//!
//! The rules follow those that the W3C publishes
//! (<https://www.w3.org/WAI/standards-guidelines/act/rules/>) where there is
//! one. They are written here, and no tool is used. What they find is a part
//! of what has to be looked at, and no statement about a page as a whole.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use ide_contracts::colour::{self, Colour};
use ide_language_api::markup::{Content, Element, Markup, Value};

pub mod aria;
mod html;
#[cfg(test)]
mod tests;

pub use html::Html;

/// Of the rules. It goes up when what they say changes, so that two looks
/// can be compared.
pub const RULES_VERSION: &str = "1";

#[derive(Debug, PartialEq, Eq)]
pub struct Rule {
    /// As settings and comments name it.
    pub id: &'static str,
    pub title: &'static str,
    /// Why it matters, and what helps.
    pub help: &'static str,
    /// The success criterion of WCAG 2.2, if it is of one.
    pub criterion: Option<&'static str>,
    /// The rule of the W3C that it follows.
    pub act: Option<&'static str>,
}

impl Rule {
    /// The page of the W3C's rule.
    pub fn address(&self) -> Option<String> {
        let base = "https://www.w3.org/WAI/standards-guidelines/act/rules";
        self.act.map(|id| format!("{base}/{id}/"))
    }
}

macro_rules! rules {
    ($($name:ident $id:literal $title:literal, $criterion:expr, $act:expr, $help:literal;)*) => {
        $(pub static $name: Rule = Rule {
            id: $id, title: $title, help: $help, criterion: $criterion, act: $act,
        };)*
        pub static RULES: &[&Rule] = &[$(&$name),*];
    };
}

rules! {
    IMAGE "image-alt" "Image without a text", Some("1.1.1"), Some("23a2a8"),
        "Somebody who cannot see the image is told nothing, or its file name. Say with alt what it shows, or write alt=\"\" if it is only decoration.";
    BUTTON "button-name" "Button without a name", Some("4.1.2"), Some("97a4e1"),
        "A screen reader says only “button”. Put text in it, or aria-label if it only has an icon.";
    LINK "link-name" "Link without a name", Some("2.4.4"), Some("c487ae"),
        "A screen reader says only “link”, or reads the address. Put text in it, or a text for its image.";
    FIELD "field-label" "Field without a label", Some("4.1.2"), Some("e086e5"),
        "Nobody who hears the page knows what to put in. Use a label element for it, or aria-label.";
    FRAME "frame-title" "Frame without a title", Some("4.1.2"), Some("cae760"),
        "A frame is told by its title. Without one nobody knows if it is worth going into.";
    HEADING "empty-heading" "Heading without text", Some("1.3.1"), Some("ffd0e9"),
        "Many people move through a page by its headings. An empty one leads nowhere.";
    LEVEL "heading-order" "Heading leaves out a level", None, None,
        "People who move by headings think that a part is missing. Use the next level, and change its size with a style.";
    PAGE_LANGUAGE "page-language" "Page without a language", Some("3.1.1"), Some("b5c3f8"),
        "A screen reader needs the language to speak it rightly. Write it on the html element, such as lang=\"en\".";
    LANGUAGE "language-tag" "Language that is none", Some("3.1.2"), Some("de46e4"),
        "A screen reader goes on with the wrong voice. A language is written as en, de or pt-BR.";
    PAGE_TITLE "page-title" "Page without a title", Some("2.4.2"), Some("2779a5"),
        "The title is what is told first, and the name of the tab. Put a title element in the head.";
    ZOOM "page-zoom" "Page that cannot be made larger", Some("1.4.4"), Some("b4f0c3"),
        "People who do not see well enlarge a page. Leave out user-scalable=no, and a maximum-scale under 2.";
    REFRESH "page-refresh" "Page that goes away by itself", Some("2.2.1"), Some("bc659a"),
        "Somebody who reads slowly loses the place. Let people do it by themselves.";
    ROLE "aria-role" "Role that there is not", Some("4.1.2"), Some("674b10"),
        "A role that is not known does nothing, so the element is told as something else than it is.";
    ATTRIBUTE "aria-attribute" "ARIA attribute that there is not", Some("4.1.2"), Some("5f99a7"),
        "An attribute that is not known does nothing. Mostly its name is written wrongly.";
    VALUE "aria-value" "ARIA value that there is not", Some("4.1.2"), Some("6a7281"),
        "With a value that is not known the attribute does nothing.";
    NEEDED "aria-needed" "Role without what it needs", Some("4.1.2"), Some("4e8ab6"),
        "An element with this role has to tell its state as well. An element of HTML does so by itself.";
    HIDDEN_FOCUS "hidden-focus" "Hidden, but the keyboard goes there", Some("4.1.2"), Some("6cfa84"),
        "The keyboard stops where a screen reader has nothing to say. Hide it from both, or from neither.";
    INSIDE "focus-inside" "Something to use inside of a button or image", Some("4.1.2"), Some("307n5z"),
        "What is in there is told as one thing, so nobody hears of the inner one.";
    MENU_ITEM "menu-item-name" "Menu entry without a name", Some("4.1.2"), Some("m6b1q3"),
        "A screen reader says only “menu item”.";
    AUTOFILL "autocomplete" "Value of autocomplete that there is not", Some("1.3.5"), Some("73f2c2"),
        "A browser can help people to fill in their own data only when it knows what a field is for.";
    CONTRAST "contrast" "Text that hardly stands out", Some("1.4.3"), Some("afw4f7"),
        "Text needs a contrast of 4.5 to 1 to what is behind it, and large text of 3 to 1.";
    KEYBOARD "click-only" "Only the mouse can use it", Some("2.1.1"), None,
        "The keyboard does not reach it, and nobody is told that it does something. Use a button element.";
    ORDER "tab-order" "Order of the Tab key is changed", Some("2.4.3"), None,
        "A tabindex over 0 comes before everything else on the page. Use 0, and put the element where it belongs.";
    REFERENCE "missing-id" "Names an element that there is not", Some("1.3.1"), None,
        "A label or description is lost when the element that it names is not there.";
    TWICE "duplicate-id" "Two elements with one id", Some("4.1.2"), None,
        "A label that names this id goes to the first of them only.";
    CAPTIONS "captions" "Video without captions", Some("1.2.2"), Some("f51b46"),
        "Somebody who cannot hear needs captions. Give them with a track element, unless there is nothing to hear or the player has them.";
}

/// A change that makes a finding go away, and that a person looks at first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub title: String,
    /// Bytes that it replaces.
    pub at: Range<usize>,
    pub with: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub rule: &'static Rule,
    /// Bytes.
    pub at: Range<usize>,
    /// What is so here.
    pub message: String,
    /// The source is enough to know that it is wrong. Otherwise a person
    /// has to look.
    pub sure: bool,
    pub fixes: Vec<Fix>,
    /// Which element of the markup it is about.
    pub element: usize,
    /// A comment says why it may stay: its words.
    pub allowed: Option<String>,
}

/// Something that the source says, does not say, or leaves open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    Yes,
    No,
    Unknown,
}

impl Is {
    fn of(yes: bool) -> Self {
        if yes { Self::Yes } else { Self::No }
    }

    fn or(self, other: impl FnOnce() -> Self) -> Self {
        match self {
            Self::Yes => Self::Yes,
            Self::No => other(),
            Self::Unknown => match other() {
                Self::Yes => Self::Yes,
                _ => Self::Unknown,
            },
        }
    }
}

/// What a comment has to begin with to allow something.
pub const ALLOW: &str = "a11y-ignore";

struct Look<'a> {
    text: &'a str,
    markup: &'a Markup,
    /// Ids that are written as text, and the elements that have them.
    ids: HashMap<&'a str, Vec<usize>>,
    /// Some id is not known.
    some_id: bool,
    /// What a label names: the id, and the label.
    labels: HashMap<&'a str, usize>,
    some_label: bool,
    out: Vec<Finding>,
}

/// Look at the elements of a file.
pub fn look(text: &str, markup: &Markup) -> Vec<Finding> {
    let mut look = Look {
        text,
        markup,
        ids: HashMap::new(),
        some_id: false,
        labels: HashMap::new(),
        some_label: false,
        out: Vec::new(),
    };
    for (n, e) in markup.elements.iter().enumerate() {
        match e.attribute("id").map(|a| &a.value) {
            Some(Value::Text(id)) => look.ids.entry(id).or_default().push(n),
            Some(Value::Unknown) => look.some_id = true,
            _ => {}
        }
        // What is not known can have an id, or be a label.
        let open = e.component || e.spread || e.content.contains(&Content::Unknown);
        look.some_id |= open;
        if e.name == "label" {
            match e.attribute("for").map(|a| &a.value) {
                Some(Value::Text(id)) => {
                    look.labels.entry(id).or_insert(n);
                }
                Some(Value::Unknown) => look.some_label = true,
                _ => look.some_label |= e.spread,
            }
        }
        look.some_label |= e.component;
    }
    for n in 0..markup.elements.len() {
        if !markup.elements[n].component {
            look.element(n);
        }
    }
    look.page();
    look.headings();
    look.twice();
    let mut out = look.out;
    allow(text, markup, &mut out);
    out.sort_by_key(|f| (f.at.start, f.rule.id));
    out
}

/// The element that a comment is about: the one that it is right before,
/// or whose start tag it is in, right after the name. Other comments may
/// be between.
fn about(text: &str, markup: &Markup, comment: usize) -> Option<usize> {
    let at = &markup.comments[comment].0;
    let n = markup.elements.partition_point(|e| e.at.start < at.end);
    let blank = |from: usize, to: usize| {
        let between = text.get(from..to)?;
        // `{/* … */}` has its bracket between.
        let fits = |c: char| c.is_whitespace() || matches!(c, '{' | '}' | '(');
        between.chars().all(fits).then_some(())
    };
    let inside = markup.elements[..n].last().is_some_and(|e| {
        let mut from = e.name_at.end;
        e.at.contains(&at.start)
            && markup.comments[..comment].iter().all(|(c, _)| {
                let after = c.start < e.name_at.end || blank(from, c.start).is_some();
                from = from.max(c.end);
                after
            })
            && blank(from, at.start).is_some()
    });
    if inside {
        return Some(n - 1);
    }
    let mut from = at.end;
    let next = markup.elements.get(n)?.at.start;
    for (c, _) in &markup.comments[comment + 1..] {
        if c.start >= next {
            break;
        }
        blank(from, c.start)?;
        from = c.end;
    }
    blank(from, next).map(|()| n)
}

/// Findings that a comment at the element allows, with a reason:
/// `a11y-ignore image-alt: The text beside it says the same`.
fn allow(text: &str, markup: &Markup, out: &mut [Finding]) {
    for (n, (_, said)) in markup.comments.iter().enumerate() {
        let Some(said) = said.strip_prefix(ALLOW) else {
            continue;
        };
        let (rule, why) = said.split_once(':').unwrap_or((said, ""));
        let (rule, why) = (rule.trim(), why.trim());
        let Some(element) = about(text, markup, n) else {
            continue;
        };
        for finding in out.iter_mut() {
            if finding.element == element && finding.rule.id == rule {
                if why.is_empty() {
                    finding.message += " The comment at it gives no reason, so it does not count.";
                } else {
                    finding.allowed = Some(why.to_owned());
                }
            }
        }
    }
}

/// What a comment says that allows `rule`, or why `reason` cannot be one.
///
/// # Errors
///
/// Why it cannot.
pub fn allowance(rule: &Rule, reason: &str) -> Result<String, String> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err("Say why it may stay.".into());
    }
    let ends = ["--", "*/", "/*", "\n", "\r", "<", ">"];
    if reason.len() > 500 || ends.iter().any(|e| reason.contains(e)) {
        return Err("Say it in one line, without --, */, < and >.".into());
    }
    Ok(format!("{ALLOW} {}: {reason}", rule.id))
}

impl<'a> Look<'a> {
    fn find(&mut self, rule: &'static Rule, n: usize, sure: bool, message: impl Into<String>) {
        let at = self.markup.elements[n].name_at.clone();
        self.find_at(rule, n, at, sure, message);
    }

    fn find_at(
        &mut self,
        rule: &'static Rule,
        element: usize,
        at: Range<usize>,
        sure: bool,
        message: impl Into<String>,
    ) {
        let sure = sure && !self.markup.elements[element].outermost;
        self.out.push(Finding {
            rule,
            at,
            message: message.into(),
            sure,
            fixes: Vec::new(),
            element,
            allowed: None,
        });
    }

    fn fix(&mut self, title: impl Into<String>, at: Range<usize>, with: impl Into<String>) {
        if let Some(last) = self.out.last_mut() {
            last.fixes.push(Fix {
                title: title.into(),
                at,
                with: with.into(),
            });
        }
    }

    fn of(&self, n: usize) -> &'a Element {
        &self.markup.elements[n]
    }

    /// The text of an attribute, if it has one that is known.
    fn said(&self, n: usize, name: &str) -> Option<&'a str> {
        self.of(n).attribute(name).and_then(|a| a.value.text())
    }

    /// Whether an attribute is there.
    fn has(&self, n: usize, name: &str) -> Is {
        match self.of(n).attribute(name) {
            Some(_) => Is::Yes,
            None if self.of(n).spread => Is::Unknown,
            None => Is::No,
        }
    }

    /// Whether an attribute says something.
    fn says(&self, n: usize, name: &str) -> Is {
        match self.of(n).attribute(name).map(|a| &a.value) {
            Some(Value::Text(text)) => Is::of(!text.trim().is_empty()),
            Some(Value::Bare) => Is::No,
            Some(Value::Unknown) => Is::Unknown,
            None if self.of(n).spread => Is::Unknown,
            None => Is::No,
        }
    }

    fn around(&self, n: usize) -> impl Iterator<Item = usize> + use<'a> {
        let elements = &self.markup.elements;
        std::iter::successors(elements[n].parent, |p| elements[*p].parent)
    }

    /// Whether nobody gets it at all: neither by sight nor by ear.
    fn gone(&self, n: usize) -> Is {
        let one = |n: usize| {
            let e = self.of(n);
            if e.name == "template" && self.markup.page {
                return Is::Yes;
            }
            if e.name == "input"
                && self
                    .said(n, "type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("hidden"))
            {
                return Is::Yes;
            }
            let hidden = match e.attribute("hidden").map(|a| &a.value) {
                Some(Value::Unknown) => Is::Unknown,
                Some(_) => Is::Yes,
                None if e.spread => Is::Unknown,
                None => Is::No,
            };
            hidden.or(|| {
                let Some(style) = e.attribute("style") else {
                    return Is::No;
                };
                let Some(style) = style.value.text() else {
                    return Is::Unknown;
                };
                let of = |name: &str| declared(style, name);
                let display = of("display");
                let none = display.as_deref() == Some("none")
                    || matches!(of("visibility").as_deref(), Some("hidden" | "collapse"));
                match none {
                    true => Is::Yes,
                    false => match display {
                        Some(d) if d.contains('(') => Is::Unknown,
                        _ => Is::No,
                    },
                }
            })
        };
        self.around(n).fold(one(n), |is, p| is.or(|| one(p)))
    }

    /// Whether a screen reader does not get it.
    fn silent(&self, n: usize) -> Is {
        let one = |n: usize| match self.of(n).attribute("aria-hidden").map(|a| &a.value) {
            Some(Value::Text(t)) => Is::of(t.trim().eq_ignore_ascii_case("true")),
            Some(Value::Unknown) => Is::Unknown,
            _ => Is::No,
        };
        let hidden = self.around(n).fold(one(n), |is, p| is.or(|| one(p)));
        hidden.or(|| self.gone(n))
    }

    /// Whether the keyboard gets there.
    fn focusable(&self, n: usize) -> Is {
        let e = self.of(n);
        if self.gone(n) == Is::Yes {
            return Is::No;
        }
        let off = match e.attribute("disabled").map(|a| &a.value) {
            Some(Value::Unknown) => Is::Unknown,
            Some(_) => Is::Yes,
            None => Is::No,
        };
        let by_itself = match e.name.as_str() {
            "a" | "area" => self.has(n, "href"),
            "button" | "input" | "select" | "textarea" => match off {
                Is::Yes => return Is::No,
                Is::No => Is::Yes,
                Is::Unknown => Is::Unknown,
            },
            "iframe" | "summary" => Is::Yes,
            "audio" | "video" => self.has(n, "controls"),
            _ => match e.attribute("contenteditable").map(|a| &a.value) {
                Some(Value::Text(t)) if t == "false" => Is::No,
                Some(Value::Unknown) => Is::Unknown,
                Some(_) => Is::Yes,
                None => Is::No,
            },
        };
        match e.attribute("tabindex").map(|a| &a.value) {
            Some(Value::Text(t)) => match t.trim().parse::<i64>() {
                Ok(n) => Is::of(n >= 0),
                Err(_) => by_itself,
            },
            Some(Value::Unknown) => Is::Unknown,
            _ if e.spread => by_itself.or(|| Is::Unknown),
            _ => by_itself,
        }
    }

    /// What it is told as. None when that is not known.
    fn role(&self, n: usize) -> Option<&'a str> {
        let e = self.of(n);
        match e.attribute("role").map(|a| &a.value) {
            Some(Value::Unknown) => return None,
            Some(Value::Text(said)) => {
                let first = said.split_whitespace().find(|r| aria::is_role(r));
                if let Some(role) = first {
                    // It cannot be nothing and still be used or described.
                    let global = |a: &str| {
                        matches!(
                            a,
                            "aria-label"
                                | "aria-labelledby"
                                | "aria-describedby"
                                | "aria-live"
                                | "aria-controls"
                                | "aria-owns"
                                | "aria-details"
                                | "aria-atomic"
                                | "aria-busy"
                                | "aria-current"
                                | "aria-flowto"
                                | "aria-relevant"
                                | "aria-roledescription"
                        )
                    };
                    let nothing = matches!(role, "none" | "presentation");
                    let used = self.focusable(n) == Is::Yes
                        || e.attributes.iter().any(|a| global(&a.name));
                    if !(nothing && used) {
                        return Some(role);
                    }
                }
            }
            _ if e.spread => return None,
            _ => {}
        }
        let kind = || match e.attribute("type").map(|a| &a.value) {
            Some(Value::Unknown) => None,
            Some(v) => Some(v.text().unwrap_or("").trim().to_ascii_lowercase()),
            None => Some(String::new()),
        };
        Some(match e.name.as_str() {
            "button" => "button",
            "a" | "area" if self.has(n, "href") == Is::Yes => "link",
            "img" => match e.attribute("alt").map(|a| &a.value) {
                Some(Value::Bare) => "none",
                Some(Value::Text(t)) if t.is_empty() && self.says(n, "aria-label") != Is::Yes => {
                    "none"
                }
                _ => "img",
            },
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
            "select" => "combobox",
            "textarea" => "textbox",
            "option" => "option",
            "progress" => "progressbar",
            "meter" => "meter",
            "input" => match kind()?.as_str() {
                "button" | "submit" | "reset" | "image" => "button",
                "checkbox" => "checkbox",
                "radio" => "radio",
                "range" => "slider",
                "number" => "spinbutton",
                "search" => "searchbox",
                "hidden" => "",
                "color" | "date" | "datetime-local" | "file" | "month" | "password" | "time"
                | "week" => "textbox",
                _ => "textbox",
            },
            _ => "",
        })
    }

    /// Whether it has a name that is told.
    fn named(&self, n: usize) -> Is {
        self.name_of(n, true, &mut HashSet::new())
    }

    /// Whether what is inside of it tells something.
    fn inner(&self, n: usize, seen: &mut HashSet<usize>) -> Is {
        let mut is = Is::No;
        for content in &self.of(n).content {
            is = is.or(|| match content {
                Content::Text(_) => Is::Yes,
                Content::Unknown => Is::Unknown,
                Content::Element(child) => match self.silent(*child) {
                    Is::Yes => Is::No,
                    _ => self.name_of(*child, false, seen),
                },
            });
            if is == Is::Yes {
                break;
            }
        }
        is
    }

    /// `itself`: it is the one that is asked about, and not a part of it.
    fn name_of(&self, n: usize, itself: bool, seen: &mut HashSet<usize>) -> Is {
        if !seen.insert(n) {
            return Is::No;
        }
        let e = self.of(n);
        if e.component {
            return Is::Unknown;
        }
        let by = match e.attribute("aria-labelledby").map(|a| &a.value) {
            Some(Value::Unknown) => Is::Unknown,
            Some(Value::Text(ids)) => {
                let mut is = Is::No;
                for id in ids.split_whitespace() {
                    is = is.or(|| match self.ids.get(id) {
                        // Also what is hidden names something.
                        Some(of) => self.name_of(of[0], false, &mut HashSet::from([n])),
                        None if self.markup.page && !self.some_id => Is::No,
                        None => Is::Unknown,
                    });
                }
                is
            }
            _ => Is::No,
        };
        let is = by.or(|| self.says(n, "aria-label"));
        let own = is.or(|| match e.name.as_str() {
            "img" if !itself && matches!(self.role(n), Some("none" | "presentation")) => Is::No,
            "img" | "area" => self.says(n, "alt"),
            "input" => {
                let kind = self.of(n).attribute("type").map(|a| &a.value);
                let kind = kind
                    .and_then(Value::text)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                match kind.as_str() {
                    "submit" | "reset" => match self.has(n, "value") {
                        Is::No => Is::Yes,
                        _ => self.says(n, "value"),
                    },
                    "button" => self.says(n, "value"),
                    "image" => self.says(n, "alt"),
                    _ if itself => self.labelled(n),
                    _ => self.says(n, "value"),
                }
            }
            "select" | "textarea" | "meter" | "progress" | "output" if itself => self.labelled(n),
            "svg" => {
                let title = e.content.iter().find_map(|c| match c {
                    Content::Element(c) if self.of(*c).name == "title" => Some(*c),
                    _ => None,
                });
                match title {
                    Some(title) => self.inner(title, seen),
                    None => Is::of(e.content.contains(&Content::Unknown))
                        .or(|| match itself {
                            true => Is::No,
                            false => self.inner(n, seen),
                        })
                        .unsure(),
                }
            }
            // What is in it is shown when the object itself cannot be.
            "object" if itself => self.inner(n, seen).unsure(),
            "iframe" | "video" | "audio" | "canvas" if itself => Is::No,
            "style" | "script" => Is::No,
            _ => match itself && !self.named_by_content(n) {
                true => Is::No,
                false => self.inner(n, seen),
            },
        });
        let own = match itself
            && self.labels_it(n)
            && !matches!(
                e.name.as_str(),
                "input" | "select" | "textarea" | "meter" | "progress" | "output"
            ) {
            true => own.or(|| self.labelled(n)),
            false => own,
        };
        let titled = own.or(|| self.says(n, "title"));
        match matches!(e.name.as_str(), "input" | "textarea") && itself {
            true => titled.or(|| self.says(n, "placeholder")),
            false => titled,
        }
    }

    fn labels_it(&self, n: usize) -> bool {
        self.of(n).name == "button"
    }

    /// Whether what is inside of it is its name.
    fn named_by_content(&self, n: usize) -> bool {
        match self.role(n) {
            None => true,
            Some(
                "textbox" | "searchbox" | "combobox" | "listbox" | "slider" | "spinbutton"
                | "scrollbar" | "progressbar" | "meter" | "img" | "image" | "dialog"
                | "alertdialog" | "region" | "form" | "grid" | "tree" | "menu",
            ) => false,
            Some(_) => true,
        }
    }

    /// Whether a label element names it.
    fn labelled(&self, n: usize) -> Is {
        let e = self.of(n);
        for p in self.around(n) {
            let around = self.of(p);
            if around.name == "label" && self.has(p, "for") == Is::No {
                return self.inner(p, &mut HashSet::from([n]));
            }
            if around.component {
                // It can be a label, or give one.
                return Is::Unknown;
            }
        }
        match e.attribute("id").map(|a| &a.value) {
            Some(Value::Unknown) => Is::Unknown,
            Some(Value::Text(id)) => match self.labels.get(id.as_str()) {
                Some(label) => self.name_of(*label, false, &mut HashSet::from([n])),
                None if self.some_label => Is::Unknown,
                None => Is::No,
            },
            _ if e.spread => Is::Unknown,
            _ => Is::No,
        }
    }

    /// Whether all of what it belongs to is in this file, so that nothing
    /// around it can help.
    fn whole(&self, n: usize) -> bool {
        self.markup.page || self.has(n, "id") == Is::No
    }

    fn element(&mut self, n: usize) {
        let e = self.of(n);
        self.aria(n);
        self.language(n);
        self.order(n);
        self.autofill(n);
        self.references(n);
        let silent = self.silent(n);
        if silent == Is::Yes {
            self.hidden_focus(n);
            return;
        }
        if e.name == "video" {
            self.video(n);
        }
        let role = self.role(n);
        if silent == Is::No {
            self.nameless(n, role);
            self.contrast(n);
        }
        self.inside(n, role);
        self.click(n, role);
    }

    fn nameless(&mut self, n: usize, role: Option<&str>) {
        let e = self.of(n);
        let Some(role) = role else {
            return;
        };
        let name = e.name.as_str();
        let rule = match (role, name) {
            ("img" | "image", "svg") | ("graphics-document" | "graphics-symbol", _) => &IMAGE,
            ("img" | "image", _) => &IMAGE,
            (_, "input") if self.said(n, "type") == Some("image") => &IMAGE,
            ("button", _) => &BUTTON,
            ("link" | "doc-backlink" | "doc-biblioref" | "doc-glossref" | "doc-noteref", _) => {
                &LINK
            }
            ("heading", _) => &HEADING,
            ("menuitem" | "menuitemcheckbox" | "menuitemradio", _) => &MENU_ITEM,
            (
                "checkbox" | "combobox" | "listbox" | "radio" | "searchbox" | "slider"
                | "spinbutton" | "switch" | "textbox",
                _,
            ) => &FIELD,
            ("", "iframe") if self.focusable(n) != Is::No && self.has(n, "role") == Is::No => {
                &FRAME
            }
            ("", "object") if self.has(n, "data") == Is::Yes => &IMAGE,
            ("", "summary") if self.summarises(n) => &BUTTON,
            _ => return,
        };
        if self.named(n) != Is::No {
            return;
        }
        let what = match name {
            "img" => "This image has no alt text.",
            "svg" => "This drawing has the role of an image and no name.",
            "input" if std::ptr::eq(rule, &IMAGE) => "This image button has no alt text.",
            "area" => "This area of an image map has no alt text.",
            "object" => "This object has no text for who cannot see it.",
            "summary" => "Nothing says what this opens.",
            _ if std::ptr::eq(rule, &IMAGE) => "This has the role of an image and no name.",
            _ if std::ptr::eq(rule, &BUTTON) => "Nothing says what this button does.",
            _ if std::ptr::eq(rule, &LINK) => "Nothing says where this link leads.",
            _ if std::ptr::eq(rule, &FIELD) => "Nothing says what belongs in this field.",
            _ if std::ptr::eq(rule, &FRAME) => "Nothing says what this frame shows.",
            _ if std::ptr::eq(rule, &HEADING) => "This heading has no text.",
            _ => "This menu entry has no name.",
        };
        // A label can be in another file when the field has an id for it.
        let sure = !std::ptr::eq(rule, &FIELD) || self.whole(n);
        self.find(rule, n, sure, what);
        let end = e.name_at.end;
        if name == "img" && e.attribute("alt").is_none() {
            self.fix("It Is Decoration: Write alt=\"\"", end..end, " alt=\"\"");
        }
    }

    /// Whether it is what opens a `details`: the first one in it.
    fn summarises(&self, n: usize) -> bool {
        self.of(n).parent.is_some_and(|p| {
            let all = self.of(p).content.iter();
            let first = all.filter_map(|c| match c {
                Content::Element(c) if self.of(*c).name == "summary" => Some(*c),
                _ => None,
            });
            self.of(p).name == "details" && first.take(1).any(|c| c == n)
        })
    }

    fn aria(&mut self, n: usize) {
        let e = self.of(n);
        for a in &e.attributes {
            if !a.name.starts_with("aria-") {
                continue;
            }
            let known = aria::ATTRIBUTES.iter().find(|(name, _)| *name == a.name);
            let Some((_, values)) = known else {
                let near = aria::nearest(&a.name);
                let more = near.map_or(String::new(), |near| format!(" Is it {near}?"));
                let message = format!("There is no {}.{more}", a.name);
                self.find_at(&ATTRIBUTE, n, a.at.clone(), true, message);
                if let Some(near) = near {
                    self.fix(format!("Change It to {near}"), a.at.clone(), near);
                }
                continue;
            };
            if let Value::Text(said) = &a.value
                && !said.trim().is_empty()
                && let Some(why) = aria::wrong(*values, said)
            {
                let at = a.value_at.clone().unwrap_or_else(|| a.at.clone());
                let message = format!("{} cannot be “{}”. {why}.", a.name, said.trim());
                self.find_at(&VALUE, n, at, true, message);
            }
        }
        let Some(role) = e.attribute("role") else {
            return;
        };
        let at = role.value_at.clone().unwrap_or_else(|| role.at.clone());
        let Some(said) = role.value.text().filter(|t| !t.trim().is_empty()) else {
            return;
        };
        let lower = said.to_ascii_lowercase();
        let Some(first) = lower.split_whitespace().find(|r| aria::is_role(r)) else {
            if self.silent(n) != Is::Yes {
                let message = format!("There is no role “{}”.", said.trim());
                self.find_at(&ROLE, n, at, true, message);
            }
            return;
        };
        if self.silent(n) == Is::Yes || e.spread {
            return;
        }
        // What an element of HTML tells by itself need not be written.
        let by_itself = match e.name.as_str() {
            "input" => match self
                .said(n, "type")
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "checkbox" | "radio" => &["aria-checked"][..],
                "range" | "number" => &["aria-valuenow"],
                _ => &[],
            },
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => &["aria-level"],
            "meter" | "progress" => &["aria-valuenow"],
            "select" => &["aria-expanded", "aria-controls"],
            "option" => &["aria-selected"],
            _ => &[],
        };
        let mut needed = aria::needed(first).to_vec();
        if first == "separator" && self.focusable(n) == Is::Yes && e.name != "hr" {
            needed.push("aria-valuenow");
        }
        let missing: Vec<&str> = (needed.into_iter())
            .filter(|a| !by_itself.contains(a))
            .filter(|a| {
                let given = e.attribute(a).map(|a| &a.value);
                !matches!(given, Some(Value::Unknown))
                    && given
                        .and_then(Value::text)
                        .is_none_or(|t| t.trim().is_empty())
            })
            .collect();
        if !missing.is_empty() {
            let message = format!("The role “{first}” needs {}.", missing.join(" and "));
            self.find_at(&NEEDED, n, at, true, message);
        }
    }

    fn language(&mut self, n: usize) {
        for name in ["lang", "xml:lang"] {
            let Some(a) = self.of(n).attribute(name) else {
                continue;
            };
            let Value::Text(said) = &a.value else {
                continue;
            };
            let root = self.of(n).name == "html";
            let blank = said.is_empty() || root && said.trim().is_empty();
            if name == "xml:lang" && root || blank || aria::is_language(said) {
                continue;
            }
            let speaks = root || self.gone(n) != Is::Yes && self.speaks(n);
            if speaks {
                let at = a.value_at.clone().unwrap_or_else(|| a.at.clone());
                let message = format!("“{}” is no language.", said.trim());
                self.find_at(&LANGUAGE, n, at, true, message);
            }
        }
    }

    /// Whether something is read in the language that this element says.
    fn speaks(&self, n: usize) -> bool {
        let e = self.of(n);
        let names = ["alt", "aria-label", "title"];
        names.iter().any(|a| self.says(n, a) != Is::No)
            || e.content.iter().any(|c| match c {
                Content::Element(c) => {
                    self.of(*c).attribute("lang").is_none()
                        && self.gone(*c) != Is::Yes
                        && self.speaks(*c)
                }
                _ => true,
            })
    }

    fn order(&mut self, n: usize) {
        let Some(a) = self.of(n).attribute("tabindex") else {
            return;
        };
        if let (Value::Text(said), Some(at)) = (&a.value, &a.value_at)
            && said.trim().parse::<i64>().is_ok_and(|n| n > 0)
        {
            let message = format!("With tabindex {} it comes before the rest.", said.trim());
            self.find_at(&ORDER, n, at.clone(), false, message);
            self.fix("Change It to 0", at.clone(), "0");
        }
    }

    fn autofill(&mut self, n: usize) {
        let e = self.of(n);
        if !matches!(e.name.as_str(), "input" | "select" | "textarea")
            || self.silent(n) == Is::Yes
            || e.attribute("disabled").is_some()
            || self.said(n, "aria-disabled") == Some("true")
        {
            return;
        }
        let kind = self.said(n, "type").unwrap_or("").to_ascii_lowercase();
        if matches!(
            kind.as_str(),
            "button" | "submit" | "reset" | "hidden" | "checkbox" | "radio" | "file" | "image"
        ) {
            return;
        }
        let Some(a) = e.attribute("autocomplete") else {
            return;
        };
        let Value::Text(said) = &a.value else {
            return;
        };
        let lower = said.to_ascii_lowercase();
        let mut words: Vec<&str> = lower.split_whitespace().collect();
        if words.is_empty() || matches!(words[..], ["on" | "off"]) {
            return;
        }
        if words.last() == Some(&"webauthn") && words.len() > 1 {
            words.pop();
        }
        let mut rest = &words[..];
        let mut take = |fits: &dyn Fn(&str) -> bool| {
            if rest.len() > 1 && fits(rest[0]) {
                rest = &rest[1..];
                return true;
            }
            false
        };
        take(&|w| w.len() > 8 && w.starts_with("section-"));
        take(&|w| matches!(w, "shipping" | "billing"));
        let reach = take(&|w| aria::REACH.contains(&w));
        let fits = match rest {
            [one] => {
                aria::AUTOFILL.contains(one)
                    && (!reach || *one == "email" || one.starts_with("tel"))
                    || *one == "impp"
            }
            _ => false,
        };
        if !fits {
            let at = a.value_at.clone().unwrap_or_else(|| a.at.clone());
            let message = format!("autocomplete does not know “{}”.", said.trim());
            self.find_at(&AUTOFILL, n, at, true, message);
        }
    }

    /// Ids that nobody has. Only a page is sure to have them in the file.
    fn references(&mut self, n: usize) {
        if !self.markup.page || self.some_id || !self.markup.complete {
            return;
        }
        for name in ["for", "aria-labelledby", "aria-describedby"] {
            if name == "for" && self.of(n).name != "label" {
                continue;
            }
            let Some(a) = self.of(n).attribute(name) else {
                continue;
            };
            for id in a.value.text().unwrap_or("").split_whitespace() {
                if !self.ids.contains_key(id) {
                    let at = a.value_at.clone().unwrap_or_else(|| a.at.clone());
                    // A program can make it later.
                    let message = format!("No element of this file has the id “{id}”.");
                    self.find_at(&REFERENCE, n, at, false, message);
                }
            }
        }
    }

    fn hidden_focus(&mut self, n: usize) {
        if self.gone(n) == Is::No && self.focusable(n) == Is::Yes {
            let e = self.of(n);
            // A closed dialog or drawer is taken out of sight by its class,
            // and then the keyboard does not get there either.
            let closed = |p: usize| {
                let by = self.of(p);
                self.said(p, "aria-hidden").is_some() && by.attribute("class").is_some()
            };
            if self.around(n).any(closed) {
                return;
            }
            // A program can send the keyboard on at once, as the edges of a
            // dialog do.
            let scripts = self.markup.elements.iter().any(|e| e.name == "script");
            let sent = e.attribute("onfocus").is_some() || scripts && e.attribute("id").is_some();
            let message = "aria-hidden hides this, but the keyboard still goes there.";
            self.find(&HIDDEN_FOCUS, n, !sent, message);
        }
    }

    fn inside(&mut self, n: usize, role: Option<&str>) {
        if self.focusable(n) != Is::Yes {
            return;
        }
        let over = self.around(n).find(|p| {
            !self.of(*p).component && self.role(*p).is_some_and(|r| aria::ONE_THING.contains(&r))
        });
        if let Some(over) = over {
            let what = self.role(over).unwrap_or("");
            let this = role.filter(|r| !r.is_empty()).unwrap_or(&self.of(n).name);
            let message =
                format!("This {this} is inside of an element that is told as one {what}.");
            self.find(&INSIDE, n, true, message);
        }
    }

    fn click(&mut self, n: usize, role: Option<&str>) {
        let e = self.of(n);
        let own = matches!(
            e.name.as_str(),
            "a" | "area"
                | "button"
                | "input"
                | "select"
                | "textarea"
                | "summary"
                | "label"
                | "option"
                | "video"
                | "audio"
                | "details"
                | "html"
                | "body"
                | "form"
                | "dialog"
        );
        let on_link = e.name == "a" && self.has(n, "href") == Is::No;
        if own && !on_link || e.attribute("onclick").is_none() || role.is_none() || e.spread {
            return;
        }
        // What is inside can be what people use, and the click only comes
        // up from there.
        let holds = |n: usize| {
            self.markup
                .elements
                .iter()
                .enumerate()
                .skip(n + 1)
                .any(|(c, _)| self.around(c).any(|p| p == n) && self.focusable(c) != Is::No)
                || self.markup.elements[n].content.contains(&Content::Unknown)
        };
        if holds(n)
            || self
                .said(n, "role")
                .is_some_and(|r| matches!(r, "none" | "presentation"))
        {
            return;
        }
        let keys = ["onkeydown", "onkeyup", "onkeypress"];
        let missing = [
            (self.focusable(n) == Is::No && self.has(n, "tabindex") == Is::No)
                .then_some("the keyboard does not reach it"),
            (!keys.iter().any(|k| e.attribute(k).is_some())).then_some("no key does the same"),
            (!role.is_some_and(|r| aria::WIDGETS.contains(&r)))
                .then_some("nobody is told what it is"),
        ];
        let missing: Vec<&str> = missing.into_iter().flatten().collect();
        if !missing.is_empty() {
            let message = format!(
                "A click does something here, but {}.",
                missing.join(", and ")
            );
            self.find(&KEYBOARD, n, false, message);
        }
    }

    fn video(&mut self, n: usize) {
        let e = self.of(n);
        let track = self.markup.elements.iter().enumerate().any(|(c, t)| {
            t.parent == Some(n)
                && t.name == "track"
                && !matches!(
                    self.said(c, "kind"),
                    Some("chapters" | "metadata" | "descriptions")
                )
        });
        let open = e.spread || e.content.contains(&Content::Unknown);
        let quiet = e.attribute("muted").is_some();
        if !track && !open && !quiet && self.gone(n) == Is::No {
            self.find(
                &CAPTIONS,
                n,
                false,
                "No track element gives captions for this video.",
            );
        }
    }

    fn contrast(&mut self, n: usize) {
        let words = self.of(n).content.iter().any(|c| match c {
            // A line of signs says nothing.
            Content::Text(at) => {
                let said = self.text.get(at.clone()).unwrap_or("");
                said.contains(char::is_alphanumeric)
            }
            _ => false,
        });
        // What cannot be used now may be faint, and its label too.
        let off = |n: usize| {
            self.said(n, "aria-disabled") == Some("true")
                || self.of(n).attribute("disabled").is_some()
        };
        let labels = self.of(n).name == "label" && {
            let named = self.said(n, "for").and_then(|id| self.ids.get(id));
            named.is_some_and(|of| off(of[0]))
                || (self.markup.elements.iter().enumerate())
                    .any(|(c, e)| e.parent == Some(n) && off(c))
        };
        if !words || labels || off(n) || self.around(n).any(off) {
            return;
        }
        let style = |n: usize, name: &str| {
            self.said(n, "style")
                .and_then(|s| declared(s, name))
                .map(|v| (n, v))
        };
        let near = |name: &str| {
            std::iter::once(n)
                .chain(self.around(n))
                .find_map(|n| style(n, name))
        };
        if near("text-shadow").is_some_and(|(_, s)| s != "none") {
            return;
        }
        let Some((front_of, front)) = near("color") else {
            return;
        };
        let back = std::iter::once(n).chain(self.around(n)).find_map(|n| {
            if style(n, "background-image").is_some() {
                return Some((n, String::new()));
            }
            style(n, "background-color").or_else(|| style(n, "background"))
        });
        let Some((back_of, back)) = back else {
            return;
        };
        let (Some(front), Some(back)) = (solid(&front), solid(&back)) else {
            return;
        };
        if front.alpha <= 0.0 || back.alpha < 1.0 {
            return;
        }
        let contrast = front.over(back).contrast(back);
        let size = near("font-size").and_then(|(_, s)| points(&s));
        let bold = near("font-weight").is_some_and(|(_, w)| {
            w == "bold" || w == "bolder" || w.parse::<u32>().is_ok_and(|w| w >= 700)
        });
        let large = size.map(|s| s >= 18.0 || bold && s >= 14.0);
        let enough = if large == Some(true) { 3.0 } else { 4.5 };
        if contrast >= enough {
            return;
        }
        // A style sheet can say something else, and a size that is not
        // known can be large.
        let alone = self.of(n).attribute("class").is_none();
        let sure = front_of == n && back_of == n && alone && (large.is_some() || contrast < 3.0);
        let shown = (contrast * 100.0).floor() / 100.0;
        let message = match large {
            None => format!(
                "The contrast is {shown} to 1. Text needs 4.5 to 1, or 3 to 1 if it is large."
            ),
            Some(_) => format!("The contrast is {shown} to 1. This text needs {enough} to 1."),
        };
        self.find(&CONTRAST, n, sure, message);
    }

    fn page(&mut self) {
        let elements = &self.markup.elements;
        for (n, e) in elements.iter().enumerate() {
            if e.name != "meta" {
                continue;
            }
            let content = self.said(n, "content").unwrap_or("");
            let lower = content.to_ascii_lowercase();
            if self
                .said(n, "name")
                .is_some_and(|t| t.eq_ignore_ascii_case("viewport"))
            {
                let of = |name: &str| {
                    let all = lower.split([',', ';']).filter_map(|p| p.split_once('='));
                    let mut of = all.filter(|(k, _)| k.trim() == name).map(|(_, v)| v.trim());
                    of.next_back().map(str::to_owned)
                };
                let fixed = of("user-scalable")
                    .is_some_and(|v| v != "yes" && !v.parse::<f64>().is_ok_and(|v| v.abs() >= 1.0));
                let most = of("maximum-scale").and_then(|v| match v.as_str() {
                    "yes" => Some(1.0),
                    "no" => Some(0.1),
                    // A browser takes what is no number for 0.
                    v if v.starts_with("device-") => None,
                    v => Some(v.parse::<f64>().unwrap_or(0.0)),
                });
                if fixed || most.is_some_and(|m| (0.0..2.0).contains(&m)) {
                    let a = e.attribute("content").and_then(|a| a.value_at.clone());
                    let at = a.unwrap_or_else(|| e.name_at.clone());
                    let message = "People cannot make this page twice as large.";
                    self.find_at(&ZOOM, n, at, true, message);
                }
            }
            if self
                .said(n, "http-equiv")
                .is_some_and(|t| t.eq_ignore_ascii_case("refresh"))
            {
                let first = (elements[..n].iter().enumerate()).any(|(m, e)| {
                    e.name == "meta"
                        && self
                            .said(m, "http-equiv")
                            .is_some_and(|t| t.eq_ignore_ascii_case("refresh"))
                        && self.said(m, "content").is_some_and(|c| wait(c).is_some())
                });
                if !first && let Some(seconds) = wait(content).filter(|s| *s > 0 && *s <= 72_000) {
                    let message = format!("The page goes on by itself after {seconds} s.");
                    self.find(&REFRESH, n, true, message);
                }
            }
        }
        if !self.markup.page || !self.markup.complete {
            return;
        }
        let Some(root) = elements
            .iter()
            .position(|e| e.name == "html" && e.parent.is_none())
        else {
            return;
        };
        if self.says(root, "lang") == Is::No {
            self.find(
                &PAGE_LANGUAGE,
                root,
                true,
                "Nothing says in which language this page is.",
            );
        }
        // A part of the head that is not known can give it.
        let unknown = elements.iter().any(|e| {
            matches!(e.name.as_str(), "html" | "head") && e.content.contains(&Content::Unknown)
        });
        let titles = (elements.iter().enumerate()).filter(|(_, e)| {
            let over = e.parent.map(|p| self.of(p).name.as_str());
            e.name == "title"
                && !self.within(e, "svg")
                && !self.within(e, "template")
                && over.is_some()
        });
        let said = titles
            .map(|(n, _)| self.inner(n, &mut HashSet::new()))
            .next();
        if !unknown && said.unwrap_or(Is::No) == Is::No {
            self.find(&PAGE_TITLE, root, true, "This page has no title.");
        }
    }

    fn within(&self, e: &Element, name: &str) -> bool {
        let parents = std::iter::successors(e.parent, |p| self.of(*p).parent);
        parents.into_iter().any(|p| self.of(p).name == name)
    }

    fn headings(&mut self) {
        let mut last = None;
        for (n, e) in self.markup.elements.iter().enumerate() {
            // What stands between is not known.
            if e.component || e.content.contains(&Content::Unknown) {
                last = None;
            }
            let level = match e.name.as_bytes() {
                [b'h', d @ b'1'..=b'6'] => i64::from(d - b'0'),
                _ => continue,
            };
            let level = match e.attribute("aria-level").map(|a| &a.value) {
                Some(Value::Text(t)) => t.trim().parse().unwrap_or(level),
                Some(_) => continue,
                None => level,
            };
            if self.role(n) != Some("heading") || self.silent(n) != Is::No {
                continue;
            }
            if let Some(last) = last.replace(level)
                && level > last + 1
            {
                let message =
                    format!("A heading of level {level} comes after one of level {last}.");
                self.find(&LEVEL, n, false, message);
            }
        }
    }

    /// Ids that two elements have, where something names them.
    fn twice(&mut self) {
        if !self.markup.page {
            return;
        }
        let named: HashSet<&str> = (self.markup.elements.iter())
            .flat_map(|e| &e.attributes)
            .filter(|a| {
                matches!(
                    a.name.as_str(),
                    "for" | "aria-labelledby" | "aria-describedby"
                )
            })
            .flat_map(|a| a.value.text().unwrap_or("").split_whitespace())
            .collect();
        let mut again: Vec<(usize, &str)> = (self.ids.iter())
            .filter(|(id, of)| of.len() > 1 && named.contains(**id))
            .flat_map(|(id, of)| of[1..].iter().map(|n| (*n, *id)))
            .collect();
        again.sort_unstable();
        for (n, id) in again {
            let message = format!("Another element before it has the id “{id}” too.");
            self.find(&TWICE, n, false, message);
        }
    }
}

impl Is {
    /// Yes is not known to be yes.
    fn unsure(self) -> Self {
        match self {
            Self::Yes => Self::Unknown,
            other => other,
        }
    }
}

/// How many seconds a `refresh` waits.
fn wait(content: &str) -> Option<u64> {
    let content = content.trim_start();
    let digits: String = content.chars().take_while(char::is_ascii_digit).collect();
    let rest = content[digits.len()..].trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    let goes_on =
        rest.is_empty() || rest.starts_with([';', ',']) || rest.starts_with(char::is_whitespace);
    digits.parse().ok().filter(|_| goes_on)
}

/// What a style says for a name; the last one counts.
fn declared(style: &str, name: &str) -> Option<String> {
    let all = style.split(';').filter_map(|d| d.split_once(':'));
    let mut of = all.filter(|(n, _)| n.trim().eq_ignore_ascii_case(name));
    let value = of.next_back()?.1.trim();
    let value = value.strip_suffix("!important").unwrap_or(value).trim();
    Some(value.to_ascii_lowercase())
}

/// The colour that a value is, and nothing else.
fn solid(value: &str) -> Option<Colour> {
    colour::read(value)
        .filter(|r| r.len == value.len())
        .map(|r| r.colour)
}

/// A size in points, where that can be told from it alone.
fn points(size: &str) -> Option<f64> {
    let digits = size.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
    let number: f64 = digits.trim().parse().ok()?;
    match &size[digits.len()..] {
        "px" => Some(number * 0.75),
        "pt" => Some(number),
        _ => None,
    }
}
