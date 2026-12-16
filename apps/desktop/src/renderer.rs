//! Renderer choice, made before the first window (NF-004, ADR 0045).
//!
//! Two decisions: the toolkit renderer that draws the window (eframe's
//! `glow` OpenGL path, or `wgpu` when built with the `wgpu` feature), and
//! the editor presenter ([`crate::present`]). The command line wins, then
//! the environment (`SORITE_RENDERER`, `SORITE_PRESENTER`), then
//! `[native] renderer` in settings.toml, then the automatic choice. The decision and its reason are
//! logged on one line and shown in diagnostics.
//!
//! When the chosen renderer cannot start (no OpenGL context, no wgpu
//! adapter), the other one is tried once before giving up.

use crate::present;

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Choice {
    #[default]
    Auto,
    Glow,
    Wgpu,
}

impl std::str::FromStr for Choice {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "auto" => Ok(Self::Auto),
            "glow" | "opengl" => Ok(Self::Glow),
            "wgpu" => Ok(Self::Wgpu),
            other => Err(format!(
                "--renderer: expected auto, glow or wgpu, not {other}"
            )),
        }
    }
}

/// A renderer this build can start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Glow,
    Wgpu,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Self::Glow => "glow",
            Self::Wgpu => "wgpu",
        }
    }

    pub fn eframe(self) -> eframe::Renderer {
        match self {
            Self::Glow => eframe::Renderer::Glow,
            #[cfg(feature = "wgpu")]
            Self::Wgpu => eframe::Renderer::Wgpu,
            #[cfg(not(feature = "wgpu"))]
            Self::Wgpu => eframe::Renderer::Glow,
        }
    }
}

/// Built with the wgpu renderer.
pub const WGPU_BUILT: bool = cfg!(feature = "wgpu");

/// What the machine looks like, as far as can be told without a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gpu {
    /// A GPU device this user can open (Linux: a DRM render node or WSL's
    /// `/dev/dxg`).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Present,
    /// None: OpenGL will be a software rasteriser.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Absent,
    /// Cannot tell before a window (Windows, macOS).
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Unknown,
}

/// The operating system the default is chosen for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Windows,
    MacOs,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Where each answer came from.
#[derive(Debug, Clone, Default)]
pub struct Asked {
    pub cli_renderer: Option<Choice>,
    pub env_renderer: Option<String>,
    pub settings_renderer: Option<String>,
    pub cli_presenter: Option<present::Kind>,
    pub env_presenter: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub backend: Backend,
    /// Tried when `backend` cannot start.
    pub fallback: Option<Backend>,
    pub presenter: present::Kind,
    /// One line: what was chosen and why.
    pub reason: String,
}

fn parse<T: std::str::FromStr>(
    value: Option<&str>,
    notes: &mut Vec<String>,
    what: &str,
) -> Option<T> {
    let v = value?.trim();
    match v.parse() {
        Ok(t) => Some(t),
        Err(_) => {
            notes.push(format!("ignored {what} {v:?}"));
            None
        }
    }
}

pub fn decide(asked: &Asked, platform: Platform, gpu: Gpu, wgpu_built: bool) -> Decision {
    let mut notes = Vec::new();
    let (choice, from) = if let Some(c) = asked.cli_renderer {
        (c, "--renderer")
    } else if let Some(c) = parse(asked.env_renderer.as_deref(), &mut notes, "SORITE_RENDERER") {
        (c, "SORITE_RENDERER")
    } else if let Some(c) = parse(
        asked.settings_renderer.as_deref(),
        &mut notes,
        "settings native.renderer",
    ) {
        (c, "settings")
    } else {
        (Choice::Auto, "auto")
    };
    let (backend, why) = match choice {
        Choice::Glow => (Backend::Glow, from.to_owned()),
        Choice::Wgpu if wgpu_built => (Backend::Wgpu, from.to_owned()),
        Choice::Wgpu => {
            notes.push("wgpu not in this build".to_owned());
            (Backend::Glow, "wgpu unavailable".to_owned())
        }
        // The default: see ADR 0045 for the evidence behind it.
        Choice::Auto => auto(platform, gpu, wgpu_built),
    };
    let fallback = match backend {
        Backend::Glow if wgpu_built => Some(Backend::Wgpu),
        Backend::Glow => None,
        Backend::Wgpu => Some(Backend::Glow),
    };
    let (presenter, pwhy) = if let Some(k) = asked.cli_presenter {
        (k, "--presenter")
    } else if let Some(k) = parse(
        asked.env_presenter.as_deref(),
        &mut notes,
        "SORITE_PRESENTER",
    ) {
        (k, "SORITE_PRESENTER")
    } else {
        (present::Kind::Mesh, "default")
    };
    let mut reason = format!(
        "renderer {} ({why}), presenter {} ({pwhy})",
        backend.name(),
        match presenter {
            present::Kind::Mesh => "mesh",
            present::Kind::Retained => "retained",
        }
    );
    if !notes.is_empty() {
        reason.push_str("; ");
        reason.push_str(&notes.join("; "));
    }
    Decision {
        backend,
        fallback,
        presenter,
        reason,
    }
}

/// The automatic choice (ADR 0045, provisional until measured on
/// hardware):
///
/// * Linux: glow. On the measured machine it started sooner and held about
///   40 MiB less than wgpu, with or without a GPU device.
/// * Windows and macOS: wgpu (Direct3D 12, Metal). Windows machines without
///   an OpenGL 2 driver (CI runners, some virtual machines and remote
///   sessions) cannot start glow at all; OpenGL is deprecated on macOS.
///
/// Either way the other renderer is the fallback.
fn auto(platform: Platform, gpu: Gpu, wgpu_built: bool) -> (Backend, String) {
    let gpu = match gpu {
        Gpu::Present => ", GPU device found",
        Gpu::Absent => ", no GPU device (software rendering)",
        Gpu::Unknown => "",
    };
    match platform {
        Platform::Linux => (Backend::Glow, format!("auto: Linux{gpu}")),
        Platform::Windows | Platform::MacOs if wgpu_built => {
            (Backend::Wgpu, format!("auto: {platform:?}{gpu}"))
        }
        Platform::Windows | Platform::MacOs => (
            Backend::Glow,
            format!("auto: {platform:?}, wgpu not in this build"),
        ),
    }
}

/// Look for a GPU device without opening a window.
pub fn probe() -> Gpu {
    #[cfg(target_os = "linux")]
    {
        let openable = |p: &std::path::Path| {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(p)
                .is_ok()
        };
        if openable(std::path::Path::new("/dev/dxg")) {
            return Gpu::Present;
        }
        let Ok(dir) = std::fs::read_dir("/dev/dri") else {
            return Gpu::Absent;
        };
        for entry in dir.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.starts_with("renderD") {
                continue;
            }
            // Software-only kernel drivers never accelerate.
            let driver = std::fs::read_link(format!("/sys/class/drm/{name}/device/driver"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            if matches!(driver.as_deref(), Some("vgem" | "vkms")) {
                continue;
            }
            if openable(&entry.path()) {
                return Gpu::Present;
            }
        }
        Gpu::Absent
    }
    #[cfg(not(target_os = "linux"))]
    {
        Gpu::Unknown
    }
}

/// Start with `decision.backend`; if that fails before the window exists,
/// try the fallback once. Returns the backend that ran.
pub fn start<E: std::fmt::Display>(
    decision: &Decision,
    mut run: impl FnMut(Backend) -> Result<(), E>,
) -> Result<Backend, String> {
    match run(decision.backend) {
        Ok(()) => Ok(decision.backend),
        Err(first) => {
            let Some(other) = decision.fallback else {
                return Err(first.to_string());
            };
            log::warn!(
                "{} renderer could not start ({first}); trying {}",
                decision.backend.name(),
                other.name()
            );
            run(other)
                .map(|()| other)
                .map_err(|second| format!("{first}; {}: {second}", other.name()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_beats_environment_beats_settings() {
        let mut asked = Asked {
            settings_renderer: Some("wgpu".into()),
            ..Asked::default()
        };
        let d = decide(&asked, Platform::Linux, Gpu::Present, true);
        assert_eq!(d.backend, Backend::Wgpu);
        assert!(d.reason.contains("settings"), "{}", d.reason);
        asked.env_renderer = Some("glow".into());
        assert_eq!(
            decide(&asked, Platform::Linux, Gpu::Present, true).backend,
            Backend::Glow
        );
        asked.cli_renderer = Some(Choice::Wgpu);
        let d = decide(&asked, Platform::Linux, Gpu::Present, true);
        assert_eq!(
            (d.backend, d.fallback),
            (Backend::Wgpu, Some(Backend::Glow))
        );
        assert!(
            d.reason.starts_with("renderer wgpu (--renderer)"),
            "{}",
            d.reason
        );
    }

    #[test]
    fn unknown_values_are_ignored_and_reported() {
        let asked = Asked {
            env_renderer: Some("vulkan".into()),
            env_presenter: Some("fast".into()),
            ..Asked::default()
        };
        let d = decide(&asked, Platform::Linux, Gpu::Unknown, true);
        assert_eq!(d.backend, Backend::Glow);
        assert_eq!(d.presenter, present::Kind::Mesh);
        assert!(
            d.reason.contains("ignored SORITE_RENDERER \"vulkan\""),
            "{}",
            d.reason
        );
        assert!(
            d.reason.contains("ignored SORITE_PRESENTER"),
            "{}",
            d.reason
        );
    }

    #[test]
    fn a_renderer_missing_from_the_build_falls_back() {
        let asked = Asked {
            cli_renderer: Some(Choice::Wgpu),
            ..Asked::default()
        };
        let d = decide(&asked, Platform::Linux, Gpu::Present, false);
        assert_eq!((d.backend, d.fallback), (Backend::Glow, None));
        assert!(d.reason.contains("wgpu not in this build"));
    }

    #[test]
    fn a_renderer_that_cannot_start_is_followed_by_the_other() {
        let d = decide(&Asked::default(), Platform::Linux, Gpu::Absent, true);
        let started = start(&d, |b| {
            if b == Backend::Glow {
                Err::<(), String>("no GL context".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(started, Ok(Backend::Wgpu));
        let both_fail = start(&d, |_| Err::<(), String>("nothing".into()));
        assert!(both_fail.unwrap_err().contains("nothing"));
    }

    #[test]
    fn the_automatic_choice_per_platform() {
        let none = Asked::default();
        let linux = decide(&none, Platform::Linux, Gpu::Absent, true);
        assert_eq!(
            (linux.backend, linux.fallback),
            (Backend::Glow, Some(Backend::Wgpu))
        );
        assert!(
            linux.reason.contains("software rendering"),
            "{}",
            linux.reason
        );
        for p in [Platform::Windows, Platform::MacOs] {
            let d = decide(&none, p, Gpu::Unknown, true);
            assert_eq!(
                (d.backend, d.fallback),
                (Backend::Wgpu, Some(Backend::Glow))
            );
            let d = decide(&none, p, Gpu::Unknown, false);
            assert_eq!((d.backend, d.fallback), (Backend::Glow, None));
        }
    }
}
