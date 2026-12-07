//! 004K: WebKitGTK renderer choice on Linux, decided per machine.
//!
//! WebKitGTK's default renderer (accelerated compositing over DMA-BUF) is
//! the right choice on a GPU, but without one every frame is drawn by Mesa's
//! software rasteriser (llvmpipe): on the 004 VM that costs about 2.8 s of
//! CPU per 10 s idle and 150 MiB more memory. Disabling DMA-BUF globally
//! (`WEBKIT_DISABLE_DMABUF_RENDERER=1`) fixes that but would also take it
//! away from machines where it works. Instead the Tauri 2 host turns off
//! accelerated compositing for the one WebView, through the
//! `hardware-acceleration-policy` setting, only when the machine has no GPU
//! render node, or when the user asks for it.
//!
//! `--renderer auto|gpu|software`; `auto` is the default. This module is
//! the runtime-independent decision; the Tauri 2 host applies it
//! (`main.rs`). Environment
//! variables that WebKit reads itself still win, so a user can always
//! override the choice.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Renderer {
    /// Software compositing when no GPU render node is usable.
    #[default]
    Auto,
    /// Leave WebKit's default (accelerated compositing, DMA-BUF).
    Gpu,
    /// Always turn accelerated compositing off.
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

/// Whether the WebView should run without accelerated compositing.
pub fn use_software(choice: Renderer, gpu_render_node: bool) -> bool {
    match choice {
        Renderer::Gpu => false,
        Renderer::Software => true,
        Renderer::Auto => !gpu_render_node,
    }
}

/// Whether `dri` (normally `/dev/dri`) has a DRM render node that this user
/// can open. Without one, Mesa can only rasterise in software. A render node
/// does not prove that the driver accelerates (a VM may expose a 2D-only
/// device); `--renderer software` covers that case.
pub fn has_render_node(dri: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dri) else {
        return false;
    };
    entries.flatten().any(|e| {
        e.file_name().to_string_lossy().starts_with("renderD")
            && std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(e.path())
                .is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice() {
        assert!(!use_software(Renderer::Gpu, false));
        assert!(use_software(Renderer::Software, true));
        assert!(use_software(Renderer::Auto, false));
        assert!(!use_software(Renderer::Auto, true));
        assert_eq!("auto".parse(), Ok(Renderer::Auto));
        assert!("vulkan".parse::<Renderer>().is_err());
    }

    #[test]
    fn render_node_detection() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!has_render_node(&dir.path().join("missing")));
        assert!(!has_render_node(dir.path()));
        std::fs::write(dir.path().join("card0"), b"").unwrap();
        assert!(!has_render_node(dir.path()));
        std::fs::write(dir.path().join("renderD128"), b"").unwrap();
        assert!(has_render_node(dir.path()));
    }
}
