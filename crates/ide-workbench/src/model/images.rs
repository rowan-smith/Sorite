//! Pictures of inspected files (Image Inspector, P4E-037): what the tab
//! says of them and how they lie in their area. The core reads and draws
//! (`ide_core::artifacts`); nothing here knows a toolkit.

use ide_core::artifacts::{
    ArtifactEntry, ArtifactId, DifferenceView, Inspection, Picture, PictureView,
};

use super::settings::grouped;

/// What lies under the clear parts of a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ground {
    /// Small squares, which show that it is clear there.
    #[default]
    Checks,
    Light,
    Dark,
}

impl Ground {
    pub const ALL: [Self; 3] = [Self::Checks, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::Checks => "Checks",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// How the picture of a tab is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Look {
    /// Which of the file's pictures.
    pub index: usize,
    /// Screen pixels for each pixel of the drawing; `None` fits it into its
    /// area, never larger than it is.
    pub zoom: Option<f32>,
    /// How far the picture's middle is moved from the area's, in points.
    pub pan: [f32; 2],
    pub ground: Ground,
    /// The artifact that this one is compared with.
    pub against: Option<ArtifactId>,
    /// Compared, show where the two differ rather than both.
    pub differences: bool,
}

/// The steps of zooming in and out.
const ZOOMS: [f32; 13] = [
    0.05, 0.1, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0,
];

/// The next step from `now`, larger or smaller.
pub fn step(now: f32, larger: bool) -> f32 {
    let close = now * 0.001;
    let next = if larger {
        ZOOMS.iter().find(|z| **z > now + close)
    } else {
        ZOOMS.iter().rev().find(|z| **z < now - close)
    };
    next.copied().unwrap_or(now)
}

/// The zoom at which a picture of `size` fits an area of `room`, both in
/// screen pixels. A small picture keeps its size.
pub fn fit(size: [f32; 2], room: [f32; 2]) -> f32 {
    (room[0] / size[0])
        .min(room[1] / size[1])
        .clamp(ZOOMS[0], 1.0)
}

/// Keep some of the picture in sight: its middle moves no further than half
/// of its own size and half of the area's.
pub fn held(pan: [f32; 2], drawn: [f32; 2], room: [f32; 2]) -> [f32; 2] {
    std::array::from_fn(|i| {
        // What fits wholly stays in the middle.
        let most = ((drawn[i] - room[i]) / 2.0).max(0.0);
        pan[i].clamp(-most, most)
    })
}

/// `37 %` of the picture's own size: a picture that was made smaller counts.
pub fn zoom_text(zoom: f32, picture: &Picture) -> String {
    let real = zoom * 100.0 / picture.reduced as f32;
    if real < 10.0 {
        format!("{real:.1} %")
    } else {
        format!("{real:.0} %")
    }
}

/// What to say below a picture: how it is drawn and how much is clear.
pub fn notes(picture: &Picture) -> Vec<String> {
    let mut out = Vec::new();
    if picture.reduced > 1 {
        out.push(format!(
            "Drawn smaller: one pixel for each {0} × {0} of the file",
            picture.reduced
        ));
    }
    let clear = picture.transparent + picture.partly;
    if clear == 0 {
        out.push("No pixel is transparent".into());
    } else {
        let side = u64::from(picture.reduced);
        // Cells at the edge may stand for fewer: close enough for a share.
        let all = u64::from(picture.width) * u64::from(picture.height) * side * side;
        let share = |n: u64| match n as f64 * 100.0 / all as f64 {
            s if n > 0 && s < 0.1 => "under 0.1 %".to_owned(),
            s => format!("{s:.1} %"),
        };
        out.push(format!(
            "{} fully transparent, {} partly",
            share(picture.transparent),
            share(picture.partly)
        ));
    }
    out.extend(picture.notes.iter().cloned());
    out
}

/// The pixel under the pointer: place in the file, colour, and how opaque
/// it is where it is not wholly so.
pub fn pixel_text(picture: &Picture, x: u32, y: u32) -> Option<String> {
    let [r, g, b, a] = picture.pixel(x, y)?;
    let place = format!("{}, {}", x * picture.reduced, y * picture.reduced);
    Some(match a {
        0 => format!("{place}  transparent"),
        255 => format!("{place}  #{r:02X}{g:02X}{b:02X}"),
        _ => format!(
            "{place}  #{r:02X}{g:02X}{b:02X}{a:02X}, {} % opaque",
            u32::from(a) * 100 / 255
        ),
    })
}

/// Whether `path` is below another entry of `list`, which says enough: an
/// image without its camera's metadata has none of the values in it.
pub fn below_another(list: &[String], path: &str) -> bool {
    path.match_indices('/')
        .any(|(at, _)| list.iter().any(|other| *other == path[..at]))
}

/// What the comparison of two pictures found.
pub fn difference_text(view: &DifferenceView) -> String {
    match view {
        DifferenceView::Working => "Comparing the pixels…".into(),
        DifferenceView::Failed(why) => format!("The pixels could not be compared: {why}"),
        DifferenceView::Ready(None) => {
            "The pictures have different sizes: their pixels are not compared.".into()
        }
        DifferenceView::Ready(Some(d)) if d.different == 0 => "Every pixel is the same.".into(),
        DifferenceView::Ready(Some(d)) => {
            let share = d.different as f64 * 100.0 / d.pixels as f64;
            let share = if share < 0.1 {
                "under 0.1 %".to_owned()
            } else {
                format!("{share:.1} %")
            };
            format!(
                "{} of {} pixels differ ({share}), at most by {} of 255.",
                grouped(d.different),
                grouped(d.pixels),
                d.largest
            )
        }
    }
}

/// The facts of the tab as text, for the clipboard. What can name a place
/// or a person is not in the inspection, so it is not here.
pub fn details(entry: &ArtifactEntry) -> Option<String> {
    let inspection: &Inspection = entry.inspection()?;
    let mut out = format!("{}: {}\n", entry.name, inspection.kind);
    for (name, value) in &inspection.summary {
        out.push_str(&format!("{name}: {value}\n"));
    }
    for node in &inspection.nodes {
        let indent = "  ".repeat(node.depth.into());
        let detail = node.detail.as_deref().unwrap_or_default();
        out.push_str(format!("{indent}{}: {detail}", node.label).trim_end());
        out.push('\n');
    }
    for warning in &inspection.warnings {
        out.push_str(&format!("Warning: {warning}\n"));
    }
    Some(out)
}

/// What a screen reader says of the picture.
pub fn spoken(entry: &ArtifactEntry, index: usize) -> String {
    let size = entry
        .inspection()
        .and_then(|i| i.pictures.get(index))
        .map(|p| format!(", {} by {} pixels", p.width, p.height));
    format!("Picture of {}{}", entry.name, size.unwrap_or_default())
}

/// Ask for the picture `index` of `entry` unless it was asked for.
pub fn wanted(entry: &ArtifactEntry, index: usize) -> bool {
    let drawable = entry
        .inspection()
        .and_then(|i| i.pictures.get(index))
        .is_some_and(|p| p.undrawn.is_none());
    drawable && entry.picture(index).is_none()
}

/// The pixels, once they are there.
pub fn ready(entry: &ArtifactEntry, index: usize) -> Option<&std::sync::Arc<Picture>> {
    match entry.picture(index)? {
        PictureView::Ready(picture) => Some(picture),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(reduced: u32) -> Picture {
        Picture {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 16, 255, 1, 2, 3, 128],
            reduced,
            transparent: 0,
            partly: 1,
            notes: vec!["The file ends early.".into()],
        }
    }

    #[test]
    fn zoom_goes_in_steps_and_fits() {
        assert_eq!(step(1.0, true), 1.5);
        assert_eq!(step(1.0, false), 0.75);
        assert_eq!(step(0.37, true), 0.5);
        assert_eq!(step(0.37, false), 0.25);
        assert_eq!((step(64.0, true), step(0.05, false)), (64.0, 0.05));
        assert_eq!(fit([100.0, 50.0], [400.0, 400.0]), 1.0);
        assert_eq!(fit([800.0, 100.0], [400.0, 400.0]), 0.5);
        assert_eq!(zoom_text(0.5, &picture(4)), "12 %");
        assert_eq!(zoom_text(0.25, &picture(4)), "6.2 %");
    }

    #[test]
    fn a_picture_cannot_be_moved_out_of_sight() {
        let room = [100.0, 100.0];
        assert_eq!(held([500.0, -500.0], [300.0, 50.0], room), [100.0, 0.0]);
        assert_eq!(held([20.0, 0.0], [300.0, 50.0], room), [20.0, 0.0]);
    }

    #[test]
    fn a_group_stands_for_what_is_in_it() {
        let list = ["EXIF", "EXIF/Maker", "Texts/Title"].map(String::from);
        let kept: Vec<_> = list.iter().filter(|p| !below_another(&list, p)).collect();
        assert_eq!(kept, ["EXIF", "Texts/Title"]);
        assert_eq!(
            [grouped(7), grouped(65_536), grouped(100_000)],
            ["7", "65,536", "100,000"]
        );
    }

    #[test]
    fn what_is_seen_is_said() {
        assert_eq!(pixel_text(&picture(1), 0, 0).unwrap(), "0, 0  #FF0010");
        assert_eq!(
            pixel_text(&picture(4), 1, 0).unwrap(),
            "4, 0  #01020380, 50 % opaque"
        );
        assert_eq!(pixel_text(&picture(1), 2, 0), None);
        assert_eq!(
            notes(&picture(1)),
            [
                "0.0 % fully transparent, 50.0 % partly",
                "The file ends early."
            ]
        );
        assert!(notes(&picture(4))[0].contains("4 × 4"));
    }
}
