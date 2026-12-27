//! The still pictures behind the themes that have one.

use slint::{Rgb8Pixel, SharedPixelBuffer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Stars,
    Sakura,
    Abyss,
    Antartika,
    Kraft,
    Nous,
    LiquidLight,
    LiquidDark,
    Galaxy,
    Sea,
}

type Rgb = [f32; 3];

fn hex(value: u32) -> Rgb {
    [(value >> 16 & 255) as f32, (value >> 8 & 255) as f32, (value & 255) as f32]
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// The colour at `t` between stops at 0, `middle` and 1.
fn ramp(stops: [u32; 3], middle: f32, t: f32) -> Rgb {
    let [a, b, c] = stops.map(hex);
    if t < middle { mix(a, b, t / middle) } else { mix(b, c, (t - middle) / (1.0 - middle)) }
}

/// Always the same numbers, so a scene looks the same at every start.
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 % 10_000) as f32 / 10_000.0
    }
}

struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<Rgb>,
}

impl Canvas {
    fn new(width: usize, height: usize, color: impl Fn(f32, f32) -> Rgb) -> Self {
        let at = |i: usize| ((i % width) as f32 / width as f32, (i / width) as f32 / height as f32);
        let pixels = (0..width * height).map(|i| color(at(i).0, at(i).1)).collect();
        Self { width, height, pixels }
    }

    /// Lay a colour over a box in pixels; `cover` tells how much of it shows at a point.
    fn lay(&mut self, area: [f32; 4], color: Rgb, cover: impl Fn(f32, f32) -> f32) {
        let clamp = |value: f32, most: usize| value.clamp(0.0, most as f32) as usize;
        for y in clamp(area[1], self.height)..clamp(area[3].ceil(), self.height) {
            for x in clamp(area[0], self.width)..clamp(area[2].ceil(), self.width) {
                let alpha = cover(x as f32 + 0.5, y as f32 + 0.5).clamp(0.0, 1.0);
                if alpha > 0.0 {
                    let pixel = &mut self.pixels[y * self.width + x];
                    *pixel = mix(*pixel, color, alpha);
                }
            }
        }
    }

    fn whole(&self) -> [f32; 4] {
        [0.0, 0.0, self.width as f32, self.height as f32]
    }

    /// A glow that fades out; position and radii are parts of the picture.
    fn glow(&mut self, x: f32, y: f32, rx: f32, ry: f32, color: u32, alpha: f32) {
        let (w, h) = (self.width as f32, self.height as f32);
        self.lay(self.whole(), hex(color), |px, py| {
            alpha * (1.0 - ((px / w - x) / rx).hypot((py / h - y) / ry))
        });
    }

    /// A disc in pixels; `soft` is how far its edge fades.
    fn disc(&mut self, x: f32, y: f32, r: f32, soft: f32, color: u32, alpha: f32) {
        let reach = r + soft;
        self.lay([x - reach, y - reach, x + reach, y + reach], hex(color), |px, py| {
            alpha * ((reach - (px - x).hypot(py - y)) / soft.max(1.0)).min(1.0)
        });
    }

    fn ring(&mut self, x: f32, y: f32, r: f32, thick: f32, color: u32, alpha: f32) {
        let reach = r + thick;
        self.lay([x - reach, y - reach, x + reach, y + reach], hex(color), |px, py| {
            alpha * (1.0 - ((px - x).hypot(py - y) - r).abs() / thick)
        });
    }

    fn ellipse(&mut self, x: f32, y: f32, rx: f32, ry: f32, turn: f32, color: u32, alpha: f32) {
        let reach = rx.max(ry) + 1.0;
        let (sin, cos) = turn.to_radians().sin_cos();
        self.lay([x - reach, y - reach, x + reach, y + reach], hex(color), |px, py| {
            let (dx, dy) = (px - x, py - y);
            let away = ((dx * cos + dy * sin) / rx).hypot((dy * cos - dx * sin) / ry);
            alpha * ((1.0 - away) * rx.min(ry)).min(1.0)
        });
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32), thick: f32, color: u32, alpha: f32) {
        let area = [
            from.0.min(to.0) - thick - 1.0,
            from.1.min(to.1) - thick - 1.0,
            from.0.max(to.0) + thick + 1.0,
            from.1.max(to.1) + thick + 1.0,
        ];
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length = (dx * dx + dy * dy).max(0.001);
        self.lay(area, hex(color), |px, py| {
            let along = (((px - from.0) * dx + (py - from.1) * dy) / length).clamp(0.0, 1.0);
            let away = (px - from.0 - along * dx).hypot(py - from.1 - along * dy);
            alpha * (thick / 2.0 + 0.5 - away)
        });
    }

    /// Everything below a line that is given for each column.
    fn below(&mut self, color: u32, alpha: f32, top: impl Fn(f32) -> f32) {
        self.lay(self.whole(), hex(color), |px, py| alpha * (py - top(px) + 0.5).clamp(0.0, 1.0));
    }

    fn finish(self) -> SharedPixelBuffer<Rgb8Pixel> {
        let mut out = SharedPixelBuffer::<Rgb8Pixel>::new(self.width as u32, self.height as u32);
        let mut dice = Dice(7);
        for (to, from) in out.make_mut_slice().iter_mut().zip(&self.pixels) {
            // A little noise hides the steps of dark gradients.
            let noise = dice.roll();
            let [r, g, b] = from.map(|value| (value + noise).clamp(0.0, 255.0) as u8);
            *to = Rgb8Pixel { r, g, b };
        }
        out
    }
}

/// Plain colour runs need far fewer pixels than stars and petals.
const SMOOTH: (usize, usize) = (800, 500);
const SHARP: (usize, usize) = (1600, 1000);

pub fn draw(scene: Scene) -> SharedPixelBuffer<Rgb8Pixel> {
    let (width, height) = match scene {
        Scene::LiquidLight | Scene::LiquidDark => SMOOTH,
        _ => SHARP,
    };
    draw_at(scene, width, height)
}

fn draw_at(scene: Scene, width: usize, height: usize) -> SharedPixelBuffer<Rgb8Pixel> {
    let (w, h) = (width as f32, height as f32);
    let mut dice = Dice(0x2f6e_2b1d);
    let canvas = |color: &dyn Fn(f32, f32) -> Rgb| Canvas::new(width, height, color);
    let mut c;
    match scene {
        Scene::LiquidLight => {
            c = canvas(&|x, y| ramp([0xe0f2fe, 0xf5f3ff, 0xecfdf5], 0.52, (x + y) / 2.0));
            c.glow(0.24, 0.80, 0.5, 0.72, 0xc4b5fd, 0.7);
            c.glow(0.72, 0.84, 0.52, 0.76, 0xa7f3d0, 0.75);
            c.glow(0.86, 0.22, 0.48, 0.7, 0xf4b4e8, 0.72);
            c.glow(0.14, 0.18, 0.5, 0.74, 0x7dd3fc, 0.85);
        }
        Scene::LiquidDark => {
            c = canvas(&|x, y| ramp([0x060b16, 0x0f172a, 0x090d1a], 0.5, (x + y) / 2.0));
            c.glow(0.22, 0.78, 0.5, 0.72, 0xec4899, 0.30);
            c.glow(0.70, 0.82, 0.52, 0.76, 0x10b981, 0.32);
            c.glow(0.82, 0.24, 0.48, 0.7, 0x8b5cf6, 0.44);
            c.glow(0.18, 0.20, 0.5, 0.74, 0x0ea5e9, 0.48);
        }
        Scene::Stars => {
            c = canvas(&|_, y| ramp([0x1c1233, 0x21143d, 0x2a1848], 0.6, y));
            c.glow(0.78, 0.1, 0.5, 0.6, 0x62429f, 0.35);
            for i in 0..260 {
                let (x, y) = (dice.roll() * w, dice.roll() * h);
                let near = i % 9 == 0;
                let color = if i % 3 == 0 { 0xe9d5ff } else { 0xffffff };
                if near {
                    c.disc(x, y, 1.0, 6.0, 0xd8b4fe, 0.35);
                }
                c.disc(
                    x,
                    y,
                    if near { 1.5 } else { 0.4 + dice.roll() * 0.7 },
                    1.0,
                    color,
                    0.4 + dice.roll() * 0.55,
                );
            }
            for (x, y) in [(0.22, 0.18), (0.74, 0.62), (0.34, 0.78), (0.84, 0.3), (0.56, 0.1)] {
                c.disc(x * w, y * h, 1.0, 16.0, 0xd8b4fe, 0.5);
                c.disc(x * w, y * h, 2.2, 1.5, 0xffffff, 1.0);
            }
        }
        Scene::Sakura => {
            c = canvas(&|_, y| ramp([0xfde4f0, 0xfbcfe8, 0xf6bcd9], 0.55, y));
            c.glow(0.2, 0.0, 0.7, 0.6, 0xfff7fb, 0.6);
            for (x, y, size, alpha) in [
                (0.12, 0.22, 74.0, 0.55),
                (0.86, 0.66, 60.0, 0.5),
                (0.75, 0.13, 44.0, 0.42),
                (0.3, 0.8, 50.0, 0.45),
            ] {
                let (x, y) = (x * w, y * h);
                for petal in 0..5 {
                    let turn = petal as f32 * 72.0 + 12.0;
                    let (sin, cos) = turn.to_radians().sin_cos();
                    let (px, py) = (x + sin * size * 0.46, y - cos * size * 0.46);
                    c.ellipse(px, py, size * 0.34, size * 0.5, turn, 0xd66391, alpha * 0.35);
                    c.ellipse(px, py, size * 0.32, size * 0.48, turn, 0xffe4f1, alpha);
                }
                c.disc(x, y, size * 0.13, 1.5, 0xf4c95d, alpha);
            }
            for _ in 0..34 {
                let (x, y) = (dice.roll() * w, dice.roll() * h);
                let size = 7.0 + dice.roll() * 9.0;
                let (turn, alpha) = (dice.roll() * 360.0, 0.4 + dice.roll() * 0.4);
                c.ellipse(x, y, size, size * 0.62, turn, 0xe27fae, alpha);
                c.ellipse(x - size * 0.2, y - size * 0.16, size * 0.55, size * 0.3, turn, 0xffd7e8, alpha);
            }
        }
        Scene::Abyss => {
            c = canvas(&|_, y| ramp([0x24070b, 0x100204, 0x030001], 0.48, y));
            c.glow(0.5, -0.18, 0.75, 0.75, 0xec5a66, 0.3);
            let ledges = [1.0, 0.72, 0.9, 0.66, 0.86, 0.6, 0.79, 0.55];
            let wall = c.whole();
            for mirrored in [false, true] {
                c.lay(wall, hex(0x4a0f18), |px, py| {
                    let along = if mirrored { w - px } else { px } / w;
                    let step = py / h * (ledges.len() - 1) as f32;
                    let at = (step as usize).min(ledges.len() - 2);
                    let reach = ledges[at] + (ledges[at + 1] - ledges[at]) * (step - at as f32);
                    let edge = 0.38 * reach;
                    if along > edge { 0.0 } else { (along / edge).powf(1.5) * 0.62 }
                });
            }
            c.glow(0.5, 1.18, 0.7, 0.6, 0x000000, 0.9);
        }
        Scene::Antartika => {
            c = canvas(&|_, y| ramp([0xf4faff, 0xe9f5fc, 0xdceef8], 0.5, y));
            c.glow(0.5, 0.0, 0.7, 0.8, 0xffffff, 0.9);
            for i in 0..42 {
                let (x, y) = (dice.roll() * w, dice.roll() * h);
                let (size, alpha) = (6.0 + dice.roll() * 10.0, 0.25 + dice.roll() * 0.4);
                if i % 3 == 0 {
                    c.disc(x, y, size * 0.2, 1.5, 0x9cc7df, alpha);
                    continue;
                }
                let start = dice.roll() * 60.0;
                for arm in 0..6 {
                    let (sin, cos) = (start + arm as f32 * 60.0).to_radians().sin_cos();
                    let at = |far: f32, side: f32| {
                        (x + (cos * far - sin * side) * size, y + (sin * far + cos * side) * size)
                    };
                    c.line((x, y), at(1.0, 0.0), 1.2, 0x6fa9c8, alpha);
                    c.line(at(0.62, 0.0), at(0.86, 0.22), 1.0, 0x6fa9c8, alpha);
                    c.line(at(0.62, 0.0), at(0.86, -0.22), 1.0, 0x6fa9c8, alpha);
                }
            }
        }
        Scene::Kraft => {
            c = canvas(&|_, _| hex(0xe6cfa8));
            c.glow(0.2, 0.2, 0.5, 0.6, 0xfff8eb, 0.4);
            let whole = c.whole();
            c.lay(whole, hex(0x78522d), |px, py| {
                let weave = (px as usize).is_multiple_of(5) || (py as usize).is_multiple_of(6);
                if weave { 0.05 } else { 0.0 }
            });
            for _ in 0..700 {
                let (x, y) = (dice.roll() * w, dice.roll() * h);
                let (dx, dy) = (dice.roll() * 14.0 - 7.0, dice.roll() * 6.0 - 3.0);
                c.line((x, y), (x + dx, y + dy), 1.0, 0x78522d, 0.05 + dice.roll() * 0.1);
            }
        }
        Scene::Nous => {
            c = canvas(&|x, y| ramp([0x0505b8, 0x071e68, 0x04103e], 0.55, y * 0.85 + x * 0.15));
            c.glow(0.5, 0.18, 0.62, 0.6, 0x0505e8, 0.72);
            c.glow(0.85, 0.88, 0.5, 0.45, 0x1c5cff, 0.34);
            let whole = c.whole();
            c.lay(whole, hex(0xf8faff), |px, py| {
                let grid = (px as usize).is_multiple_of(32) || (py as usize).is_multiple_of(32);
                if grid { 0.06 } else { 0.0 }
            });
        }
        Scene::Galaxy => {
            c = canvas(&|_, y| ramp([0x040611, 0x0b1026, 0x071224], 0.55, y));
            c.glow(0.22, 0.28, 0.48, 0.7, 0x6d28d9, 0.34);
            c.glow(0.78, 0.22, 0.42, 0.62, 0xc084fc, 0.24);
            c.glow(0.5, 0.62, 0.7, 0.16, 0x34d399, 0.14);
            c.glow(0.6, 0.67, 0.6, 0.13, 0x22d3ee, 0.14);
            for i in 0..170 {
                let (x, y) = (dice.roll() * w, dice.roll() * h * 0.82);
                let (r, alpha) = (0.4 + dice.roll() * 1.1, 0.35 + dice.roll() * 0.65);
                c.disc(x, y, r, 1.0, 0xf1f5ff, alpha);
                if i % 19 == 0 {
                    let arm = 5.0 + r * 4.0;
                    c.line((x - arm, y), (x + arm, y), 0.8, 0xe0f2fe, 0.45);
                    c.line((x, y - arm), (x, y + arm), 0.8, 0xe0f2fe, 0.45);
                }
            }
            // The Earth rising from below, with the sun about to follow.
            let radius = w * 1.15;
            let (cx, cy) = (w * 0.5, h * 0.9 + radius);
            let whole = c.whole();
            c.lay(whole, hex(0x7dd3fc), |px, py| {
                let above = (px - cx).hypot(py - cy) - radius;
                if above < 0.0 { 0.0 } else { 0.34 * (1.0 - above / 40.0) }
            });
            c.lay(whole, hex(0x081a30), |px, py| radius - (px - cx).hypot(py - cy));
            c.lay(whole, hex(0x030814), |px, py| (radius - (px - cx).hypot(py - cy)) / 240.0);
            for _ in 0..90 {
                let (x, depth) = (dice.roll() * w, 10.0 + dice.roll() * 170.0);
                let y = cy - (radius * radius - (x - cx) * (x - cx)).sqrt() + depth;
                c.disc(x, y, 0.5 + dice.roll(), 1.2, 0xfde08a, 0.2 + dice.roll() * 0.45);
            }
            c.ring(cx, cy, radius, 2.0, 0x7dd3fc, 0.5);
            let sun = w * 0.8;
            let y = cy - (radius * radius - (sun - cx) * (sun - cx)).sqrt();
            c.disc(sun, y, 0.0, 150.0, 0x38bdf8, 0.26);
            c.disc(sun, y, 0.0, 44.0, 0xe6f6ff, 0.8);
        }
        Scene::Sea => {
            c = canvas(&|_, y| ramp([0x030b16, 0x061b30, 0x082940], 0.45, y));
            let whole = c.whole();
            for i in 0..4 {
                let top = w * (0.14 + i as f32 * 0.22);
                c.lay(whole, hex(0x38bdf8), |px, py| {
                    let down = py / h;
                    let middle = top + down * 90.0;
                    let half = 45.0 + down * 85.0;
                    (1.0 - ((px - middle) / half).abs()).max(0.0) * 0.26 * (1.0 - down)
                });
            }
            for (y, amp, freq, start, fill, alpha, edge) in [
                (0.66, 20.0, 0.0045, 0.4, 0x0e7490, 0.20, 0x67e8f9),
                (0.74, 26.0, 0.0038, 2.1, 0x0891b2, 0.18, 0x38bdf8),
                (0.83, 18.0, 0.0052, 4.0, 0x064e70, 0.30, 0x22d3ee),
            ] {
                let top = |x: f32| y * h + (x * freq + start).sin() * amp;
                c.below(fill, alpha, top);
                c.lay(whole, hex(edge), |px, py| 0.24 * (1.0 - (py - top(px)).abs() / 1.4));
            }
            for i in 0..56 {
                let (x, y) = (dice.roll() * w, dice.roll() * h);
                let alpha = 0.2 + dice.roll() * 0.3;
                if i % 4 == 0 {
                    c.ring(x, y, 3.0 + dice.roll() * 4.0, 1.2, 0xa5f3fc, alpha * 0.8);
                } else {
                    c.disc(x, y, 0.2, 5.0, 0x22d3ee, alpha * 0.4);
                    c.disc(x, y, 0.8 + dice.roll(), 1.0, 0x67e8f9, alpha);
                }
            }
        }
    }
    c.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenes_are_drawn() {
        use Scene::*;
        for scene in [Stars, Sakura, Abyss, Antartika, Kraft, Nous, LiquidLight, LiquidDark, Galaxy, Sea] {
            // Small, because it is slow without optimizations.
            let picture = draw_at(scene, 240, 150);
            let first = picture.as_slice()[0];
            assert!(picture.as_slice().iter().any(|p| p.r.abs_diff(first.r) > 8), "{scene:?} is empty");
        }
    }
}
