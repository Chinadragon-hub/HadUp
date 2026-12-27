use crate::biquad::FilterKind;
use crate::enhancer::{DEFAULT_EQ_FREQS, HadUpParams, NUM_EQ_BANDS};
use crate::presets::Preset;

fn slugify_id(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_us = false;
    for ch in name.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            last_us = false;
        } else if !last_us && !out.is_empty() {
            out.push('_');
            last_us = true;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() { "imported_preset".into() } else { trimmed }
}

/// Parses an FxSound `.fac` v9 preset file directly (compatible with existing user presets).
/// Hardened against truncated, binary, malformed, and NaN/Inf inputs.
pub fn parse_fac(text: &str) -> Result<Preset, String> {
    if text.len() > 256_000 {
        return Err("Preset file too large".into());
    }
    let mut lines = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty());
    let header = lines.next().ok_or("Empty .fac file")?;
    if !header.to_ascii_uppercase().contains("CLASS") {
        return Err("Invalid .fac header (expected CLASS marker)".into());
    }
    let version_line = lines.next().ok_or("Missing version line")?;
    if !version_line.contains(':') {
        return Err("Invalid .fac version line".into());
    }
    let name = lines
        .next()
        .ok_or("Missing preset name")?
        .chars()
        .take(64)
        .collect::<String>()
        .trim()
        .to_string();
    if name.is_empty() {
        return Err("Preset name is empty".into());
    }

    let mut params = HadUpParams::default();
    let mut main = [0.0_f32; 6];
    let mut current_band: Option<usize> = None;

    for line in text.lines() {
        let s = line.trim();
        if let Some(rest) = s.strip_prefix("Band ") {
            if let Ok(idx) = rest.trim().parse::<usize>() {
                current_band = if (1..=NUM_EQ_BANDS).contains(&idx) {
                    Some(idx - 1)
                } else {
                    None
                };
            } else {
                current_band = None;
            }
            continue;
        }
        if let Some((val_str, label)) = s.split_once(':') {
            let val_s = val_str.trim();
            let lab = label.trim();
            if let Some(m_idx) = lab.strip_prefix("Main ").and_then(|n| n.parse::<usize>().ok()) {
                if m_idx < 6 {
                    if let Ok(v) = val_s.parse::<f32>() {
                        if v.is_finite() {
                            main[m_idx] = (v / 127.0).clamp(0.0, 1.0);
                        }
                    }
                }
            } else if lab == "CF" {
                if let (Some(bi), Ok(v)) = (current_band, val_s.parse::<f32>()) {
                    if v.is_finite() {
                        params.eq_freqs[bi] = v.clamp(20.0, 20_000.0);
                    }
                }
            } else if lab == "Boost/Cut" {
                if let (Some(bi), Ok(v)) = (current_band, val_s.parse::<f32>()) {
                    if v.is_finite() {
                        params.eq_gains_db[bi] = v.clamp(-12.0, 12.0);
                    }
                }
            } else if lab == "On/Off Flag" {
                params.eq_enabled = val_s != "0";
            }
        }
    }

    // Verified Main 0..5 mapping from installed FxSound v1.2.16.0:
    params.clarity = main[0];
    params.ambience = main[1];
    // main[2] is legacy/unused
    params.surround = main[3];
    params.dynamic_boost = main[4];
    params.bass_boost = main[5];

    if params.eq_freqs.iter().any(|&f| !f.is_finite() || f <= 0.0) {
        params.eq_freqs = DEFAULT_EQ_FREQS;
    }

    let id = slugify_id(&name);
    Ok(Preset {
        id,
        name,
        subtitle: "Imported .fac preset".into(),
        params,
    })
}

/// Parses an AutoEq / Equalizer APO `.txt` filter file into a 10-band HadUp `Preset`.
/// Supports `Preamp: X dB` and `Filter N: ON <PK|LSC|LS|HSC|HS|HP|HPQ|LP> Fc X Hz Gain Y dB Q Z`.
pub fn parse_autoeq_txt(text: &str, name: &str) -> Result<Preset, String> {
    if text.len() > 256_000 {
        return Err("AutoEq file too large".into());
    }
    let mut preamp_db = 0.0_f32;
    let mut has_explicit_preamp = false;
    let mut parsed: Vec<(FilterKind, f32, f32, f32)> = Vec::new(); // (kind, fc, gain, q)

    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.len() >= 7 && line[..7].eq_ignore_ascii_case("preamp:") {
            let rest = &line[7..];
            let num_s = rest.trim().split_whitespace().next().unwrap_or("");
            if let Ok(v) = num_s.parse::<f32>() {
                if v.is_finite() {
                    preamp_db = v.clamp(-18.0, 12.0);
                    has_explicit_preamp = true;
                }
            }
            continue;
        }
        if !line.starts_with("Filter") {
            continue;
        }
        let Some((_, body)) = line.split_once(':') else {
            continue;
        };
        let tokens: Vec<&str> = body.split_whitespace().collect();
        if tokens.len() < 2 {
            continue;
        }
        if tokens[0].eq_ignore_ascii_case("OFF") {
            continue;
        }
        if !tokens[0].eq_ignore_ascii_case("ON") {
            continue;
        }
        let kind = match tokens[1].to_ascii_uppercase().as_str() {
            "PK" | "PEQ" | "NO" => FilterKind::Peak,
            "LS" | "LSC" | "LSH" => FilterKind::LowShelf,
            "HS" | "HSC" | "HSH" => FilterKind::HighShelf,
            "HP" | "HPQ" | "HPC" => FilterKind::HighPass,
            "LP" | "LPQ" | "LPC" => FilterKind::LowPass,
            _ => continue,
        };
        let mut fc: Option<f32> = None;
        let mut gain = 0.0_f32;
        let mut q = 1.0_f32;

        let mut i = 2;
        while i + 1 < tokens.len() {
            match tokens[i].to_ascii_lowercase().as_str() {
                "fc" => {
                    if let Ok(v) = tokens[i + 1].parse::<f32>() {
                        if v.is_finite() {
                            fc = Some(v.clamp(20.0, 20_000.0));
                        }
                    }
                    i += 2;
                }
                "gain" => {
                    if let Ok(v) = tokens[i + 1].parse::<f32>() {
                        if v.is_finite() {
                            gain = v.clamp(-12.0, 12.0);
                        }
                    }
                    i += 2;
                }
                "q" => {
                    if let Ok(v) = tokens[i + 1].parse::<f32>() {
                        if v.is_finite() {
                            q = v.clamp(0.25, 8.0);
                        }
                    }
                    i += 2;
                }
                _ => {
                    i += 1;
                }
            }
        }
        if let Some(freq) = fc {
            parsed.push((kind, freq, gain, q));
        }
    }

    if parsed.is_empty() {
        return Err("No active Equalizer APO filters found".into());
    }

    // If more than 10 filters, keep the 10 most impactful (preferring non-Peak & largest |gain|)
    if parsed.len() > NUM_EQ_BANDS {
        parsed.sort_by(|a, b| {
            let sa = a.2.abs() + if a.0 != FilterKind::Peak { 3.0 } else { 0.0 };
            let sb = b.2.abs() + if b.0 != FilterKind::Peak { 3.0 } else { 0.0 };
            sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
        });
        parsed.truncate(NUM_EQ_BANDS);
    }
    parsed.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

    // EqualizerAPO/AutoEq best practice: if no explicit Preamp was provided, auto-attenuate
    // by the largest positive boost so EQ curves never slam into the limiter.
    if !has_explicit_preamp {
        let max_boost = parsed
            .iter()
            .filter(|(k, _, _, _)| matches!(k, FilterKind::Peak | FilterKind::LowShelf | FilterKind::HighShelf))
            .map(|(_, _, g, _)| *g)
            .fold(0.0_f32, f32::max);
        if max_boost > 0.0 {
            preamp_db = (-max_boost).clamp(-12.0, 0.0);
        }
    }

    let mut params = HadUpParams::default();
    params.eq_enabled = true;
    params.master_gain_db = preamp_db;
    params.eq_freqs = DEFAULT_EQ_FREQS;
    params.eq_gains_db = [0.0; NUM_EQ_BANDS];
    params.eq_kinds = [FilterKind::Peak; NUM_EQ_BANDS];

    let mut q_sum = 0.0_f32;
    for (idx, (kind, freq, gain, q)) in parsed.iter().enumerate() {
        params.eq_kinds[idx] = *kind;
        params.eq_freqs[idx] = *freq;
        params.eq_gains_db[idx] = *gain;
        params.eq_qs[idx] = q.clamp(0.4, 3.5);
        q_sum += *q;
    }
    params.filter_q = (q_sum / parsed.len() as f32).clamp(0.4, 3.5);

    let clean_name = name.trim();
    let display: String = if clean_name.is_empty() {
        "AutoEq Import".to_string()
    } else {
        clean_name.chars().take(64).collect()
    };
    let id = slugify_id(&display);
    Ok(Preset {
        id,
        name: display,
        subtitle: format!("Imported AutoEq ({} bands)", parsed.len()),
        params,
    })
}
