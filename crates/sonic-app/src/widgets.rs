use std::f32::consts::PI;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Vec2,
};
use sonic_dsp::{DspChain, FilterKind, HadUpParams, NUM_EQ_BANDS};
use sonic_engine::NUM_BINS;

use crate::theme::{self, with_alpha};

pub fn lerp_col(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgb(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t) as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t) as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t) as u8,
    )
}

/// Draw a vector arc polyline centered at `c` with radius `r`.
fn arc_points(c: Pos2, r: f32, a0: f32, a1: f32, steps: usize) -> Vec<Pos2> {
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let a = a0 + (a1 - a0) * t;
            Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect()
}

/// Minimal flat hardware rotary knob with glowing arc progress ring.
/// Vertical drag adjusts value, double-click resets to `default_val`, scroll fine-tunes.
pub fn rotary_knob(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default_val: f32,
    display_text: &str,
    accent: Color32,
    size: f32,
    active_fx: bool,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-5);
    let mut changed = false;

    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }

        if resp.dragged() {
            let dy = -resp.drag_delta().y;
            let fine = if ui.input(|i| i.modifiers.shift) { 0.25 } else { 1.0 };
            let next = (*value + (dy / 145.0) * span * fine).clamp(min, max);
            if (next - *value).abs() > 1e-5 {
                *value = next;
                changed = true;
            }
        }
        if resp.hovered() {
            let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 0.2 {
                let next = (*value + (scroll_y / 420.0) * span).clamp(min, max);
                if (next - *value).abs() > 1e-5 {
                    *value = next;
                    changed = true;
                }
            }
        }
        if resp.double_clicked() {
            *value = default_val;
            changed = true;
        }

        let norm = ((*value - min) / span).clamp(0.0, 1.0);
        let p = ui.painter();
        let c = rect.center();
        let r_arc = size * 0.43;
        let r_dial = size * 0.31;

        // Sweep from 135 deg (7:30) clockwise to 405 deg (4:30) = 270 deg
        let a_start = 0.75 * PI;
        let a_end = 2.25 * PI;
        let a_val = a_start + (a_end - a_start) * norm;

        // Background track arc
        let track_pts = arc_points(c, r_arc, a_start, a_end, 36);
        p.add(Shape::line(track_pts, Stroke::new(3.5_f32, theme::knob_track())));

        // Active glowing progress arc
        let col = if active_fx { accent } else { theme::text_low() };
        if norm > 0.005 {
            let active_pts = arc_points(c, r_arc, a_start, a_val, ((norm * 36.0) as usize).max(4));
            let glow_alpha = if resp.hovered() || resp.dragged() { 85 } else { 42 };
            p.add(Shape::line(
                active_pts.clone(),
                Stroke::new(7.5_f32, with_alpha(col, glow_alpha)),
            ));
            p.add(Shape::line(active_pts, Stroke::new(3.5_f32, col)));
        }

        // Matte dial cap
        let dial_fill = if resp.hovered() || resp.dragged() {
            theme::knob_face_hi()
        } else {
            theme::knob_face_lo()
        };
        p.circle_filled(c, r_dial, dial_fill);
        p.circle_stroke(c, r_dial, Stroke::new(1.0_f32, theme::knob_ring()));

        // Crisp indicator notch line
        let inner = Pos2::new(c.x + r_dial * 0.38 * a_val.cos(), c.y + r_dial * 0.38 * a_val.sin());
        let outer = Pos2::new(c.x + r_dial * 0.86 * a_val.cos(), c.y + r_dial * 0.86 * a_val.sin());
        p.line_segment(
            [inner, outer],
            Stroke::new(2.2_f32, if active_fx { theme::text_hi() } else { theme::text_low() }),
        );

        // Center subtle detent dot (high-contrast on both dark & light themes)
        let center_dot = if theme::current().is_light {
            theme::text_mid()
        } else {
            theme::bg_base()
        };
        p.circle_filled(c, 2.0, center_dot);

        ui.label(
            egui::RichText::new(label)
                .size(11.5)
                .color(if resp.hovered() || resp.dragged() { theme::text_hi() } else { theme::text_mid() }),
        );
        ui.label(
            egui::RichText::new(display_text)
                .size(11.0)
                .strong()
                .color(if active_fx && norm > 0.005 { col } else { theme::text_low() }),
        );
    });

    changed
}

/// Tactile pill power switch (animated-looking clean toggle).
pub fn power_toggle(ui: &mut egui::Ui, on: &mut bool) -> bool {
    let desired = Vec2::new(52.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let mut changed = false;
    if resp.clicked() {
        *on = !*on;
        changed = true;
    }

    let p = ui.painter();
    let acc = theme::accent();
    let track_fill = if *on {
        with_alpha(acc, 48)
    } else {
        theme::bg_elevated()
    };
    let track_stroke = if *on {
        Stroke::new(1.5_f32, acc)
    } else {
        Stroke::new(1.0_f32, theme::border())
    };
    p.rect(rect, CornerRadius::same(13), track_fill, track_stroke, StrokeKind::Inside);

    let thumb_x = if *on { rect.right() - 13.0 } else { rect.left() + 13.0 };
    let thumb_c = Pos2::new(thumb_x, rect.center().y);
    if *on {
        p.circle_filled(thumb_c, 11.5, with_alpha(acc, 55));
    }
    p.circle_filled(thumb_c, 8.5, if *on { acc } else { theme::text_low() });

    resp.on_hover_text(if *on { "Active — click to bypass" } else { "Bypassed — click to enable" });
    changed
}

/// Interactive FabFilter Pro-Q inspired center-stage canvas:
/// - Smooth continuous filled FFT spectrum
/// - Subtle logarithmic frequency / linear dB grid
/// - Glowing composite EQ + Bass/Clarity response curve with translucent fill
/// - 10 directly draggable EQ nodes (vertical drag = gain, double-click = 0 dB, scroll = Filter Q)
pub fn interactive_eq_canvas(
    ui: &mut egui::Ui,
    params: &mut HadUpParams,
    curve_dsp: &DspChain,
    pre_fft_bins: &[f32; NUM_BINS],
    fft_bins: &[f32; NUM_BINS],
    height: f32,
    dragging_node: &mut Option<usize>,
    ctx_menu_node: &mut Option<usize>,
) -> bool {
    let mut changed = false;
    let desired = Vec2::new(ui.available_width(), height);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click_and_drag());
    let p = ui.painter_at(rect);

    // Canvas backdrop
    p.rect(rect, CornerRadius::same(14), theme::surface_canvas(), Stroke::new(1.0_f32, theme::border()), StrokeKind::Inside);

    let pad_x = 18.0;
    let pad_top = 18.0;
    let pad_bot = 26.0;
    let plot = Rect::from_min_max(
        Pos2::new(rect.left() + pad_x, rect.top() + pad_top),
        Pos2::new(rect.right() - pad_x, rect.bottom() - pad_bot),
    );

    let f_min = 32.0_f32;
    let f_max = 18_000.0_f32;
    let log_ratio = (f_max / f_min).ln();
    let db_max = 14.0_f32;

    let freq_to_x = |f: f32| -> f32 {
        let t = ((f.clamp(f_min, f_max) / f_min).ln() / log_ratio).clamp(0.0, 1.0);
        plot.left() + t * plot.width()
    };
    let db_to_y = |db: f32| -> f32 {
        let t = 0.5 - (db / (2.0 * db_max));
        plot.top() + t * plot.height()
    };
    let y_to_db = |y: f32| -> f32 {
        let t = (y - plot.top()) / plot.height().max(1.0);
        ((0.5 - t) * 2.0 * db_max).clamp(-12.0, 12.0)
    };

    // 1. Subtle horizontal dB grid lines + labels
    for db in [-12.0_f32, -6.0, 0.0, 6.0, 12.0] {
        let y = db_to_y(db);
        let is_zero = db.abs() < 0.1;
        let col = if is_zero {
            theme::grid_major()
        } else {
            theme::grid_minor()
        };
        p.line_segment([Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)], Stroke::new(1.0_f32, col));
        if db != 0.0 {
            let lbl = if db > 0.0 { format!("+{db:.0}") } else { format!("{db:.0}") };
            p.text(
                Pos2::new(plot.left() + 2.0, y - 8.0),
                Align2::LEFT_CENTER,
                lbl,
                FontId::proportional(9.5),
                theme::text_low(),
            );
        }
    }

    // 2. Subtle logarithmic frequency vertical grid lines + labels
    for (f, lbl) in [
        (60.0_f32, "60"),
        (125.0, "125"),
        (250.0, "250"),
        (500.0, "500"),
        (1000.0, "1k"),
        (2000.0, "2k"),
        (4000.0, "4k"),
        (8000.0, "8k"),
        (16000.0, "16k"),
    ] {
        let x = freq_to_x(f);
        p.line_segment(
            [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
            Stroke::new(1.0_f32, theme::grid_minor()),
        );
        p.text(
            Pos2::new(x, plot.bottom() + 12.0),
            Align2::CENTER_CENTER,
            lbl,
            FontId::proportional(10.0),
            theme::text_low(),
        );
    }

    // 3a. Dim raw Pre-EQ input FFT spectrum behind processed output
    if pre_fft_bins.iter().any(|&v| v > 0.01) {
        let mut pre_mesh = egui::Mesh::default();
        let pre_bot = with_alpha(theme::text_mid(), 0);
        let pre_top = with_alpha(theme::text_mid(), 32);
        for i in 0..NUM_BINS {
            let t = i as f32 / (NUM_BINS - 1) as f32;
            let x = plot.left() + t * plot.width();
            let y_top = plot.bottom() - pre_fft_bins[i].powf(0.85) * (plot.height() * 0.92);
            let idx = pre_mesh.vertices.len() as u32;
            pre_mesh.vertices.push(egui::epaint::Vertex { pos: Pos2::new(x, y_top), uv: Pos2::ZERO, color: pre_top });
            pre_mesh.vertices.push(egui::epaint::Vertex { pos: Pos2::new(x, plot.bottom()), uv: Pos2::ZERO, color: pre_bot });
            if i > 0 {
                pre_mesh.indices.extend_from_slice(&[idx - 2, idx - 1, idx, idx - 1, idx + 1, idx]);
            }
        }
        p.add(Shape::mesh(pre_mesh));
        let pre_ridge: Vec<Pos2> = (0..NUM_BINS)
            .map(|i| {
                let t = i as f32 / (NUM_BINS - 1) as f32;
                let x = plot.left() + t * plot.width();
                let y = plot.bottom() - pre_fft_bins[i].powf(0.85) * (plot.height() * 0.92);
                Pos2::new(x, y)
            })
            .collect();
        p.add(Shape::line(
            pre_ridge,
            Stroke::new(1.0_f32, with_alpha(theme::text_mid(), 56)),
        ));
    }

    // 3b. Smooth continuous Post-EQ FFT spectrum mesh (renders concave valleys cleanly)
    let acc = theme::accent();
    let mut mesh = egui::Mesh::default();
    let bot_col = with_alpha(acc, 0);
    let top_col = if params.enabled {
        with_alpha(acc, if theme::current().is_light { 46 } else { 58 })
    } else {
        with_alpha(theme::text_low(), 24)
    };
    for i in 0..NUM_BINS {
        let t = i as f32 / (NUM_BINS - 1) as f32;
        let x = plot.left() + t * plot.width();
        let y_top = plot.bottom() - fft_bins[i].powf(0.85) * (plot.height() * 0.92);
        let idx = mesh.vertices.len() as u32;
        mesh.vertices.push(egui::epaint::Vertex { pos: Pos2::new(x, y_top), uv: Pos2::ZERO, color: top_col });
        mesh.vertices.push(egui::epaint::Vertex { pos: Pos2::new(x, plot.bottom()), uv: Pos2::ZERO, color: bot_col });
        if i > 0 {
            mesh.indices.extend_from_slice(&[idx - 2, idx - 1, idx, idx - 1, idx + 1, idx]);
        }
    }
    p.add(Shape::mesh(mesh));
    // Spectrum whisper ridge line (only when signal is present)
    if fft_bins.iter().any(|&v| v > 0.015) {
        let ridge: Vec<Pos2> = (0..NUM_BINS)
            .map(|i| {
                let t = i as f32 / (NUM_BINS - 1) as f32;
                let x = plot.left() + t * plot.width();
                let y = plot.bottom() - fft_bins[i].powf(0.85) * (plot.height() * 0.92);
                Pos2::new(x, y)
            })
            .collect();
        p.add(Shape::line(
            ridge,
            Stroke::new(1.2_f32, with_alpha(acc, if params.enabled { 96 } else { 32 })),
        ));
    }

    // 4. Subtle EQ-only ghost curve (so draggable dots always sit on an exact line) + composite curve
    let steps = 110;
    let zero_y = db_to_y(0.0);
    let mut eq_only_pts = Vec::with_capacity(steps);
    let mut curve_pts = Vec::with_capacity(steps);
    let mut fill_mesh = egui::Mesh::default();
    let curve_col = if params.enabled && params.eq_enabled { acc } else { theme::text_low() };
    let fill_hi = with_alpha(curve_col, if params.enabled { 46 } else { 14 });
    let fill_lo = with_alpha(curve_col, 0);
    let has_shelves = params.bass_boost > 0.005 || params.clarity > 0.005;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let freq = f_min * (f_max / f_min).powf(t);
        let db = curve_dsp.total_eq_response_db(freq).clamp(-13.5, 13.5);
        let x = plot.left() + t * plot.width();
        let y = db_to_y(db);
        curve_pts.push(Pos2::new(x, y));

        if has_shelves {
            let eq_db = curve_dsp.eq_only_response_db(freq).clamp(-13.5, 13.5);
            eq_only_pts.push(Pos2::new(x, db_to_y(eq_db)));
        }

        let idx = fill_mesh.vertices.len() as u32;
        fill_mesh.vertices.push(egui::epaint::Vertex { pos: Pos2::new(x, y), uv: Pos2::ZERO, color: fill_hi });
        fill_mesh.vertices.push(egui::epaint::Vertex { pos: Pos2::new(x, zero_y), uv: Pos2::ZERO, color: fill_lo });
        if i > 0 {
            fill_mesh.indices.extend_from_slice(&[idx - 2, idx - 1, idx, idx - 1, idx + 1, idx]);
        }
    }
    p.add(Shape::mesh(fill_mesh));
    if has_shelves {
        p.add(Shape::line(
            eq_only_pts,
            Stroke::new(1.1_f32, with_alpha(theme::text_mid(), if params.enabled && params.eq_enabled { 95 } else { 32 })),
        ));
    }
    // Soft glow under composite curve
    p.add(Shape::line(
        curve_pts.clone(),
        Stroke::new(6.0_f32, Color32::from_rgba_unmultiplied(curve_col.r(), curve_col.g(), curve_col.b(), if params.enabled { 42 } else { 0 })),
    ));
    p.add(Shape::line(curve_pts, Stroke::new(2.2_f32, curve_col)));

    // 5. Interactive Draggable 10-Band Nodes
    let pointer_pos = ui.input(|i| i.pointer.hover_pos());
    let mut hovered_idx: Option<usize> = None;

    let node_positions: [Pos2; NUM_EQ_BANDS] = std::array::from_fn(|i| {
        Pos2::new(freq_to_x(params.eq_freqs[i]), db_to_y(params.eq_gains_db[i]))
    });

    if let Some(pos) = pointer_pos {
        if rect.contains(pos) {
            let mut best = (usize::MAX, 20.0_f32);
            for (i, np) in node_positions.iter().enumerate() {
                let d = np.distance(pos);
                if d < best.1 {
                    best = (i, d);
                }
            }
            if best.0 != usize::MAX {
                hovered_idx = Some(best.0);
            }
        }
    }

    if resp.drag_started() {
        // Use press_origin so fast click-drags always lock onto the exact node clicked
        let start_pos = ui.input(|i| i.pointer.press_origin()).or(pointer_pos);
        if let Some(pos) = start_pos {
            let mut best = (usize::MAX, 24.0_f32);
            for (i, np) in node_positions.iter().enumerate() {
                let d = np.distance(pos);
                if d < best.1 {
                    best = (i, d);
                }
            }
            if best.0 != usize::MAX {
                *dragging_node = Some(best.0);
            }
        }
    }
    if hovered_idx.is_some() || dragging_node.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if resp.dragged() {
        if let (Some(idx), Some(pos)) = (*dragging_node, ui.input(|i| i.pointer.interact_pos())) {
            let new_db = (y_to_db(pos.y) * 2.0).round() * 0.5; // crisp 0.5 dB detent
            if (new_db - params.eq_gains_db[idx]).abs() > 0.01 {
                params.eq_gains_db[idx] = new_db;
                changed = true;
            }
        }
    }
    if resp.drag_stopped() {
        *dragging_node = None;
    }
    if resp.double_clicked() {
        if let Some(idx) = hovered_idx {
            params.eq_gains_db[idx] = 0.0;
            changed = true;
        }
    }
    if resp.secondary_clicked() {
        if let Some(idx) = hovered_idx {
            *ctx_menu_node = Some(idx);
        } else {
            *ctx_menu_node = None;
        }
    } else if resp.clicked() && hovered_idx.is_none() {
        *ctx_menu_node = None;
    }
    if let Some(idx) = hovered_idx {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.2 {
            let all_bands = ui.input(|i| i.modifiers.shift);
            if all_bands {
                let q_next = (params.filter_q + scroll * 0.008).clamp(0.4, 4.0);
                if (q_next - params.filter_q).abs() > 0.005 {
                    params.filter_q = q_next;
                    params.eq_qs = [q_next; NUM_EQ_BANDS];
                    changed = true;
                }
            } else {
                let q_next = (params.eq_qs[idx] + scroll * 0.008).clamp(0.4, 4.0);
                if (q_next - params.eq_qs[idx]).abs() > 0.005 {
                    params.eq_qs[idx] = q_next;
                    changed = true;
                }
            }
        }
    }

    let active_idx = dragging_node.or(hovered_idx);
    for (i, np) in node_positions.iter().enumerate() {
        let is_active = active_idx == Some(i) || *ctx_menu_node == Some(i);
        let kind = params.eq_kinds[i];
        let has_gain = params.eq_gains_db[i].abs() > 0.1 || kind != FilterKind::Peak;
        let node_col = if !params.enabled || !params.eq_enabled {
            theme::text_low()
        } else if is_active {
            theme::text_hi()
        } else if kind != FilterKind::Peak {
            theme::accent_violet()
        } else if has_gain {
            acc
        } else {
            theme::text_mid()
        };
        let r = if is_active { 7.5 } else if has_gain { 5.5 } else { 4.2 };

        if is_active {
            p.circle_filled(*np, 14.0, with_alpha(acc, 42));
            // Subtle vertical crosshair
            p.line_segment(
                [Pos2::new(np.x, plot.top()), Pos2::new(np.x, plot.bottom())],
                Stroke::new(1.0_f32, with_alpha(acc, 55)),
            );
        }
        p.circle_filled(*np, r, theme::bg_base());
        if kind != FilterKind::Peak {
            // Distinct tiny diamond ring for non-Peak filter types
            let d = r + 1.5;
            let pts = vec![
                Pos2::new(np.x, np.y - d),
                Pos2::new(np.x + d, np.y),
                Pos2::new(np.x, np.y + d),
                Pos2::new(np.x - d, np.y),
                Pos2::new(np.x, np.y - d),
            ];
            p.add(Shape::line(pts, Stroke::new(if is_active { 2.2_f32 } else { 1.8_f32 }, node_col)));
        } else {
            p.circle_stroke(*np, r, Stroke::new(if is_active { 2.4_f32 } else { 1.8_f32 }, node_col));
        }
    }

    // Floating HUD Tooltip over active node (hidden when right-click menu is open for that node)
    if let Some(idx) = active_idx {
        if *ctx_menu_node != Some(idx) {
            let np = node_positions[idx];
            let f = params.eq_freqs[idx];
            let f_str = if f >= 1000.0 { format!("{:.1} kHz", f / 1000.0) } else { format!("{f:.0} Hz") };
            let g = params.eq_gains_db[idx];
            let hud_txt = format!("{}  ·  {}  ·  {:+.1} dB  ·  Q {:.2}", params.eq_kinds[idx].short_label(), f_str, g, params.eq_qs[idx]);
            let hud_w = 186.0;
            let hud_h = 22.0;
            let hud_x = (np.x - hud_w * 0.5).clamp(plot.left() + 4.0, plot.right() - hud_w - 4.0);
            let hud_y = if np.y - 34.0 > plot.top() { np.y - 34.0 } else { np.y + 14.0 };
            let hud_rect = Rect::from_min_size(Pos2::new(hud_x, hud_y), Vec2::new(hud_w, hud_h));
            p.rect(
                hud_rect,
                CornerRadius::same(6),
                with_alpha(theme::hud_bg(), 236),
                Stroke::new(1.0_f32, with_alpha(acc, 120)),
                StrokeKind::Inside,
            );
            p.text(hud_rect.center(), Align2::CENTER_CENTER, hud_txt, FontId::proportional(10.5), theme::text_hi());
        }
    }

    // Right-click filter-type popover menu (Peak / LowShelf / HighShelf / HighPass)
    if let Some(idx) = *ctx_menu_node {
        let np = node_positions[idx];
        let menu_pos = Pos2::new(
            (np.x + 12.0).min(rect.right() - 122.0),
            (np.y - 12.0).clamp(rect.top() + 8.0, rect.bottom() - 118.0),
        );
        let mut close = false;
        egui::Area::new(egui::Id::new("eq_node_type_menu"))
            .fixed_pos(menu_pos)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(theme::popup_bg())
                    .stroke(Stroke::new(1.0_f32, with_alpha(acc, 120)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_min_width(104.0);
                        ui.label(RichText::new(format!("Band {} Type", idx + 1)).size(9.5).color(theme::text_low()));
                        for kind in FilterKind::EQ_TYPES {
                            let sel = params.eq_kinds[idx] == kind;
                            if ui
                                .selectable_label(
                                    sel,
                                    RichText::new(format!("{}  {}", kind.short_label(), kind.as_str()))
                                        .size(11.0)
                                        .color(if sel { acc } else { theme::text_hi() }),
                                )
                                .clicked()
                            {
                                params.eq_kinds[idx] = kind;
                                changed = true;
                                close = true;
                            }
                        }
                    });
            });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) || close {
            *ctx_menu_node = None;
        }
    }

    changed
}

/// Slim vertical stereo peak meter.
pub fn vertical_meter(ui: &mut egui::Ui, peak: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(6.0, height), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), theme::bg_elevated());
    let h = (peak.clamp(0.0, 1.0) * rect.height()).max(0.0);
    if h > 1.0 {
        let col = if peak > 0.92 {
            theme::accent_warn()
        } else if peak > 0.72 {
            theme::accent_violet()
        } else {
            theme::accent_mint()
        };
        p.rect_filled(
            Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - h), rect.max),
            CornerRadius::same(3),
            col,
        );
    }
}
