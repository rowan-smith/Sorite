//! The presenter: draws an editor view's scene with egui.
//!
//! Views know nothing of the renderer. A host calls [`present`] once per
//! visible view; replacing the renderer (NF-004) replaces this file only.

use eframe::egui::{self, Color32, Pos2, Rect, TextureHandle, TextureOptions};
use ide_editor_view::{Scene, Shared};

/// The glyph atlas as an egui texture, uploaded again only where it
/// changed.
#[derive(Default)]
pub struct Atlas {
    texture: Option<(TextureHandle, u64)>,
}

impl std::fmt::Debug for Atlas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Atlas")
            .field("generation", &self.texture.as_ref().map(|t| t.1))
            .finish()
    }
}

impl Atlas {
    fn upload(&mut self, ctx: &egui::Context, shared: &mut Shared) -> egui::TextureId {
        let atlas = &mut shared.atlas;
        let size = [atlas.width as usize, atlas.height as usize];
        match &mut self.texture {
            Some((tex, generation)) if *generation == atlas.generation => {
                if let Some((y0, y1)) = atlas.dirty.take() {
                    let rows = &atlas.pixels
                        [(y0 * atlas.width * 4) as usize..(y1 * atlas.width * 4) as usize];
                    let image = egui::ColorImage::from_rgba_premultiplied(
                        [size[0], (y1 - y0) as usize],
                        rows,
                    );
                    tex.set_partial([0, y0 as usize], image, TextureOptions::NEAREST);
                }
            }
            _ => {
                let image = egui::ColorImage::from_rgba_premultiplied(size, &atlas.pixels);
                let tex = ctx.load_texture("editor-glyphs", image, TextureOptions::NEAREST);
                atlas.dirty = None;
                self.texture = Some((tex, atlas.generation));
            }
        }
        self.texture.as_ref().map(|t| t.0.id()).unwrap_or_default()
    }
}

/// Draw `scene` (physical pixels, origin at the view's top-left corner)
/// as one textured mesh clipped to `clip` (points). `origin` is the view's
/// top-left corner in physical pixels. Carets are drawn when `caret_on`.
pub fn present(
    painter: &egui::Painter,
    atlas: &mut Atlas,
    shared: &mut Shared,
    scene: &Scene,
    origin: Pos2,
    ppp: f32,
    caret_on: bool,
) {
    let texture = atlas.upload(painter.ctx(), shared);
    let atlas = &shared.atlas;
    let (aw, ah) = (atlas.width as f32, atlas.height as f32);
    let (wu, wv) = atlas.white();
    let white = Pos2::new(wu / aw, wv / ah);
    let mut mesh = egui::Mesh::with_texture(texture);
    let at = |x: f32, y: f32| Pos2::new((origin.x + x) / ppp, (origin.y + y) / ppp);
    let rgba = |c: [u8; 4]| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
    let solid = |mesh: &mut egui::Mesh, r: &ide_editor_view::Rect| {
        let rect = Rect::from_min_max(at(r.x, r.y), at(r.x + r.w, r.y + r.h));
        mesh.add_rect_with_uv(rect, Rect::from_min_max(white, white), rgba(r.color));
    };
    let carets = if caret_on { scene.carets.len() } else { 0 };
    mesh.reserve_triangles(
        (scene.below.len() + scene.glyphs.len() + scene.above.len() + carets) * 2,
    );
    for r in &scene.below {
        solid(&mut mesh, r);
    }
    for g in &scene.glyphs {
        let rect = Rect::from_min_max(at(g.x, g.y), at(g.x + g.w, g.y + g.h));
        let uv = Rect::from_min_max(
            Pos2::new(g.u / aw, g.v / ah),
            Pos2::new((g.u + g.w) / aw, (g.v + g.h) / ah),
        );
        mesh.add_rect_with_uv(rect, uv, rgba(g.color));
    }
    for r in &scene.above {
        solid(&mut mesh, r);
    }
    if caret_on {
        for r in &scene.carets {
            solid(&mut mesh, r);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}
