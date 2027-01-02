//! What a scenario runs as: once, or once for each row of its examples,
//! with the steps of the backgrounds before its own.

use super::read::{BlockKind, Feature};

/// A step of a case, as the program gets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseStep {
    /// Into [`Feature::blocks`], and into the steps of that.
    pub step: (usize, usize),
    /// With the values of the row.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub name: String,
    /// Those of the feature, the rule, the scenario and the examples.
    pub tags: Vec<String>,
    pub scenario: usize,
    /// The examples and their row, if it has some.
    pub row: Option<(usize, usize)>,
    pub steps: Vec<CaseStep>,
}

/// The values of a row put into a text.
fn filled(text: &str, head: &[String], row: &[String]) -> String {
    if !text.contains('<') {
        return text.to_owned();
    }
    (head.iter().zip(row)).fold(text.to_owned(), |text, (name, value)| {
        text.replace(&format!("<{name}>"), value)
    })
}

/// The blocks around one, from the outside.
fn around(feature: &Feature, block: usize) -> Vec<usize> {
    let mut all = vec![block];
    while let Some(parent) = feature.blocks[*all.last().expect("not empty")].parent {
        all.push(parent);
    }
    all.reverse();
    all
}

/// The first `most` cases of a file, and whether there are more.
pub fn cases(feature: &Feature, most: usize) -> (Vec<Case>, bool) {
    let mut all = Vec::new();
    for (n, scenario) in feature.blocks.iter().enumerate() {
        if scenario.kind != BlockKind::Scenario {
            continue;
        }
        let mut steps: Vec<(usize, usize)> = Vec::new();
        if !scenario.steps.is_empty() {
            let outer = around(feature, n);
            let backgrounds = feature.blocks.iter().enumerate().filter(|(_, b)| {
                b.kind == BlockKind::Background && b.parent.is_some_and(|p| outer.contains(&p))
            });
            for (at, block) in backgrounds.chain([(n, scenario)]) {
                steps.extend((0..block.steps.len()).map(|s| (at, s)));
            }
        }
        let tags = |of: usize| {
            let mut tags: Vec<String> = Vec::new();
            for at in around(feature, of) {
                let own = feature.blocks[at].tags.iter().map(|t| t.name.clone());
                tags.extend(own);
            }
            tags
        };
        let case = |row: Option<(usize, usize)>| {
            let texts = |cells: &[super::read::Cell]| -> Vec<String> {
                cells.iter().map(|c| c.text.clone()).collect()
            };
            let (head, values) = match row {
                Some((e, r)) => {
                    let rows = &feature.blocks[e].rows;
                    (texts(&rows[0].cells), texts(&rows[r].cells))
                }
                None => (Vec::new(), Vec::new()),
            };
            let put = |text: &str| filled(text, &head, &values);
            let step = |(b, s): &(usize, usize)| CaseStep {
                step: (*b, *s),
                // A background does not get the values of a row.
                text: if *b == n {
                    put(&feature.blocks[*b].steps[*s].text)
                } else {
                    feature.blocks[*b].steps[*s].text.clone()
                },
            };
            Case {
                name: put(&scenario.name),
                tags: tags(row.map_or(n, |(e, _)| e)),
                scenario: n,
                row,
                steps: steps.iter().map(step).collect(),
            }
        };
        let examples: Vec<usize> = (feature.blocks.iter().enumerate())
            .filter(|(_, b)| b.kind == BlockKind::Examples && b.parent == Some(n))
            .map(|(e, _)| e)
            .collect();
        if examples.is_empty() {
            if all.len() >= most {
                return (all, true);
            }
            all.push(case(None));
        }
        for e in examples {
            for r in 1..feature.blocks[e].rows.len() {
                if all.len() >= most {
                    return (all, true);
                }
                all.push(case(Some((e, r))));
            }
        }
    }
    (all, false)
}
