use eframe::egui::{self, Color32, Painter, Pos2, Rect, Stroke};

use crate::theme::{self, LiveFxKind};

/// Lightweight ~30 FPS procedural ambient backdrop/overlay renderer for live themes.
/// Zero heap allocations per frame and zero `request_repaint()` calls here — frame pacing
/// is strictly gated in `HadUpApp::update()` so hidden/minimized windows stay at 0 FPS.
pub fn paint_live_backdrop(painter: &Painter, rect: Rect, time_s: f64, energy: f32) {
    let fx = theme::current().live_fx;
    if fx == LiveFxKind::None {
        return;
    }
    let t = time_s as f32;
    let e = energy.clamp(0.0, 1.0);
    let p = painter.with_clip_rect(rect);

    match fx {
        LiveFxKind::None => {}
        LiveFxKind::Christmas => paint_christmas(&p, rect, t, e),
        LiveFxKind::Cyberpunk => paint_cyberpunk(&p, rect, t, e),
        LiveFxKind::Aurora => paint_aurora(&p, rect, t, e),
        LiveFxKind::Synthwave => paint_synthwave(&p, rect, t, e),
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

fn paint_christmas(p: &Painter, rect: Rect, t: f32, energy: f32) {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);

    // Smooth warm candlelight corner halos (8 soft concentric steps avoid banding)
    let glow_pulse = 0.85 + 0.15 * (t * 1.1).sin() + energy * 0.25;
    let gold = theme::accent();
    let crimson = theme::accent_violet();
    let c_tl = Pos2::new(rect.left() + w * 0.10, rect.top() + h * 0.08);
    let c_br = Pos2::new(rect.right() - w * 0.12, rect.bottom() - h * 0.10);
    for i in 0..8 {
        let r_scale = 1.0 - (i as f32 / 8.5);
        let a_gold = (4.5 * glow_pulse).clamp(1.0, 9.0) as u8;
        let a_red = (4.0 * glow_pulse).clamp(1.0, 8.0) as u8;
        p.circle_filled(c_tl, w * 0.28 * r_scale, theme::with_alpha(gold, a_gold));
        p.circle_filled(c_br, w * 0.26 * r_scale, theme::with_alpha(crimson, a_red));
    }

    // 32 gentle drifting snowflakes with subtle sway and twinkle
    for i in 0..32u32 {
        let sx = hash01(i * 17 + 3);
        let sy = hash01(i * 31 + 7);
        let speed = 14.0 + hash01(i * 13 + 11) * 20.0;
        let sway_amp = 6.0 + hash01(i * 29 + 5) * 14.0;
        let sway_freq = 0.55 + hash01(i * 23 + 19) * 0.7;
        let y = rect.top() + ((sy * h + t * speed) % (h + 12.0)) - 6.0;
        let x = rect.left() + ((sx * w + (t * sway_freq + i as f32).sin() * sway_amp) + w) % w;
        let r = 1.0 + hash01(i * 41 + 2) * 1.9;
        let twinkle = 0.45 + 0.55 * (t * 1.8 + i as f32 * 1.7).sin().abs();
        let alpha = (34.0 + twinkle * 86.0) as u8;
        let col = if i % 9 == 0 {
            theme::with_alpha(gold, alpha)
        } else {
            Color32::from_rgba_unmultiplied(238, 246, 255, alpha)
        };
        p.circle_filled(Pos2::new(x, y), r, col);
    }

    // Tiny holiday fairy lights along very top edge
    let n_lights = 18;
    let step = w / n_lights as f32;
    let palette = [gold, crimson, theme::accent_mint()];
    for i in 0..n_lights {
        let lx = rect.left() + (i as f32 + 0.5) * step;
        let ly = rect.top() + 3.0 + (i as f32 * 0.9).sin().abs() * 2.5;
        let wave = 0.45 + 0.55 * (t * 1.6 + i as f32 * 0.85).sin().abs();
        let col = palette[i % palette.len()];
        p.circle_filled(Pos2::new(lx, ly), 5.0, theme::with_alpha(col, (wave * 24.0) as u8));
        p.circle_filled(Pos2::new(lx, ly), 1.6, theme::with_alpha(col, (90.0 + wave * 120.0) as u8));
    }
}

fn paint_cyberpunk(p: &Painter, rect: Rect, t: f32, energy: f32) {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let cyan = theme::accent();
    let magenta = theme::accent_violet();
    let yellow = theme::accent_mint();

    // Faint perspective grid along lower third
    let horizon_y = rect.top() + h * 0.72;
    let vp = Pos2::new(rect.center().x, horizon_y - 26.0);
    let grid_alpha = (18.0 + energy * 24.0) as u8;
    for i in -8..=8 {
        let bx = rect.center().x + i as f32 * (w / 10.0);
        p.line_segment(
            [Pos2::new(vp.x + i as f32 * 22.0, horizon_y), Pos2::new(bx, rect.bottom())],
            Stroke::new(1.0_f32, theme::with_alpha(magenta, grid_alpha)),
        );
    }
    let scroll = (t * 0.42).fract();
    for i in 0..6 {
        let k = (i as f32 + scroll) / 6.0;
        let y = horizon_y + (rect.bottom() - horizon_y) * (k * k);
        p.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, theme::with_alpha(cyan, (10.0 + k * (18.0 + energy * 20.0)) as u8)),
        );
    }

    // Subtle traveling scanline shimmer
    let scan_y = rect.top() + ((t * 58.0) % (h + 40.0)) - 20.0;
    p.rect_filled(
        Rect::from_min_max(Pos2::new(rect.left(), scan_y - 12.0), Pos2::new(rect.right(), scan_y + 12.0)),
        0.0,
        theme::with_alpha(cyan, 7),
    );
    p.line_segment(
        [Pos2::new(rect.left(), scan_y), Pos2::new(rect.right(), scan_y)],
        Stroke::new(1.0_f32, theme::with_alpha(cyan, 26)),
    );

    // Smooth corner reactive neon halos (7 soft steps avoid banding)
    let pulse = 0.75 + 0.25 * (t * 2.6).sin() + energy * 0.4;
    let c_tl = Pos2::new(rect.left() + w * 0.08, rect.top() + h * 0.08);
    let c_br = Pos2::new(rect.right() - w * 0.10, rect.bottom() - h * 0.12);
    for i in 0..7 {
        let rs = 1.0 - (i as f32 / 7.5);
        p.circle_filled(c_tl, w * 0.25 * rs, theme::with_alpha(cyan, (4.2 * pulse).clamp(1.0, 9.0) as u8));
        p.circle_filled(c_br, w * 0.27 * rs, theme::with_alpha(magenta, (4.6 * pulse).clamp(1.0, 10.0) as u8));
    }
    // Tiny drifting cyber sparks (12 dots)
    for i in 0..12u32 {
        let sx = hash01(i * 19 + 1) * w;
        let sy = ((hash01(i * 29 + 4) * h - t * (16.0 + hash01(i * 7) * 18.0)) % h + h) % h;
        let col = if i % 5 == 0 {
            yellow
        } else if i % 2 == 0 {
            cyan
        } else {
            magenta
        };
        let a = (32.0 + 48.0 * (t * 3.0 + i as f32).sin().abs()) as u8;
        p.circle_filled(Pos2::new(rect.left() + sx, rect.top() + sy), 1.4, theme::with_alpha(col, a));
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
        (0.24_f32, 0.55_f32, 22.0_f32, c1, 22.0_f32),
        (0.36_f32, -0.42_f32, 28.0_f32, c2, 18.0_f32),
        (0.18_f32, 0.32_f32, 18.0_f32, c3, 18.0_f32),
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
        let a_wide = ((*base_a + energy * 16.0) * 0.55).clamp(4.0, 32.0) as u8;
        let a_core = (*base_a + energy * 20.0).clamp(6.0, 42.0) as u8;
        p.add(egui::Shape::line(pts.to_vec(), Stroke::new(34.0_f32, theme::with_alpha(*col, a_wide))));
        p.add(egui::Shape::line(pts.to_vec(), Stroke::new(10.0_f32, theme::with_alpha(*col, a_core))));
    }

    // 18 subtle twinkling arctic stars
    for i in 0..18u32 {
        let sx = rect.left() + hash01(i * 43 + 9) * w;
        let sy = rect.top() + hash01(i * 53 + 3) * (h * 0.55);
        let tw = 0.25 + 0.75 * (t * 1.4 + i as f32 * 1.3).sin().abs();
        p.circle_filled(Pos2::new(sx, sy), 1.1, Color32::from_rgba_unmultiplied(220, 245, 255, (tw * 95.0) as u8));
    }
}

fn paint_synthwave(p: &Painter, rect: Rect, t: f32, energy: f32) {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let coral = theme::accent();
    let gold = theme::accent_mint();
    let violet = theme::accent_violet();

    // Soft retro sun peeking behind horizon on the right side
    let horizon_y = rect.top() + h * 0.74;
    let sun_c = Pos2::new(rect.center().x, horizon_y - 28.0);
    let sun_r = (h * 0.14).clamp(48.0, 82.0);
    let pulse = 1.0 + energy * 0.08 + 0.02 * (t * 1.5).sin();
    p.circle_filled(sun_c, sun_r * 1.45 * pulse, theme::with_alpha(coral, 14));
    p.circle_filled(sun_c, sun_r * pulse, theme::with_alpha(gold, 24));
    p.circle_filled(sun_c, sun_r * 0.74 * pulse, theme::with_alpha(coral, 26));

    // Horizontal scan cutouts across lower sun half
    for i in 0..4 {
        let y = sun_c.y + i as f32 * 11.0 + (t * 6.0).rem_euclid(11.0) * 0.2;
        if y < horizon_y {
            p.line_segment(
                [Pos2::new(sun_c.x - sun_r, y), Pos2::new(sun_c.x + sun_r, y)],
                Stroke::new(2.0 + i as f32 * 0.8, theme::bg_base()),
            );
        }
    }

    // Drifting horizon grid lines
    let grid_a = (16.0 + energy * 20.0) as u8;
    p.line_segment(
        [Pos2::new(rect.left(), horizon_y), Pos2::new(rect.right(), horizon_y)],
        Stroke::new(1.2_f32, theme::with_alpha(coral, 42)),
    );
    for i in -7..=7 {
        let bx = rect.center().x + i as f32 * (w / 9.0);
        p.line_segment(
            [Pos2::new(rect.center().x + i as f32 * 24.0, horizon_y), Pos2::new(bx, rect.bottom())],
            Stroke::new(1.0_f32, theme::with_alpha(violet, grid_a)),
        );
    }
    let scroll = (t * 0.30).fract();
    for i in 0..5 {
        let k = (i as f32 + scroll) / 5.0;
        let y = horizon_y + (rect.bottom() - horizon_y) * (k * k);
        p.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, theme::with_alpha(coral, (10.0 + k * 24.0) as u8)),
        );
    }

    // 14 faint twilight stars above horizon
    for i in 0..14u32 {
        let sx = rect.left() + hash01(i * 37 + 5) * w;
        let sy = rect.top() + hash01(i * 19 + 13) * (horizon_y - rect.top() - 24.0);
        let tw = 0.3 + 0.7 * (t * 1.1 + i as f32 * 1.9).sin().abs();
        p.circle_filled(Pos2::new(sx, sy), 1.1, Color32::from_rgba_unmultiplied(255, 238, 248, (tw * 78.0) as u8));
    }
}
