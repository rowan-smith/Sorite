//! Image Inspector (P4E-037): which files it opens, its command, and the
//! reader of SVG files, which are checked and drawn by the same code as
//! icons (`ide-svg`). Everything else about images is the extension's
//! (`ide-images`) and goes through [`crate::artifacts`] like any other
//! inspected file.

use std::path::Path;
use std::sync::Arc;

use ide_artifacts::{
    ArtifactError, ArtifactInput, ArtifactProvider, Budget, Inspection, Picture, PictureEntry,
    PictureRequest, Probe, Registration, VirtualDocument,
};

use crate::Ide;
use crate::commands::{CommandContext, CommandDescriptor, CommandSource};
use crate::contracts::{ExtensionId, Origin};

pub const EXTENSION: &str = "sorite.image-inspector";
pub const INSPECT: &str = "sorite.image-inspector.inspect";
const COMMAND_OWNER: &str = "image-inspector";

/// Files that open as a picture, not as text.
const OPENS: [&str; 9] = [
    "png", "apng", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "cur",
];

fn commands() -> [CommandDescriptor; 1] {
    [CommandDescriptor::frontend(
        COMMAND_OWNER,
        INSPECT,
        "Inspect Image",
        "View",
        &[CommandContext::Editor],
    )]
}

/// The inspectors that the extension registers.
pub(crate) fn inspectors() -> Vec<Registration> {
    let Ok(id) = ExtensionId::parse(EXTENSION) else {
        return Vec::new();
    };
    let providers: [Arc<dyn ArtifactProvider>; 2] =
        [Arc::new(ide_images::ImageProvider), Arc::new(Svg)];
    providers
        .map(|provider| Registration {
            provider,
            origin: Origin::Extension { id: id.clone() },
        })
        .into()
}

impl Ide {
    /// Register the command while the extension is on.
    pub(crate) fn image_files_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.image_files {
            return;
        }
        if want {
            for err in self.register_commands(commands()) {
                debug_assert!(false, "Image Inspector command: {err}");
            }
        } else {
            for command in commands() {
                let owner = CommandSource::Frontend(COMMAND_OWNER.into());
                self.unregister_command(&command.id, &owner);
            }
        }
        self.image_files = want;
    }

    /// Whether opening `path` shows a picture: the extension is on, the name
    /// is that of an image, and the file lies in an open folder. An SVG file
    /// opens as the text that it is.
    pub fn opens_as_picture(&self, path: &Path) -> bool {
        self.image_files
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| OPENS.iter().any(|o| e.eq_ignore_ascii_case(o)))
            && self.owner_root_respelled(path).is_some()
    }
}

/// SVG files.
#[derive(Debug)]
struct Svg;

impl ArtifactProvider for Svg {
    fn id(&self) -> &str {
        "svg"
    }

    fn label(&self) -> &str {
        "SVG"
    }

    fn sniff(&self, probe: &Probe<'_>) -> bool {
        probe.extension().as_deref() == Some("svg")
    }

    fn inspect(&self, input: &ArtifactInput, _: &Budget) -> Result<Inspection, ArtifactError> {
        let mut out = Inspection {
            kind: "SVG image".into(),
            ..Inspection::default()
        };
        let mut fact = |name: &str, value: String| out.summary.push((name.to_owned(), value));
        let undrawn = match ide_svg::describe(&input.bytes) {
            Ok(about) => {
                fact("View box", about.view);
                if !about.colours.is_empty() {
                    fact("Colours", about.colours.join(", "));
                }
                ide_svg::Icon::parse(&input.bytes).err()
            }
            Err(why) => Some(why),
        };
        fact("File size", ide_images::file_size(input.bytes.len() as u64));
        out.pictures.push(PictureEntry {
            title: format!("Drawn {0} × {0}", ide_svg::MAX_PIXELS),
            width: ide_svg::MAX_PIXELS,
            height: ide_svg::MAX_PIXELS,
            undrawn: undrawn.map(|why| format!("Sorite does not draw this file: it {why}.")),
        });
        Ok(out)
    }

    fn document(
        &self,
        _: &ArtifactInput,
        key: &str,
        _: &Budget,
    ) -> Result<VirtualDocument, ArtifactError> {
        Err(ArtifactError::NotFound(format!("no document {key}")))
    }

    fn picture(
        &self,
        input: &ArtifactInput,
        request: &PictureRequest,
        _: &Budget,
    ) -> Result<Picture, ArtifactError> {
        let refused = |e: ide_svg::Refusal| ArtifactError::Unsupported(e.to_string());
        let most = request.max_pixels.isqrt().min(u64::from(request.max_side)) as u32;
        let drawn = ide_svg::Icon::parse(&input.bytes)
            .and_then(|icon| icon.draw(ide_svg::MAX_PIXELS.min(most)))
            .map_err(refused)?;
        let (mut transparent, mut partly) = (0, 0);
        let mut rgba = drawn.rgba;
        for pixel in rgba.chunks_exact_mut(4) {
            match pixel[3] {
                0 => transparent += 1,
                255 => {}
                alpha => {
                    partly += 1;
                    for channel in &mut pixel[..3] {
                        let whole = u16::from(*channel) * 255 / u16::from(alpha);
                        *channel = whole.min(255) as u8;
                    }
                }
            }
        }
        Ok(Picture {
            width: drawn.side,
            height: drawn.side,
            rgba,
            reduced: 1,
            transparent,
            partly,
            notes: Vec::new(),
        })
    }
}
