//! WebKitGTK renderer choice on Linux, decided per machine before the WebView
//! exists (ADR 0028).
//!
//! WebKitGTK's default renderer (accelerated compositing, DMA-BUF) is right
//! on a working GPU. Without one, Mesa draws every frame in software
//! (llvmpipe), which on the 004K VM cost about 2.6 s of CPU per 10 s idle and
//! 140 MiB more memory. `--renderer auto` (the default) therefore turns
//! accelerated compositing off for Sorite's own WebView only when the GPU is
//! known not to work:
//!
//! 1. no DRM render node that this user can open, or one served by a
//!    software-only kernel driver (`vgem`, `vkms`); or
//! 2. an earlier run's WebGL probe on the same render node reported a
//!    software rasteriser (cached in `renderer-probe.json` in the config
//!    directory).
//!
//! Otherwise the GPU path is kept and checked once after the first paint:
//! a web process that renders on the GPU holds the render node open, while
//! Mesa's software rasterisers do not. (WebGL's renderer string cannot tell:
//! WebKit masks it, reporting "Apple GPU" everywhere.) A software result is
//! cached, applied to the running view, and applied before creation from the
//! next start on.
//! `gpu` and `software` override everything; WebKit's own environment
//! variables still apply on top.
//!
//! WSL2 (WSLg) has no DRM render node: Mesa reaches the Windows GPU through
//! `/dev/dxg` (the `d3d12` driver). That device counts as a render node,
//! and a web process holding it open counts as rendering on the GPU.
//! Render nodes that exist but this user cannot open are reported in the
//! decision's reason (the usual fix is the `render` group), because Mesa's
//! own warnings about them do not say what to do.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Renderer {
    #[default]
    Auto,
    Gpu,
    Software,
}

impl std::str::FromStr for Renderer {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "auto" => Ok(Self::Auto),
            "gpu" => Ok(Self::Gpu),
            "software" => Ok(Self::Software),
            other => Err(format!(
                "--renderer: expected auto, gpu or software, not {other}"
            )),
        }
    }
}

/// Kernel DRM drivers that never accelerate rendering.
const SOFTWARE_DRM_DRIVERS: &[&str] = &["vgem", "vkms"];

/// A usable DRM render node and the kernel driver behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderNode {
    pub name: String,
    pub driver: Option<String>,
}

/// The first render node in `dri` (normally `/dev/dri`) that this user can
/// open read-write, with its driver read from `sys_drm`
/// (`/sys/class/drm/<node>/device/driver`).
pub fn find_render_node(dri: &Path, sys_drm: &Path) -> Option<RenderNode> {
    let mut nodes: Vec<PathBuf> = std::fs::read_dir(dri)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("renderD"))
        })
        .collect();
    nodes.sort();
    nodes.into_iter().find_map(|path| {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .ok()?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        let driver = std::fs::read_link(sys_drm.join(&name).join("device/driver"))
            .ok()
            .and_then(|l| l.file_name().map(|n| n.to_string_lossy().into_owned()));
        Some(RenderNode { name, driver })
    })
}

/// WSL2's GPU device (`/dev/dxg`), when this user can open it: Mesa's
/// `d3d12` driver renders on the Windows GPU through it.
pub fn find_dxg(dxg: &Path) -> Option<RenderNode> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dxg)
        .ok()?;
    Some(RenderNode {
        name: "dxg".into(),
        driver: Some("dxg".into()),
    })
}

/// The best GPU device: a DRM render node, else WSL2's `/dev/dxg`.
pub fn find_gpu(dri: &Path, sys_drm: &Path, dxg: &Path) -> Option<RenderNode> {
    find_render_node(dri, sys_drm).or_else(|| find_dxg(dxg))
}

/// Render nodes in `dri` that exist but this user cannot open (names).
pub fn inaccessible_render_nodes(dri: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dri) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("renderD"))
        })
        .filter(|p| {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(p)
                .is_err()
        })
        .filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
        .collect();
    out.sort();
    out.truncate(8);
    out
}

/// Whether a WebGL `UNMASKED_RENDERER_WEBGL` string names a software
/// rasteriser.
pub fn is_software_renderer(renderer: &str) -> bool {
    let r = renderer.to_ascii_lowercase();
    [
        "llvmpipe",
        "softpipe",
        "swrast",
        "swiftshader",
        "software rasterizer",
        "lavapipe",
    ]
    .iter()
    .any(|s| r.contains(s))
}

/// Whether any WebKit web process under `root` (descendants, including
/// those started through bubblewrap) holds a DRM render node open. `None`
/// when no web process was found or its descriptors cannot be read.
pub fn web_process_uses_render_node(proc_dir: &Path, root: u32) -> Option<bool> {
    let mut children: std::collections::HashMap<u32, Vec<u32>> = Default::default();
    let mut names: std::collections::HashMap<u32, String> = Default::default();
    for entry in std::fs::read_dir(proc_dir).ok()?.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else {
            continue;
        };
        names.insert(pid, stat[open + 1..close].to_owned());
        if let Some(ppid) = stat[close + 1..]
            .split_whitespace()
            .nth(1)
            .and_then(|p| p.parse().ok())
        {
            children.entry(ppid).or_default().push(pid);
        }
    }
    let mut stack = vec![root];
    let mut found = None;
    while let Some(pid) = stack.pop() {
        if let Some(kids) = children.get(&pid) {
            stack.extend(kids);
        }
        if !names
            .get(&pid)
            .is_some_and(|n| n.starts_with("WebKitWebProces"))
        {
            continue;
        }
        let Ok(fds) = std::fs::read_dir(proc_dir.join(pid.to_string()).join("fd")) else {
            continue;
        };
        let uses = fds.flatten().any(|fd| {
            std::fs::read_link(fd.path()).is_ok_and(|t| {
                let t = t.to_string_lossy();
                t.starts_with("/dev/dri/renderD") || t == "/dev/dxg"
            })
        });
        found = Some(found.unwrap_or(false) || uses);
    }
    found
}

/// A cached probe result for one render node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeCache {
    pub node: String,
    pub driver: Option<String>,
    pub renderer: String,
    pub software: bool,
}

impl ProbeCache {
    pub fn path(config_dir: &Path) -> PathBuf {
        config_dir.join("renderer-probe.json")
    }

    pub fn load(config_dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(Self::path(config_dir)).ok()?;
        if text.len() > 4096 {
            return None;
        }
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self, config_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(config_dir)?;
        let json = serde_json::to_string(self).map_err(std::io::Error::other)?;
        std::fs::write(Self::path(config_dir), json)
    }

    fn matches(&self, node: &RenderNode) -> bool {
        self.node == node.name && self.driver == node.driver
    }
}

/// What the host decided before creating the WebView.
#[cfg_attr(all(test, contract_types), derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    /// Accelerated compositing off.
    pub software: bool,
    /// Why, in a few words (shown in diagnostics).
    pub reason: String,
    /// The frontend should run the WebGL probe once.
    pub probe: bool,
}

pub fn decide(choice: Renderer, node: Option<&RenderNode>, cache: Option<&ProbeCache>) -> Decision {
    let d = |software: bool, reason: &str, probe: bool| Decision {
        software,
        reason: reason.to_owned(),
        probe,
    };
    match choice {
        Renderer::Gpu => d(false, "--renderer gpu", false),
        Renderer::Software => d(true, "--renderer software", false),
        Renderer::Auto => match node {
            None => d(true, "no usable GPU render node", false),
            Some(n)
                if n.driver
                    .as_deref()
                    .is_some_and(|dr| SOFTWARE_DRM_DRIVERS.contains(&dr)) =>
            {
                d(true, "software-only DRM driver", false)
            }
            Some(n) => match cache.filter(|c| c.matches(n)) {
                Some(c) if c.software => d(true, "WebGL probe found a software rasteriser", false),
                Some(_) => d(false, "WebGL probe found a GPU", false),
                None => d(false, "GPU render node; probing once", true),
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(driver: Option<&str>) -> RenderNode {
        RenderNode {
            name: "renderD128".into(),
            driver: driver.map(Into::into),
        }
    }

    #[test]
    fn overrides_win() {
        assert!(!decide(Renderer::Gpu, None, None).software);
        assert!(decide(Renderer::Software, Some(&node(Some("i915"))), None).software);
        assert_eq!("auto".parse(), Ok(Renderer::Auto));
        assert!("vulkan".parse::<Renderer>().is_err());
    }

    #[test]
    fn auto_uses_node_driver_and_cache() {
        assert!(decide(Renderer::Auto, None, None).software);
        assert!(decide(Renderer::Auto, Some(&node(Some("vgem"))), None).software);
        let fresh = decide(Renderer::Auto, Some(&node(Some("amdgpu"))), None);
        assert!(!fresh.software && fresh.probe);
        let cache = ProbeCache {
            node: "renderD128".into(),
            driver: Some("virtio_gpu".into()),
            renderer: "llvmpipe (LLVM 19.1.1, 256 bits)".into(),
            software: true,
        };
        let cached = decide(
            Renderer::Auto,
            Some(&node(Some("virtio_gpu"))),
            Some(&cache),
        );
        assert!(cached.software && !cached.probe);
        // A cache for another driver (GPU replaced) is ignored.
        assert!(decide(Renderer::Auto, Some(&node(Some("i915"))), Some(&cache)).probe);
    }

    #[test]
    fn software_renderer_names() {
        assert!(is_software_renderer("llvmpipe (LLVM 19.1.1, 256 bits)"));
        assert!(is_software_renderer("Google SwiftShader"));
        assert!(!is_software_renderer(
            "Mesa Intel(R) UHD Graphics 620 (KBL GT2)"
        ));
        assert!(!is_software_renderer(
            "AMD Radeon RX 6600 (radeonsi, navi23, LLVM 17)"
        ));
    }

    #[test]
    fn render_node_detection() {
        let dir = tempfile::tempdir().unwrap();
        let dri = dir.path().join("dri");
        let sys = dir.path().join("sys");
        assert_eq!(find_render_node(&dri, &sys), None);
        std::fs::create_dir_all(&dri).unwrap();
        std::fs::write(dri.join("card0"), b"").unwrap();
        assert_eq!(find_render_node(&dri, &sys), None);
        std::fs::write(dri.join("renderD128"), b"").unwrap();
        assert_eq!(find_render_node(&dri, &sys), Some(node(None)));
        #[cfg(unix)]
        {
            std::fs::create_dir_all(sys.join("renderD128/device")).unwrap();
            std::os::unix::fs::symlink(
                dir.path().join("drivers/vkms"),
                sys.join("renderD128/device/driver"),
            )
            .unwrap();
            assert_eq!(find_render_node(&dri, &sys), Some(node(Some("vkms"))));
        }
    }

    /// Regression (Ubuntu under WSLg): WSL2 has no DRM render node, only
    /// `/dev/dxg`; without it the GPU was taken as missing.
    #[test]
    fn wsl_gpu_device_counts_as_a_gpu() {
        let dir = tempfile::tempdir().unwrap();
        let dri = dir.path().join("dri");
        let sys = dir.path().join("sys");
        let dxg = dir.path().join("dxg");
        assert_eq!(find_gpu(&dri, &sys, &dxg), None);
        std::fs::write(&dxg, b"").unwrap();
        let found = find_gpu(&dri, &sys, &dxg).unwrap();
        assert_eq!(found.name, "dxg");
        let decision = decide(Renderer::Auto, Some(&found), None);
        assert!(!decision.software && decision.probe, "{decision:?}");
        // A DRM render node wins when there is one.
        std::fs::create_dir_all(&dri).unwrap();
        std::fs::write(dri.join("renderD128"), b"").unwrap();
        assert_eq!(find_gpu(&dri, &sys, &dxg), Some(node(None)));
        assert!(inaccessible_render_nodes(&dri).is_empty());
    }

    // `/proc` and device links are Linux concepts.
    #[cfg(unix)]
    #[test]
    fn web_process_render_node_scan() {
        let dir = tempfile::tempdir().unwrap();
        let proc_dir = dir.path();
        let mk = |pid: u32, ppid: u32, name: &str, fds: &[&str]| {
            let p = proc_dir.join(pid.to_string());
            std::fs::create_dir_all(p.join("fd")).unwrap();
            std::fs::write(p.join("stat"), format!("{pid} ({name}) S {ppid} 1 1")).unwrap();
            for (i, t) in fds.iter().enumerate() {
                std::os::unix::fs::symlink(t, p.join("fd").join(i.to_string())).unwrap();
            }
        };
        mk(10, 1, "sorite-web", &["/dev/null"]);
        assert_eq!(web_process_uses_render_node(proc_dir, 10), None);
        mk(11, 10, "bwrap", &[]);
        mk(12, 11, "WebKitWebProces", &["/dev/null", "socket:[1]"]);
        assert_eq!(web_process_uses_render_node(proc_dir, 10), Some(false));
        #[cfg(unix)]
        {
            mk(13, 11, "WebKitWebProces", &["/dev/dri/renderD128"]);
            assert_eq!(web_process_uses_render_node(proc_dir, 10), Some(true));
        }
        // WSLg: the web process renders through /dev/dxg.
        let wsl = tempfile::tempdir().unwrap();
        let p = wsl.path().join("20");
        std::fs::create_dir_all(p.join("fd")).unwrap();
        std::fs::write(p.join("stat"), "20 (sorite-web) S 1 1 1").unwrap();
        let w = wsl.path().join("21");
        std::fs::create_dir_all(w.join("fd")).unwrap();
        std::fs::write(w.join("stat"), "21 (WebKitWebProces) S 20 1 1").unwrap();
        std::os::unix::fs::symlink("/dev/dxg", w.join("fd/0")).unwrap();
        assert_eq!(web_process_uses_render_node(wsl.path(), 20), Some(true));
    }

    #[test]
    fn cache_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ProbeCache::load(dir.path()), None);
        let c = ProbeCache {
            node: "renderD128".into(),
            driver: None,
            renderer: "x".into(),
            software: false,
        };
        c.save(dir.path()).unwrap();
        assert_eq!(ProbeCache::load(dir.path()), Some(c));
    }
}
