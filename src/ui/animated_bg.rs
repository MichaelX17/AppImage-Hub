//! Animated "blurry flare" canvas background: updates vertex colors in place
//! on a cached coarse mesh (24×14 full / 14×8 preview), avoiding both per-frame
//! index rebuilds and OpenGL `glTexImage2D` texture uploads while keeping smooth
//! GPU-interpolated Gaussian flares at 60 FPS.

use eframe::egui::{self, pos2, Color32, Rect};
use std::cell::RefCell;
use std::f32::consts::PI;

const FULL_COLS: usize = 24;
const FULL_ROWS: usize = 14;
const PREVIEW_COLS: usize = 14;
const PREVIEW_ROWS: usize = 8;

struct CachedMesh {
    rect: Rect,
    cols: usize,
    rows: usize,
    mesh: egui::Mesh,
}

thread_local! {
    static FULL_MESH: RefCell<Option<CachedMesh>> = const { RefCell::new(None) };
    static PREVIEW_MESH: RefCell<Option<CachedMesh>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy)]
struct FlareBlob {
    cx: f32,
    cy: f32,
    inv_2rx2: f32,
    inv_2ry2: f32,
    weight: f32,
    color: [f32; 3],
    core_color: [f32; 3],
}

/// Paints the animated background over `rect` and requests the next frame at 60 FPS.
const FRAME_60FPS: std::time::Duration = std::time::Duration::from_millis(16);

fn should_animate(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        let vp = i.viewport();
        let focused = vp.focused.unwrap_or(true);
        let minimized = vp.minimized.unwrap_or(false);
        focused && !minimized
    })
}

pub fn paint_animated_background(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: Rect,
    base: Color32,
    tint: Color32,
    dark_mode: bool,
) {
    if should_animate(ctx) {
        ctx.request_repaint_after(FRAME_60FPS);
    }
    let t = ctx.input(|i| i.time) as f32;
    let peak = if dark_mode { 0.56 } else { 0.46 };
    paint_cached_mesh(
        painter, rect, base, tint, dark_mode, t, FULL_COLS, FULL_ROWS, peak, &FULL_MESH,
    );
}

/// Small live preview for the settings card (clipped by the caller's painter).
pub fn paint_animated_preview(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: Rect,
    base: Color32,
    tint: Color32,
    dark_mode: bool,
) {
    if should_animate(ctx) {
        ctx.request_repaint_after(FRAME_60FPS);
    }
    let t = ctx.input(|i| i.time) as f32;
    let peak = if dark_mode { 0.68 } else { 0.58 };
    paint_cached_mesh(
        painter,
        rect,
        base,
        tint,
        dark_mode,
        t,
        PREVIEW_COLS,
        PREVIEW_ROWS,
        peak,
        &PREVIEW_MESH,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_cached_mesh(
    painter: &egui::Painter,
    rect: Rect,
    base: Color32,
    tint: Color32,
    dark_mode: bool,
    t: f32,
    cols: usize,
    rows: usize,
    peak_mix: f32,
    slot: &'static std::thread::LocalKey<RefCell<Option<CachedMesh>>>,
) {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let (primary, luminous) = derive_flare_tones(tint);
    let flares = evaluate_flares(t, primary, luminous);
    let base_f = to_rgb_f32(base);

    let (vx, vy) = (cols + 1, rows + 1);
    let inv_cols = 1.0 / cols as f32;
    let inv_rows = 1.0 / rows as f32;

    let mesh = slot.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let needs_rebuild = match borrow.as_ref() {
            Some(c) => c.rect != rect || c.cols != cols || c.rows != rows,
            None => true,
        };
        if needs_rebuild {
            let mut m = egui::Mesh::default();
            m.vertices.reserve(vx * vy);
            m.indices.reserve(cols * rows * 6);
            for row in 0..vy {
                let v = row as f32 * inv_rows;
                for col in 0..vx {
                    let u = col as f32 * inv_cols;
                    m.colored_vertex(
                        pos2(
                            rect.left() + u * rect.width(),
                            rect.top() + v * rect.height(),
                        ),
                        Color32::TRANSPARENT,
                    );
                }
            }
            for row in 0..rows {
                for col in 0..cols {
                    let tl = (row * vx + col) as u32;
                    let tr = tl + 1;
                    let bl = ((row + 1) * vx + col) as u32;
                    let br = bl + 1;
                    m.add_triangle(tl, tr, br);
                    m.add_triangle(tl, br, bl);
                }
            }
            *borrow = Some(CachedMesh {
                rect,
                cols,
                rows,
                mesh: m,
            });
        }
        let cached = borrow.as_mut();
        if let Some(c) = cached {
            let mut idx = 0;
            for row in 0..vy {
                let v = row as f32 * inv_rows;
                for col in 0..vx {
                    let u = col as f32 * inv_cols;
                    if let Some(vert) = c.mesh.vertices.get_mut(idx) {
                        vert.color = sample_field(u, v, base_f, &flares, dark_mode, peak_mix);
                    }
                    idx += 1;
                }
            }
            Some(c.mesh.clone())
        } else {
            None
        }
    });

    if let Some(mesh) = mesh {
        painter.add(egui::Shape::mesh(mesh));
    }
}

fn evaluate_flares(t: f32, color: [f32; 3], core: [f32; 3]) -> [FlareBlob; 4] {
    let rising = |phase: f32, speed: f32| {
        let u = (phase + t * speed).rem_euclid(1.0);
        (1.24 - u * 1.48, (u * PI).sin().powi(2))
    };
    let (cy0, env0) = rising(0.22, 0.045);
    let (cy1, env1) = rising(0.72, 0.039);
    let blob = |cx: f32, cy: f32, rx: f32, ry: f32, weight: f32| FlareBlob {
        cx,
        cy,
        inv_2rx2: 1.0 / (2.0 * rx * rx),
        inv_2ry2: 1.0 / (2.0 * ry * ry),
        weight,
        color,
        core_color: core,
    };
    [
        blob(
            0.13 + 0.11 * (0.21 * t + 0.4).sin(),
            cy0,
            0.14,
            0.19,
            env0 * (0.85 + 0.15 * (0.35 * t).sin()),
        ),
        blob(
            0.87 + 0.11 * (0.18 * t + 1.9).cos(),
            cy1,
            0.14,
            0.20,
            env1 * (0.85 + 0.15 * (0.31 * t + 1.6).sin()),
        ),
        blob(
            0.50 + 0.38 * (0.15 * t + 2.3).sin(),
            0.15 + 0.12 * (0.13 * t + 0.7).cos(),
            0.16,
            0.16,
            0.76 + 0.22 * (0.29 * t + 0.5).sin(),
        ),
        blob(
            0.48 + 0.38 * (0.14 * t + 4.1).cos(),
            0.86 + 0.10 * (0.16 * t + 1.8).sin(),
            0.16,
            0.17,
            0.74 + 0.22 * (0.26 * t + 2.2).cos(),
        ),
    ]
}

fn sample_field(
    u: f32,
    v: f32,
    base: [f32; 3],
    flares: &[FlareBlob; 4],
    dark_mode: bool,
    peak_mix: f32,
) -> Color32 {
    let (mut sum_w, mut acc) = (0.0_f32, [0.0_f32; 3]);
    for f in flares {
        let (dx, dy) = (u - f.cx, v - f.cy);
        let g = (-(dx * dx * f.inv_2rx2 + dy * dy * f.inv_2ry2)).exp();
        let halo = g * g * f.weight;
        if halo <= 1e-4 {
            continue;
        }
        let core_t = (g * g * g).clamp(0.0, 1.0) * 0.58;
        let col = lerp_rgb(f.color, f.core_color, core_t);
        sum_w += halo;
        for (a, c) in acc.iter_mut().zip(col) {
            *a += c * halo;
        }
    }
    if sum_w <= 1e-4 {
        return from_rgb_f32(base);
    }
    let inv = 1.0 / sum_w;
    let mut flare_rgb = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
    if !dark_mode {
        flare_rgb = lerp_rgb(flare_rgb, [1.0; 3], 0.12);
    }
    let mix = (1.0 - (-sum_w * 0.95).exp()) * peak_mix;
    from_rgb_f32(lerp_rgb(base, flare_rgb, mix))
}

fn derive_flare_tones(tint: Color32) -> ([f32; 3], [f32; 3]) {
    let (h, s, l) = rgb_to_hsl(to_rgb_f32(tint));
    let primary = hsl_to_rgb(h, s, l.clamp(0.28, 0.72));
    let luminous = hsl_to_rgb(
        (h - 14.0).rem_euclid(360.0),
        (s * 1.05).min(1.0),
        (l + (1.0 - l) * 0.36).clamp(0.48, 0.86),
    );
    (primary, luminous)
}

fn to_rgb_f32(c: Color32) -> [f32; 3] {
    [
        c.r() as f32 / 255.0,
        c.g() as f32 / 255.0,
        c.b() as f32 / 255.0,
    ]
}

fn from_rgb_f32(c: [f32; 3]) -> Color32 {
    let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(q(c[0]), q(c[1]), q(c[2]))
}

fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Returns (hue degrees 0..360, saturation 0..1, lightness 0..1).
fn rgb_to_hsl(c: [f32; 3]) -> (f32, f32, f32) {
    let [r, g, b] = c;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d <= 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r + m, g + m, b + m]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl_round_trip() {
        for rgb in [
            [14u8, 132, 245],
            [217, 70, 239],
            [245, 158, 11],
            [16, 185, 129],
        ] {
            let f = to_rgb_f32(Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
            let (h, s, l) = rgb_to_hsl(f);
            let back = from_rgb_f32(hsl_to_rgb(h, s, l));
            for (a, b) in [(back.r(), rgb[0]), (back.g(), rgb[1]), (back.b(), rgb[2])] {
                assert!((a as i32 - b as i32).abs() <= 2);
            }
        }
    }

    #[test]
    fn dark_base_stays_dark() {
        let base = to_rgb_f32(Color32::from_rgb(7, 9, 12));
        let (p, c) = derive_flare_tones(Color32::from_rgb(14, 132, 245));
        let flares = evaluate_flares(3.0, p, c);
        let mut lum = Vec::new();
        for y in 0..11 {
            for x in 0..11 {
                let col = sample_field(x as f32 / 10.0, y as f32 / 10.0, base, &flares, true, 0.56);
                lum.push((col.r() as u32 + col.g() as u32 + col.b() as u32) / 3);
            }
        }
        lum.sort_unstable();
        assert!(lum[lum.len() / 2] < 80);
    }
}
