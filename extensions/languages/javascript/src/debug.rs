//! Node.js and browser debug launch plans: how a program is started
//! paused with the inspector listening on loopback, and how the address it
//! prints is read. A debug adapter speaking the Debug Adapter Protocol
//! (for example `js-debug`) attaches to these endpoints. Never listens on
//! another interface; never attaches to a remote address.
//!
//! [`NodeDebug`] (019) is the shared debugger's Node.js provider:
//! Microsoft's JavaScript debugger (`js-debug`, MIT) runs as a Debug
//! Adapter Protocol server (`dapDebugServer.js`) on an ephemeral loopback
//! port (contract 3.2, [`AdapterTransport::Server`]). It launches the
//! program itself and asks for a child session per process it finds
//! (`startDebugging`), which the host joins on the same server. The
//! adapter is installed by the user (the `js-debug-dap` release, unpacked
//! in `$JS_DEBUG_HOME` or the usual folders below); Sorite does not
//! download it. The same adapter debugs a page of a development server
//! (P4-037, contract 3.43) in an installed Chromium-based browser with a
//! throw-away profile.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ide_language_api::prelude::{
    AdapterTransport, DebugConfig, DebugRequest, Invocation, LanguageProvider, LaunchPlan,
    ProviderError, ProviderId, ProviderRole,
};
use serde_json::json;

use crate::providers::{id, is_typescript};

/// Paused at the first line, inspector on an ephemeral loopback port.
pub const INSPECT_FLAG: &str = "--inspect-brk=127.0.0.1:0";

/// How long js-debug waits for the page of a browser it starts: as long as
/// the host waits for a launch.
const PAGE_START_MS: u64 = 60_000;

/// A Node program to debug.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeLaunch {
    /// The `node` program (the project's selected or resolved one).
    pub node: PathBuf,
    /// The entry file.
    pub entry: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

impl NodeLaunch {
    /// The command: inspector paused on loopback, source maps on (stack
    /// traces show the source a person wrote), TypeScript entries with
    /// Node's type stripping.
    pub fn invocation(&self) -> Result<Invocation, ProviderError> {
        if !self.entry.is_absolute() || !self.entry.is_file() {
            return Err(ProviderError::Invalid(format!(
                "{} is not a file to run",
                self.entry.display()
            )));
        }
        let mut args = vec![INSPECT_FLAG.to_owned(), "--enable-source-maps".to_owned()];
        if self
            .entry
            .file_name()
            .is_some_and(|n| is_typescript(&n.to_string_lossy()))
        {
            args.push("--experimental-strip-types".into());
        }
        args.push(self.entry.to_string_lossy().into_owned());
        args.extend(self.args.iter().cloned());
        Ok(Invocation {
            program: self.node.clone(),
            args,
            cwd: self.cwd.clone(),
            env: BTreeMap::new(),
        })
    }
}

/// The WebSocket address of `Debugger listening on ws://…` (Node) or
/// `DevTools listening on ws://…` (Chromium), when it is on loopback.
pub fn listening_url(line: &str) -> Option<String> {
    let rest = line
        .strip_prefix("Debugger listening on ")
        .or_else(|| line.strip_prefix("DevTools listening on "))?;
    let url = rest.trim();
    loopback_ws(url).then(|| url.to_owned())
}

/// Whether `url` is a `ws://` address on the loopback interface.
pub fn loopback_ws(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("ws://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.parse::<u16>().is_ok() => h,
        _ => return false,
    };
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// The port of a loopback `ws://` address.
pub fn port(url: &str) -> Option<u16> {
    let host = url.strip_prefix("ws://")?.split('/').next()?;
    host.rsplit_once(':')?.1.parse().ok()
}

/// Attaching to a running inspector: only on loopback.
pub fn attach(url: &str) -> Result<String, ProviderError> {
    if loopback_ws(url) {
        Ok(url.to_owned())
    } else {
        Err(ProviderError::Invalid(format!(
            "`{url}` is not an inspector on this computer's loopback interface; attaching elsewhere is not supported"
        )))
    }
}

/// Whether `url` is an `http(s)://` page on loopback.
pub fn loopback_http(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
    else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.parse::<u16>().is_ok() => h,
        _ => host,
    };
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// Where a development server says it serves (`Local: http://…` from
/// Vite, `- Local: http://…` from Next.js, `http://localhost:4200/` from
/// Angular), when on loopback. Colour codes are ignored.
pub fn dev_server_url(line: &str) -> Option<String> {
    let plain = strip_ansi(line);
    let start = plain.find("http://").or_else(|| plain.find("https://"))?;
    let url: String = plain[start..]
        .chars()
        .take_while(|c| !c.is_whitespace())
        .collect();
    let url = url.trim_end_matches([',', ')']).to_owned();
    loopback_http(&url).then_some(url)
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// A generated file's original sources, for setting breakpoints where a
/// person wrote them (the adapter maps them while debugging).
pub fn original_sources(generated: &Path) -> Vec<PathBuf> {
    match crate::sourcemap::for_generated(generated) {
        Some(Ok(map)) => map.sources,
        _ => Vec::new(),
    }
}

/// The adapter's entry point, relative to an unpacked `js-debug-dap`
/// release.
const SERVER: &str = "src/dapDebugServer.js";

/// Folders searched for js-debug, most specific first.
fn js_debug_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let mut folders: Vec<PathBuf> = std::env::var_os("JS_DEBUG_HOME")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if let Some(home) = &home {
        folders.push(home.join(".local/share/js-debug"));
    }
    if cfg!(target_os = "linux") {
        folders.push("/opt/js-debug".into());
        folders.push("/usr/share/js-debug".into());
    }
    if cfg!(target_os = "macos")
        && let Some(home) = &home
    {
        folders.push(home.join("Library/Application Support/js-debug"));
    }
    if cfg!(windows)
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
    {
        folders.push(PathBuf::from(local).join("js-debug"));
    }
    folders
}

/// js-debug's DAP server script in the first of `folders` holding one:
/// the folder itself is the unpacked `js-debug` folder, or contains it
/// (the release archive's layout).
pub fn find_server_in(folders: &[PathBuf]) -> Option<PathBuf> {
    folders.iter().find_map(|folder| {
        [folder.join(SERVER), folder.join("js-debug").join(SERVER)]
            .into_iter()
            .find(|p| p.is_file())
    })
}

/// The installed js-debug DAP server script, if any.
pub fn find_server() -> Option<PathBuf> {
    find_server_in(&js_debug_folders())
}

/// Programs of Chromium-based browsers looked for on `PATH`.
fn browser_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["chrome.exe", "msedge.exe", "chromium.exe", "brave.exe"]
    } else {
        &[
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
            "microsoft-edge-stable",
            "brave-browser",
        ]
    }
}

/// Where installers put them when `PATH` does not say.
fn browser_programs() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let folders = [
            Some(PathBuf::from("/Applications")),
            home.map(|h| h.join("Applications")),
        ];
        folders
            .into_iter()
            .flatten()
            .flat_map(|folder| {
                [
                    "Google Chrome",
                    "Chromium",
                    "Microsoft Edge",
                    "Brave Browser",
                ]
                .map(|name| folder.join(format!("{name}.app/Contents/MacOS/{name}")))
            })
            .collect()
    } else if cfg!(windows) {
        ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .into_iter()
            .filter_map(std::env::var_os)
            .flat_map(|folder| {
                [
                    "Google/Chrome/Application/chrome.exe",
                    "Chromium/Application/chrome.exe",
                    "Microsoft/Edge/Application/msedge.exe",
                    "BraveSoftware/Brave-Browser/Application/brave.exe",
                ]
                .map(|program| Path::new(&folder).join(program))
            })
            .collect()
    } else {
        Vec::new()
    }
}

/// The browser `named` (never another when it is missing), else the first
/// found in `folders`, else the first of `programs` that exists. Only files
/// are looked at: some browsers open a window when asked for a version.
fn find_browser_in(
    named: Option<PathBuf>,
    folders: &[PathBuf],
    programs: &[PathBuf],
) -> Option<PathBuf> {
    if let Some(named) = named {
        return (named.is_absolute() && named.is_file()).then_some(named);
    }
    // A relative `PATH` entry would find programs of the open folder.
    let folders = || folders.iter().filter(|f| f.is_absolute());
    browser_names()
        .iter()
        .flat_map(|name| folders().map(move |f| f.join(name)))
        .chain(programs.iter().cloned())
        .find(|p| p.is_file())
}

/// An installed Chromium-based browser: `$CHROME_PATH` when set.
pub fn find_browser() -> Option<PathBuf> {
    let folders: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    find_browser_in(
        std::env::var_os("CHROME_PATH").map(PathBuf::from),
        &folders,
        &browser_programs(),
    )
}

/// Files Node runs directly: JavaScript, and TypeScript through Node's
/// type stripping.
fn runnable(program: &Path) -> bool {
    program
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|e| matches!(e.as_str(), "js" | "mjs" | "cjs" | "ts" | "mts" | "cts"))
}

/// The folder holding the nearest `package.json` above `program`, else
/// its folder.
fn package_folder(program: &Path) -> PathBuf {
    program
        .ancestors()
        .skip(1)
        .find(|d| d.join("package.json").is_file())
        .or_else(|| program.parent())
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

#[derive(Debug)]
pub struct NodeDebug {
    id: ProviderId,
}

impl NodeDebug {
    pub fn new() -> Self {
        Self {
            id: id("sorite.javascript/debug"),
        }
    }

    /// The plan for `server` (js-debug's DAP server script): pure, for
    /// tests.
    pub fn plan_with(
        &self,
        config: &DebugConfig,
        server: &Path,
    ) -> Result<LaunchPlan, ProviderError> {
        if matches!(config.request, DebugRequest::Module { .. }) {
            return Err(DebugRequest::module_refused("JavaScript"));
        }
        if matches!(config.request, DebugRequest::Page { .. }) {
            let browser =
                find_browser().ok_or_else(|| ProviderError::Failed(NEEDS_BROWSER.into()))?;
            return self.page_with(config, server, &browser);
        }
        if let DebugRequest::Connect { host, port } = &config.request {
            return self.attach_with(config, server, host, *port);
        }
        let DebugRequest::Launch { program, args } = &config.request else {
            return Err(ProviderError::Invalid(ATTACH_NEEDS_INSPECTOR.into()));
        };
        if !program.is_absolute() || !program.is_file() || !runnable(program) {
            return Err(ProviderError::Invalid(format!(
                "{} is not a JavaScript or TypeScript file Node.js runs",
                program.display()
            )));
        }
        let node = node_of(config)?;
        let folder = package_folder(program);
        let cwd = config.cwd.clone().unwrap_or_else(|| folder.clone());
        let mut runtime_args = vec!["--enable-source-maps".to_owned()];
        if program
            .file_name()
            .is_some_and(|n| is_typescript(&n.to_string_lossy()))
        {
            runtime_args.push("--experimental-strip-types".into());
        }
        // js-debug's documented `pwa-node` launch configuration. Output
        // comes back as protocol events from the program's own streams.
        let mut arguments = json!({
            "type": "pwa-node",
            "name": config.name,
            "request": "launch",
            "program": program,
            "args": args,
            "cwd": cwd,
            "runtimeExecutable": node,
            "runtimeArgs": runtime_args,
            "console": "internalConsole",
            "outputCapture": "std",
            "sourceMaps": true,
            "skipFiles": ["<node_internals>/**"],
            "stopOnEntry": false,
        });
        if !config.env.is_empty() {
            arguments["env"] = json!(config.env);
        }
        Ok(LaunchPlan {
            adapter: adapter(node, server, folder),
            adapter_id: "pwa-node".into(),
            adapter_version: None,
            request: config.request.clone(),
            arguments,
            cwd,
            // Previews can call getters.
            locals_without_side_effects: false,
            transport: AdapterTransport::Server,
        })
    }

    /// Open a page under the debugger in `browser`: js-debug starts it
    /// with the host's throw-away profile and talks to it over a pipe, so
    /// nothing listens on the network. Pure, for tests.
    pub fn page_with(
        &self,
        config: &DebugConfig,
        server: &Path,
        browser: &Path,
    ) -> Result<LaunchPlan, ProviderError> {
        let DebugRequest::Page { url, root, profile } = &config.request else {
            return Err(ProviderError::Invalid("not a page to debug".into()));
        };
        if !loopback_http(url) {
            return Err(ProviderError::Invalid(format!(
                "`{url}` is not a page served on this computer"
            )));
        }
        if !config.env.is_empty() {
            return Err(ProviderError::Invalid(
                "a page in a browser takes no environment variables".into(),
            ));
        }
        let arguments = json!({
            "type": "pwa-chrome",
            "name": config.name,
            "request": "launch",
            "url": url,
            "webRoot": root,
            "runtimeExecutable": browser,
            "userDataDir": profile,
            // 0 is js-debug's pipe to the browser it starts.
            "port": 0,
            // js-debug gives up after 10 seconds, less than a browser may
            // take on a busy computer. The host's own limit decides.
            "timeout": PAGE_START_MS,
            "cleanUp": "wholeBrowser",
            "sourceMaps": true,
            "skipFiles": ["<node_internals>/**"],
        });
        Ok(LaunchPlan {
            adapter: adapter(node_of(config)?, server, root.clone()),
            adapter_id: "pwa-chrome".into(),
            adapter_version: None,
            request: config.request.clone(),
            arguments,
            cwd: root.clone(),
            // Previews can call getters.
            locals_without_side_effects: false,
            transport: AdapterTransport::Server,
        })
    }

    /// Attach to a program the person started with `node --inspect`: the
    /// adapter connects to the inspector at `host:port`, which the host
    /// checked (loopback, the person's own program). Ending the session
    /// leaves the program running.
    fn attach_with(
        &self,
        config: &DebugConfig,
        server: &Path,
        host: &str,
        port: u16,
    ) -> Result<LaunchPlan, ProviderError> {
        attach(&format!("ws://{host}:{port}"))?;
        // The adapter's own folder: a program that runs already keeps its
        // folder, and breakpoints name files by their full path.
        let cwd = server.parent().map(Path::to_path_buf).unwrap_or_default();
        let arguments = json!({
            "type": "pwa-node",
            "name": config.name,
            "request": "attach",
            "address": host,
            "port": port,
            "sourceMaps": true,
            "skipFiles": ["<node_internals>/**"],
            // A program waiting in `--inspect-brk` stays paused at its
            // first line until the person continues it.
            "continueOnAttach": false,
            // Following children would change the running program: the
            // adapter puts its own loader into the environment they get.
            "autoAttachChildProcesses": false,
            "attachExistingChildren": false,
            "restart": false,
        });
        Ok(LaunchPlan {
            adapter: adapter(node_of(config)?, server, cwd.clone()),
            adapter_id: "pwa-node".into(),
            adapter_version: None,
            request: config.request.clone(),
            arguments,
            cwd,
            locals_without_side_effects: false,
            transport: AdapterTransport::Server,
        })
    }
}

/// Why a process number is not enough: Node.js opens its inspector only
/// when told to.
const ATTACH_NEEDS_INSPECTOR: &str = "Node.js accepts a debugger only through its inspector: start the program with `node --inspect=127.0.0.1:9229`, then attach to the endpoint 127.0.0.1:9229 instead of the process";

const NEEDS_BROWSER: &str = "Debugging a page needs a Chromium-based browser (Chrome, Chromium, Edge or Brave). Install one, or name its program in $CHROME_PATH; Firefox and Safari are not supported.";

/// Run and Debug use the same Node: the project's. It runs the adapter
/// too.
fn node_of(config: &DebugConfig) -> Result<PathBuf, ProviderError> {
    config
        .toolchain
        .clone()
        .or_else(|| config.tools.get("node").map(Path::to_path_buf))
        .ok_or_else(|| ProviderError::Failed("no Node.js is selected or found".into()))
}

/// js-debug as a server on port 0: an ephemeral port, announced on
/// stdout; loopback only.
fn adapter(node: PathBuf, server: &Path, cwd: PathBuf) -> Invocation {
    Invocation {
        program: node,
        args: vec![
            server.to_string_lossy().into_owned(),
            "0".into(),
            "127.0.0.1".into(),
        ],
        cwd,
        env: BTreeMap::new(),
    }
}

impl Default for NodeDebug {
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageProvider for NodeDebug {
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Debug]
    }
    fn debugs_single_files(&self) -> bool {
        true
    }

    fn debug_plan(&self, config: &DebugConfig) -> Result<LaunchPlan, ProviderError> {
        config.check_attach_options()?;
        let server = find_server().ok_or_else(|| {
            ProviderError::Failed(format!(
                "Node.js debugging needs js-debug (the js-debug-dap release of vscode-js-debug, with {SERVER}) in $JS_DEBUG_HOME or ~/.local/share/js-debug; Sorite does not download it."
            ))
        })?;
        self.plan_with(config, &server)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_listens_paused_on_loopback_with_source_maps() {
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("main.ts");
        std::fs::write(&entry, "console.log(1)\n").unwrap();
        let launch = NodeLaunch {
            node: "node".into(),
            entry: entry.clone(),
            args: vec!["--port".into(), "1".into()],
            cwd: dir.path().into(),
        };
        let inv = launch.invocation().unwrap();
        assert_eq!(inv.args[0], INSPECT_FLAG);
        assert!(inv.args.contains(&"--enable-source-maps".to_owned()));
        assert!(inv.args.contains(&"--experimental-strip-types".to_owned()));
        assert_eq!(inv.args[inv.args.len() - 3], entry.to_string_lossy());
        let missing = NodeLaunch {
            entry: dir.path().join("gone.js"),
            ..launch
        };
        assert!(missing.invocation().is_err());
    }

    #[test]
    fn only_loopback_endpoints_are_used() {
        let line =
            "Debugger listening on ws://127.0.0.1:40123/3f1c0e2e-aaaa-bbbb-cccc-000000000000";
        let url = listening_url(line).unwrap();
        assert_eq!(port(&url), Some(40123));
        assert!(
            listening_url("DevTools listening on ws://127.0.0.1:9222/devtools/browser/x").is_some()
        );
        assert!(listening_url("Debugger listening on ws://10.0.0.5:9229/x").is_none());
        assert!(attach("ws://192.168.1.2:9229/x").is_err());
        assert!(attach("ws://localhost:9229/x").is_ok());
        assert!(attach("ws://localhost.evil.com:9229/x").is_err());
    }

    fn page(url: &str) -> DebugConfig {
        DebugConfig {
            request: DebugRequest::Page {
                url: url.into(),
                root: "/work/web".into(),
                profile: "/tmp/profile".into(),
            },
            env: BTreeMap::new(),
            ..config("/unused".into(), &[])
        }
    }

    #[test]
    fn a_page_on_this_computer_opens_in_a_browser_with_its_own_profile() {
        let server = Path::new("/opt/js-debug/src/dapDebugServer.js");
        let browser = Path::new("/usr/bin/chromium");
        let debug = NodeDebug::new();
        let plan = debug
            .page_with(&page("http://localhost:5173/"), server, browser)
            .unwrap();
        assert_eq!(plan.adapter_id, "pwa-chrome");
        assert_eq!(plan.transport, AdapterTransport::Server);
        let args = &plan.arguments;
        assert_eq!(args["request"], "launch");
        assert_eq!(args["url"], "http://localhost:5173/");
        assert_eq!(args["webRoot"], "/work/web");
        assert_eq!(args["userDataDir"], "/tmp/profile");
        assert_eq!(args["timeout"], 60_000);
        assert_eq!(args["runtimeExecutable"], "/usr/bin/chromium");
        for elsewhere in ["https://example.com", "http://localhost:80@example.com/"] {
            assert!(debug.page_with(&page(elsewhere), server, browser).is_err());
        }
        let mut with_env = page("http://localhost:5173/");
        with_env.env.insert("A".into(), "1".into());
        assert!(debug.page_with(&with_env, server, browser).is_err());
    }

    #[test]
    fn a_browser_is_found_by_name_and_a_relative_folder_is_not_searched() {
        let dir = tempfile::tempdir().unwrap();
        let name = browser_names()[0];
        let program = dir.path().join(name);
        assert_eq!(find_browser_in(None, &[dir.path().into()], &[]), None);
        std::fs::write(&program, "").unwrap();
        let folders = [PathBuf::from("."), dir.path().into()];
        assert_eq!(find_browser_in(None, &folders, &[]), Some(program.clone()));
        // The named one wins, and is never replaced by another.
        let other = dir.path().join("other");
        assert_eq!(
            find_browser_in(Some(other.clone()), &folders, &[]),
            None,
            "the named browser is not there"
        );
        std::fs::write(&other, "").unwrap();
        assert_eq!(
            find_browser_in(Some(other.clone()), &folders, &[]),
            Some(other)
        );
        assert_eq!(
            find_browser_in(None, &[], std::slice::from_ref(&program)),
            Some(program)
        );
    }

    #[test]
    fn dev_server_addresses_are_read_from_their_banners() {
        assert_eq!(
            dev_server_url("  \u{1b}[32m➜\u{1b}[39m  \u{1b}[1mLocal\u{1b}[22m:   \u{1b}[36mhttp://localhost:\u{1b}[1m5173\u{1b}[22m/\u{1b}[39m").as_deref(),
            Some("http://localhost:5173/")
        );
        assert_eq!(
            dev_server_url("   - Local:        http://localhost:3000").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            dev_server_url("  ➜  Network: http://192.168.0.4:5173/"),
            None
        );
    }

    fn config(program: PathBuf, args: &[&str]) -> DebugConfig {
        DebugConfig {
            name: "main".into(),
            project: None,
            request: DebugRequest::Launch {
                program,
                args: args.iter().map(|a| a.to_string()).collect(),
            },
            toolchain: Some("/usr/bin/node".into()),
            tools: Default::default(),
            env: BTreeMap::from([("MODE".to_owned(), "test".to_owned())]),
            cwd: None,
            adapter: None,
        }
    }

    #[test]
    fn js_debug_serves_on_loopback_and_launches_with_the_projects_node() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("package.json"), "{}").unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        let entry = dir.path().join("src/main.ts");
        std::fs::write(&entry, "console.log(1)\n").unwrap();
        let server = PathBuf::from("/opt/js-debug/src/dapDebugServer.js");
        let plan = NodeDebug::new()
            .plan_with(&config(entry.clone(), &["a b"]), &server)
            .unwrap();
        assert_eq!(plan.transport, AdapterTransport::Server);
        assert_eq!(plan.adapter.program, PathBuf::from("/usr/bin/node"));
        assert_eq!(plan.adapter.args[1..], ["0", "127.0.0.1"]);
        assert_eq!(plan.adapter.cwd, dir.path());
        let a = &plan.arguments;
        assert_eq!(a["type"], "pwa-node");
        assert_eq!(a["runtimeExecutable"], "/usr/bin/node");
        assert_eq!(a["args"], json!(["a b"]));
        assert_eq!(a["cwd"], json!(dir.path()));
        assert_eq!(a["env"]["MODE"], "test");
        assert!(
            a["runtimeArgs"]
                .as_array()
                .unwrap()
                .contains(&json!("--experimental-strip-types"))
        );

        let js = dir.path().join("tool.mjs");
        std::fs::write(&js, "").unwrap();
        let mut plain = config(js, &[]);
        plain.env.clear();
        plain.cwd = Some(dir.path().join("src"));
        let plan = NodeDebug::new().plan_with(&plain, &server).unwrap();
        assert_eq!(
            plan.arguments["runtimeArgs"],
            json!(["--enable-source-maps"])
        );
        assert!(plan.arguments.get("env").is_none());
        assert_eq!(plan.arguments["cwd"], json!(dir.path().join("src")));
    }

    #[test]
    fn other_files_attach_and_a_missing_node_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path().join("dapDebugServer.js");
        let jsx = dir.path().join("view.tsx");
        std::fs::write(&jsx, "").unwrap();
        assert!(
            NodeDebug::new()
                .plan_with(&config(jsx, &[]), &server)
                .is_err()
        );
        let js = dir.path().join("main.js");
        std::fs::write(&js, "").unwrap();
        let mut no_node = config(js, &[]);
        no_node.toolchain = None;
        let err = NodeDebug::new().plan_with(&no_node, &server).unwrap_err();
        assert!(err.to_string().contains("no Node.js"), "{err}");
        let attach = DebugConfig {
            request: DebugRequest::Attach { process_id: 7 },
            env: BTreeMap::new(),
            ..no_node
        };
        let err = NodeDebug::new().plan_with(&attach, &server).unwrap_err();
        assert!(err.to_string().contains("--inspect"), "{err}");
    }

    #[test]
    fn a_listening_program_is_attached_to_without_changing_it() {
        let server = Path::new("/opt/js-debug/src/dapDebugServer.js");
        let connect = |host: &str| DebugConfig {
            request: DebugRequest::Connect {
                host: host.into(),
                port: 9229,
            },
            ..config("/unused".into(), &[])
        };
        let plan = NodeDebug::new()
            .plan_with(&connect("127.0.0.1"), server)
            .unwrap();
        assert_eq!(plan.transport, AdapterTransport::Server);
        assert_eq!(plan.adapter.args[1..], ["0", "127.0.0.1"]);
        let args = &plan.arguments;
        assert_eq!(args["request"], "attach");
        assert_eq!(
            (&args["address"], &args["port"]),
            (&json!("127.0.0.1"), &json!(9229))
        );
        for off in [
            "autoAttachChildProcesses",
            "attachExistingChildren",
            "continueOnAttach",
        ] {
            assert_eq!(args[off], false, "{off}");
        }
        assert!(
            NodeDebug::new()
                .plan_with(&connect("10.0.0.5"), server)
                .is_err()
        );
    }

    #[test]
    fn the_server_is_found_in_a_release_folder_or_its_parent() {
        let dir = tempfile::tempdir().unwrap();
        let release = dir.path().join("js-debug/src");
        std::fs::create_dir_all(&release).unwrap();
        std::fs::write(release.join("dapDebugServer.js"), "").unwrap();
        let expected = dir.path().join("js-debug/src/dapDebugServer.js");
        assert_eq!(find_server_in(&[dir.path().into()]), Some(expected.clone()));
        assert_eq!(
            find_server_in(&[dir.path().join("none"), dir.path().join("js-debug")]),
            Some(expected)
        );
        assert_eq!(find_server_in(&[dir.path().join("none")]), None);
    }
}
