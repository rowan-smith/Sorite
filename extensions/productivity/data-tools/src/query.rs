//! JSONPath, as RFC 9535 defines it, over JSON, YAML and TOML.
//!
//! Left out, and said so: the functions `match` and `search`, whose regular
//! expressions have a syntax of their own (RFC 9485).

use std::cmp::Ordering;

use crate::value::{Node, Step, Value, same, same_number};

/// Longest query read.
pub const MAX_QUERY: usize = 4096;
/// Deepest nesting of a query, and of a value that `..` goes down.
const MAX_DEPTH: usize = 128;

/// A query that was understood.
#[derive(Debug, Clone, PartialEq)]
pub struct Query(Vec<Segment>);

#[derive(Debug, Clone, PartialEq)]
struct Segment {
    /// `..`: every value below as well.
    below: bool,
    selectors: Vec<Selector>,
}

#[derive(Debug, Clone, PartialEq)]
enum Selector {
    Name(String),
    Any,
    Index(i64),
    Slice(Option<i64>, Option<i64>, i64),
    Filter(Test),
}

#[derive(Debug, Clone, PartialEq)]
enum Test {
    Or(Vec<Test>),
    And(Vec<Test>),
    Not(Box<Test>),
    Exists(Inner),
    Compare(Operand, Sign, Operand),
}

/// A query inside a filter: from `@` or from `$`.
#[derive(Debug, Clone, PartialEq)]
struct Inner {
    here: bool,
    query: Query,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sign {
    Equal,
    Not,
    Less,
    LessOrEqual,
    More,
    MoreOrEqual,
}

#[derive(Debug, Clone, PartialEq)]
enum Operand {
    Literal(Value),
    Query(Inner),
    /// Characters, items or members.
    Length(Box<Operand>),
    /// How many values a query finds.
    Count(Inner),
    /// The value of a query that finds one.
    Value(Inner),
}

/// What is wrong with a query, and at which character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistake {
    pub at: usize,
    pub what: String,
}

/// What a query found.
#[derive(Debug, Clone, PartialEq)]
pub struct Found<'a> {
    pub node: &'a Node,
    pub steps: Vec<Step>,
}

/// The matches, in the order of the text, and whether there are more.
#[derive(Debug, Clone, PartialEq)]
pub struct Matches<'a> {
    pub found: Vec<Found<'a>>,
    /// Stopped at a limit of matches or of work.
    pub more: bool,
}

impl Query {
    pub fn parse(text: &str) -> Result<Self, Mistake> {
        let chars: Vec<char> = text.trim_end().chars().collect();
        if chars.len() > MAX_QUERY {
            return Err(Mistake {
                at: MAX_QUERY,
                what: format!("longer than {MAX_QUERY} characters"),
            });
        }
        let mut p = Parser {
            chars,
            at: 0,
            depth: 0,
        };
        p.blanks();
        if !p.take('$') {
            return p.fail("a query begins with $");
        }
        let query = p.segments()?;
        p.blanks();
        if p.at < p.chars.len() {
            return p.fail("not expected here");
        }
        Ok(query)
    }

    /// Ask `root`. At most `most` matches, after at most `work` values
    /// looked at.
    pub fn ask<'a>(&self, root: &'a Node, most: usize, work: usize) -> Matches<'a> {
        let mut run = Run {
            root,
            work,
            over: false,
        };
        let mut found = run.query(self, root, Vec::new());
        let more = run.over || found.len() > most;
        found.truncate(most);
        Matches { found, more }
    }
}

struct Run<'a> {
    root: &'a Node,
    work: usize,
    over: bool,
}

impl<'a> Run<'a> {
    fn spend(&mut self) -> bool {
        self.over |= self.work == 0;
        self.work = self.work.saturating_sub(1);
        !self.over
    }

    fn query(&mut self, query: &Query, from: &'a Node, steps: Vec<Step>) -> Vec<Found<'a>> {
        let mut now = vec![Found { node: from, steps }];
        for segment in &query.0 {
            let mut next = Vec::new();
            for found in now {
                if segment.below {
                    self.below(segment, found, 0, &mut next);
                } else {
                    self.select(segment, &found, &mut next);
                }
            }
            now = next;
        }
        now
    }

    fn below(&mut self, segment: &Segment, at: Found<'a>, depth: usize, out: &mut Vec<Found<'a>>) {
        if depth > MAX_DEPTH {
            self.over = true;
        }
        if !self.spend() {
            return;
        }
        self.select(segment, &at, out);
        for child in children(&at) {
            if child.node.value.is_container() {
                self.below(segment, child, depth + 1, out);
            }
        }
    }

    fn select(&mut self, segment: &Segment, at: &Found<'a>, out: &mut Vec<Found<'a>>) {
        for selector in &segment.selectors {
            match selector {
                Selector::Name(name) => {
                    if let Some(node) = at.node.value.get(name) {
                        out.push(at.child(node, Step::Key(name.clone())));
                    }
                }
                Selector::Any => {
                    for child in children(at) {
                        if !self.spend() {
                            return;
                        }
                        out.push(child);
                    }
                }
                Selector::Index(i) => {
                    if let Value::List(items) = &at.node.value
                        && let Some(i) = index(*i, items.len())
                    {
                        out.push(at.child(&items[i], Step::Index(i)));
                    }
                }
                Selector::Slice(from, to, by) => {
                    if let Value::List(items) = &at.node.value {
                        for i in slice(*from, *to, *by, items.len()) {
                            if !self.spend() {
                                return;
                            }
                            out.push(at.child(&items[i], Step::Index(i)));
                        }
                    }
                }
                Selector::Filter(test) => {
                    for child in children(at) {
                        if !self.spend() {
                            return;
                        }
                        // What a stopped question would say is not an answer.
                        if self.holds(test, child.node) && !self.over {
                            out.push(child);
                        }
                    }
                }
            }
        }
    }

    fn inner(&mut self, inner: &Inner, here: &'a Node) -> Vec<Found<'a>> {
        let from = if inner.here { here } else { self.root };
        self.query(&inner.query, from, Vec::new())
    }

    fn holds(&mut self, test: &Test, here: &'a Node) -> bool {
        match test {
            Test::Or(tests) => tests.iter().any(|t| self.holds(t, here)),
            Test::And(tests) => tests.iter().all(|t| self.holds(t, here)),
            Test::Not(t) => !self.holds(t, here),
            Test::Exists(inner) => !self.inner(inner, here).is_empty(),
            Test::Compare(a, sign, b) => {
                let (a, b) = (self.operand(a, here), self.operand(b, here));
                compare(a.as_ref(), *sign, b.as_ref())
            }
        }
    }

    /// None is the RFC's "Nothing".
    fn operand(&mut self, operand: &Operand, here: &'a Node) -> Option<Value> {
        match operand {
            Operand::Literal(value) => Some(value.clone()),
            Operand::Query(inner) | Operand::Value(inner) => {
                let found = self.inner(inner, here);
                match &found[..] {
                    [one] => Some(one.node.value.clone()),
                    _ => None,
                }
            }
            Operand::Count(inner) => {
                let n = self.inner(inner, here).len();
                Some(Value::Number(n.to_string()))
            }
            Operand::Length(of) => {
                let n = match self.operand(of, here)? {
                    Value::Text(t) => t.chars().count(),
                    Value::List(l) => l.len(),
                    Value::Map(m) => m.len(),
                    _ => return None,
                };
                Some(Value::Number(n.to_string()))
            }
        }
    }
}

fn compare(a: Option<&Value>, sign: Sign, b: Option<&Value>) -> bool {
    let equal = match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => same(a, b),
        _ => false,
    };
    let less = |a: Option<&Value>, b: Option<&Value>| match (a, b) {
        (Some(Value::Number(a)), Some(Value::Number(b))) => {
            !same_number(a, b) && order(a, b) == Some(Ordering::Less)
        }
        (Some(Value::Text(a) | Value::DateTime(a)), Some(Value::Text(b) | Value::DateTime(b))) => {
            a < b
        }
        _ => false,
    };
    match sign {
        Sign::Equal => equal,
        Sign::Not => !equal,
        Sign::Less => less(a, b),
        Sign::LessOrEqual => equal || less(a, b),
        Sign::More => less(b, a),
        Sign::MoreOrEqual => equal || less(b, a),
    }
}

fn order(a: &str, b: &str) -> Option<Ordering> {
    match (a.parse::<i128>(), b.parse::<i128>()) {
        (Ok(a), Ok(b)) => Some(a.cmp(&b)),
        _ => a.parse::<f64>().ok()?.partial_cmp(&b.parse::<f64>().ok()?),
    }
}

impl<'a> Found<'a> {
    fn child(&self, node: &'a Node, step: Step) -> Self {
        let mut steps = self.steps.clone();
        steps.push(step);
        Self { node, steps }
    }
}

fn children<'a>(at: &Found<'a>) -> impl Iterator<Item = Found<'a>> + use<'a> {
    let (list, map): (&'a [Node], &'a [(String, Node)]) = match &at.node.value {
        Value::List(items) => (items, &[]),
        Value::Map(members) => (&[], members),
        _ => (&[], &[]),
    };
    let steps = at.steps.clone();
    let of = Found {
        node: at.node,
        steps,
    };
    let again = of.clone();
    (list.iter().enumerate())
        .map(move |(i, n)| of.child(n, Step::Index(i)))
        .chain(
            map.iter()
                .map(move |(k, n)| again.child(n, Step::Key(k.clone()))),
        )
}

fn index(i: i64, len: usize) -> Option<usize> {
    let i = if i < 0 { i + len as i64 } else { i };
    usize::try_from(i).ok().filter(|i| *i < len)
}

/// RFC 9535, 2.3.4.2.2.
fn slice(from: Option<i64>, to: Option<i64>, by: i64, len: usize) -> Vec<usize> {
    let len = len as i64;
    let norm = |i: i64| if i < 0 { i + len } else { i };
    let mut out = Vec::new();
    if by > 0 {
        let mut i = norm(from.unwrap_or(0)).clamp(0, len);
        let end = norm(to.unwrap_or(len)).clamp(0, len);
        while i < end {
            out.push(i as usize);
            i = i.saturating_add(by);
        }
    } else if by < 0 {
        let mut i = from.map_or(len - 1, norm).clamp(-1, len - 1);
        let end = to.map_or(-1, |t| norm(t).clamp(-1, len - 1));
        while i > end {
            out.push(i as usize);
            i = i.saturating_add(by);
        }
    }
    out
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    depth: usize,
}

type Parsed<T> = Result<T, Mistake>;

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn take(&mut self, c: char) -> bool {
        let is = self.peek() == Some(c);
        self.at += usize::from(is);
        is
    }

    fn take_all(&mut self, text: &str) -> bool {
        let is = text
            .chars()
            .enumerate()
            .all(|(i, c)| self.chars.get(self.at + i) == Some(&c));
        if is {
            self.at += text.chars().count();
        }
        is
    }

    fn blanks(&mut self) {
        while self.peek().is_some_and(|c| " \t\n\r".contains(c)) {
            self.at += 1;
        }
    }

    fn fail<T>(&self, what: &str) -> Parsed<T> {
        Err(Mistake {
            at: self.at,
            what: what.to_owned(),
        })
    }

    fn need(&mut self, c: char) -> Parsed<()> {
        self.blanks();
        if self.take(c) {
            Ok(())
        } else {
            self.fail(&format!("{c} is missing"))
        }
    }

    fn deeper<T>(&mut self, then: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.fail("nested too deeply");
        }
        let out = then(self);
        self.depth -= 1;
        out
    }

    fn segments(&mut self) -> Parsed<Query> {
        let mut out = Vec::new();
        loop {
            let before = self.at;
            self.blanks();
            if self.take_all("..") {
                let selectors = if self.peek() == Some('[') {
                    self.brackets()?
                } else {
                    vec![self.short()?]
                };
                out.push(Segment {
                    below: true,
                    selectors,
                });
            } else if self.take('.') {
                out.push(Segment {
                    below: false,
                    selectors: vec![self.short()?],
                });
            } else if self.peek() == Some('[') {
                out.push(Segment {
                    below: false,
                    selectors: self.brackets()?,
                });
            } else {
                self.at = before;
                return Ok(Query(out));
            }
        }
    }

    /// `name` or `*`.
    fn short(&mut self) -> Parsed<Selector> {
        if self.take('*') {
            return Ok(Selector::Any);
        }
        let start = self.at;
        while self.peek().is_some_and(|c| {
            c == '_' || c.is_ascii_alphabetic() || !c.is_ascii() || {
                self.at > start && c.is_ascii_digit()
            }
        }) {
            self.at += 1;
        }
        if start == self.at {
            return self.fail("a name or * is missing; other names stand in ['quotes']");
        }
        Ok(Selector::Name(self.chars[start..self.at].iter().collect()))
    }

    fn brackets(&mut self) -> Parsed<Vec<Selector>> {
        self.need('[')?;
        let mut out = Vec::new();
        loop {
            self.blanks();
            out.push(match self.peek() {
                Some('\'' | '"') => Selector::Name(self.quoted()?),
                Some('*') => {
                    self.at += 1;
                    Selector::Any
                }
                Some('?') => {
                    self.at += 1;
                    Selector::Filter(self.deeper(Self::or)?)
                }
                Some(c) if c == ':' || c == '-' || c.is_ascii_digit() => self.index_or_slice()?,
                _ => return self.fail("a name in quotes, a number, * or ? is missing"),
            });
            self.blanks();
            if self.take(']') {
                return Ok(out);
            }
            if !self.take(',') {
                return self.fail("] or , is missing");
            }
        }
    }

    fn whole(&mut self) -> Parsed<Option<i64>> {
        let start = self.at;
        self.take('-');
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        if start == self.at {
            return Ok(None);
        }
        let text: String = self.chars[start..self.at].iter().collect();
        let digits = text.trim_start_matches('-');
        let value = text.parse::<i64>().ok();
        match value.filter(|v| v.unsigned_abs() < 1 << 53) {
            Some(v) if digits.len() == 1 && text != "-0" || !digits.starts_with('0') => Ok(Some(v)),
            _ => self.fail("not a whole number that a query can have"),
        }
    }

    fn index_or_slice(&mut self) -> Parsed<Selector> {
        let from = self.whole()?;
        self.blanks();
        if !self.take(':') {
            return match from {
                Some(i) => Ok(Selector::Index(i)),
                None => self.fail("a number is missing"),
            };
        }
        self.blanks();
        let to = self.whole()?;
        self.blanks();
        let mut by = 1;
        if self.take(':') {
            self.blanks();
            by = self.whole()?.unwrap_or(1);
        }
        Ok(Selector::Slice(from, to, by))
    }

    fn quoted(&mut self) -> Parsed<String> {
        let quote = self.chars[self.at];
        self.at += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else {
                return self.fail("the closing quote is missing");
            };
            self.at += 1;
            if c == quote {
                return Ok(out);
            }
            if c != '\\' {
                if c < ' ' {
                    return self.fail("a control character has to be written with \\");
                }
                out.push(c);
                continue;
            }
            let c = self.peek();
            self.at += 1;
            out.push(match c {
                Some('b') => '\u{8}',
                Some('f') => '\u{c}',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some(c @ ('/' | '\\')) => c,
                Some(c) if c == quote => c,
                Some('u') => self.unicode()?,
                _ => return self.fail("not known after \\"),
            });
        }
    }

    fn unicode(&mut self) -> Parsed<char> {
        let first = self.four()?;
        let code = if (0xd800..0xdc00).contains(&first) && self.take_all("\\u") {
            let second = self.four()?;
            if !(0xdc00..0xe000).contains(&second) {
                return self.fail("not a character");
            }
            0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
        } else {
            first
        };
        match char::from_u32(code) {
            Some(c) => Ok(c),
            None => self.fail("not a character"),
        }
    }

    fn four(&mut self) -> Parsed<u32> {
        let mut out = 0;
        for _ in 0..4 {
            let Some(d) = self.peek().and_then(|c| c.to_digit(16)) else {
                return self.fail("four hex digits follow \\u");
            };
            self.at += 1;
            out = out << 4 | d;
        }
        Ok(out)
    }

    fn or(&mut self) -> Parsed<Test> {
        let mut tests = vec![self.and()?];
        loop {
            self.blanks();
            if !self.take_all("||") {
                break;
            }
            tests.push(self.and()?);
        }
        Ok(one_or(tests, Test::Or))
    }

    fn and(&mut self) -> Parsed<Test> {
        let mut tests = vec![self.basic()?];
        loop {
            self.blanks();
            if !self.take_all("&&") {
                break;
            }
            tests.push(self.basic()?);
        }
        Ok(one_or(tests, Test::And))
    }

    fn basic(&mut self) -> Parsed<Test> {
        self.blanks();
        if self.take('!') {
            self.blanks();
            let test = if self.take('(') {
                let test = self.deeper(Self::or)?;
                self.need(')')?;
                test
            } else {
                match self.inner()? {
                    Some(inner) => Test::Exists(inner),
                    None => return self.fail("@, $ or ( is missing after !"),
                }
            };
            return Ok(Test::Not(Box::new(test)));
        }
        if self.take('(') {
            let test = self.deeper(Self::or)?;
            self.need(')')?;
            return Ok(test);
        }
        let start = self.at;
        let left = self.operand()?;
        self.blanks();
        let Some(sign) = self.sign() else {
            return match left {
                Operand::Query(inner) => Ok(Test::Exists(inner)),
                _ => self.fail("a comparison is missing"),
            };
        };
        self.single(&left, start)?;
        self.blanks();
        let start = self.at;
        let right = self.operand()?;
        self.single(&right, start)?;
        Ok(Test::Compare(left, sign, right))
    }

    /// Only a query that finds at most one value can be compared.
    fn single(&self, operand: &Operand, at: usize) -> Parsed<()> {
        let Operand::Query(inner) = operand else {
            return Ok(());
        };
        let one = inner.query.0.iter().all(|s| {
            !s.below && matches!(s.selectors[..], [Selector::Name(_) | Selector::Index(_)])
        });
        if one {
            return Ok(());
        }
        Err(Mistake {
            at,
            what: "this can find several values; compare one, or use count()".to_owned(),
        })
    }

    fn sign(&mut self) -> Option<Sign> {
        [
            ("==", Sign::Equal),
            ("!=", Sign::Not),
            ("<=", Sign::LessOrEqual),
            (">=", Sign::MoreOrEqual),
            ("<", Sign::Less),
            (">", Sign::More),
        ]
        .into_iter()
        .find_map(|(text, sign)| self.take_all(text).then_some(sign))
    }

    fn inner(&mut self) -> Parsed<Option<Inner>> {
        let here = match self.peek() {
            Some('@') => true,
            Some('$') => false,
            _ => return Ok(None),
        };
        self.at += 1;
        let query = self.deeper(Self::segments)?;
        Ok(Some(Inner { here, query }))
    }

    fn operand(&mut self) -> Parsed<Operand> {
        if let Some(inner) = self.inner()? {
            return Ok(Operand::Query(inner));
        }
        let literal = |v| Ok(Operand::Literal(v));
        match self.peek() {
            Some('\'' | '"') => return literal(Value::Text(self.quoted()?)),
            Some(c) if c == '-' || c.is_ascii_digit() => return self.number(),
            _ => {}
        }
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        {
            self.at += 1;
        }
        let word: String = self.chars[start..self.at].iter().collect();
        match &*word {
            "true" => literal(Value::Bool(true)),
            "false" => literal(Value::Bool(false)),
            "null" => literal(Value::Null),
            "length" | "count" | "value" => {
                if !self.take('(') {
                    return self.fail("( is missing");
                }
                self.blanks();
                let out = if word == "length" {
                    let at = self.at;
                    let of = self.deeper(Self::operand)?;
                    self.single(&of, at)?;
                    Operand::Length(Box::new(of))
                } else {
                    match self.inner()? {
                        Some(i) if word == "count" => Operand::Count(i),
                        Some(i) => Operand::Value(i),
                        None => return self.fail("a query is missing"),
                    }
                };
                self.need(')')?;
                Ok(out)
            }
            "match" | "search" => {
                self.at = start;
                self.fail("match() and search() are not supported here")
            }
            _ => {
                self.at = start;
                self.fail("a value to compare is missing")
            }
        }
    }

    fn number(&mut self) -> Parsed<Operand> {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || "+-.eE".contains(c))
        {
            self.at += 1;
        }
        let text: String = self.chars[start..self.at].iter().collect();
        // JSON's numbers are the query's numbers.
        if serde_json::from_str::<serde_json::Number>(&text).is_err() {
            self.at = start;
            return self.fail("not a number");
        }
        Ok(Operand::Literal(Value::Number(text)))
    }
}

fn one_or(mut tests: Vec<Test>, many: fn(Vec<Test>) -> Test) -> Test {
    if tests.len() == 1 {
        tests.remove(0)
    } else {
        many(tests)
    }
}
