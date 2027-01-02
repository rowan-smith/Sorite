//! syrupy: an `.ambr` file for each test file, its values two columns in
//! between `# name:` and `# ---`.

/// One value of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub value: String,
}

pub fn read(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut open: Option<Entry> = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("# name: ") {
            open = Some(Entry {
                name: name.to_owned(),
                value: String::new(),
            });
        } else if line == "# ---" {
            entries.extend(open.take());
        } else if let Some(entry) = &mut open {
            if !entry.value.is_empty() {
                entry.value.push('\n');
            }
            entry
                .value
                .push_str(line.strip_prefix("  ").unwrap_or(line));
        }
    }
    entries
}
