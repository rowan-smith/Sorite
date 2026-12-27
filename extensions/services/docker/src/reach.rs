//! What the services of a Compose project can do outside themselves, from
//! the project as Compose resolved it. A setting that is not known to be
//! harmless is told: a new one should ask, not pass.

use std::collections::BTreeMap;

use ide_contracts::ContractError;
use ide_contracts::services::ConnectionContext;
use serde_json::Value;

use crate::compose::{Model, text};
use crate::inspect::{self, Container, Volume};

/// Longest text about unusual rights: the host cuts at 256.
const MAX_REASON: usize = 240;

/// The question about things that can do more than usual, each with what.
pub fn told(able: &[(String, String)]) -> Option<String> {
    if able.is_empty() {
        return None;
    }
    let each: Vec<String> = able
        .iter()
        .map(|(name, reach)| format!("{name} {reach}"))
        .collect();
    let why = format!("{}.", each.join("; "));
    if why.len() <= MAX_REASON {
        return Some(why);
    }
    // Said in full in the details of each.
    let some: Vec<&str> = able.iter().take(3).map(|(name, _)| &**name).collect();
    let more = able.len() - some.len();
    let more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    Some(format!(
        "{}{more} can do more on this computer than other containers. The details of each say what.",
        some.join(", ")
    ))
}

/// Settings of a service that stay inside its container, or that are looked
/// at below.
const KNOWN: [&str; 86] = [
    "annotations",
    "attach",
    "blkio_config",
    "build",
    "cap_add",
    "cap_drop",
    "cgroup",
    "command",
    "configs",
    "container_name",
    "cpu_count",
    "cpu_percent",
    "cpu_period",
    "cpu_quota",
    "cpu_rt_period",
    "cpu_rt_runtime",
    "cpu_shares",
    "cpus",
    "cpuset",
    "depends_on",
    "deploy",
    "develop",
    "device_cgroup_rules",
    "devices",
    "dns",
    "dns_opt",
    "dns_search",
    "domainname",
    "entrypoint",
    "environment",
    "expose",
    "extra_hosts",
    "gpus",
    "healthcheck",
    "hostname",
    "image",
    "init",
    "ipc",
    "labels",
    "links",
    "logging",
    "mac_address",
    "mem_limit",
    "mem_reservation",
    "mem_swappiness",
    "memswap_limit",
    "network_mode",
    "networks",
    "oom_kill_disable",
    "oom_score_adj",
    "pid",
    "pids_limit",
    "platform",
    "ports",
    "post_start",
    "pre_stop",
    "privileged",
    "profiles",
    "pull_policy",
    "read_only",
    "restart",
    "runtime",
    "scale",
    "secrets",
    "security_opt",
    "shm_size",
    "stdin_open",
    "stop_grace_period",
    "stop_signal",
    "storage_opt",
    "tmpfs",
    "tty",
    "ulimits",
    "use_api_socket",
    "user",
    "userns_mode",
    "uts",
    "volumes",
    "volumes_from",
    "working_dir",
    "models",
    "provider",
    "isolation",
    "env_file",
    "label_file",
    "extends",
];
/// The same for how an image is built.
const KNOWN_BUILD: [&str; 16] = [
    "additional_contexts",
    "args",
    "cache_from",
    "context",
    "dockerfile",
    "dockerfile_inline",
    "isolation",
    "labels",
    "network",
    "no_cache",
    "platforms",
    "pull",
    "secrets",
    "shm_size",
    "tags",
    "target",
];

fn is_set(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(on) => *on,
        Value::String(text) => !text.is_empty(),
        Value::Array(all) => !all.is_empty(),
        Value::Object(all) => !all.is_empty(),
        Value::Number(_) => true,
    }
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn is_on(value: &Value, key: &str) -> bool {
    value
        .get(key)
        .is_some_and(|v| *v != Value::Bool(false) && is_set(v))
}

/// What each of these services can do, in words, without those that can do
/// nothing unusual.
pub fn of_project(
    to: &ConnectionContext,
    model: &Model,
    services: &[String],
) -> Result<Vec<(String, String)>, ContractError> {
    // A volume that is there already is what the engine made it, whatever
    // the file says now.
    let mut names: Vec<String> = model
        .volumes
        .values()
        .map(|v| text(v, "name").to_owned())
        .filter(|n| !n.is_empty())
        .collect();
    names.sort_unstable();
    names.dedup();
    let there: BTreeMap<String, Volume> = inspect::volumes_there(to, &names)?
        .into_iter()
        .map(|v| (v.name.clone(), v))
        .collect();
    Ok(services
        .iter()
        .filter_map(|name| {
            let words = of_service(model, name, &there).join(", ");
            (!words.is_empty()).then(|| (name.clone(), words))
        })
        .collect())
}

fn of_service(model: &Model, name: &str, there: &BTreeMap<String, Volume>) -> Vec<String> {
    let Some(service) = model.services.get(name) else {
        return Vec::new();
    };
    let mut c = Container::default();
    let mut more = Vec::new();
    let host = &mut c.host_config;
    host.privileged = is_on(service, "privileged");
    let strings = |key: &str| -> Vec<String> {
        list(service, key)
            .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
            .collect()
    };
    host.cap_add = strings("cap_add");
    host.security_opt = strings("security_opt");
    host.device_cgroup_rules = strings("device_cgroup_rules");
    text(service, "runtime").clone_into(&mut host.runtime);
    for device in list(service, "devices") {
        let from = device
            .as_str()
            .map_or_else(|| text(device, "source"), |d| d);
        host.devices.push(inspect::Device {
            path_on_host: from.to_owned(),
        });
    }
    let reserved = service.pointer("/deploy/resources/reservations/devices");
    host.wants_devices = is_on(service, "gpus") || reserved.is_some_and(is_set);
    for (key, mode, what) in [
        ("network_mode", &mut host.network_mode, "network"),
        ("pid", &mut host.pid_mode, "processes"),
        ("ipc", &mut host.ipc_mode, "shared memory"),
        ("uts", &mut host.uts_mode, "name"),
        ("userns_mode", &mut host.userns_mode, "users"),
    ] {
        let said = text(service, key);
        match said.split_once(':') {
            // Another service of this project, which is told of too.
            Some(("service", _)) => {}
            Some((_, other)) => {
                more.push(format!("shares the {what} of the container {other}"));
            }
            None => said.clone_into(mode),
        }
    }
    if text(service, "cgroup") == "host" {
        more.push("shares this computer's control groups".into());
    }
    if is_on(service, "use_api_socket") {
        more.push("can control Docker itself, with your registry sign-in".into());
    }
    for from in strings("volumes_from") {
        if let Some(other) = from.strip_prefix("container:") {
            more.push(format!("uses the volumes of the container {other}"));
        }
    }
    let driver = service.get("logging").map_or("", |l| text(l, "driver"));
    if !matches!(driver, "" | "json-file" | "local" | "none") {
        more.push(format!("sends what it writes to `{driver}`"));
    }
    for hook in ["post_start", "pre_stop"] {
        if list(service, hook).any(|h| is_on(h, "privileged")) {
            more.push("runs a command that is privileged".into());
        }
    }
    for mount in list(service, "volumes") {
        let source = text(mount, "source");
        let mut entry = inspect::Mount {
            r#type: text(mount, "type").to_owned(),
            source: source.to_owned(),
            destination: text(mount, "target").to_owned(),
            rw: !is_on(mount, "read_only"),
            ..inspect::Mount::default()
        };
        if entry.r#type == "volume" && !source.is_empty() {
            volume(model, source, there, &mut entry);
        }
        c.mounts.push(entry);
    }
    // Files of the project folder are what the person trusted.
    for (key, all) in [("secrets", &model.secrets), ("configs", &model.configs)] {
        for used in list(service, key) {
            let file = all
                .get(text(used, "source"))
                .map_or("", |s| text(s, "file"));
            if !file.is_empty() {
                c.mounts.push(inspect::Mount {
                    r#type: "bind".into(),
                    source: file.to_owned(),
                    ..inspect::Mount::default()
                });
            }
        }
    }
    let unknown = |value: &Value, known: &[&str], at: &str| -> Vec<String> {
        value
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(k, v)| is_set(v) && !k.starts_with("x-") && !known.contains(&k.as_str()))
            .map(|(k, _)| format!("uses `{at}{k}`, which Sorite cannot judge"))
            .collect()
    };
    more.extend(unknown(service, &KNOWN, ""));
    if let Some(build) = service.get("build") {
        more.extend(unknown(build, &KNOWN_BUILD, "build."));
        let network = text(build, "network");
        if network == "host" {
            more.push("is built with this computer's network".into());
        }
        let others = build.get("additional_contexts").and_then(Value::as_object);
        let mut from: Vec<&str> = others
            .into_iter()
            .flatten()
            .filter_map(|(_, v)| v.as_str())
            .collect();
        let secrets = list(build, "secrets").filter_map(|s| model.secrets.get(text(s, "source")));
        from.extend(secrets.map(|s| text(s, "file")).filter(|f| !f.is_empty()));
        if !from.is_empty() {
            more.push(format!("is built with {}", from.join(", ")));
        }
    }
    let mut networks: Vec<&str> = service
        .get("networks")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(name, _)| model.networks.get(name))
        .map(|n| text(n, "driver"))
        .filter(|d| !matches!(*d, "" | "bridge" | "overlay" | "none"))
        .collect();
    networks.sort_unstable();
    networks.dedup();
    if !networks.is_empty() {
        more.push(format!("uses networks of the kind {}", networks.join(", ")));
    }
    let mut out = c.reach();
    out.append(&mut more);
    out
}

/// What a named volume really is.
fn volume(
    model: &Model,
    source: &str,
    there: &BTreeMap<String, Volume>,
    entry: &mut inspect::Mount,
) {
    let Some(declared) = model.volumes.get(source) else {
        return;
    };
    let name = text(declared, "name");
    entry.name = if name.is_empty() { source } else { name }.to_owned();
    let made = there.get(&entry.name).cloned().unwrap_or_else(|| Volume {
        name: entry.name.clone(),
        driver: text(declared, "driver").to_owned(),
        options: declared
            .get("driver_opts")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect(),
    });
    entry.driver.clone_from(&made.driver);
    entry.device = made.device().map(|(_, d)| d).unwrap_or_default();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reach(service: &str, rest: &str) -> String {
        let model: Model = serde_json::from_str(&format!(
            r#"{{"name":"p","services":{{"web":{service}}}{rest}}}"#
        ))
        .unwrap();
        of_service(&model, "web", &BTreeMap::new()).join("; ")
    }

    #[test]
    fn an_ordinary_service_reaches_nothing() {
        let plain = r#"{"image":"x","command":null,"environment":{"A":"b"},"ports":[{"target":80}],
            "networks":{"default":null},"depends_on":{"db":{}},"cap_drop":["ALL"],"privileged":false,
            "security_opt":["no-new-privileges:true"],"x-own":{"a":1},"network_mode":"service:db",
            "deploy":{"resources":{"limits":{"cpus":"1"}},"placement":{}},"build":{"context":"/p"},
            "volumes":[{"type":"volume","source":"data","target":"/d"},{"type":"tmpfs","target":"/t"}]}"#;
        let rest =
            r#","volumes":{"data":{"name":"p_data"}},"networks":{"default":{"name":"p_default"}}"#;
        assert_eq!(reach(plain, rest), "");
    }

    #[test]
    fn everything_that_leads_outside_or_is_not_known_is_told() {
        for (service, told) in [
            (r#"{"privileged":true}"#, "privileged"),
            (r#"{"cap_add":["NET_ADMIN"]}"#, "NET_ADMIN"),
            (r#"{"network_mode":"host"}"#, "computer's network"),
            (r#"{"network_mode":"container:x"}"#, "of the container x"),
            (r#"{"pid":"host"}"#, "processes"),
            (r#"{"ipc":"host"}"#, "shared memory"),
            (r#"{"uts":"host"}"#, "name"),
            (r#"{"userns_mode":"host"}"#, "users"),
            (r#"{"cgroup":"host"}"#, "control groups"),
            (
                r#"{"security_opt":["seccomp:unconfined"]}"#,
                "without a protection",
            ),
            (r#"{"runtime":"mine"}"#, "runtime mine"),
            (r#"{"gpus":[{"count":-1}]}"#, "graphics card"),
            (
                r#"{"deploy":{"resources":{"reservations":{"devices":[{"capabilities":["gpu"]}]}}}}"#,
                "graphics card",
            ),
            (
                r#"{"devices":[{"source":"/dev/sda","target":"/dev/x"}]}"#,
                "/dev/sda",
            ),
            (r#"{"device_cgroup_rules":["c 1:3 mr"]}"#, "c 1:3 mr"),
            (r#"{"use_api_socket":true}"#, "control Docker"),
            (
                r#"{"volumes_from":["container:x"]}"#,
                "volumes of the container x",
            ),
            (r#"{"logging":{"driver":"syslog"}}"#, "syslog"),
            (
                r#"{"post_start":[{"command":["a"],"privileged":true}]}"#,
                "privileged",
            ),
            (r#"{"credential_spec":{"file":"x"}}"#, "`credential_spec`"),
            (r#"{"cgroup_parent":"x"}"#, "`cgroup_parent`"),
            (r#"{"something_new":1}"#, "`something_new`"),
            (
                r#"{"build":{"context":"/p","network":"host"}}"#,
                "computer's network",
            ),
            (
                r#"{"build":{"context":"/p","ssh":["default"]}}"#,
                "`build.ssh`",
            ),
            (
                r#"{"build":{"context":"/p","privileged":true}}"#,
                "`build.privileged`",
            ),
            (
                r#"{"build":{"context":"/p","additional_contexts":{"a":"/etc"}}}"#,
                "/etc",
            ),
            (
                r#"{"volumes":[{"type":"bind","source":"/home/me","target":"/x"}]}"#,
                "can change /home/me",
            ),
            (
                r#"{"volumes":[{"type":"bind","source":"/etc","target":"/x","read_only":true}]}"#,
                "can read /etc",
            ),
            (
                r#"{"volumes":[{"type":"bind","source":"/run/docker.sock","target":"/x"}]}"#,
                "control Docker",
            ),
            (
                r#"{"volumes":[{"type":"cluster","source":"x","target":"/x"}]}"#,
                "cluster",
            ),
        ] {
            let said = reach(service, "");
            assert!(said.contains(told), "{service}: {said}");
        }
    }

    #[test]
    fn a_volume_is_what_its_driver_and_options_make_it() {
        let service = r#"{"volumes":[{"type":"volume","source":"d","target":"/d"}]}"#;
        let with = |volume: &str| reach(service, &format!(r#","volumes":{{"d":{volume}}}"#));
        assert_eq!(with(r#"{"name":"p_d","driver":"local"}"#), "");
        assert!(with(r#"{"name":"p_d","driver":"far"}"#).contains("far"));
        assert_eq!(
            with(r#"{"name":"p_d","driver_opts":{"type":"none","o":"bind","device":"/etc"}}"#),
            "can change /etc"
        );
        // One that is there already counts as it is.
        let model: Model = serde_json::from_str(&format!(
            r#"{{"name":"p","services":{{"web":{service}}},"volumes":{{"d":{{"name":"p_d"}}}}}}"#
        ))
        .unwrap();
        let made = Volume {
            name: "p_d".into(),
            driver: "local".into(),
            options: BTreeMap::from([("device".into(), "/srv".into())]),
        };
        let there = BTreeMap::from([("p_d".to_owned(), made)]);
        assert_eq!(of_service(&model, "web", &there), ["can change /srv"]);
    }

    #[test]
    fn many_are_named_and_not_described() {
        let one = |n: usize| {
            (
                format!("service-{n}"),
                "can change ".to_owned() + &"x".repeat(60),
            )
        };
        let all: Vec<_> = (0..5).map(one).collect();
        assert_eq!(told(&[]), None);
        assert!(told(&all[..1]).unwrap().contains("xxx"));
        let many = told(&all).unwrap();
        assert!(
            many.contains("service-0, service-1, service-2 and 2 more"),
            "{many}"
        );
        assert!(many.len() <= MAX_REASON, "{many}");
    }
}
