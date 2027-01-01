//! Where pixels go: a drawing no larger than was asked for, whatever the
//! file says.

use ide_artifacts::{ArtifactError, Picture, PictureRequest};

use crate::MAX_PIXELS;

/// A picture that is drawn row by row. Made smaller, each pixel of it is
/// the mean of those it stands for, where the rows come in order.
pub struct Canvas {
    width: u32,
    height: u32,
    by: u32,
    out: Picture,
    /// Whether the rows come from the top, once the first has come.
    down: Option<bool>,
    /// Sums of the row being made: colour times alpha, alpha, pixels.
    sums: Vec<[u64; 5]>,
}

impl Canvas {
    pub fn new(width: u32, height: u32, request: &PictureRequest) -> Result<Self, ArtifactError> {
        if width == 0 || height == 0 {
            return Err(ArtifactError::Malformed("the picture has no pixels".into()));
        }
        if u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err(ArtifactError::Limit(
                "the picture has too many pixels".into(),
            ));
        }
        if request.max_side == 0 || request.max_pixels == 0 {
            return Err(ArtifactError::Limit("no room to draw in".into()));
        }
        let by = request.reduction(width, height);
        let (w, h) = (width.div_ceil(by), height.div_ceil(by));
        Ok(Self {
            width,
            height,
            by,
            down: None,
            sums: if by > 1 {
                vec![[0; 5]; w as usize]
            } else {
                Vec::new()
            },
            out: Picture {
                width: w,
                height: h,
                rgba: vec![0; w as usize * h as usize * 4],
                reduced: by,
                transparent: 0,
                partly: 0,
                notes: Vec::new(),
            },
        })
    }

    fn count(&mut self, alpha: u8) {
        match alpha {
            0 => self.out.transparent += 1,
            255 => {}
            _ => self.out.partly += 1,
        }
    }

    /// The pixels of row `y`, from the left. Rows come in order, from the
    /// top or from the bottom.
    pub fn row(&mut self, y: u32, pixels: impl Iterator<Item = [u8; 4]>) {
        let by = self.by;
        let start = (y / by) as usize * self.out.width as usize;
        for (x, pixel) in pixels.take(self.width as usize).enumerate() {
            self.count(pixel[3]);
            if by == 1 {
                let at = (start + x) * 4;
                self.out.rgba[at..at + 4].copy_from_slice(&pixel);
                continue;
            }
            let sum = &mut self.sums[x / by as usize];
            let alpha = u64::from(pixel[3]);
            for (s, p) in sum.iter_mut().zip(&pixel[..3]) {
                *s += u64::from(*p) * alpha;
            }
            sum[3] += alpha;
            sum[4] += 1;
        }
        if by > 1 {
            // Every row leaves its mean so far: the last one is right from
            // either direction, and so is a picture that ends early.
            let first = y.is_multiple_of(by);
            let last = y % by == by - 1 || y + 1 == self.height;
            let cells = self.out.rgba[start * 4..].chunks_exact_mut(4);
            for (sum, cell) in self.sums.iter().zip(cells) {
                if let Some(alpha) = sum[3].checked_div(sum[4]) {
                    for i in 0..3 {
                        cell[i] = sum[i].checked_div(sum[3]).unwrap_or(0) as u8;
                    }
                    cell[3] = alpha as u8;
                }
            }
            let ends = if *self.down.get_or_insert(y == 0) {
                last
            } else {
                first
            };
            if ends {
                self.sums.fill([0; 5]);
            }
        }
    }

    /// One pixel, in any order. Made smaller, one of those it stands for is
    /// taken.
    pub fn place(&mut self, x: u32, y: u32, pixel: [u8; 4]) {
        if x >= self.width || y >= self.height {
            return;
        }
        self.count(pixel[3]);
        if x.is_multiple_of(self.by) && y.is_multiple_of(self.by) {
            let at = (y / self.by) as usize * self.out.width as usize + (x / self.by) as usize;
            self.out.rgba[at * 4..at * 4 + 4].copy_from_slice(&pixel);
        }
    }

    pub fn finish(mut self, notes: Vec<String>) -> Picture {
        self.out.notes = notes;
        self.out
    }
}
