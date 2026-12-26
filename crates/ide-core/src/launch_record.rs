//! What Sorite started a program with (P4-037A): the program, its
//! arguments, folder and variables, taken from the finished launch plan.
//! It is made to be shown: a secret's value is left out when the record is
//! made, so nothing that reads a record can reveal one. The program may
//! change its variables afterwards; nothing here looks at a process.

use std::path::PathBuf;

use ide_process::redaction::{Profile, redact};

/// Variables one record holds; the ones Sorite set come first.
pub const MAX_VARIABLES: usize = 512;
/// Characters of one argument or value.
pub const MAX_TEXT: usize = 2048;
/// Arguments one record holds.
pub const MAX_ARGS: usize = 512;

/// Where a variable's value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum VariableSource {
    /// The task or run configuration.
    Run,
    /// The variables kept for the project.
    Project,
    /// The installations Sorite resolved (`PATH`, `JAVA_HOME`).
    Tools,
    /// The build tool's own command, as the language's provider made it.
    Command,
    /// What Sorite was started with, without variables named like secrets.
    Inherited,
}

/// One variable of the program. The value of a secret is not here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchVariable {
    pub name: String,
    /// `None`: a secret.
    pub value: Option<String>,
    pub source: VariableSource,
}

/// What a program was started with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchRecord {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// By source, then by name.
    pub env: Vec<LaunchVariable>,
    /// Arguments and variables left out because there were too many.
    pub left_out: usize,
}

/// A variable of the plan, before it is made safe to show.
pub(crate) struct Planned {
    pub name: String,
    pub value: String,
    pub source: VariableSource,
    pub secret: bool,
}

impl LaunchRecord {
    /// `planned` wins over `inherited` for the same name. The value of
    /// every secret is masked wherever else it appears.
    pub(crate) fn new(
        program: PathBuf,
        args: &[String],
        cwd: PathBuf,
        planned: Vec<Planned>,
        inherited: impl IntoIterator<Item = (String, String)>,
    ) -> Self {
        let mut secrets: Vec<String> = planned
            .iter()
            .filter(|p| p.secret && !p.value.is_empty())
            .map(|p| p.value.clone())
            .collect();
        // The longest first: one secret may contain another.
        secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
        let mut env: Vec<LaunchVariable> = planned
            .into_iter()
            .map(|p| variable(p.name, &p.value, p.source, p.secret, &secrets))
            .collect();
        for (name, value) in inherited {
            if !env.iter().any(|v| same_name(&v.name, &name)) {
                env.push(variable(
                    name,
                    &value,
                    VariableSource::Inherited,
                    false,
                    &secrets,
                ));
            }
        }
        env.sort_by(|a, b| (a.source, &a.name).cmp(&(b.source, &b.name)));
        let left_out =
            env.len().saturating_sub(MAX_VARIABLES) + args.len().saturating_sub(MAX_ARGS);
        env.truncate(MAX_VARIABLES);
        Self {
            program,
            args: arguments(args, &secrets),
            cwd,
            env,
            left_out,
        }
    }
}

/// Windows compares the names without regard to case.
fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn variable(
    name: String,
    value: &str,
    source: VariableSource,
    secret: bool,
    secrets: &[String],
) -> LaunchVariable {
    // `TOKEN=…` is judged by its name too, whoever set it.
    let hidden = secret || {
        let (_, found) = redact(&format!("{name}=x"), Profile::UserInterface);
        found > 0
    };
    LaunchVariable {
        value: (!hidden).then(|| shown(value, secrets)),
        name,
        source,
    }
}

/// `--password x` is two arguments: the second is judged with the first.
fn arguments(args: &[String], secrets: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut names_secret = false;
    for arg in args.iter().take(MAX_ARGS) {
        if names_secret {
            out.push("[redacted]".into());
            names_secret = false;
            continue;
        }
        names_secret = arg.starts_with('-') && !arg.contains('=') && {
            let name = arg.trim_start_matches('-');
            redact(&format!("{name}=x"), Profile::UserInterface).1 > 0
        };
        out.push(shown(arg, secrets));
    }
    out
}

fn shown(text: &str, secrets: &[String]) -> String {
    let mut text = text.to_owned();
    for secret in secrets {
        text = text.replace(secret.as_str(), "******");
    }
    let (mut text, _) = redact(&text, Profile::UserInterface);
    // Cut last, so that a cut never leaves half a secret unrecognised.
    if let Some((at, _)) = text.char_indices().nth(MAX_TEXT) {
        text.truncate(at);
        text.push('…');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planned(name: &str, value: &str, source: VariableSource, secret: bool) -> Planned {
        Planned {
            name: name.into(),
            value: value.into(),
            source,
            secret,
        }
    }

    fn record(args: &[&str], plan: Vec<Planned>, inherited: &[(&str, &str)]) -> LaunchRecord {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let inherited = (inherited.iter()).map(|(n, v)| ((*n).to_owned(), (*v).to_owned()));
        LaunchRecord::new("/bin/shop".into(), &args, "/shop".into(), plan, inherited)
    }

    #[test]
    fn a_secret_is_in_no_part_of_a_record() {
        let r = record(
            &[
                "--key=canary-1",
                "--password",
                "hunter-2",
                "--verbose",
                "https://ann:pw-3@example.org/",
            ],
            vec![
                planned("LICENCE", "canary-1", VariableSource::Run, true),
                planned(
                    "URL",
                    "http://h/?k=canary-1",
                    VariableSource::Project,
                    false,
                ),
                planned("API_TOKEN", "tok-4", VariableSource::Run, false),
            ],
            &[
                ("HTTPS_PROXY", "http://ann:pw-5@proxy:3128"),
                ("COPY", "canary-1"),
            ],
        );
        let text = format!("{r:?}");
        for secret in ["canary-1", "hunter-2", "pw-3", "tok-4", "pw-5"] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        let value = |name: &str| r.env.iter().find(|v| v.name == name).unwrap();
        assert_eq!(value("LICENCE").value, None);
        assert_eq!(value("API_TOKEN").value, None);
        assert!(
            value("URL")
                .value
                .as_deref()
                .unwrap()
                .starts_with("http://h/")
        );
        assert_eq!(r.args[3], "--verbose");
    }

    #[test]
    fn a_password_that_looks_like_an_option_is_hidden_too() {
        let r = record(&["--password", "-hunter-2", "--port", "80"], vec![], &[]);
        assert_eq!(r.args, ["--password", "[redacted]", "--port", "80"]);
    }

    #[test]
    fn what_was_set_wins_over_what_was_inherited_and_comes_first() {
        let r = record(
            &[],
            vec![
                planned("PATH", "/tools", VariableSource::Tools, false),
                planned("PORT", "80", VariableSource::Run, false),
            ],
            &[("LANG", "C"), ("PATH", "/usr/bin")],
        );
        let list: Vec<_> = (r.env.iter())
            .map(|v| (v.name.as_str(), v.value.as_deref().unwrap(), v.source))
            .collect();
        assert_eq!(
            list,
            [
                ("PORT", "80", VariableSource::Run),
                ("PATH", "/tools", VariableSource::Tools),
                ("LANG", "C", VariableSource::Inherited),
            ]
        );
    }

    #[test]
    fn a_record_is_bounded() {
        let many: Vec<(String, String)> = (0..MAX_VARIABLES + 5)
            .map(|n| (format!("V{n}"), "x".repeat(MAX_TEXT + 10)))
            .collect();
        let set = planned("ZED", "1", VariableSource::Run, false);
        let r = LaunchRecord::new("p".into(), &[], "/".into(), vec![set], many);
        assert_eq!((r.env.len(), r.left_out), (MAX_VARIABLES, 6));
        assert_eq!(r.env[0].name, "ZED", "what Sorite set is kept");
        let longest = r.env[1].value.as_deref().unwrap().chars().count();
        assert_eq!(longest, MAX_TEXT + 1);
    }
}
