//! The model of the comparison slice (Stage C1): a lazily listed file
//! tree, a bottom panel with many rows, and theme tokens. Hosts render it;
//! they do not own it. Counters show what work was done, so that a hidden
//! panel can be shown to do none.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Theme tokens. One place for every colour and size a host uses, so that
/// restyling is a change of data. The values are a neutral dark set, not
/// the Architect design.
#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    pub window: [u8; 3],
    pub panel: [u8; 3],
    pub editor: [u8; 3],
    pub border: [u8; 3],
    pub text: [u8; 3],
    pub muted: [u8; 3],
    pub accent: [u8; 3],
    pub hover: [u8; 3],
    pub selected: [u8; 3],
    pub row_height: f32,
    pub font_size: f32,
    pub tree_width: f32,
    pub panel_height: f32,
    pub tab_height: f32,
    pub indent: f32,
}

pub const DARK: Tokens = Tokens {
    window: [0x2b, 0x2d, 0x30],
    panel: [0x2b, 0x2d, 0x30],
    editor: [0x1e, 0x1f, 0x22],
    border: [0x39, 0x3b, 0x40],
    text: [0xdf, 0xe1, 0xe5],
    muted: [0x86, 0x8a, 0x91],
    accent: [0x35, 0x74, 0xf0],
    hover: [0x35, 0x37, 0x3b],
    selected: [0x2e, 0x43, 0x6e],
    row_height: 22.0,
    font_size: 13.0,
    tree_width: 260.0,
    panel_height: 180.0,
    tab_height: 30.0,
    indent: 14.0,
};

#[derive(Debug, Clone)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub dir: bool,
    pub expanded: bool,
}

/// A file tree that lists a folder only when it is expanded, and flattens
/// what is expanded into rows. A host draws the rows in view.
#[derive(Debug)]
pub struct Tree {
    root: PathBuf,
    expanded: HashSet<PathBuf>,
    rows: Vec<Row>,
    dirty: bool,
    /// Folders read from disk since start.
    pub listings: u64,
}

impl Tree {
    pub fn new(root: &Path) -> Self {
        let mut expanded = HashSet::new();
        expanded.insert(root.to_owned());
        Self {
            root: root.to_owned(),
            expanded,
            rows: Vec::new(),
            dirty: true,
            listings: 0,
        }
    }

    pub fn rows(&mut self) -> &[Row] {
        if self.dirty {
            self.dirty = false;
            let mut rows = Vec::new();
            let root = self.root.clone();
            self.list(&root, 0, &mut rows);
            self.rows = rows;
        }
        &self.rows
    }

    fn list(&mut self, dir: &Path, depth: usize, out: &mut Vec<Row>) {
        self.listings += 1;
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<(bool, String, PathBuf)> = read
            .flatten()
            .map(|e| {
                let path = e.path();
                (
                    path.is_dir(),
                    e.file_name().to_string_lossy().into_owned(),
                    path,
                )
            })
            .filter(|e| e.1 != ".git" && e.1 != "target" && e.1 != "node_modules")
            .collect();
        entries.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
        });
        for (dir, name, path) in entries {
            let expanded = dir && self.expanded.contains(&path);
            out.push(Row {
                path: path.clone(),
                name,
                depth,
                dir,
                expanded,
            });
            if expanded {
                self.list(&path, depth + 1, out);
            }
        }
    }

    /// Expand or collapse a folder row. Returns the file to open when the
    /// row is a file.
    pub fn activate(&mut self, index: usize) -> Option<PathBuf> {
        let row = self.rows.get(index)?.clone();
        if !row.dir {
            return Some(row.path);
        }
        if !self.expanded.remove(&row.path) {
            self.expanded.insert(row.path);
        }
        self.dirty = true;
        None
    }

    /// Expand every folder down to `depth`: a large tree for the
    /// virtualisation check.
    pub fn expand_all(&mut self, depth: usize) {
        fn walk(dir: &Path, depth: usize, out: &mut HashSet<PathBuf>) {
            if depth == 0 {
                return;
            }
            let Ok(read) = std::fs::read_dir(dir) else {
                return;
            };
            for e in read.flatten() {
                let path = e.path();
                let name = e.file_name();
                if path.is_dir() && name != ".git" && name != "target" && name != "node_modules" {
                    walk(&path, depth - 1, out);
                    out.insert(path);
                }
            }
        }
        let root = self.root.clone();
        walk(&root, depth, &mut self.expanded);
        self.dirty = true;
    }
}

/// The bottom panel: many rows of output, to be drawn virtualised.
#[derive(Debug)]
pub struct Panel {
    pub lines: Vec<String>,
    /// Rows a host asked for since start. A hidden panel must not add.
    pub rows_drawn: std::cell::Cell<u64>,
}

impl Panel {
    pub fn new(rows: usize) -> Self {
        Self {
            lines: (0..rows)
                .map(|i| {
                    format!(
                        "[{:>6}] warning: unused variable `value_{i}` in module_{}.rs:{}",
                        i,
                        i % 97,
                        i % 400 + 1
                    )
                })
                .collect(),
            rows_drawn: std::cell::Cell::new(0),
        }
    }

    pub fn line(&self, index: usize) -> &str {
        self.rows_drawn.set(self.rows_drawn.get() + 1);
        &self.lines[index]
    }
}

/// Own proportional set size in KiB, with the anonymous and file-backed
/// parts, from the kernel's rollup.
pub fn memory() -> (u64, u64, u64) {
    let text = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    let field = |name: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(name))
            .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
            .unwrap_or(0)
    };
    (field("Pss:"), field("Pss_Anon:"), field("Pss_File:"))
}
