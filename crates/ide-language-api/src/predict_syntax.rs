//! Tree-sitter helpers shared by the prediction interpreters (feature
//! `tree-sitter`). Re-exported from [`crate::predict`].

use crate::predict::PredictLimits;

/// Parse `source` with `language`, within the byte limit.
pub fn parse(
    source: &str,
    language: &tree_sitter::Language,
    limits: &PredictLimits,
) -> Result<tree_sitter::Tree, String> {
    if source.len() > limits.max_source_bytes {
        return Err("the file is too large to analyse".into());
    }
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(language)
        .map_err(|e| format!("grammar: {e}"))?;
    parser
        .parse(source, None)
        .ok_or_else(|| "the file could not be parsed".into())
}

/// The innermost node starting at the first non-blank character of
/// `line` (1-based), or `None` for a blank line or one that is inside a
/// string or comment spanning lines.
pub fn node_at_line<'t>(
    tree: &'t tree_sitter::Tree,
    source: &str,
    line: u32,
) -> Option<tree_sitter::Node<'t>> {
    let row = usize::try_from(line.checked_sub(1)?).ok()?;
    let text = source.lines().nth(row)?;
    let column = text.len() - text.trim_start().len();
    if column == text.len() {
        return None;
    }
    let point = tree_sitter::Point { row, column };
    tree.root_node().descendant_for_point_range(point, point)
}

/// 1-based line of a node's start.
pub fn line_of(node: tree_sitter::Node<'_>) -> u32 {
    u32::try_from(node.start_position().row + 1).unwrap_or(u32::MAX)
}

/// 1-based line of a node's end.
pub fn last_line_of(node: tree_sitter::Node<'_>) -> u32 {
    u32::try_from(node.end_position().row + 1).unwrap_or(u32::MAX)
}

/// The operator of a binary, unary or assignment node: its `operator`
/// field, else its first unnamed child.
pub fn operator<'s>(node: tree_sitter::Node<'_>, source: &'s str) -> Option<&'s str> {
    let op = node.child_by_field_name("operator").or_else(|| {
        let mut cursor = node.walk();
        node.children(&mut cursor).find(|c| !c.is_named())
    })?;
    source.get(op.byte_range())
}
