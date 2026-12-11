//! The Run tool window's task part (NF-016, a port of the WebView's
//! TasksPanel.tsx and tasksModel.ts): which task the Run button starts,
//! which run is shown, the shown output (read from the core in bounded
//! chunks as it grows). The core runs the tasks, keeps their output and
//! reports their progress and outcome as notifications; this decides
//! what is shown.

use std::ops::Range;

use ide_core::Ide;
use ide_core::languages::provider::OutputStream;
use ide_core::tasks::{OutputChunk, RunId, RunState, RunView, TaskConfig, TaskId};
use ide_editor_view::{LineDeco, Rgba, Source};

/// Bytes of output kept on screen; the run keeps more (up to its ring).
pub const SHOWN_OUTPUT: usize = 200 * 1024;
/// Bytes read from the core per frame: a flood is shown in steps, and a
/// frame never copies more than this.
pub const READ_PER_FRAME: usize = 256 * 1024;

/// The text of a run's state (`runStateText`).
pub fn state_text(state: &RunState) -> String {
    match state {
        RunState::Exited {
            success: true,
            status,
            ..
        } => format!("succeeded ({status})"),
        RunState::Exited { status, .. } => format!("failed ({status})"),
        RunState::Failed(reason) => format!("could not start: {reason}"),
        other => other.label(),
    }
}

/// Task arguments as edited: one per line, exactly as written, without
/// trailing blank lines (`argsFromText`).
pub fn args_from_text(text: &str) -> Vec<String> {
    let mut args: Vec<String> = text.split('\n').map(str::to_owned).collect();
    while args.last().is_some_and(String::is_empty) {
        args.pop();
    }
    args
}

/// The shown output of one stream: the newest [`SHOWN_OUTPUT`] bytes,
/// grown chunk by chunk from the core's byte offsets (`appendChunk`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutputBuffer {
    /// Next byte offset to ask for.
    pub offset: u64,
    pub text: String,
    /// The start was cut to keep the view bounded.
    pub trimmed: bool,
    /// Byte where each line starts (the first is 0).
    starts: Vec<usize>,
    /// Bumped on every change: the editor view's revision.
    pub version: u64,
}

impl OutputBuffer {
    pub fn append(&mut self, chunk: &OutputChunk, limit: usize) {
        if chunk.skipped > 0 {
            self.text
                .push_str(&format!("[… {} bytes were dropped …]\n", chunk.skipped));
        }
        self.text.push_str(&chunk.text);
        if self.text.len() > limit {
            // Start at a line boundary after the cut, when one is near.
            let mut cut = self.text.len() - limit;
            while !self.text.is_char_boundary(cut) {
                cut += 1;
            }
            let start = match self.text[cut..].find('\n') {
                Some(i) if i < 4096 => cut + i + 1,
                _ => cut,
            };
            self.text.drain(..start);
            self.trimmed = true;
        }
        self.offset = chunk.end;
        self.version += 1;
        self.index();
    }

    fn index(&mut self) {
        self.starts.clear();
        self.starts.push(0);
        self.starts.extend(
            self.text
                .match_indices('\n')
                .map(|(i, _)| i + 1)
                .filter(|&i| i < self.text.len()),
        );
    }

    pub fn lines(&self) -> usize {
        self.starts.len().max(1)
    }

    /// One line, without its newline.
    pub fn line(&self, i: usize) -> &str {
        let Some(&start) = self.starts.get(i) else {
            return "";
        };
        let end = self.starts.get(i + 1).map_or(self.text.len(), |&e| e);
        self.text[start..end].trim_end_matches(['\n', '\r'])
    }
}

/// The output as a document the editor view draws: read-only lines,
/// with markers (dropped bytes) in a muted colour.
#[derive(Debug)]
pub struct OutputSource<'a> {
    pub buffer: &'a OutputBuffer,
    pub muted: Rgba,
}

impl Source for OutputSource<'_> {
    fn revision(&self) -> u64 {
        self.buffer.version
    }

    fn len_lines(&self) -> usize {
        self.buffer.lines()
    }

    fn line_len(&self, line: usize) -> usize {
        self.buffer.line(line).len()
    }

    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let text = self.buffer.line(line);
        let mut b = byte.min(text.len());
        while !text.is_char_boundary(b) {
            b -= 1;
        }
        b
    }

    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        out.push_str(&self.buffer.line(line)[range]);
    }

    fn decorate(&self, line: usize, range: Range<usize>, out: &mut LineDeco) {
        let text = self.buffer.line(line);
        if text.starts_with("[… ") && text.ends_with(" …]") {
            out.spans.push((range, self.muted));
        }
    }
}

/// A tab of the run's results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Output,
    Errors,
    Problems,
    Tests,
}

/// What the window shows.
#[derive(Debug)]
pub struct TasksView {
    pub configs: Vec<TaskConfig>,
    pub runs: Vec<RunView>,
    /// Index in `runs` of the run shown.
    pub shown: Option<usize>,
}

impl TasksView {
    pub fn run(&self) -> Option<&RunView> {
        self.shown.map(|i| &self.runs[i])
    }
}

/// The window's state.
#[derive(Debug, Default)]
pub struct Tasks {
    /// The task the Run button starts.
    pub selected: Option<TaskId>,
    /// The run shown.
    pub run: Option<RunId>,
    pub tab: Tab,
    /// The shown run's output of the shown stream.
    output: Option<(RunId, OutputStream, OutputBuffer)>,
    /// Views built (the hidden-view assertion).
    pub builds: u64,
}

impl Tasks {
    pub fn view(&mut self, ide: &Ide) -> TasksView {
        self.builds += 1;
        let configs = ide.task_configs().to_vec();
        if self
            .selected
            .as_ref()
            .is_none_or(|id| configs.iter().all(|c| &c.id != id))
        {
            self.selected = configs.first().map(|c| c.id.clone());
        }
        let runs = ide.task_runs();
        if self.run.is_none_or(|r| runs.iter().all(|v| v.id != r)) {
            self.run = runs.last().map(|r| r.id);
        }
        let shown = self.run.and_then(|r| runs.iter().position(|v| v.id == r));
        TasksView {
            configs,
            runs,
            shown,
        }
    }

    /// The task Rerun starts again: the shown run's.
    pub fn rerun_target(view: &TasksView) -> Option<TaskId> {
        view.run().map(|r| r.task.clone())
    }

    /// The shown run while it runs (Stop is enabled).
    pub fn stoppable(view: &TasksView) -> Option<RunId> {
        view.run().filter(|r| r.state.is_active()).map(|r| r.id)
    }

    /// Show a run (one just started).
    pub fn show_run(&mut self, run: RunId) {
        self.run = Some(run);
        self.tab = Tab::Output;
    }

    /// Read new output of the shown run's shown stream, at most
    /// [`READ_PER_FRAME`] bytes. Returns true while more is waiting (draw
    /// another frame).
    pub fn sync_output(&mut self, ide: &Ide) -> bool {
        let stream = match self.tab {
            Tab::Output => OutputStream::Stdout,
            Tab::Errors => OutputStream::Stderr,
            _ => return false,
        };
        let Some(run) = self.run else {
            self.output = None;
            return false;
        };
        if self
            .output
            .as_ref()
            .is_none_or(|(r, s, _)| *r != run || *s != stream)
        {
            self.output = Some((run, stream, OutputBuffer::default()));
        }
        let Some((_, _, buffer)) = self.output.as_mut() else {
            return false;
        };
        let Some(chunk) = ide.task_output_since(run, stream, buffer.offset, READ_PER_FRAME) else {
            return false;
        };
        if chunk.end > buffer.offset || chunk.skipped > 0 {
            buffer.append(&chunk, SHOWN_OUTPUT);
        }
        chunk.end < chunk.total
    }

    pub fn output(&self) -> Option<&OutputBuffer> {
        self.output.as_ref().map(|(_, _, b)| b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(start: u64, text: &str, skipped: u64) -> OutputChunk {
        OutputChunk {
            start,
            end: start + text.len() as u64,
            skipped,
            text: text.to_owned(),
            total: start + text.len() as u64,
        }
    }

    #[test]
    fn output_appends_chunks_and_moves_the_offset() {
        let mut b = OutputBuffer::default();
        b.append(&chunk(0, "a\n", 0), 100);
        b.append(&chunk(2, "b", 0), 100);
        assert_eq!((b.offset, b.text.as_str(), b.trimmed), (3, "a\nb", false));
        assert_eq!((b.lines(), b.line(0), b.line(1)), (2, "a", "b"));
    }

    #[test]
    fn output_marks_bytes_the_run_dropped() {
        let mut b = OutputBuffer::default();
        b.append(&chunk(10, "x", 10), 100);
        assert_eq!(b.text, "[… 10 bytes were dropped …]\nx");
        assert!(
            OutputSource {
                buffer: &b,
                muted: [0; 4]
            }
            .buffer
            .line(0)
            .starts_with("[…")
        );
    }

    #[test]
    fn output_keeps_the_newest_within_the_limit_from_a_line_start() {
        let mut b = OutputBuffer::default();
        b.append(&chunk(0, "first line\nsecond\nthird\n", 0), 12);
        assert_eq!(b.text, "third\n");
        assert!(b.trimmed);
        assert_eq!(b.lines(), 1);
    }

    #[test]
    fn run_states_describe_results_and_activity() {
        let failed = RunState::Exited {
            code: Some(101),
            success: false,
            status: "exit code 101".into(),
        };
        assert_eq!(state_text(&failed), "failed (exit code 101)");
        assert_eq!(
            state_text(&RunState::Failed("not trusted".into())),
            "could not start: not trusted"
        );
        assert!(RunState::Cancelling.is_active());
        assert!(!RunState::Cancelled.is_active());
    }

    #[test]
    fn arguments_are_one_per_line_exactly_as_written() {
        assert!(args_from_text("").is_empty());
        assert_eq!(args_from_text("-c\necho  'a b'\n\n"), ["-c", "echo  'a b'"]);
        assert_eq!(args_from_text("\nx"), ["", "x"]);
    }
}
