//! The icons of contributed packs on the screen (P4-035, ADR 0065): the
//! core's pixels ([`IconImages`]) copied into a few shared textures.
//!
//! Drawing never waits: an icon that is not ready is asked for, the
//! caller draws the built-in one, and the core wakes the window when the
//! pixels are there. Icons are drawn at the exact device size, on whole
//! pixels, so nothing is resampled. With the built-in packs none of this
//! exists: no texture, no table, one lookup that finds nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use eframe::egui::{self, Color32, ColorImage, Rect, TextureHandle, TextureOptions};
use ide_core::Ide;
use ide_core::contracts::appearance::PackAsset;
use ide_core::icon_images::{IconImage, IconImages, MAX_PIXELS};
use ide_core::icon_packs::Variant;
use ide_workbench::model::file_icons::{FileIcon, PackImage, workbench_icons};
use ide_workbench::model::icons::Icon;

use crate::style;

/// Side of a texture in pixels: 1 MiB of colours.
const PAGE: usize = 512;
/// Textures kept, and the most when one frame shows more than they hold.
const PAGES: usize = 2;
const MAX_PAGES: usize = 8;

type Key = (PackAsset, Variant, bool);

/// One texture of equal cells.
struct Page {
    texture: TextureHandle,
    side: usize,
    cells: HashMap<Key, usize>,
    used: u64,
}

impl Page {
    /// Icons and a pixel between them.
    fn per_row(side: usize) -> usize {
        PAGE / (side + 1)
    }

    fn origin(&self, cell: usize) -> [usize; 2] {
        let row = Self::per_row(self.side);
        [cell % row, cell / row].map(|n| n * (self.side + 1))
    }

    fn has_room(&self) -> bool {
        self.cells.len() < Self::per_row(self.side).pow(2)
    }
}

struct Drawn {
    images: Arc<IconImages>,
    generation: u64,
    appearance: u64,
    variant: Variant,
    frame: u64,
    pages: Vec<Page>,
    /// Workbench icons a pack or an override replaced.
    workbench: HashMap<Icon, FileIcon>,
}

#[derive(Clone)]
struct Shared(Arc<Mutex<Drawn>>);

fn id() -> egui::Id {
    egui::Id::unique("pack-icons")
}

/// Once per frame, before anything is painted.
pub fn begin_frame(ctx: &egui::Context, ide: &Ide) {
    let appearance = ide.appearance();
    let shared = ctx.data(|d| d.get_temp::<Shared>(id()));
    // Nothing to draw and nothing to change: the usual case.
    if shared.is_none() && !appearance.has_own_icons() {
        return;
    }
    if !appearance.has_own_icons() {
        ctx.data_mut(|d| d.remove::<Shared>(id()));
        return;
    }
    let images = ide.icon_images();
    images.begin_frame();
    let variant = if appearance.settings().high_contrast {
        Variant::HighContrast
    } else if style::tokens(ctx).variant == ide_core::theme::ThemeVariant::Light {
        Variant::Light
    } else {
        Variant::Dark
    };
    let shared = shared.unwrap_or_else(|| {
        let new = Shared(Arc::new(Mutex::new(Drawn {
            images: Arc::clone(images),
            generation: 0,
            appearance: 0,
            variant,
            frame: 0,
            pages: Vec::new(),
            workbench: HashMap::new(),
        })));
        ctx.data_mut(|d| d.insert_temp(id(), new.clone()));
        new
    });
    let mut d = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
    d.frame += 1;
    let generation = images.generation();
    if d.generation != generation || d.variant != variant {
        d.generation = generation;
        d.variant = variant;
        d.pages.clear();
    }
    if d.appearance != appearance.generation() {
        d.appearance = appearance.generation();
        d.workbench = workbench_icons(ide).into_iter().collect();
    }
}

fn drawn<T>(ctx: &egui::Context, f: impl FnOnce(&mut Drawn) -> T) -> Option<T> {
    let shared = ctx.data(|d| d.get_temp::<Shared>(id()))?;
    let mut d = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
    Some(f(&mut d))
}

/// What replaces a workbench icon, if anything does.
pub fn replacement(ctx: &egui::Context, icon: Icon) -> Option<FileIcon> {
    drawn(ctx, |d| d.workbench.get(&icon).cloned()).flatten()
}

/// Draw `image` centred in `rect`: in its own colours, or its shape in
/// `color`. `false` while it is not ready or when it cannot be drawn.
pub fn paint(painter: &egui::Painter, rect: Rect, image: &PackImage, color: Color32) -> bool {
    let ctx = painter.ctx();
    let scale = ctx.pixels_per_point();
    let side = (rect.width().min(rect.height()) * scale).round();
    if side < 1.0 {
        return false;
    }
    let pixels = (side as u32).min(MAX_PIXELS);
    let Some(Some((texture, uv))) = drawn(ctx, |d| d.place(ctx, image, pixels)) else {
        return false;
    };
    // On whole pixels, at the size it was drawn for.
    let corner = ((rect.center() * scale) - egui::Vec2::splat(side / 2.0)).round();
    let at = Rect::from_min_size(
        egui::pos2(corner.x / scale, corner.y / scale),
        egui::Vec2::splat(side / scale),
    );
    let tint = if image.original {
        Color32::WHITE
    } else {
        color
    };
    painter.image(texture, at, uv, tint);
    true
}

impl Drawn {
    /// The texture and the part of it that shows `image`, copied there
    /// first when it is new.
    fn place(
        &mut self,
        ctx: &egui::Context,
        image: &PackImage,
        pixels: u32,
    ) -> Option<(egui::TextureId, Rect)> {
        let key = (image.asset, self.variant, image.original);
        let side = pixels as usize;
        let frame = self.frame;
        let (page, cell) = if let Some(page) = self
            .pages
            .iter_mut()
            .find(|p| p.side == side && p.cells.contains_key(&key))
        {
            page.used = frame;
            let cell = page.cells[&key];
            (&*page, cell)
        } else {
            let raster = match self.images.get(image.asset, pixels, self.variant) {
                IconImage::Ready(raster) => raster,
                IconImage::Pending | IconImage::Failed => return None,
            };
            let raster = if image.original {
                raster
            } else {
                Arc::new((*raster).clone().into_mask())
            };
            let colours = ColorImage::from_rgba_premultiplied([side, side], &raster.rgba);
            let page = self.room(ctx, side)?;
            let cell = page.cells.len();
            page.cells.insert(key, cell);
            page.used = frame;
            let origin = page.origin(cell);
            page.texture
                .set_partial(origin, colours, TextureOptions::LINEAR);
            (&*page, cell)
        };
        let [x, y] = page.origin(cell).map(|n| n as f32 / PAGE as f32);
        let size = side as f32 / PAGE as f32;
        Some((
            page.texture.id(),
            Rect::from_min_size(egui::pos2(x, y), egui::Vec2::splat(size)),
        ))
    }

    /// A page with room for one more icon of `side`: one there is, a new
    /// one, or the one longest not shown, emptied. `None` when this frame
    /// shows more than [`MAX_PAGES`] hold.
    fn room(&mut self, ctx: &egui::Context, side: usize) -> Option<&mut Page> {
        if let Some(i) = self
            .pages
            .iter()
            .position(|p| p.side == side && p.has_room())
        {
            return self.pages.get_mut(i);
        }
        let old = (0..self.pages.len())
            .filter(|i| self.pages[*i].used < self.frame)
            .min_by_key(|i| self.pages[*i].used);
        if self.pages.len() >= PAGES
            && let Some(old) = old
        {
            // Dropping the handle frees the texture after this frame.
            self.pages.remove(old);
        } else if self.pages.len() >= MAX_PAGES {
            return None;
        }
        let texture = ctx.load_texture(
            "pack-icons",
            ColorImage::filled([PAGE, PAGE], Color32::TRANSPARENT),
            TextureOptions::LINEAR,
        );
        self.pages.push(Page {
            texture,
            side,
            cells: HashMap::new(),
            used: self.frame,
        });
        self.pages.last_mut()
    }
}

/// Textures in use, for the tests and the figures.
#[cfg(test)]
pub fn pages(ctx: &egui::Context) -> usize {
    drawn(ctx, |d| d.pages.len()).unwrap_or(0)
}
