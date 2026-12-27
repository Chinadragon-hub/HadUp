use std::sync::{Mutex, OnceLock};

use eframe::egui::{self, Color32, ColorImage, Painter, Pos2, Rect, Stroke, TextureHandle, TextureOptions, Vec2};

use crate::theme::{self, LiveFxKind};

/// Cached 128x128 smooth dithered white radial falloff texture (uploaded once, zero per-frame allocs).
/// Uses smoothstep + interleaved gradient noise dithering so 8-bit displays show ZERO bullseye banding.
fn radial_glow_tex(ctx: &egui::Context) -> Option<TextureHandle> {
    static CACHE: OnceLock<Mutex<Option<TextureHandle>>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().ok()?;
    if let Some(h) = guard.as_ref() {
        return Some(h.clone());
    }
    const N: usize = 128;
    let mut pixels = Vec::with_capacity(N * N * 4);
    for y in 0..N {
        let dy = (y as f32 + 0.5) / N as f32 * 2.0 - 1.0;
        for x in 0..N {
            let dx = (x as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let d = (dx * dx + dy * dy).sqrt().clamp(0.0, 1.0);
            // Smooth cubic falloff with zero edge step
            let t = 1.0 - d;
            let falloff = t * t * (3.0 - 2.0 * t);
            // Interleaved gradient noise dither (+/- 0.5 LSB) kills 8-bit banding
            let ign = ((52.9829189_f32 * ((0.06711056_f32 * x as f32 + 0.00583715_f32 * y as f32).fract())).fract()) - 0.5;
            let a = (falloff * falloff * 255.0 + ign * 1.4).clamp(0.0, 255.0) as u8;
            pixels.extend_from_slice(&[255, 255, 255, a]);
        }
    }
    let img = ColorImage::from_rgba_unmultiplied([N, N], &pixels);
    let handle = ctx.load_texture("hadup-radial-glow", img, TextureOptions::LINEAR);
    *guard = Some(handle.clone());
    Some(handle)
}

fn draw_soft_glow(p: &Painter, tex: Option<&TextureHandle>, center: Pos2, radius: f32, color: Color32) {
    if let Some(t) = tex {
        let r = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
        p.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), color);
    }
}

/// Lightweight ~30 FPS procedural ambient backdrop renderer for live themes.
/// Zero heap allocations per frame and zero `request_repaint()` calls here — frame pacing
/// is strictly gated in `HadUpApp::update()` so hidden/minimized windows stay at 0 FPS.
pub fn paint_live_backdrop(ctx: &egui::Context, painter: &Painter, rect: Rect, time_s: f64, energy: f32) {
    let fx = theme::current().live_fx;
    if fx == LiveFxKind::None {
        return;
    }
    let t = time_s as f32;
    let e = energy.clamp(0.0, 1.0);
    let p = painter.with_clip_rect(rect);
    let glow_tex = radial_glow_tex(ctx);

    match fx {
        LiveFxKind::None => {}
        LiveFxKind::Christmas => paint_christmas(&p, glow_tex.as_ref(), rect, t, e),
        LiveFxKind::Cyberpunk => paint_cyberpunk(&p, glow_tex.as_ref(), rect, t, e),
        LiveFxKind::Aurora => paint_aurora(&p, rect, t, e),
        LiveFxKind::Synthwave => paint_synthwave(&p, glow_tex.as_ref(), rect, t, e),
    }
}

/// Deterministic pseudo-random float in [0.0, 1.0) without RNG state or dependencies.
#[inline(always)]
fn hash01(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9).wrapping_add(0x85EB_CA6B);
    x ^= x >> 13;
    x = x.wrapping_mul(0xC2B2_AE35);
    x ^= x >> 16;
    (x & 0x00FF_FFFF) as f32 / 16_777_216.0
}

fn paint_christmas(p: &Painter, glow_tex: Option<&TextureHandle>, rect: Rect, t: f32, energy: f32) {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let gold = theme::accent();
    let crimson = theme::accent_violet();
    let pine = theme::accent_mint();

    // Smooth dithered candlelight halos kept gentle & positioned away from top-left hint text
    let pulse = 0.85 + 0.15 * (t * 1.1).sin() + energy * 0.18;
    draw_soft_glow(
        p,
        glow_tex,
        Pos2::new(rect.left() + w * 0.06, rect.top() + h * 0.03),
        w * 0.24,
        theme::with_alpha(gold, (34.0 * pulse).clamp(0.0, 52.0) as u8),
    );
    draw_soft_glow(
        p,
        glow_tex,
        Pos2::new(rect.right() - w * 0.08, rect.bottom() - h * 0.10),
        w * 0.26,
        theme::with_alpha(crimson, (32.0 * pulse).clamp(0.0, 50.0) as u8),
    );

    // 26 gentle drifting snowflakes confined above the footer dock so controls stay spotless
    let snow_bottom = rect.bottom() - 52.0;
    let snow_h = (snow_bottom - rect.top()).max(60.0);
    for i in 0..26u32 {
        let sx = hash01(i * 17 + 3);
        let sy = hash01(i * 31 + 7);
        let speed = 12.0 + hash01(i * 13 + 11) * 18.0;
        let sway_amp = 5.0 + hash01(i * 29 + 5) * 12.0;
        let sway_freq = 0.50 + hash01(i * 23 + 19) * 0.65;
        let y = rect.top() + 14.0 + ((sy * snow_h + t * speed) % (snow_h - 14.0));
        let x = rect.left() + ((sx * w + (t * sway_freq + i as f32).sin() * sway_amp) + w) % w;
        let r = 0.9 + hash01(i * 41 + 2) * 1.5;
        let twinkle = 0.45 + 0.55 * (t * 1.8 + i as f32 * 1.7).sin().abs();
        let alpha = (28.0 + twinkle * 68.0) as u8;
        let col = if i % 9 == 0 {
            theme::with_alpha(gold, alpha)
        } else {
            Color32::from_rgba_unmultiplied(238, 246, 255, alpha)
        };
        p.circle_filled(Pos2::new(x, y), r, col);
    }

    // Crisp unclipped holiday string lights along top margin (y = 8..10 inside frame)
    let n_lights = 18;
    let step = (w - 32.0) / n_lights as f32;
    let palette = [gold, crimson, pine];
    for i in 0..n_lights {
        let lx = rect.left() + 16.0 + (i as f32 + 0.5) * step;
        let ly = rect.top() + 7.0 + (i as f32 * 0.9).sin().abs() * 2.0;
        let wave = 0.45 + 0.55 * (t * 1.5 + i as f32 * 0.85).sin().abs();
        let col = palette[i % palette.len()];
        draw_soft_glow(p, glow_tex, Pos2::new(lx, ly), 6.0, theme::with_alpha(col, (wave * 62.0) as u8));
        p.circle_filled(Pos2::new(lx, ly), 1.6, theme::with_alpha(col, (115.0 + wave * 120.0) as u8));
    }
}

fn paint_cyberpunk(p: &Painter, glow_tex: Option<&TextureHandle>, rect: Rect, t: f32, energy: f32) {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let cyan = theme::accent();
    let magenta = theme::accent_violet();
    let yellow = theme::accent_mint();

    // Smooth dithered neon corner glows (subtle enough that hint text stays crisp & readable)
    let pulse = 0.78 + 0.22 * (t * 2.4).sin() + energy * 0.28;
    draw_soft_glow(
        p,
        glow_tex,
        Pos2::new(rect.left() + w * 0.05, rect.top() + h * 0.02),
        w * 0.22,
        theme::with_alpha(cyan, (36.0 * pulse).clamp(0.0, 56.0) as u8),
    );
    draw_soft_glow(
        p,
        glow_tex,
        Pos2::new(rect.right() - w * 0.06, rect.bottom() - h * 0.08),
        w * 0.26,
        theme::with_alpha(magenta, (40.0 * pulse).clamp(0.0, 60.0) as u8),
    );

    // Subtle perspective grid along lower third
    let horizon_y = rect.top() + h * 0.74;
    let vp = Pos2::new(rect.center().x, horizon_y - 24.0);
    let grid_alpha = (18.0 + energy * 22.0) as u8;
    for i in -8..=8 {
        let bx = rect.center().x + i as f32 * (w / 10.0);
        p.line_segment(
            [Pos2::new(vp.x + i as f32 * 22.0, horizon_y), Pos2::new(bx, rect.bottom())],
            Stroke::new(1.0_f32, theme::with_alpha(magenta, grid_alpha)),
        );
    }
    let scroll = (t * 0.40).fract();
    for i in 0..6 {
        let k = (i as f32 + scroll) / 6.0;
        let y = horizon_y + (rect.bottom() - horizon_y) * (k * k);
        p.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, theme::with_alpha(cyan, (10.0 + k * (18.0 + energy * 18.0)) as u8)),
        );
    }

    // Subtle traveling scanline shimmer
    let scan_y = rect.top() + ((t * 54.0) % (h + 40.0)) - 20.0;
    p.rect_filled(
        Rect::from_min_max(Pos2::new(rect.left(), scan_y - 10.0), Pos2::new(rect.right(), scan_y + 10.0)),
        0.0,
        theme::with_alpha(cyan, 6),
    );
    p.line_segment(
        [Pos2::new(rect.left(), scan_y), Pos2::new(rect.right(), scan_y)],
        Stroke::new(1.0_f32, theme::with_alpha(cyan, 22)),
    );

    // Tiny drifting cyber sparks (12 dots, kept clear of footer controls)
    let spark_h = (h - 52.0).max(80.0);
    for i in 0..12u32 {
        let sx = hash01(i * 19 + 1) * w;
        let sy = ((hash01(i * 29 + 4) * spark_h - t * (16.0 + hash01(i * 7) * 16.0)) % spark_h + spark_h) % spark_h;
        let col = if i % 5 == 0 {
            yellow
        } else if i % 2 == 0 {
            cyan
        } else {
            magenta
        };
        let a = (30.0 + 42.0 * (t * 2.8 + i as f32).sin().abs()) as u8;
        p.circle_filled(Pos2::new(rect.left() + sx, rect.top() + sy), 1.3, theme::with_alpha(col, a));
    }
}

fn paint_aurora(p: &Painter, rect: Rect, t: f32, energy: f32) {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let c1 = theme::accent();
    let c2 = theme::accent_mint();
    let c3 = theme::accent_violet();

    // 3 soft northern-light ribbon curves using lightweight polylines (18 segments each)
    let bands = [
        (0.24_f32, 0.50_f32, 20.0_f32, c1, 20.0_f32),
        (0.36_f32, -0.38_f32, 26.0_f32, c2, 16.0_f32),
        (0.18_f32, 0.28_f32, 16.0_f32, c3, 16.0_f32),
    ];
    let mut pts = [Pos2::ZERO; 19];
    for (idx, (y_frac, speed, amp, col, base_a)) in bands.iter().enumerate() {
        let phase = t * speed + idx as f32 * 2.1;
        for (s, slot) in pts.iter_mut().enumerate() {
            let u = s as f32 / 18.0;
            let x = rect.left() + u * w;
            let y = rect.top()
                + h * y_frac
                + (u * 4.2 + phase).sin() * amp
                + (u * 7.8 - phase * 0.7).cos() * (amp * 0.35);
            *slot = Pos2::new(x, y);
        }
        let a_wide = ((*base_a + energy * 14.0) * 0.55).clamp(4.0, 28.0) as u8;
        let a_core = (*base_a + energy * 18.0).clamp(6.0, 38.0) as u8;
        p.add(egui::Shape::line(pts.to_vec(), Stroke::new(34.0_f32, theme::with_alpha(*col, a_wide))));
        p.add(egui::Shape::line(pts.to_vec(), Stroke::new(10.0_f32, theme::with_alpha(*col, a_core))));
    }

    // 16 subtle twinkling arctic stars
    for i in 0..16u32 {
        let sx = rect.left() + hash01(i * 43 + 9) * w;
        let sy = rect.top() + hash01(i * 53 + 3) * (h * 0.55);
        let tw = 0.25 + 0.75 * (t * 1.4 + i as f32 * 1.3).sin().abs();
        p.circle_filled(Pos2::new(sx, sy), 1.1, Color32::from_rgba_unmultiplied(220, 245, 255, (tw * 90.0) as u8));
    }
}

fn paint_synthwave(p: &Painter, glow_tex: Option<&TextureHandle>, rect: Rect, t: f32, energy: f32) {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let coral = theme::accent();
    let gold = theme::accent_mint();
    let violet = theme::accent_violet();

    // Place retro horizon cleanly inside the upper EQ sky band so the sun never collides with the knobs
    let horizon_y = rect.top() + h * 0.53;
    let sun_c = Pos2::new(rect.center().x, horizon_y - 34.0);
    let sun_r = (h * 0.115).clamp(42.0, 66.0);
    let pulse = 1.0 + energy * 0.06 + 0.015 * (t * 1.4).sin();

    // Smooth dithered sunset corona behind sun
    draw_soft_glow(
        p,
        glow_tex,
        sun_c,
        sun_r * 2.6 * pulse,
        theme::with_alpha(coral, (48.0 + energy * 24.0).clamp(0.0, 76.0) as u8),
    );
    draw_soft_glow(
        p,
        glow_tex,
        sun_c,
        sun_r * 1.5 * pulse,
        theme::with_alpha(gold, (40.0 + energy * 18.0).clamp(0.0, 64.0) as u8),
    );

    // Subtle crisp horizon glow & receding sunset grid along lower section
    let grid_top = rect.top() + h * 0.80;
    p.line_segment(
        [Pos2::new(rect.left(), grid_top), Pos2::new(rect.right(), grid_top)],
        Stroke::new(1.2_f32, theme::with_alpha(coral, 42)),
    );
    let grid_a = (15.0 + energy * 18.0) as u8;
    for i in -7..=7 {
        let bx = rect.center().x + i as f32 * (w / 9.0);
        p.line_segment(
            [Pos2::new(rect.center().x + i as f32 * 24.0, grid_top), Pos2::new(bx, rect.bottom())],
            Stroke::new(1.0_f32, theme::with_alpha(violet, grid_a)),
        );
    }
    let scroll = (t * 0.28).fract();
    for i in 0..4 {
        let k = (i as f32 + scroll) / 4.0;
        let y = grid_top + (rect.bottom() - grid_top) * (k * k);
        p.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, theme::with_alpha(coral, (10.0 + k * 24.0) as u8)),
        );
    }

    // 14 faint twilight stars above horizon
    for i in 0..14u32 {
        let sx = rect.left() + hash01(i * 37 + 5) * w;
        let sy = rect.top() + hash01(i * 19 + 13) * (horizon_y - rect.top() - 18.0);
        let tw = 0.3 + 0.7 * (t * 1.1 + i as f32 * 1.9).sin().abs();
        p.circle_filled(Pos2::new(sx, sy), 1.1, Color32::from_rgba_unmultiplied(255, 238, 248, (tw * 78.0) as u8));
    }
}
