//! Cobertura and JaCoCo XML reports.
//!
//! Both formats may start with a `<!DOCTYPE>` naming an external DTD,
//! which is never fetched. A document type with an internal subset
//! (where entities would be defined) is refused, so no entity expansion
//! can grow a small report into a large one.

use roxmltree::{Document, Node, ParsingOptions};

use crate::{Builder, CoverageError, Format, MAX_XML_NODES, Report};

pub(crate) fn parse(text: &str) -> Result<Report, CoverageError> {
    let format = crate::sniff(text).ok_or(CoverageError::Unrecognised)?;
    let malformed = |reason: String| CoverageError::Malformed { format, reason };
    if let Some(start) = text.find("<!DOCTYPE") {
        let end = text[start..].find('>').map_or(text.len(), |e| start + e);
        if text[start..end].contains('[') {
            return Err(malformed(
                "it defines its own document type entities, which are not read".into(),
            ));
        }
    }
    let options = ParsingOptions {
        allow_dtd: true,
        nodes_limit: MAX_XML_NODES,
        entity_resolver: None,
    };
    let doc = Document::parse_with_options(text, options).map_err(|e| malformed(e.to_string()))?;
    let root = doc.root_element();
    match (format, root.tag_name().name()) {
        (Format::Cobertura, "coverage") => Ok(cobertura(root)),
        (Format::Jacoco, "report") => Ok(jacoco(root)),
        (_, other) => Err(malformed(format!("unexpected root element <{other}>"))),
    }
}

fn number<T: std::str::FromStr>(node: Node, name: &str) -> Option<T> {
    node.attribute(name)?.trim().parse().ok()
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children()
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

/// `condition-coverage="50% (1/2)"` -> (1, 2).
fn condition(text: &str) -> Option<(u32, u32)> {
    let inner = text.split_once('(')?.1.split_once(')')?.0;
    let (covered, total) = inner.split_once('/')?;
    Some((covered.trim().parse().ok()?, total.trim().parse().ok()?))
}

fn hits(node: Node) -> Option<u64> {
    let text = node.attribute("hits")?.trim();
    text.parse::<u64>().ok().or_else(|| {
        text.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v as u64)
    })
}

/// `<coverage><sources><source>…</source></sources><packages><package>
/// <classes><class filename="…"><methods><method name="…"><lines>…</lines>
/// </method></methods><lines><line number="1" hits="3" branch="true"
/// condition-coverage="50% (1/2)"/></lines></class>…`
fn cobertura(root: Node) -> Report {
    let mut b = Builder::new(Format::Cobertura);
    for sources in children(root, "sources") {
        for source in children(sources, "source") {
            if let Some(text) = source.text().map(str::trim).filter(|t| !t.is_empty())
                && b.report.sources.len() < 64
            {
                b.report.sources.push(crate::bounded(text));
            }
        }
    }
    for packages in children(root, "packages") {
        for package in children(packages, "package") {
            for classes in children(package, "classes") {
                for class in children(classes, "class") {
                    let Some(path) = class.attribute("filename").filter(|p| !p.is_empty()) else {
                        b.report.dropped_records += 1;
                        continue;
                    };
                    let file = b.file(path).unwrap_or(usize::MAX);
                    for lines in children(class, "lines") {
                        for line in children(lines, "line") {
                            cobertura_line(&mut b, file, line);
                        }
                    }
                    for methods in children(class, "methods") {
                        for method in children(methods, "method") {
                            let name = method.attribute("name").unwrap_or("");
                            let lines: Vec<Node> = children(method, "lines")
                                .flat_map(|l| children(l, "line"))
                                .collect();
                            let first = lines
                                .iter()
                                .filter_map(|l| number::<u32>(*l, "number"))
                                .min();
                            let ran = lines.iter().filter_map(|l| hits(*l)).max().unwrap_or(0);
                            if !name.is_empty() {
                                b.function(file, name, first, ran);
                            }
                            // Method lines repeat the class lines in most
                            // writers; add any the class omitted.
                            for line in lines {
                                if let Some(n) = number::<u32>(line, "number")
                                    && file != usize::MAX
                                    && !b.files[file].lines.contains_key(&n)
                                {
                                    cobertura_line(&mut b, file, line);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    b.finish()
}

fn cobertura_line(b: &mut Builder, file: usize, line: Node) {
    match (number::<u32>(line, "number"), hits(line)) {
        (Some(n), Some(h)) => {
            let branches = (line.attribute("branch") == Some("true"))
                .then(|| line.attribute("condition-coverage").and_then(condition))
                .flatten();
            b.line(file, n, h, branches);
        }
        _ => b.report.dropped_records += 1,
    }
}

/// `<report><package name="com/acme"><class name="com/acme/Cart"
/// sourcefilename="Cart.java"><method name="add" desc="(I)V" line="12">
/// <counter type="METHOD" missed="0" covered="1"/></method></class>
/// <sourcefile name="Cart.java"><line nr="12" mi="0" ci="3" mb="0"
/// cb="0"/></sourcefile></package></report>`. A JaCoCo report may also
/// group packages in `<group>`s.
fn jacoco(root: Node) -> Report {
    let mut b = Builder::new(Format::Jacoco);
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        for group in children(node, "group") {
            stack.push(group);
        }
        for package in children(node, "package") {
            let prefix = package.attribute("name").unwrap_or("");
            let path_of = |file: &str| {
                if prefix.is_empty() {
                    file.to_owned()
                } else {
                    format!("{prefix}/{file}")
                }
            };
            for source in children(package, "sourcefile") {
                let Some(name) = source.attribute("name").filter(|n| !n.is_empty()) else {
                    b.report.dropped_records += 1;
                    continue;
                };
                let file = b.file(&path_of(name)).unwrap_or(usize::MAX);
                for line in children(source, "line") {
                    let (Some(nr), Some(mi), Some(ci)) = (
                        number::<u32>(line, "nr"),
                        number::<u64>(line, "mi"),
                        number::<u64>(line, "ci"),
                    ) else {
                        b.report.dropped_records += 1;
                        continue;
                    };
                    let _ = mi;
                    let mb = number::<u32>(line, "mb").unwrap_or(0);
                    let cb = number::<u32>(line, "cb").unwrap_or(0);
                    let total = mb.saturating_add(cb);
                    b.line(file, nr, ci, (total > 0).then_some((cb, total)));
                }
            }
            for class in children(package, "class") {
                let Some(source) = class.attribute("sourcefilename") else {
                    continue;
                };
                let class_name = class
                    .attribute("name")
                    .map(|n| n.rsplit('/').next().unwrap_or(n))
                    .unwrap_or("");
                let file = b.file(&path_of(source)).unwrap_or(usize::MAX);
                for method in children(class, "method") {
                    let Some(name) = method.attribute("name") else {
                        continue;
                    };
                    let covered = children(method, "counter")
                        .find(|c| c.attribute("type") == Some("METHOD"))
                        .and_then(|c| number::<u64>(c, "covered"))
                        .unwrap_or(0);
                    // Overloads share a name: the descriptor tells them
                    // apart.
                    let full = format!(
                        "{class_name}.{name}{}",
                        method.attribute("desc").unwrap_or("")
                    );
                    b.function(file, &full, number(method, "line"), covered);
                }
            }
        }
    }
    b.finish()
}
