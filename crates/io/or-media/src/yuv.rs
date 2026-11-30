//! Planar 4:2:0 pictures, and their conversion to the RGBA a `Frame` holds.

/// One plane of a picture: `height` rows of `width` bytes, each row `stride` bytes apart.
#[derive(Debug, Clone, Copy)]
pub struct Plane<'a> {
    pub data: &'a [u8],
    pub stride: usize,
    pub width: usize,
    pub height: usize,
}

impl<'a> Plane<'a> {
    pub fn row(&self, y: usize) -> &'a [u8] {
        &self.data[y * self.stride..][..self.width]
    }

    /// The plane's bytes with no gap between rows.
    pub fn packed(&self) -> Vec<u8> {
        (0..self.height)
            .flat_map(|y| self.row(y).iter().copied())
            .collect()
    }
}

/// A picture in planar Y, U and V at half resolution each way, with an optional alpha plane.
#[derive(Debug, Clone, Copy)]
pub struct Yuv420<'a> {
    pub width: usize,
    pub height: usize,
    /// Whether Y spans 0 to 255 rather than the 16 to 235 of broadcast video.
    pub full_range: bool,
    pub y: Plane<'a>,
    pub u: Plane<'a>,
    pub v: Plane<'a>,
    pub alpha: Option<Plane<'a>>,
}

/// Fixed-point (8 bits) coefficients of ITU-R BT.601: the matrix a decoder of this era assumes.
struct Matrix {
    /// What is taken off Y before it scales.
    y_offset: i32,
    y_scale: i32,
    v_to_r: i32,
    u_to_g: i32,
    v_to_g: i32,
    u_to_b: i32,
}

const LIMITED: Matrix = Matrix {
    y_offset: 16,
    y_scale: 298,
    v_to_r: 409,
    u_to_g: -100,
    v_to_g: -208,
    u_to_b: 516,
};

const FULL: Matrix = Matrix {
    y_offset: 0,
    y_scale: 256,
    v_to_r: 359,
    u_to_g: -88,
    v_to_g: -183,
    u_to_b: 454,
};

fn clamp8(x: i32) -> u8 {
    x.clamp(0, 255) as u8
}

impl Yuv420<'_> {
    /// The picture as `width` × `height` RGBA, chroma upsampled with the 3:1 triangle filter
    /// that centres each chroma sample between its four pixels.
    pub fn to_rgba(&self) -> Vec<u8> {
        let (w, h) = (self.width, self.height);
        let m = if self.full_range { &FULL } else { &LIMITED };
        let mut out = vec![0u8; w * h * 4];
        let (cw, ch) = (self.u.width.max(1), self.u.height.max(1));
        let mut u_row = vec![0i32; cw];
        let mut v_row = vec![0i32; cw];
        for y in 0..h {
            // Two chroma rows weighted 3:1, the nearer first: 4 times the vertical blend.
            let near = (y / 2).min(ch - 1);
            let far = if y % 2 == 0 {
                near.saturating_sub(1)
            } else {
                (near + 1).min(ch - 1)
            };
            let (u_near, u_far) = (self.u.row(near), self.u.row(far));
            let (v_near, v_far) = (self.v.row(near), self.v.row(far));
            for x in 0..cw {
                u_row[x] = 3 * i32::from(u_near[x]) + i32::from(u_far[x]);
                v_row[x] = 3 * i32::from(v_near[x]) + i32::from(v_far[x]);
            }
            let luma = self.y.row(y);
            let alpha = self.alpha.map(|a| a.row(y));
            let pixels = &mut out[y * w * 4..(y + 1) * w * 4];
            // A chroma sample stands over two pixels: the left blends with the sample before it
            // and the right with the one after, three parts of its own to one.
            for cx in 0..cw {
                let beside = [cx.saturating_sub(1), (cx + 1).min(cw - 1)];
                for (side, &other) in beside.iter().enumerate() {
                    let x = 2 * cx + side;
                    if x >= w {
                        break;
                    }
                    // 16 times the 2D blend of the four nearest chroma samples.
                    let u = ((3 * u_row[cx] + u_row[other] + 8) >> 4) - 128;
                    let v = ((3 * v_row[cx] + v_row[other] + 8) >> 4) - 128;
                    let scaled = m.y_scale * (i32::from(luma[x]) - m.y_offset) + 128;
                    let pixel = &mut pixels[x * 4..x * 4 + 4];
                    pixel[0] = clamp8((scaled + m.v_to_r * v) >> 8);
                    pixel[1] = clamp8((scaled + m.u_to_g * u + m.v_to_g * v) >> 8);
                    pixel[2] = clamp8((scaled + m.u_to_b * u) >> 8);
                    pixel[3] = alpha.map_or(255, |a| a[x]);
                }
            }
        }
        out
    }
}
