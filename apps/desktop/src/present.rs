//! Presenters: draw an editor view's scene on the window.
//!
//! Views know nothing of the renderer. A host hands each visible view's
//! scene to one [`Presenter`]; there are two:
//!
//! * [`MeshPresenter`]: one textured mesh per view (glyph atlas texture,
//!   solid rectangles through its white texel). The toolkit renderer
//!   (glow or wgpu) draws it. Costs nothing on the CPU beyond building
//!   the mesh; the GPU redraws it with the window.
//! * [`RetainedPresenter`]: the view's retained software surface
//!   ([`ide_editor_view::raster::Retained`]), uploaded to one texture per
//!   view, only where bands changed or the caret blinked. The reference
//!   for tests, and the path for machines without a usable GPU.
//!
//! Both draw the same pixels within a stated tolerance
//! (`tests::presenters_draw_the_same_scene`).

use eframe::egui::{self, Color32, Pos2, Rect, TextureHandle, TextureOptions};
use ide_editor_view::raster::{Order, Retained};
use ide_editor_view::{Scene, Shared};

/// Which presenter draws the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Mesh,
    Retained,
}

impl std::str::FromStr for Kind {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "mesh" => Ok(Self::Mesh),
            "retained" => Ok(Self::Retained),
            other => Err(format!(
                "--presenter: expected mesh or retained, not {other}"
            )),
        }
    }
}

/// Where a view is drawn: its top-left corner and size in physical pixels
/// (on the pixel grid), the scale, and which view (`slot`, such as the
/// pane) so that a presenter can keep state per view.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub origin: Pos2,
    pub size: [u32; 2],
    pub ppp: f32,
    pub slot: usize,
}

/// Scene in, pixels on the window out.
pub trait Presenter {
    fn kind(&self) -> Kind;
    /// Draw `scene` (physical pixels, origin at the view's top-left
    /// corner) with `painter`, which clips to the view. Carets are drawn
    /// when `caret_on`.
    fn present(
        &mut self,
        painter: &egui::Painter,
        shared: &mut Shared,
        scene: &Scene,
        target: Target,
        caret_on: bool,
    );
    /// Bytes held outside the toolkit (CPU surfaces), for diagnostics.
    fn bytes(&self) -> usize {
        0
    }
}

pub fn new(kind: Kind) -> Box<dyn Presenter> {
    match kind {
        Kind::Mesh => Box::<MeshPresenter>::default(),
        Kind::Retained => Box::<RetainedPresenter>::default(),
    }
}

/// The toolkit path: one textured mesh per view.
#[derive(Debug, Default)]
pub struct MeshPresenter {
    atlas: Atlas,
}

impl Presenter for MeshPresenter {
    fn kind(&self) -> Kind {
        Kind::Mesh
    }
    fn present(
        &mut self,
        painter: &egui::Painter,
        shared: &mut Shared,
        scene: &Scene,
        target: Target,
        caret_on: bool,
    ) {
        present(
            painter,
            &mut self.atlas,
            shared,
            scene,
            target.origin,
            target.ppp,
            caret_on,
        );
    }
}

/// Retained surfaces kept at most: one per pane.
pub const MAX_SURFACES: usize = 14;
/// The presenter slot of the shown terminal: past the editor panes' slots.
pub const TERMINAL_SLOT: usize = MAX_SURFACES - 1;
/// The presenter slot of the Run window's output.
pub const OUTPUT_SLOT: usize = MAX_SURFACES - 2;
/// The surface of the Debugger's console.
pub const DEBUG_CONSOLE_SLOT: usize = MAX_SURFACES - 3;
/// The right column of a side-by-side comparison (the left one uses its
/// editor group's slot).
pub const DIFF_SLOT: usize = MAX_SURFACES - 4;
/// The first of the three sides of a merge (ours, base, theirs), shown
/// above the result in one editor group at a time.
pub const MERGE_SLOT: usize = MAX_SURFACES - 7;
/// The AI window's conversation, its agent log and the open AI dialog's
/// text (NF-020).
pub const AI_CHAT_SLOT: usize = MAX_SURFACES - 8;
pub const AI_LOG_SLOT: usize = MAX_SURFACES - 9;
pub const AI_DIALOG_SLOT: usize = MAX_SURFACES - 10;
/// Band height of a retained surface, in pixels.
pub const BAND: u32 = 16;

struct Surface {
    raster: Retained,
    texture: Option<TextureHandle>,
}

/// The retained path: a software surface per view, uploaded where it
/// changed. Holds at most [`MAX_SURFACES`] surfaces (a slot past that
/// reuses the last one, which then redraws in full).
#[derive(Default)]
pub struct RetainedPresenter {
    surfaces: Vec<Surface>,
    /// Pixels uploaded by the last `present`, and in all.
    pub last_upload: u64,
    pub uploaded: u64,
}

impl std::fmt::Debug for RetainedPresenter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RetainedPresenter")
            .field("surfaces", &self.surfaces.len())
            .field("uploaded", &self.uploaded)
            .finish()
    }
}

impl Presenter for RetainedPresenter {
    fn kind(&self) -> Kind {
        Kind::Retained
    }
    fn present(
        &mut self,
        painter: &egui::Painter,
        shared: &mut Shared,
        scene: &Scene,
        target: Target,
        caret_on: bool,
    ) {
        let slot = target.slot.min(MAX_SURFACES - 1);
        while self.surfaces.len() <= slot {
            self.surfaces.push(Surface {
                raster: Retained::new(Order::Rgba, BAND),
                texture: None,
            });
        }
        let surface = &mut self.surfaces[slot];
        let [w, h] = target.size;
        if w == 0 || h == 0 {
            return;
        }
        let damage = surface.raster.update(scene, &shared.atlas, w, h, caret_on);
        let front = surface.raster.front();
        let size = [w as usize, h as usize];
        self.last_upload = 0;
        match &mut surface.texture {
            Some(tex) if tex.resolution() == size => {
                for d in damage {
                    let mut rows = Vec::with_capacity((d.w * d.h * 4) as usize);
                    for y in d.y..d.y + d.h {
                        let at = ((y * w + d.x) * 4) as usize;
                        rows.extend_from_slice(&front[at..at + (d.w * 4) as usize]);
                    }
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [d.w as usize, d.h as usize],
                        &rows,
                    );
                    tex.set_partial([d.x as usize, d.y as usize], image, TextureOptions::NEAREST);
                    self.last_upload += u64::from(d.w) * u64::from(d.h);
                }
            }
            _ => {
                let image = egui::ColorImage::from_rgba_unmultiplied(size, front);
                surface.texture = Some(painter.ctx().load_texture(
                    format!("editor-surface-{slot}"),
                    image,
                    TextureOptions::NEAREST,
                ));
                self.last_upload = u64::from(w) * u64::from(h);
            }
        }
        self.uploaded += self.last_upload;
        let tex = surface.texture.as_ref().expect("uploaded above");
        let ppp = target.ppp;
        let rect = Rect::from_min_size(
            Pos2::new(target.origin.x / ppp, target.origin.y / ppp),
            egui::vec2(w as f32 / ppp, h as f32 / ppp),
        );
        painter.image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    fn bytes(&self) -> usize {
        self.surfaces.iter().map(|s| s.raster.bytes()).sum()
    }
}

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
pub(crate) fn present(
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

#[cfg(test)]
mod tests {
    //! Each presenter draws the same scene. Their egui output (meshes and
    //! textures) is rasterised on the CPU by a small reference rasteriser
    //! (pixel centres, nearest texels, premultiplied source-over, no
    //! feathering) and compared with `ide_editor_view::testing::rasterize`.
    use super::*;
    use eframe::egui::epaint::{ClippedPrimitive, ImageData, Primitive, TextureId};
    use ide_editor_view::testing::{Lines, rasterize};
    use ide_editor_view::{Colors, LineDeco, Style, View};
    use std::collections::HashMap;

    struct Canvas {
        w: usize,
        h: usize,
        px: Vec<[f32; 4]>,
        /// Physical pixels per point.
        ppp: f32,
        textures: HashMap<TextureId, (usize, usize, Vec<egui::Color32>)>,
    }

    impl Canvas {
        fn take_textures(&mut self, delta: &egui::TexturesDelta) {
            for (id, ds) in &delta.set {
                for d in ds {
                    let ImageData::Color(img) = &d.image;
                    let (w, h) = (img.resolution()[0], img.resolution()[1]);
                    match d.pos {
                        None => {
                            self.textures.insert(*id, (w, h, img.pixels().to_vec()));
                        }
                        Some([x0, y0]) => {
                            let t = self.textures.get_mut(id).expect("partial after full");
                            for y in 0..h {
                                for x in 0..w {
                                    t.2[(y0 + y) * t.0 + x0 + x] = img.pixels()[y * w + x];
                                }
                            }
                        }
                    }
                }
            }
        }

        fn draw(&mut self, prims: &[ClippedPrimitive]) {
            for p in prims {
                let Primitive::Mesh(mesh) = &p.primitive else {
                    continue;
                };
                let tex = &self.textures[&mesh.texture_id];
                let clip = p.clip_rect * self.ppp;
                // egui meshes from presenters are quads (two triangles
                // each); a pixel is drawn once per quad, by the first
                // triangle that holds its centre.
                for quad in mesh.indices.chunks_exact(6) {
                    let v: [_; 6] = std::array::from_fn(|k| {
                        let mut v = mesh.vertices[quad[k] as usize];
                        v.pos = (v.pos.to_vec2() * self.ppp).to_pos2();
                        v
                    });
                    let min_x = v
                        .iter()
                        .map(|v| v.pos.x)
                        .fold(f32::MAX, f32::min)
                        .max(clip.min.x);
                    let max_x = v
                        .iter()
                        .map(|v| v.pos.x)
                        .fold(f32::MIN, f32::max)
                        .min(clip.max.x);
                    let min_y = v
                        .iter()
                        .map(|v| v.pos.y)
                        .fold(f32::MAX, f32::min)
                        .max(clip.min.y);
                    let max_y = v
                        .iter()
                        .map(|v| v.pos.y)
                        .fold(f32::MIN, f32::max)
                        .min(clip.max.y);
                    let (y0, y1) = (
                        min_y.max(0.0).round() as usize,
                        (max_y.round().max(0.0) as usize).min(self.h),
                    );
                    let (x0, x1) = (
                        min_x.max(0.0).round() as usize,
                        (max_x.round().max(0.0) as usize).min(self.w),
                    );
                    for y in y0..y1 {
                        for x in x0..x1 {
                            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                            let hit = [&v[0..3], &v[3..6]].into_iter().find_map(|t| {
                                let area = (t[1].pos.x - t[0].pos.x) * (t[2].pos.y - t[0].pos.y)
                                    - (t[2].pos.x - t[0].pos.x) * (t[1].pos.y - t[0].pos.y);
                                if area.abs() < 1e-6 {
                                    return None;
                                }
                                let e = |a: egui::Pos2, b: egui::Pos2| {
                                    ((b.x - a.x) * (cy - a.y) - (cx - a.x) * (b.y - a.y)) / area
                                };
                                let l = [
                                    e(t[1].pos, t[2].pos),
                                    e(t[2].pos, t[0].pos),
                                    e(t[0].pos, t[1].pos),
                                ];
                                (l.iter().all(|l| *l >= -1e-4)).then(|| {
                                    let u = l[0] * t[0].uv.x + l[1] * t[1].uv.x + l[2] * t[2].uv.x;
                                    let w = l[0] * t[0].uv.y + l[1] * t[1].uv.y + l[2] * t[2].uv.y;
                                    (u, w, t[0].color)
                                })
                            });
                            let Some((u, t, color)) = hit else { continue };
                            let tx = ((u * tex.0 as f32).floor().max(0.0) as usize).min(tex.0 - 1);
                            let ty = ((t * tex.1 as f32).floor().max(0.0) as usize).min(tex.1 - 1);
                            let texel = tex.2[ty * tex.0 + tx].to_array();
                            let c = color.to_array();
                            let src: [f32; 4] = std::array::from_fn(|k| {
                                f32::from(texel[k]) * f32::from(c[k]) / (255.0 * 255.0)
                            });
                            let d = &mut self.px[y * self.w + x];
                            for k in 0..4 {
                                d[k] = src[k] + d[k] * (1.0 - src[3]);
                            }
                        }
                    }
                }
            }
        }

        fn rgba(&self) -> Vec<u8> {
            self.px
                .iter()
                .flat_map(|p| [0, 1, 2, 3].map(|k| (p[k] * 255.0).round().clamp(0.0, 255.0) as u8))
                .collect()
        }
    }

    /// Draw `scene` with `presenter` over two frames (the second exercises
    /// partial uploads) and rasterise what egui would hand the GPU.
    fn through(
        presenter: &mut dyn Presenter,
        shared: &mut Shared,
        scenes: &[&Scene],
        size: [u32; 2],
        ppp: f32,
        caret: bool,
    ) -> Vec<u8> {
        let ctx = egui::Context::default();
        ctx.tessellation_options_mut(|o| o.feathering = false);
        let (w, h) = (size[0] as usize, size[1] as usize);
        let mut canvas = Canvas {
            w,
            h,
            px: vec![[0.0; 4]; w * h],
            ppp,
            textures: HashMap::new(),
        };
        let mut prims = Vec::new();
        for scene in scenes {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(w as f32 / ppp, h as f32 / ppp),
                )),
                ..Default::default()
            };
            let mut input = input;
            input
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(ppp);
            let mut out = ctx.run_ui(input, |ui| {
                let painter = ui.ctx().layer_painter(egui::LayerId::background());
                let target = Target {
                    origin: Pos2::ZERO,
                    size,
                    ppp,
                    slot: 0,
                };
                presenter.present(&painter, shared, scene, target, caret);
            });
            canvas.take_textures(&out.textures_delta);
            out.textures_delta.clear();
            prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        }
        canvas.draw(&prims);
        canvas.rgba()
    }

    /// Fraction of pixels with a colour channel differing by more than 2.
    fn differing(a: &[u8], b: &[u8]) -> f64 {
        assert_eq!(a.len(), b.len());
        let n = a
            .chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(p, q)| (0..3).any(|k| p[k].abs_diff(q[k]) > 2))
            .count();
        n as f64 / (a.len() / 4) as f64
    }

    fn scene_with_everything(shared: &mut Shared, edit: bool) -> Scene {
        let text: String = (0..40)
            .map(|i| format!("fn line_{i}() {{ let mixed = \"שלום {i}\"; }} // 漢字\n"))
            .collect();
        let mut src = Lines::new(&text);
        let mut deco = LineDeco::default();
        deco.backgrounds.push((3..12, [200, 40, 40, 64]));
        deco.squiggles.push((0..2, [255, 0, 0, 255]));
        deco.strikes.push((14..20, [90, 90, 90, 255]));
        src.deco.push((2, deco));
        if edit {
            src.lines[5].insert_str(0, "edited ");
        }
        let mut view = View::new();
        view.set_size(700.0, 400.0);
        let mut scene = Scene::default();
        view.paint(shared, &src, &mut scene);
        // A translucent overlay, as the paused-line tint is.
        scene.above.push(ide_editor_view::Rect {
            x: 0.0,
            y: 60.0,
            w: 700.0,
            h: 20.0,
            color: [255, 220, 0, 48],
        });
        scene
    }

    #[test]
    fn presenters_draw_the_same_scene() {
        let mut shared = Shared::new(Style::new(15.0), Colors::default());
        let first = scene_with_everything(&mut shared, false);
        let second = scene_with_everything(&mut shared, true);
        let size = [700u32, 400u32];
        for (caret, ppp) in [(true, 1.0), (false, 1.0), (true, 2.0), (true, 1.5)] {
            let reference = rasterize(&second, &shared.atlas, 700, 400, caret);
            let mesh = through(
                &mut MeshPresenter::default(),
                &mut shared,
                &[&first, &second],
                size,
                ppp,
                caret,
            );
            let mut retained = RetainedPresenter::default();
            let surface = through(
                &mut retained,
                &mut shared,
                &[&first, &second],
                size,
                ppp,
                caret,
            );
            assert!(retained.uploaded > 0);
            // The second frame uploaded only the bands that changed.
            assert!(
                retained.last_upload < u64::from(size[0] * size[1]) / 4,
                "{} pixels uploaded",
                retained.last_upload
            );
            let a = differing(&mesh, &reference);
            let b = differing(&surface, &reference);
            let c = differing(&mesh, &surface);
            eprintln!(
                "caret {caret}, scale {ppp}: mesh/reference {a:.5}, retained/reference {b:.5}, mesh/retained {c:.5}"
            );
            // Tolerance: every colour channel of every pixel within 2.
            assert!(a == 0.0 && b == 0.0 && c == 0.0, "{a} {b} {c}");
        }
    }
}
