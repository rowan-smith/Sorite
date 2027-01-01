//! The icon set (UI-002): the reference prototype's outline icons, as SVG
//! path data on a 24-unit grid, drawn with one stroke weight
//! ([`super::tokens::Shape::icon_stroke`]) and tinted from the tokens. A
//! host draws the polylines [`outline`] returns; nothing is rasterised
//! from a font, so no icon can be missing.
//!
//! Origin: the owner's prototype `docs/static/design/sorite-ui-prototype.html`
//! (owner decision 2026-12-11), under the project's licence. Icons the
//! inventory needs and the prototype lacks are drawn here in the same
//! style (marked "Sorite" below).

use std::collections::HashMap;
use std::sync::OnceLock;

/// An icon of the set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Icon {
    Menu,
    Folder,
    Search,
    Git,
    Play,
    Bug,
    Settings,
    Database,
    Bell,
    Terminal,
    Alert,
    Chevron,
    Down,
    /// Chevron up (Move Up in reorderable lists).
    Up,
    Plus,
    Minus,
    Refresh,
    Target,
    Files,
    Collapse,
    More,
    Close,
    Check,
    Shield,
    Layers,
    File,
    Box,
    Table,
    Stop,
    Pause,
    Arrow,
    External,
    Keyboard,
    Sun,
    Code,
    Filter,
    Info,
    Eye,
    Clock,
    // Sorite additions in the same style.
    Output,
    Tasks,
    Sparkle,
    Pin,
    Bookmark,
    Split,
    StepOver,
    StepInto,
    StepOut,
    Restart,
    Outline,
    Extensions,
    Problems,
}

impl Icon {
    pub const ALL: &[Icon] = &[
        Icon::Menu,
        Icon::Folder,
        Icon::Search,
        Icon::Git,
        Icon::Play,
        Icon::Bug,
        Icon::Settings,
        Icon::Database,
        Icon::Bell,
        Icon::Terminal,
        Icon::Alert,
        Icon::Chevron,
        Icon::Down,
        Icon::Up,
        Icon::Plus,
        Icon::Minus,
        Icon::Refresh,
        Icon::Target,
        Icon::Files,
        Icon::Collapse,
        Icon::More,
        Icon::Close,
        Icon::Check,
        Icon::Shield,
        Icon::Layers,
        Icon::File,
        Icon::Box,
        Icon::Table,
        Icon::Stop,
        Icon::Pause,
        Icon::Arrow,
        Icon::External,
        Icon::Keyboard,
        Icon::Sun,
        Icon::Code,
        Icon::Filter,
        Icon::Info,
        Icon::Eye,
        Icon::Clock,
        Icon::Output,
        Icon::Tasks,
        Icon::Sparkle,
        Icon::Pin,
        Icon::Bookmark,
        Icon::Split,
        Icon::StepOver,
        Icon::StepInto,
        Icon::StepOut,
        Icon::Restart,
        Icon::Outline,
        Icon::Extensions,
        Icon::Problems,
    ];

    /// The icon's name, as the appearance resolver's glyphs are named
    /// (`step-over`).
    pub fn name(self) -> &'static str {
        match self {
            Icon::Menu => "menu",
            Icon::Folder => "folder",
            Icon::Search => "search",
            Icon::Git => "git",
            Icon::Play => "play",
            Icon::Bug => "bug",
            Icon::Settings => "settings",
            Icon::Database => "database",
            Icon::Bell => "bell",
            Icon::Terminal => "terminal",
            Icon::Alert => "alert",
            Icon::Chevron => "chevron",
            Icon::Down => "down",
            Icon::Up => "up",
            Icon::Plus => "plus",
            Icon::Minus => "minus",
            Icon::Refresh => "refresh",
            Icon::Target => "target",
            Icon::Files => "files",
            Icon::Collapse => "collapse",
            Icon::More => "more",
            Icon::Close => "close",
            Icon::Check => "check",
            Icon::Shield => "shield",
            Icon::Layers => "layers",
            Icon::File => "file",
            Icon::Box => "box",
            Icon::Table => "table",
            Icon::Stop => "stop",
            Icon::Pause => "pause",
            Icon::Arrow => "arrow",
            Icon::External => "external",
            Icon::Keyboard => "keyboard",
            Icon::Sun => "sun",
            Icon::Code => "code",
            Icon::Filter => "filter",
            Icon::Info => "info",
            Icon::Eye => "eye",
            Icon::Clock => "clock",
            Icon::Output => "output",
            Icon::Tasks => "tasks",
            Icon::Sparkle => "sparkle",
            Icon::Pin => "pin",
            Icon::Bookmark => "bookmark",
            Icon::Split => "split",
            Icon::StepOver => "step-over",
            Icon::StepInto => "step-into",
            Icon::StepOut => "step-out",
            Icon::Restart => "restart",
            Icon::Outline => "outline",
            Icon::Extensions => "extensions",
            Icon::Problems => "problems",
        }
    }

    /// The SVG path data (24 × 24 grid).
    pub fn path(self) -> &'static str {
        match self {
            Icon::Menu => "M4 6h16M4 12h16M4 18h16",
            Icon::Folder => {
                "M3 7V5a2 2 0 0 1 2-2h4l2 3h8a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z"
            }
            Icon::Search => "M21 21l-5-5M18 10a8 8 0 1 1-16 0 8 8 0 0 1 16 0Z",
            Icon::Git => {
                "M6 6v12M18 6v3a6 6 0 0 1-6 6H6M6 2a2 2 0 1 0 0 4 2 2 0 0 0 0-4ZM6 18a2 2 0 1 0 0 4 2 2 0 0 0 0-4ZM18 2a2 2 0 1 0 0 4 2 2 0 0 0 0-4Z"
            }
            Icon::Play => "m8 5 12 7-12 7Z",
            Icon::Bug => {
                "M8 6 5 3m11 3 3-3M8 6h8l2 4v6a6 6 0 0 1-12 0v-6l2-4ZM12 10v12M2 9l4 3m-4 7 4-3m16-7-4 3m4 7-4-3"
            }
            Icon::Settings => {
                "M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8ZM10 2h4l1 3 2 1 3-1 2 4-2 2v2l2 2-2 4-3-1-2 1-1 3h-4l-1-3-2-1-3 1-2-4 2-2v-2L2 9l2-4 3 1 2-1Z"
            }
            Icon::Database => {
                "M3 6c0-2 4-4 9-4s9 2 9 4-4 4-9 4-9-2-9-4Zm0 0v12c0 2 4 4 9 4s9-2 9-4V6M3 12c0 2 4 4 9 4s9-2 9-4"
            }
            Icon::Bell => "M18 8a6 6 0 0 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9M10 21h4",
            Icon::Terminal => "M3 4h18v16H3ZM7 8l4 4-4 4m6 0h4",
            Icon::Alert => "M12 3 2 20h20L12 3Zm0 6v4m0 3v1",
            Icon::Chevron => "m9 5 7 7-7 7",
            Icon::Down => "m6 9 6 6 6-6",
            Icon::Up => "m6 15 6-6 6 6",
            Icon::Plus => "M12 5v14M5 12h14",
            Icon::Minus => "M5 12h14",
            Icon::Refresh => "M20 8A8 8 0 0 0 6 5L3 8m0-5v5h5m-4 8a8 8 0 0 0 14 3l3-3m0 5v-5h-5",
            Icon::Target => "M12 2v4m0 12v4M2 12h4m12 0h4M12 6a6 6 0 1 0 0 12 6 6 0 0 0 0-12Z",
            Icon::Files => "M8 3h12v16H8ZM4 7v15h12",
            Icon::Collapse => "M5 8h14M5 12h14M5 16h14",
            Icon::More => "M5 12h.01M12 12h.01M19 12h.01",
            Icon::Close => "m6 6 12 12M18 6 6 18",
            Icon::Check => "m5 12 4 4L19 6",
            Icon::Shield => "M12 2 3 6v6c0 5 5 8 9 10 4-2 9-5 9-10V6L12 2Zm-4 10 3 3 5-6",
            Icon::Layers => "m3 7 9-5 9 5-9 5-9-5Zm0 5 9 5 9-5m-18 5 9 5 9-5",
            Icon::File => "M5 3h9l5 5v13H5ZM14 3v5h5",
            Icon::Box => "m3 7 9-5 9 5v10l-9 5-9-5V7Zm0 0 9 5 9-5m-9 5v10",
            Icon::Table => "M3 4h18v16H3ZM3 10h18M3 15h18M10 4v16",
            Icon::Stop => "M6 6h12v12H6Z",
            Icon::Pause => "M9 5v14m6-14v14",
            Icon::Arrow => "m6 8 6 6 6-6M12 3v11m-7 5h14",
            Icon::External => "M13 5h6v6m0-6-9 9M19 13v7H4V5h7",
            Icon::Keyboard => "M3 6h18v12H3ZM6 10h1m3 0h1m3 0h1m3 0h1M6 14h12",
            Icon::Sun => {
                "M12 2v3m0 14v3M2 12h3m14 0h3M5 5l2 2m10 10 2 2M5 19l2-2M17 7l2-2M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10Z"
            }
            Icon::Code => "m8 6-6 6 6 6m8-12 6 6-6 6m-3-15-2 18",
            Icon::Filter => "M3 5h18l-7 8v6l-4-2v-4Z",
            Icon::Info => "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm0 9v6m0-10v1",
            Icon::Eye => {
                "M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12Zm10-3a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z"
            }
            Icon::Clock => "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm0 4v6l4 2",
            // Sorite additions.
            Icon::Output => "M4 4h16v16H4ZM8 9h8M8 13h8M8 17h5",
            Icon::Tasks => "M9 6h11M9 12h11M9 18h11M4 5l1 1 2-2M4 11l1 1 2-2M4 17l1 1 2-2",
            Icon::Sparkle => "M12 3l2 6 6 2-6 2-2 6-2-6-6-2 6-2ZM19 3v4m-2-2h4",
            Icon::Bookmark => "M7 3h10v18l-5-4-5 4V3Z",
            Icon::Pin => "M9 3h6l-1 6 4 4H6l4-4-1-6ZM12 13v8",
            Icon::Split => "M3 4h18v16H3ZM12 4v16",
            Icon::StepOver => "M4 14a8 8 0 0 1 15-4m1-5v5h-5M12 18h.01",
            Icon::StepInto => "M12 3v12m-5-5 5 5 5-5M12 20h.01",
            Icon::StepOut => "M12 15V3m-5 5 5-5 5 5M12 20h.01",
            Icon::Restart => "M4 12a8 8 0 1 0 3-6L4 9m0-5v5h5",
            Icon::Outline => "M4 6h3M4 12h3M4 18h3M10 6h10M13 12h7M13 18h7",
            Icon::Extensions => "M4 4h7v7H4ZM13 4h7v7h-7ZM4 13h7v7H4ZM17 13v7m-3.5-3.5h7",
            Icon::Problems => "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20ZM9 9l6 6m0-6-6 6",
        }
    }
}

/// Polylines of an icon in grid units (0 to 24). Built once per icon.
pub fn outline(icon: Icon) -> &'static [Vec<[f32; 2]>] {
    static CACHE: OnceLock<HashMap<Icon, Vec<Vec<[f32; 2]>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        Icon::ALL
            .iter()
            .map(|i| (*i, parse(i.path()).unwrap_or_default()))
            .collect()
    });
    cache.get(&icon).map_or(&[], Vec::as_slice)
}

/// The Sorite mark: three stacked layers, each a filled quadrilateral on
/// a 28-unit grid, darkest at the bottom, with their reference colours.
pub const MARK: [([[f32; 2]; 4], [u8; 3]); 3] = [
    (
        [[4.0, 19.0], [14.0, 24.0], [24.0, 19.0], [14.0, 14.0]],
        [0x43, 0x6c, 0xc1],
    ),
    (
        [[4.0, 13.0], [14.0, 18.0], [24.0, 13.0], [14.0, 8.0]],
        [0x6e, 0x9b, 0xf0],
    ),
    (
        [[4.0, 7.0], [14.0, 12.0], [24.0, 7.0], [14.0, 2.0]],
        [0xa5, 0xc4, 0xff],
    ),
];

/// The line beside the mark.
pub const TAGLINE: &str = "Intelligence by design";

/// Segments a curve or arc is flattened into.
const CURVE_STEPS: usize = 12;

/// Parse SVG path data (M, L, H, V, C, S, Q, T, A, Z, absolute and
/// relative) into polylines. Curves and arcs are flattened.
pub fn parse(d: &str) -> Result<Vec<Vec<[f32; 2]>>, String> {
    let mut lines: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut tokens = Tokens::new(d);
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut start_x, mut start_y) = (0.0f32, 0.0f32);
    let mut last_ctrl: Option<(char, f32, f32)> = None;
    let mut cmd = None;
    while let Some(tok) = tokens.peek() {
        let c = match tok {
            Tok::Cmd(c) => {
                tokens.next();
                cmd = Some(c);
                c
            }
            Tok::Num(_) => match cmd {
                // Numbers after a moveto are linetos.
                Some('M') => 'L',
                Some('m') => 'l',
                Some(c) if c != 'Z' && c != 'z' => c,
                _ => return Err(format!("number without a command in {d}")),
            },
        };
        let rel = c.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        let mut num = || {
            tokens
                .num()
                .ok_or_else(|| format!("missing number after {c} in {d}"))
        };
        match c.to_ascii_uppercase() {
            'M' => {
                x = ox + num()?;
                y = oy + num()?;
                start_x = x;
                start_y = y;
                lines.push(vec![[x, y]]);
                cmd = Some(if rel { 'l' } else { 'L' });
                last_ctrl = None;
            }
            'L' => {
                x = ox + num()?;
                y = oy + num()?;
                push(&mut lines, x, y);
                last_ctrl = None;
            }
            'H' => {
                x = ox + num()?;
                push(&mut lines, x, y);
                last_ctrl = None;
            }
            'V' => {
                y = oy + num()?;
                push(&mut lines, x, y);
                last_ctrl = None;
            }
            'C' | 'S' => {
                let (x1, y1) = if c.eq_ignore_ascii_case(&'S') {
                    match last_ctrl {
                        Some(('C', cx, cy)) => (2.0 * x - cx, 2.0 * y - cy),
                        _ => (x, y),
                    }
                } else {
                    (ox + num()?, oy + num()?)
                };
                let (x2, y2) = (ox + num()?, oy + num()?);
                let (ex, ey) = (ox + num()?, oy + num()?);
                for i in 1..=CURVE_STEPS {
                    let t = i as f32 / CURVE_STEPS as f32;
                    let u = 1.0 - t;
                    let px = u * u * u * x
                        + 3.0 * u * u * t * x1
                        + 3.0 * u * t * t * x2
                        + t * t * t * ex;
                    let py = u * u * u * y
                        + 3.0 * u * u * t * y1
                        + 3.0 * u * t * t * y2
                        + t * t * t * ey;
                    push(&mut lines, px, py);
                }
                last_ctrl = Some(('C', x2, y2));
                x = ex;
                y = ey;
            }
            'Q' | 'T' => {
                let (x1, y1) = if c.eq_ignore_ascii_case(&'T') {
                    match last_ctrl {
                        Some(('Q', cx, cy)) => (2.0 * x - cx, 2.0 * y - cy),
                        _ => (x, y),
                    }
                } else {
                    (ox + num()?, oy + num()?)
                };
                let (ex, ey) = (ox + num()?, oy + num()?);
                for i in 1..=CURVE_STEPS {
                    let t = i as f32 / CURVE_STEPS as f32;
                    let u = 1.0 - t;
                    push(
                        &mut lines,
                        u * u * x + 2.0 * u * t * x1 + t * t * ex,
                        u * u * y + 2.0 * u * t * y1 + t * t * ey,
                    );
                }
                last_ctrl = Some(('Q', x1, y1));
                x = ex;
                y = ey;
            }
            'A' => {
                let (rx, ry, rot) = (num()?, num()?, num()?);
                let (large, sweep) = (num()? != 0.0, num()? != 0.0);
                let (ex, ey) = (ox + num()?, oy + num()?);
                for [px, py] in arc(x, y, rx, ry, rot, large, sweep, ex, ey) {
                    push(&mut lines, px, py);
                }
                x = ex;
                y = ey;
                last_ctrl = None;
            }
            'Z' => {
                push(&mut lines, start_x, start_y);
                x = start_x;
                y = start_y;
                last_ctrl = None;
                // A new subpath after Z starts where the last one began.
                if let Some(Tok::Num(_)) = tokens.peek() {
                    return Err(format!("number after Z in {d}"));
                }
                if !matches!(tokens.peek(), Some(Tok::Cmd('M' | 'm')) | None) {
                    lines.push(vec![[x, y]]);
                }
            }
            other => return Err(format!("unsupported command {other} in {d}")),
        }
    }
    lines.retain(|l| l.len() > 1);
    Ok(lines)
}

fn push(lines: &mut Vec<Vec<[f32; 2]>>, x: f32, y: f32) {
    match lines.last_mut() {
        Some(line) => line.push([x, y]),
        None => lines.push(vec![[x, y]]),
    }
}

/// Points of an elliptical arc after its start (SVG's endpoint form).
#[allow(clippy::too_many_arguments)]
fn arc(
    x1: f32,
    y1: f32,
    rx: f32,
    ry: f32,
    rotation: f32,
    large: bool,
    sweep: bool,
    x2: f32,
    y2: f32,
) -> Vec<[f32; 2]> {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || (x1 == x2 && y1 == y2) {
        return vec![[x2, y2]];
    }
    let phi = rotation.to_radians();
    let (sin, cos) = phi.sin_cos();
    let dx = (x1 - x2) / 2.0;
    let dy = (y1 - y2) / 2.0;
    let x1p = cos * dx + sin * dy;
    let y1p = -sin * dx + cos * dy;
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut coef = (num / den).max(0.0).sqrt();
    if large == sweep {
        coef = -coef;
    }
    let cxp = coef * rx * y1p / ry;
    let cyp = -coef * ry * x1p / rx;
    let cx = cos * cxp - sin * cyp + (x1 + x2) / 2.0;
    let cy = sin * cxp + cos * cyp + (y1 + y2) / 2.0;
    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| {
        let a = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        if a.is_nan() { 0.0 } else { a }
    };
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let theta = angle(1.0, 0.0, ux, uy);
    let mut delta = angle(ux, uy, vx, vy);
    if !sweep && delta > 0.0 {
        delta -= std::f32::consts::TAU;
    } else if sweep && delta < 0.0 {
        delta += std::f32::consts::TAU;
    }
    let steps = ((delta.abs() / std::f32::consts::FRAC_PI_2) * CURVE_STEPS as f32 / 2.0)
        .ceil()
        .max(2.0) as usize;
    (1..=steps)
        .map(|i| {
            let t = theta + delta * i as f32 / steps as f32;
            let (s, c) = t.sin_cos();
            [
                cos * rx * c - sin * ry * s + cx,
                sin * rx * c + cos * ry * s + cy,
            ]
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tok {
    Cmd(char),
    Num(f32),
}

/// SVG path tokens: commands and numbers (`-2`, `.5`, `1.2.3` is 1.2 and
/// .3, as SVG reads it).
struct Tokens<'a> {
    rest: &'a str,
    peeked: Option<Tok>,
}

impl<'a> Tokens<'a> {
    fn new(d: &'a str) -> Self {
        Self {
            rest: d,
            peeked: None,
        }
    }

    fn peek(&mut self) -> Option<Tok> {
        if self.peeked.is_none() {
            self.peeked = self.read();
        }
        self.peeked
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.peek();
        self.peeked = None;
        t
    }

    fn num(&mut self) -> Option<f32> {
        match self.next()? {
            Tok::Num(n) => Some(n),
            Tok::Cmd(_) => None,
        }
    }

    fn read(&mut self) -> Option<Tok> {
        self.rest = self
            .rest
            .trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        let c = self.rest.chars().next()?;
        if c.is_ascii_alphabetic() {
            self.rest = &self.rest[1..];
            return Some(Tok::Cmd(c));
        }
        let bytes = self.rest.as_bytes();
        let mut end = 0;
        if matches!(bytes.first(), Some(b'-' | b'+')) {
            end = 1;
        }
        let mut dot = false;
        while let Some(&b) = bytes.get(end) {
            match b {
                b'0'..=b'9' => end += 1,
                b'.' if !dot => {
                    dot = true;
                    end += 1;
                }
                _ => break,
            }
        }
        let (text, rest) = self.rest.split_at(end);
        self.rest = rest;
        text.parse().ok().map(Tok::Num)
    }
}

/// The icon a contributed view names (`ide_extensions::COMMAND_ICONS`).
pub fn of_contributed(name: &str) -> Option<Icon> {
    Some(match name {
        "file" => Icon::File,
        "folder" => Icon::Folder,
        "search" => Icon::Search,
        "play" => Icon::Play,
        "debug" => Icon::Bug,
        "stop" => Icon::Stop,
        "gear" => Icon::Settings,
        "history" => Icon::Clock,
        "terminal" => Icon::Terminal,
        "sparkle" => Icon::Sparkle,
        "check" => Icon::Check,
        "close" => Icon::Close,
        "edit" => Icon::Code,
        "copy" => Icon::Files,
        "link" => Icon::External,
        "list" => Icon::Tasks,
        "tag" => Icon::Pin,
        "bookmark" => Icon::Bookmark,
        "beaker" => Icon::Filter,
        _ => return None,
    })
}

/// The icon drawn beside a provenance label (AW-011): never the only sign.
pub fn of_provenance(p: ide_core::ai_references::Provenance) -> Icon {
    use ide_core::ai_references::Provenance;
    match p {
        Provenance::Observed => Icon::Eye,
        Provenance::Authoritative => Icon::Shield,
        Provenance::Derived => Icon::Layers,
        Provenance::Hypothesis => Icon::Sparkle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_parses_and_stays_on_its_grid() {
        for icon in Icon::ALL {
            let lines = parse(icon.path()).unwrap_or_else(|e| panic!("{icon:?}: {e}"));
            assert!(!lines.is_empty(), "{icon:?} draws nothing");
            for p in lines.iter().flatten() {
                assert!(
                    (-0.5..=24.5).contains(&p[0]) && (-0.5..=24.5).contains(&p[1]),
                    "{icon:?} leaves the grid at {p:?}"
                );
            }
            assert!(!outline(*icon).is_empty());
        }
    }

    #[test]
    fn paths_read_like_svg() {
        // Relative moves, implicit linetos and Z.
        let lines = parse("m8 5 12 7-12 7Z").unwrap();
        assert_eq!(
            lines,
            vec![vec![[8.0, 5.0], [20.0, 12.0], [8.0, 19.0], [8.0, 5.0]]]
        );
        // H, V and a second subpath.
        let lines = parse("M3 4h18v16H3ZM3 10h18").unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0][1], [21.0, 4.0]);
        assert_eq!(lines[1], vec![[3.0, 10.0], [21.0, 10.0]]);
        // A half circle of radius 8 ends where it says.
        let lines = parse("M18 10a8 8 0 1 1-16 0").unwrap();
        let end = lines[0].last().unwrap();
        assert!((end[0] - 2.0).abs() < 1e-3 && (end[1] - 10.0).abs() < 1e-3);
        // The arc passes through the bottom of the circle (sweep 1 from right to left).
        assert!(lines[0].iter().any(|p| p[1] > 17.9));
        assert!(parse("M0 0 X1").is_err());
    }

    #[test]
    fn every_icon_is_listed_once() {
        let mut seen = std::collections::BTreeSet::new();
        for icon in Icon::ALL {
            assert!(seen.insert(*icon), "{icon:?} listed twice");
        }
    }
}
