//! Which files hold schedules, and where in them. Whoever has the file
//! read it; nothing is opened here.

use std::path::Path;

use crate::Dialect;

/// Where a YAML file keeps its schedules, as the keys that lead there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub dialect: Dialect,
    /// The keys down to what holds the schedule.
    pub holder: &'static [&'static str],
    /// Whether that is a list, with a schedule in each item.
    pub list: bool,
    /// The key of the schedule in the holder.
    pub schedule: &'static str,
    /// The key of its time zone in the holder.
    pub zone: Option<&'static str>,
    /// The keys from the document to the name of what runs.
    pub name: &'static [&'static str],
    /// The key of its name in the holder, when it has one of its own.
    pub own_name: Option<&'static str>,
}

/// A file in `.github/workflows`.
const WORKFLOW: Place = Place {
    dialect: Dialect::GitHub,
    holder: &["on", "schedule"],
    list: true,
    schedule: "cron",
    zone: Some("timezone"),
    name: &["name"],
    own_name: None,
};

const CRON_JOB: Place = Place {
    dialect: Dialect::Kubernetes,
    holder: &["spec"],
    list: false,
    schedule: "schedule",
    zone: Some("timeZone"),
    name: &["metadata", "name"],
    own_name: None,
};

const PIPELINE: Place = Place {
    dialect: Dialect::Azure,
    holder: &["schedules"],
    list: true,
    schedule: "cron",
    zone: None,
    name: &[],
    own_name: Some("displayName"),
};

/// Where a YAML document has schedules. `kind` and `api` are the values of
/// its keys `kind` and `apiVersion`.
pub fn place(path: &Path, kind: Option<&str>, api: Option<&str>) -> Option<Place> {
    let mut folders = path.ancestors().skip(1).filter_map(Path::file_name);
    if folders.next().is_some_and(|f| f == "workflows")
        && folders.next().is_some_and(|f| f == ".github")
    {
        return Some(WORKFLOW);
    }
    if kind == Some("CronJob") && api.is_some_and(|api| api.starts_with("batch/")) {
        return Some(CRON_JOB);
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let pipeline = name.to_ascii_lowercase().contains("azure-pipelines")
        || path
            .ancestors()
            .filter_map(Path::file_name)
            .any(|folder| folder == ".azure-pipelines" || folder == ".azuredevops");
    pipeline.then_some(PIPELINE)
}

/// A file whose name says that it is a crontab.
pub fn is_crontab(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let folder = path.parent().and_then(Path::file_name);
    name == "crontab"
        || name.starts_with("crontab.")
        || name.ends_with(".crontab")
        || name.ends_with(".cron")
        || folder.is_some_and(|folder| folder == "cron.d")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_says_whose_schedules_it_has() {
        let of = |path: &str, kind, api| place(Path::new(path), kind, api).map(|p| p.dialect);
        let job = (Some("CronJob"), Some("batch/v1"));
        assert_eq!(
            of("/w/.github/workflows/a.yml", None, None),
            Some(Dialect::GitHub)
        );
        assert_eq!(of("/w/workflows/a.yml", None, None), None);
        assert_eq!(of("/w/job.yaml", job.0, job.1), Some(Dialect::Kubernetes));
        assert_eq!(of("/w/job.yaml", job.0, Some("acme.dev/v1")), None);
        assert_eq!(of("/w/job.yaml", Some("Job"), job.1), None);
        assert_eq!(
            of("/w/azure-pipelines.yml", None, None),
            Some(Dialect::Azure)
        );
        assert_eq!(
            of("/w/.azuredevops/ci.yml", None, None),
            Some(Dialect::Azure)
        );
        for yes in [
            "/etc/crontab",
            "/w/crontab.txt",
            "/w/a.cron",
            "/etc/cron.d/backup",
        ] {
            assert!(is_crontab(Path::new(yes)), "{yes}");
        }
        assert!(!is_crontab(Path::new("/w/crontabs.md")));
    }
}
