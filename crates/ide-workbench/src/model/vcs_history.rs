//! Version control history and annotations (NF-019): a port of the
//! WebView's `vcsHistoryModel.ts`. The core pages, filters, draws graph
//! lanes and annotates ([`ide_core::vcs::history`]); this keeps what a
//! history tab shows (selection, the filter being typed), turns lanes into
//! line segments, picks the rows to draw, moves the selection by key, and
//! words dates and annotation labels. Nothing here reads a repository.

use std::collections::HashMap;
use std::ops::Range;

use ide_core::vcs::history::{HistoryView, LineOrigin};
use ide_vcs::{AnnotatedRevision, GraphRow, HistoryFilter, HistoryScope, RevisionRef};

/// Rows past the last shown one that make the list read the next page.
const MORE_MARGIN: usize = 20;
/// Rows drawn above and below the visible ones.
pub const OVERSCAN: usize = 8;

/// One line of a graph row in lane units: `x` is a lane's centre
/// (`column + 0.5`), `y` runs from 0 (top of the row) to 1 (bottom).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub from: (f32, f32),
    pub to: (f32, f32),
}

fn x(column: u16) -> f32 {
    f32::from(column) + 0.5
}

/// The lines of one row (`graphPaths`): into the node from the children
/// above, out of it to the parents below, and lanes passing by; and the
/// node's centre.
pub fn graph_segments(row: &GraphRow) -> (Vec<Segment>, (f32, f32)) {
    let mid = 0.5;
    let node = (x(row.column), mid);
    let mut out = Vec::with_capacity(row.up.len() + row.down.len() + row.through.len());
    for &c in &row.up {
        out.push(Segment {
            from: (x(c), 0.0),
            to: node,
        });
    }
    for &c in &row.down {
        out.push(Segment {
            from: node,
            to: (x(c), 1.0),
        });
    }
    for &(a, b) in &row.through {
        out.push(Segment {
            from: (x(a), 0.0),
            to: (x(b), 1.0),
        });
    }
    (out, node)
}

/// How many lanes wide the graph of `rows` is.
pub fn graph_lanes(rows: &[GraphRow]) -> usize {
    rows.iter()
        .map(|r| {
            let lanes =
                r.up.iter()
                    .chain(&r.down)
                    .copied()
                    .chain(r.through.iter().flat_map(|&(a, b)| [a, b]));
            lanes.fold(r.column, u16::max)
        })
        .max()
        .map_or(0, |m| usize::from(m) + 1)
}

/// The rows to draw for a scroll position (`visibleRows`), with
/// [`OVERSCAN`] more above and below.
pub fn visible_rows(top: f32, height: f32, count: usize, row: f32) -> Range<usize> {
    if row <= 0.0 {
        return 0..0;
    }
    let first = (top / row).floor().max(0.0) as usize;
    let last = ((top + height) / row).ceil().max(0.0) as usize;
    first.saturating_sub(OVERSCAN).min(count)..(last + OVERSCAN).min(count)
}

/// A key the revision list answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Down,
    Up,
    PageDown,
    PageUp,
    Home,
    End,
}

/// The selected row after a key (`moveSelection`); `None` in an empty
/// list.
pub fn move_selection(key: Move, current: usize, count: usize, page: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let last = count - 1;
    Some(match key {
        Move::Down => (current + 1).min(last),
        Move::Up => current.saturating_sub(1),
        Move::PageDown => (current + page).min(last),
        Move::PageUp => current.saturating_sub(page),
        Move::Home => 0,
        Move::End => last,
    })
}

/// Whether to read the next page (`wantsMore`): the selection or the
/// list's end is near what is held, and the core can read more.
pub fn wants_more(view: &HistoryView, last_shown: usize) -> bool {
    view.more && !view.loading && !view.capped && last_shown + MORE_MARGIN >= view.revisions.len()
}

/// Days since 1970-01-01 to a civil date (proleptic Gregorian, UTC).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The day of `seconds` since the epoch, `YYYY-MM-DD` (UTC).
pub fn day(seconds: i64) -> String {
    let (y, m, d) = civil(seconds.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

/// A date for people (`formatTime`): relative when recent, else the day.
pub fn format_time(seconds: i64, now: i64) -> String {
    let diff = (now - seconds).max(0);
    match diff {
        d if d < 60 => "just now".into(),
        d if d < 3_600 => format!("{} min ago", d / 60),
        d if d < 86_400 => format!("{} h ago", d / 3_600),
        d if d < 86_400 * 30 => format!("{} d ago", d / 86_400),
        _ => day(seconds),
    }
}

/// A full date and time (`fullTime`): `YYYY-MM-DD HH:MM UTC`.
pub fn full_time(seconds: i64) -> String {
    let secs = seconds.rem_euclid(86_400);
    format!(
        "{} {:02}:{:02} UTC",
        day(seconds),
        secs / 3_600,
        secs % 3_600 / 60
    )
}

/// What an annotated line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelKind {
    Revision,
    Uncommitted,
    Unsaved,
}

/// What one annotated line shows (`annotationLabels`): only the first
/// line of a run from the same origin carries text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationLabel {
    pub kind: LabelKind,
    pub start: bool,
    pub text: String,
    pub title: String,
    /// Index into the annotation's revisions.
    pub revision: Option<usize>,
}

/// Labels for annotated lines.
pub fn annotation_labels(
    lines: &[LineOrigin],
    revisions: &[AnnotatedRevision],
    now: i64,
) -> Vec<AnnotationLabel> {
    let mut out = Vec::with_capacity(lines.len());
    let mut previous = None;
    for &line in lines {
        let start = Some(line) != previous;
        previous = Some(line);
        let text = |t: &str| if start { t.to_owned() } else { String::new() };
        out.push(match line {
            LineOrigin::Unsaved => AnnotationLabel {
                kind: LabelKind::Unsaved,
                start,
                text: text("Unsaved"),
                title: "Changed in the editor, not saved".into(),
                revision: None,
            },
            LineOrigin::Revision(i) if revisions.get(i as usize).is_some() => {
                let r = &revisions[i as usize];
                AnnotationLabel {
                    kind: LabelKind::Revision,
                    start,
                    text: text(&format!(
                        "{} {} {}",
                        r.short_id,
                        r.author,
                        format_time(r.time, now)
                    )),
                    title: format!(
                        "{} · {} · {}\n{}",
                        r.short_id,
                        r.author,
                        full_time(r.time),
                        r.subject
                    ),
                    revision: Some(i as usize),
                }
            }
            LineOrigin::Revision(_) | LineOrigin::Uncommitted => AnnotationLabel {
                kind: LabelKind::Uncommitted,
                start,
                text: text("Not committed"),
                title: "Saved, but not in any revision yet".into(),
                revision: None,
            },
        });
    }
    out
}

/// Labels for a file annotated at a revision (no editor, so no unsaved
/// lines): `None` lines are not in any revision.
pub fn revision_labels(
    lines: &[Option<u32>],
    revisions: &[AnnotatedRevision],
    now: i64,
) -> Vec<AnnotationLabel> {
    let origins: Vec<LineOrigin> = lines
        .iter()
        .map(|l| l.map_or(LineOrigin::Uncommitted, LineOrigin::Revision))
        .collect();
    annotation_labels(&origins, revisions, now)
}

/// A ref beside a revision: its name, and whether the working copy is on
/// it. The kind is the provider's (`git.branch`, …).
pub fn ref_badge(r: &RevisionRef) -> String {
    if r.current {
        format!("{} (current)", r.name)
    } else {
        r.name.clone()
    }
}

/// The tab's title: what the history is of.
pub fn title(view: &HistoryView) -> String {
    let repo = view.repo_root.file_name().map_or_else(
        || view.repo_root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    match &view.scope {
        HistoryScope::Repository => format!("History of {repo}"),
        HistoryScope::Path { path, .. } => {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            format!("History of {name} ({repo})")
        }
        HistoryScope::Lines { path, name, .. } => {
            let file = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            format!("History of {name} in {file}")
        }
    }
}

/// The line under the list (`role="status"` in the WebView).
pub fn status(view: &HistoryView) -> String {
    if let Some(e) = &view.error {
        return e.clone();
    }
    let n = view.revisions.len();
    if view.loading {
        "Loading…".into()
    } else if n == 0 {
        "No revisions".into()
    } else if view.capped {
        format!("Showing the newest {n}; narrow the filter to see older revisions")
    } else if view.more {
        format!("{n} revisions so far")
    } else if n == 1 {
        "1 revision".into()
    } else {
        format!("{n} revisions")
    }
}

/// What a history tab keeps: the selected revision and the filter being
/// typed (applied on Enter). One per open tab; the core keeps at most its
/// own bounded number of views.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub selected: usize,
    pub text: String,
    pub author: String,
    pub all: bool,
    /// The core's view generation the selection belongs to: a new filter
    /// starts the selection again.
    pub generation: u64,
    /// Keep the selected row in view on the next frame.
    pub reveal: bool,
    /// A revision to select once the list holds it (opened from an
    /// annotation); given up when the list has loaded without it.
    pub wanted: Option<String>,
}

impl Page {
    /// The filter as typed.
    pub fn filter(&self) -> HistoryFilter {
        HistoryFilter {
            text: self.text.trim().to_owned(),
            author: self.author.trim().to_owned(),
            all: self.all,
        }
    }

    /// Follow the core's view: a new generation resets the selection; it
    /// never points past the list.
    pub fn settle(&mut self, view: &HistoryView) {
        if view.generation != self.generation {
            self.generation = view.generation;
            self.selected = 0;
        }
        if let Some(want) = &self.wanted {
            if let Some(i) = view.revisions.iter().position(|r| &r.id == want) {
                self.selected = i;
                self.reveal = true;
                self.wanted = None;
            } else if !view.loading {
                self.wanted = None;
            }
        }
        self.selected = self.selected.min(view.revisions.len().saturating_sub(1));
    }
}

/// The pages of the open history tabs, by the core's view id.
#[derive(Debug, Default)]
pub struct Pages {
    pages: HashMap<u64, Page>,
}

impl Pages {
    pub fn page(&mut self, id: u64) -> &mut Page {
        self.pages.entry(id).or_default()
    }
    pub fn get(&self, id: u64) -> Option<&Page> {
        self.pages.get(&id)
    }
    pub fn forget(&mut self, id: u64) {
        self.pages.remove(&id);
    }
}

/// Characters of an annotation label beside the text.
pub const LABEL_WIDTH: usize = 30;

/// A file as it was in a revision, each line led by the label of the
/// revision that last changed it (muted), for the editor view. Read-only.
#[derive(Debug)]
pub struct AnnotatedText {
    lines: Vec<String>,
    /// Bytes of each line's label column.
    prefix: Vec<usize>,
    pub labels: Vec<AnnotationLabel>,
    muted: ide_editor_view::Rgba,
    revision: u64,
}

impl AnnotatedText {
    pub fn new(
        text: &str,
        labels: Vec<AnnotationLabel>,
        muted: ide_editor_view::Rgba,
        revision: u64,
    ) -> Self {
        let mut lines = Vec::new();
        let mut prefix = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let label = labels.get(i).map_or("", |l| l.text.as_str());
            let mut shown: String = label.chars().take(LABEL_WIDTH - 1).collect();
            if label.chars().count() >= LABEL_WIDTH {
                shown.pop();
                shown.push('…');
            }
            let pad = LABEL_WIDTH - shown.chars().count();
            shown.extend(std::iter::repeat_n(' ', pad));
            prefix.push(shown.len());
            shown.push_str(line);
            lines.push(shown);
        }
        Self {
            lines,
            prefix,
            labels,
            muted,
            revision,
        }
    }

    pub fn line(&self, i: usize) -> &str {
        self.lines.get(i).map_or("", String::as_str)
    }
}

impl ide_editor_view::Source for AnnotatedText {
    fn revision(&self) -> u64 {
        self.revision
    }
    fn len_lines(&self) -> usize {
        self.lines.len().max(1)
    }
    fn line_len(&self, line: usize) -> usize {
        self.line(line).len()
    }
    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let text = self.line(line);
        let mut b = byte.min(text.len());
        while !text.is_char_boundary(b) {
            b -= 1;
        }
        b
    }
    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        if let Some(s) = self.line(line).get(range) {
            out.push_str(s);
        }
    }
    fn decorate(&self, line: usize, range: Range<usize>, out: &mut ide_editor_view::LineDeco) {
        let end = self.prefix.get(line).copied().unwrap_or(0);
        if range.start < end {
            out.spans.push((0..end, self.muted));
        }
    }
    fn marks(&self, _line: usize, _out: &mut ide_editor_view::LineMarks) {}
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn view(n: usize) -> HistoryView {
        HistoryView {
            id: 1,
            generation: 0,
            provider: "git".into(),
            repo_root: PathBuf::from("/w/ws"),
            scope: HistoryScope::Repository,
            filter: HistoryFilter::default(),
            revisions: (0..n)
                .map(|i| ide_vcs::RevisionInfo {
                    id: format!("c{i}"),
                    short_id: format!("c{i}"),
                    parents: vec![],
                    author: "a".into(),
                    email: String::new(),
                    time: 0,
                    subject: format!("s{i}"),
                    refs: vec![],
                    path: None,
                })
                .collect(),
            graph: None,
            loading: false,
            more: true,
            capped: false,
            error: None,
        }
    }

    #[test]
    fn reads_on_near_the_end_unless_capped_or_loading() {
        let v = view(100);
        assert!(!wants_more(&v, 10));
        assert!(wants_more(&v, 90));
        let mut capped = view(1);
        capped.capped = true;
        assert!(!wants_more(&capped, 0));
        let mut loading = view(1);
        loading.loading = true;
        assert!(!wants_more(&loading, 0));
        let mut all = view(1);
        all.more = false;
        assert!(!wants_more(&all, 0));
    }

    #[test]
    fn a_new_filter_starts_the_selection_again() {
        let mut page = Page {
            selected: 50,
            ..Page::default()
        };
        let mut v = view(100);
        page.settle(&v);
        assert_eq!(page.selected, 50);
        v.generation = 1;
        page.settle(&v);
        assert_eq!(page.selected, 0);
        page.selected = 99;
        page.settle(&view(3));
        assert_eq!(page.selected, 0, "new generation 0 != 1");
        page.selected = 99;
        let mut v = view(3);
        v.generation = 0;
        page.settle(&v);
        assert_eq!(page.selected, 2, "never past the list");
        page.text = "  fix ".into();
        assert_eq!(page.filter().text, "fix");
    }

    #[test]
    fn draws_lanes_into_the_node_and_out_to_parents() {
        let row = GraphRow {
            column: 1,
            up: vec![0],
            down: vec![1, 2],
            through: vec![(3, 3)],
        };
        let (lines, node) = graph_segments(&row);
        assert_eq!(lines.len(), 4);
        assert_eq!(node, (1.5, 0.5));
        assert_eq!(lines[0].from, (0.5, 0.0));
        assert_eq!(lines[3].to, (3.5, 1.0));
        let wide = GraphRow {
            column: 0,
            up: vec![],
            down: vec![0, 2],
            through: vec![],
        };
        assert_eq!(graph_lanes(&[wide]), 3);
        assert_eq!(graph_lanes(&[]), 0);
    }

    #[test]
    fn draws_only_rows_near_the_viewport_and_moves_the_selection_by_key() {
        assert_eq!(visible_rows(0.0, 240.0, 5000, 24.0), 0..18);
        assert_eq!(visible_rows(24_000.0, 240.0, 5000, 24.0), 992..1018);
        assert_eq!(visible_rows(0.0, 240.0, 3, 24.0), 0..3);
        assert_eq!(move_selection(Move::Down, 0, 3, 10), Some(1));
        assert_eq!(move_selection(Move::Up, 0, 3, 10), Some(0));
        assert_eq!(move_selection(Move::PageDown, 0, 3, 10), Some(2));
        assert_eq!(move_selection(Move::End, 0, 3, 10), Some(2));
        assert_eq!(move_selection(Move::Home, 2, 3, 10), Some(0));
        assert_eq!(move_selection(Move::Down, 0, 0, 10), None);
    }

    #[test]
    fn says_when_briefly() {
        let now = 1_000_000;
        assert_eq!(format_time(now - 30, now), "just now");
        assert_eq!(format_time(now - 7200, now), "2 h ago");
        assert_eq!(format_time(0, 100_000_000), "1970-01-01");
        assert_eq!(day(951_782_400), "2000-02-29");
        assert_eq!(full_time(1_765_000_000), "2025-12-06 05:46 UTC");
    }

    fn revisions() -> Vec<AnnotatedRevision> {
        ["ann", "bob"]
            .iter()
            .enumerate()
            .map(|(i, a)| AnnotatedRevision {
                id: format!("c{}", i + 1),
                short_id: format!("c{}", i + 1),
                author: (*a).into(),
                time: 0,
                subject: if i == 0 { "first" } else { "second" }.into(),
                path: PathBuf::from("a.txt"),
                previous: None,
                cut_off: false,
            })
            .collect()
    }

    #[test]
    fn labels_the_first_line_of_each_run_and_tells_unsaved_from_uncommitted() {
        use LineOrigin::*;
        let labels = annotation_labels(
            &[Revision(0), Revision(0), Revision(1), Uncommitted, Unsaved],
            &revisions(),
            0,
        );
        let kinds: Vec<(LabelKind, bool)> = labels.iter().map(|l| (l.kind, l.start)).collect();
        assert_eq!(
            kinds,
            [
                (LabelKind::Revision, true),
                (LabelKind::Revision, false),
                (LabelKind::Revision, true),
                (LabelKind::Uncommitted, true),
                (LabelKind::Unsaved, true),
            ]
        );
        assert!(labels[0].text.contains("ann"));
        assert_eq!(labels[1].text, "");
        assert!(labels[2].title.contains("second"));
        assert_eq!(labels[2].revision, Some(1));
        // A file at a revision: lines in no revision are not committed.
        let at = revision_labels(&[Some(1), None, Some(7)], &revisions(), 0);
        assert_eq!(at[0].kind, LabelKind::Revision);
        assert_eq!(at[1].kind, LabelKind::Uncommitted);
        assert_eq!(at[2].kind, LabelKind::Uncommitted, "an index past the list");
    }

    #[test]
    fn an_annotated_file_leads_each_run_with_its_label() {
        let labels = revision_labels(&[Some(0), Some(0), Some(1)], &revisions(), 0);
        let text = AnnotatedText::new("one\ntwo\nthree\n", labels, [1, 2, 3, 4], 1);
        assert!(text.line(0).starts_with("c1 ann just now"));
        assert!(text.line(0).ends_with("one"));
        assert!(text.line(1).trim_start().starts_with("two"));
        assert!(text.line(2).starts_with("c2 bob"));
        let mut deco = ide_editor_view::LineDeco::default();
        ide_editor_view::Source::decorate(&text, 0, 0..5, &mut deco);
        assert_eq!(deco.spans[0].0, 0..LABEL_WIDTH);
    }
}
