//! Launch profiles of `Properties/launchSettings.json`, as `dotnet run`
//! applies them: a profile that runs the project sets its variables, the
//! addresses the server listens on and the program's arguments.
//!
//! Sorite reads the profile itself and tells `dotnet run` to apply none
//! (`--no-launch-profile`), so Run and Debug start the program with the
//! same values. The browser a profile opens is not opened: a run
//! configuration says that for itself.

use ide_language_api::prelude::{LaunchProfile, ProjectDescriptor, ProviderError, TargetKind};
use serde_json::Value;

use crate::providers::read_small;

/// Largest `launchSettings.json` read.
const MAX_LAUNCH_SETTINGS: u64 = 256 * 1024;
/// Variables and arguments a profile may set.
const MAX_ENV: usize = 128;
const MAX_ARGS: usize = 128;

/// The file's text as JSON; Visual Studio writes it with a byte order mark.
pub(crate) fn parse(text: &str) -> Option<Value> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

pub(crate) fn profile(
    project: &ProjectDescriptor,
    target: Option<&str>,
    name: &str,
) -> Result<LaunchProfile, ProviderError> {
    let invalid = |why: String| ProviderError::Invalid(why);
    // A target is named by its name, or by the id of one of its tasks
    // (`run:Shop/Shop.csproj@net10.0`).
    let file_of_id = target
        .and_then(|t| t.split_once(':'))
        .map(|(_, rest)| rest.rsplit_once('@').map_or(rest, |(file, _)| file));
    let mut runnable = project
        .targets
        .iter()
        .filter(|t| t.kind == TargetKind::Binary)
        .filter(|t| target.is_none_or(|n| t.name == n || t.package.as_deref() == file_of_id));
    let file = runnable
        .next()
        .and_then(|t| t.package.as_deref())
        .ok_or_else(|| {
            invalid(format!(
                "no runnable project `{}` for the launch profile `{name}`",
                target.unwrap_or_default()
            ))
        })?;
    if runnable.any(|t| t.package.as_deref() != Some(file)) {
        return Err(invalid(format!(
            "several projects could have the launch profile `{name}`; name a target"
        )));
    }
    let folder = file.rsplit_once('/').map_or("", |(folder, _)| folder);
    let path = project
        .root
        .join(folder)
        .join("Properties")
        .join("launchSettings.json");
    let shown = format!("{folder}/Properties/launchSettings.json");
    let shown = shown.trim_start_matches('/');
    let settings = read_small(&path, MAX_LAUNCH_SETTINGS)
        .and_then(|text| parse(&text))
        .ok_or_else(|| invalid(format!("{shown} could not be read")))?;
    let found = settings
        .get("profiles")
        .and_then(|p| p.get(name))
        .ok_or_else(|| invalid(format!("{shown} has no launch profile `{name}`")))?;
    read(found, name)
}

fn read(profile: &Value, name: &str) -> Result<LaunchProfile, ProviderError> {
    let text = |key: &str| profile.get(key).and_then(Value::as_str);
    let command = text("commandName").unwrap_or("Project");
    if command != "Project" {
        return Err(ProviderError::Invalid(format!(
            "the launch profile `{name}` starts {command}, not the project"
        )));
    }
    let mut env: Vec<(String, String)> = Vec::new();
    if let Some(urls) = text("applicationUrl").filter(|u| !u.is_empty()) {
        env.push(("ASPNETCORE_URLS".into(), urls.to_owned()));
    }
    env.push(("DOTNET_LAUNCH_PROFILE".into(), name.to_owned()));
    if let Some(variables) = profile
        .get("environmentVariables")
        .and_then(Value::as_object)
    {
        for (key, value) in variables {
            let value = match value {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            // The profile's own variables win over what the other keys set.
            env.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
            env.push((key.clone(), value));
        }
    }
    let args = split_arguments(text("commandLineArgs").unwrap_or_default());
    if env.len() > MAX_ENV || args.len() > MAX_ARGS {
        return Err(ProviderError::Invalid(format!(
            "the launch profile `{name}` sets more than {MAX_ENV} variables or {MAX_ARGS} arguments"
        )));
    }
    Ok(LaunchProfile {
        run_args: vec!["--no-launch-profile".into(), "--".into()],
        args,
        env,
    })
}

/// `commandLineArgs` as separate arguments, by the rules .NET itself
/// splits them with: spaces separate, double quotes group, and a
/// backslash matters only before a quote.
fn split_arguments(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let mut slashes = 1;
                while chars.next_if_eq(&'\\').is_some() {
                    slashes += 1;
                }
                if chars.peek() == Some(&'"') {
                    current.extend(std::iter::repeat_n('\\', slashes / 2));
                    if slashes % 2 == 1 {
                        chars.next();
                        current.push('"');
                    }
                } else {
                    current.extend(std::iter::repeat_n('\\', slashes));
                }
                started = true;
            }
            '"' => {
                // Two quotes inside a quoted part are one quote.
                if quoted && chars.next_if_eq(&'"').is_some() {
                    current.push('"');
                } else {
                    quoted = !quoted;
                }
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(current);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_sets_what_dotnet_run_would() {
        let settings = parse(
            "\u{feff}{\"profiles\": {\"http\": {
                \"commandName\": \"Project\",
                \"applicationUrl\": \"http://localhost:5080\",
                \"commandLineArgs\": \"--seed \\\"two words\\\" C:\\\\data\\\\ \",
                \"environmentVariables\": {\"ASPNETCORE_ENVIRONMENT\": \"Development\"}},
              \"iis\": {\"commandName\": \"IISExpress\"},
              \"own\": {\"commandName\": \"Project\", \"applicationUrl\": \"http://a\",
                \"environmentVariables\": {\"ASPNETCORE_URLS\": \"http://b\"}}}}",
        )
        .unwrap();
        let of = |name: &str| read(&settings["profiles"][name], name);
        let http = of("http").unwrap();
        assert_eq!(http.args, ["--seed", "two words", "C:\\data\\"]);
        assert_eq!(http.run_args, ["--no-launch-profile", "--"]);
        let env: Vec<(&str, &str)> = http
            .env
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            env,
            [
                ("ASPNETCORE_URLS", "http://localhost:5080"),
                ("DOTNET_LAUNCH_PROFILE", "http"),
                ("ASPNETCORE_ENVIRONMENT", "Development"),
            ]
        );
        assert!(of("iis").unwrap_err().to_string().contains("IISExpress"));
        let own = of("own").unwrap();
        assert!(
            own.env
                .contains(&("ASPNETCORE_URLS".into(), "http://b".into()))
        );
        assert_eq!(own.env.len(), 2);
    }

    #[test]
    fn arguments_split_as_dotnet_splits_them() {
        for (text, wanted) in [
            ("", vec![]),
            ("  a   b ", vec!["a", "b"]),
            (r#""" x"#, vec!["", "x"]),
            (r#"a\"b"#, vec!["a\"b"]),
            (r#""a\\" b"#, vec!["a\\", "b"]),
            (r#""say ""hi""""#, vec!["say \"hi\""]),
        ] {
            assert_eq!(split_arguments(text), wanted, "{text}");
        }
    }
}
