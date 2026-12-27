use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};
use sonic_dsp::{parse_autoeq_txt, parse_fac, FilterKind, HadUpParams, Preset, DEFAULT_EQ_FREQS, NUM_EQ_BANDS};
use sonic_engine::EngineMode;

pub const WATCHED_GAMES: &[&str] = &["RustClient.exe", "BloodStrike.exe", "ROB RUN.exe"];

fn default_eq_kinds() -> [String; NUM_EQ_BANDS] {
    std::array::from_fn(|_| "Peak".to_string())
}

fn default_true() -> bool {
    true
}

fn default_theme() -> String {
    "obsidian".into()
}

fn default_device_profiles() -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("airpods pro".into(), "gaming".into());
    m.insert("realtek".into(), "normal".into());
    m.insert("jbl go".into(), "music".into());
    m
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UserPresetFile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub subtitle: String,
    pub clarity: f32,
    pub ambience: f32,
    pub surround: f32,
    pub dynamic_boost: f32,
    pub bass_boost: f32,
    pub eq_enabled: bool,
    #[serde(default = "default_eq_freqs")]
    pub eq_freqs: [f32; NUM_EQ_BANDS],
    pub eq_gains_db: [f32; NUM_EQ_BANDS],
    #[serde(default = "default_eq_kinds")]
    pub eq_kinds: [String; NUM_EQ_BANDS],
    #[serde(default = "default_q")]
    pub filter_q: f32,
    #[serde(default)]
    pub eq_qs: Option<[f32; NUM_EQ_BANDS]>,
    #[serde(default)]
    pub volume_leveling: f32,
    #[serde(default)]
    pub crossfeed: f32,
    #[serde(default)]
    pub loudness_match: bool,
    #[serde(default)]
    pub balance: f32,
    #[serde(default)]
    pub master_gain_db: f32,
}

fn default_eq_freqs() -> [f32; NUM_EQ_BANDS] {
    DEFAULT_EQ_FREQS
}

fn default_q() -> f32 {
    1.0
}

impl UserPresetFile {
    pub fn from_preset(p: &Preset) -> Self {
        Self {
            id: p.id.clone(),
            name: p.name.clone(),
            subtitle: p.subtitle.clone(),
            clarity: p.params.clarity,
            ambience: p.params.ambience,
            surround: p.params.surround,
            dynamic_boost: p.params.dynamic_boost,
            bass_boost: p.params.bass_boost,
            eq_enabled: p.params.eq_enabled,
            eq_freqs: p.params.eq_freqs,
            eq_gains_db: p.params.eq_gains_db,
            eq_kinds: std::array::from_fn(|i| p.params.eq_kinds[i].as_str().to_string()),
            filter_q: p.params.filter_q,
            eq_qs: Some(p.params.eq_qs),
            volume_leveling: p.params.volume_leveling,
            crossfeed: p.params.crossfeed,
            loudness_match: p.params.loudness_match,
            balance: p.params.balance,
            master_gain_db: p.params.master_gain_db,
        }
    }

    pub fn to_preset(&self) -> Preset {
        Preset {
            id: self.id.clone(),
            name: self.name.clone(),
            subtitle: if self.subtitle.is_empty() {
                "Custom user preset".into()
            } else {
                self.subtitle.clone()
            },
            params: HadUpParams {
                enabled: true,
                clarity: self.clarity.clamp(0.0, 1.0),
                ambience: self.ambience.clamp(0.0, 1.0),
                surround: self.surround.clamp(0.0, 1.0),
                dynamic_boost: self.dynamic_boost.clamp(0.0, 1.0),
                bass_boost: self.bass_boost.clamp(0.0, 1.0),
                eq_enabled: self.eq_enabled,
                eq_freqs: self.eq_freqs,
                eq_gains_db: self.eq_gains_db,
                eq_kinds: std::array::from_fn(|i| FilterKind::from_str_lossy(&self.eq_kinds[i])),
                filter_q: self.filter_q.clamp(0.25, 8.0),
                eq_qs: self
                    .eq_qs
                    .map(|qs| qs.map(|q| q.clamp(0.25, 8.0)))
                    .unwrap_or([self.filter_q.clamp(0.25, 8.0); NUM_EQ_BANDS]),
                volume_leveling: self.volume_leveling.clamp(0.0, 1.0),
                crossfeed: self.crossfeed.clamp(0.0, 1.0),
                loudness_match: self.loudness_match,
                balance: self.balance.clamp(-1.0, 1.0),
                master_gain_db: self.master_gain_db.clamp(-18.0, 12.0),
            },
        }
    }
}

pub fn sanitize_preset_filename(name: &str) -> String {
    let mut s = String::with_capacity(name.len());
    let mut prev_us = false;
    for ch in name.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                s.push(lc);
            }
            prev_us = false;
        } else if !prev_us && !s.is_empty() {
            s.push('_');
            prev_us = true;
        }
    }
    let out = s.trim_matches('_').to_string();
    if out.is_empty() { "preset".into() } else { out }
}

/// Unicode/emoji-safe per-device auto-profile lookup.
pub fn match_device_profile(device_name: &str, profiles: &BTreeMap<String, String>) -> Option<String> {
    let low = device_name.to_lowercase();
    // Longest key match wins (more specific profile overrides generic match)
    profiles
        .iter()
        .filter(|(k, _)| {
            let kl = k.trim().to_lowercase();
            !kl.is_empty() && low.contains(&kl)
        })
        .max_by_key(|(k, _)| k.len())
        .map(|(_, v)| v.clone())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CliCommand {
    pub preset: Option<String>,
    pub power: Option<bool>,
    pub output: Option<String>,
    pub mode: Option<String>,
    pub minimized: bool,
    #[serde(default)]
    pub show: bool,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub show_themes: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeState {
    pub running: bool,
    pub power: bool,
    pub preset: String,
    pub mode: String,
    pub output_device: String,
    pub input_device: String,
    pub sample_rate: u32,
    pub buffer_ms: u32,
    pub dsp_cpu_pct: f32,
    #[serde(default)]
    pub underruns: u64,
    #[serde(default)]
    pub drift_skips: u64,
    #[serde(default)]
    pub recoveries: u64,
    #[serde(default)]
    pub active_game: Option<String>,
    #[serde(default)]
    pub loudness_match: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppConfig {
    pub active_preset: String,
    pub mode: String,
    pub capture_device_id: Option<String>,
    pub render_device_id: Option<String>,
    pub buffer_ms: u32,
    pub enabled: bool,
    pub clarity: f32,
    pub ambience: f32,
    pub surround: f32,
    pub dynamic_boost: f32,
    pub bass_boost: f32,
    pub eq_enabled: bool,
    pub eq_gains_db: [f32; NUM_EQ_BANDS],
    #[serde(default = "default_eq_kinds")]
    pub eq_kinds: [String; NUM_EQ_BANDS],
    #[serde(default = "default_eq_freqs")]
    pub eq_freqs: [f32; NUM_EQ_BANDS],
    pub filter_q: f32,
    #[serde(default)]
    pub eq_qs: Option<[f32; NUM_EQ_BANDS]>,
    pub volume_leveling: f32,
    #[serde(default)]
    pub crossfeed: f32,
    #[serde(default)]
    pub loudness_match: bool,
    pub balance: f32,
    pub master_gain_db: f32,
    #[serde(default = "default_device_profiles")]
    pub device_profiles: BTreeMap<String, String>,
    #[serde(default = "default_true")]
    pub auto_switch_devices: bool,
    #[serde(default = "default_true")]
    pub auto_route_cable: bool,
    #[serde(default = "default_true")]
    pub auto_switch_games: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_true")]
    pub live_fx: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            active_preset: "normal".into(),
            mode: "loopback".into(),
            capture_device_id: None,
            render_device_id: None,
            buffer_ms: 30,
            enabled: true,
            clarity: 0.06,
            ambience: 0.0,
            surround: 0.0,
            dynamic_boost: 0.0,
            bass_boost: 0.06,
            eq_enabled: true,
            eq_gains_db: [0.0; 10],
            eq_kinds: default_eq_kinds(),
            eq_freqs: DEFAULT_EQ_FREQS,
            filter_q: 1.0,
            eq_qs: Some([1.0; NUM_EQ_BANDS]),
            volume_leveling: 0.0,
            crossfeed: 0.0,
            loudness_match: false,
            balance: 0.0,
            master_gain_db: 0.0,
            device_profiles: default_device_profiles(),
            auto_switch_devices: true,
            auto_route_cable: true,
            auto_switch_games: true,
            theme: default_theme(),
            live_fx: true,
        }
    }
}

impl AppConfig {
    pub fn app_dir() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("HadUp")
    }

    pub fn path() -> PathBuf {
        Self::app_dir().join("config.json")
    }

    pub fn presets_dir() -> PathBuf {
        Self::app_dir().join("presets")
    }

    pub fn command_path() -> PathBuf {
        Self::app_dir().join("command.json")
    }

    pub fn state_path() -> PathBuf {
        Self::app_dir().join("state.json")
    }

    pub fn load_from_str(s: &str) -> Self {
        serde_json::from_str(s).unwrap_or_default()
    }

    pub fn parse_command_str(s: &str) -> Option<CliCommand> {
        serde_json::from_str(s).ok()
    }

    pub fn load() -> Self {
        let p = Self::path();
        std::fs::read_to_string(p)
            .ok()
            .map(|s| Self::load_from_str(&s))
            .unwrap_or_default()
    }

    pub fn load_user_presets_from(dir: &Path) -> Vec<Preset> {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(dir) else {
            return out;
        };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for path in entries {
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext == "json" {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    if let Ok(up) = serde_json::from_str::<UserPresetFile>(&text) {
                        out.push(up.to_preset());
                    }
                }
            }
        }
        out
    }

    pub fn save_user_preset_to(dir: &Path, preset: &Preset) -> Result<PathBuf, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("create presets dir: {e}"))?;
        let slug = sanitize_preset_filename(&preset.id);
        let path = dir.join(format!("{slug}.json"));
        let data = UserPresetFile::from_preset(preset);
        let json = serde_json::to_string_pretty(&data).map_err(|e| format!("serialize: {e}"))?;
        std::fs::write(&path, json).map_err(|e| format!("write preset: {e}"))?;
        Ok(path)
    }

    pub fn rename_user_preset_in(dir: &Path, old_id: &str, new_name: &str) -> Result<Preset, String> {
        let clean = new_name.trim();
        if clean.is_empty() {
            return Err("Name cannot be empty".into());
        }
        let old_path = dir.join(format!("{}.json", sanitize_preset_filename(old_id)));
        let text = std::fs::read_to_string(&old_path).map_err(|e| format!("read preset: {e}"))?;
        let mut up: UserPresetFile = serde_json::from_str(&text).map_err(|e| format!("parse preset: {e}"))?;
        let new_id = sanitize_preset_filename(clean);
        up.id = new_id.clone();
        up.name = clean.to_string();
        let new_path = dir.join(format!("{new_id}.json"));
        let json = serde_json::to_string_pretty(&up).map_err(|e| format!("serialize: {e}"))?;
        std::fs::write(&new_path, json).map_err(|e| format!("write preset: {e}"))?;
        if new_path != old_path {
            let _ = std::fs::remove_file(&old_path);
        }
        Ok(up.to_preset())
    }

    pub fn delete_user_preset_from(dir: &Path, id: &str) -> bool {
        let path = dir.join(format!("{}.json", sanitize_preset_filename(id)));
        std::fs::remove_file(path).is_ok()
    }

    pub fn import_preset_file_to(dir: &Path, src: &Path) -> Result<Preset, String> {
        let text = std::fs::read_to_string(src).map_err(|e| format!("read file: {e}"))?;
        let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("Imported");
        let preset = if ext == "fac" {
            parse_fac(&text)?
        } else if ext == "txt" {
            parse_autoeq_txt(&text, stem)?
        } else if ext == "json" {
            let up: UserPresetFile = serde_json::from_str(&text).map_err(|e| format!("invalid JSON preset: {e}"))?;
            up.to_preset()
        } else {
            return Err(format!("Unsupported preset format '.{ext}' (expected .fac, .txt, or .json)"));
        };
        Self::save_user_preset_to(dir, &preset)?;
        Ok(preset)
    }

    fn write_atomic(path: &Path, contents: &str) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let pid = std::process::id();
        let tmp = path.with_extension(format!("json.{pid}.tmp"));
        if std::fs::write(&tmp, contents).is_ok() {
            if std::fs::rename(&tmp, path).is_err() {
                let _ = std::fs::remove_file(path);
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }

    pub fn save(&self) {
        let p = Self::path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            Self::write_atomic(&p, &json);
        }
    }

    pub fn write_command(cmd: &CliCommand) {
        let p = Self::command_path();
        if let Ok(json) = serde_json::to_string(cmd) {
            Self::write_atomic(&p, &json);
        }
    }

    pub fn take_command() -> Option<CliCommand> {
        let p = Self::command_path();
        // Atomic rename-to-consume avoids TOCTOU race with concurrent writers.
        let pid = std::process::id();
        let claimed = p.with_extension(format!("json.{pid}.claimed"));
        if std::fs::rename(&p, &claimed).is_err() {
            return None;
        }
        let text = std::fs::read_to_string(&claimed).ok();
        let _ = std::fs::remove_file(&claimed);
        Self::parse_command_str(&text?)
    }

    pub fn write_state(state: &RuntimeState) {
        let p = Self::state_path();
        if let Ok(json) = serde_json::to_string_pretty(state) {
            Self::write_atomic(&p, &json);
        }
    }

    pub fn to_params(&self) -> HadUpParams {
        HadUpParams {
            enabled: self.enabled,
            clarity: self.clarity,
            ambience: self.ambience,
            surround: self.surround,
            dynamic_boost: self.dynamic_boost,
            bass_boost: self.bass_boost,
            eq_enabled: self.eq_enabled,
            eq_freqs: self.eq_freqs,
            eq_gains_db: self.eq_gains_db,
            eq_kinds: std::array::from_fn(|i| FilterKind::from_str_lossy(&self.eq_kinds[i])),
            filter_q: self.filter_q,
            eq_qs: self
                .eq_qs
                .map(|qs| qs.map(|q| q.clamp(0.25, 8.0)))
                .unwrap_or([self.filter_q.clamp(0.25, 8.0); NUM_EQ_BANDS]),
            volume_leveling: self.volume_leveling,
            crossfeed: self.crossfeed,
            loudness_match: self.loudness_match,
            balance: self.balance,
            master_gain_db: self.master_gain_db,
        }
    }

    pub fn apply_params(&mut self, p: &HadUpParams) {
        self.enabled = p.enabled;
        self.clarity = p.clarity;
        self.ambience = p.ambience;
        self.surround = p.surround;
        self.dynamic_boost = p.dynamic_boost;
        self.bass_boost = p.bass_boost;
        self.eq_enabled = p.eq_enabled;
        self.eq_freqs = p.eq_freqs;
        self.eq_gains_db = p.eq_gains_db;
        self.eq_kinds = std::array::from_fn(|i| p.eq_kinds[i].as_str().to_string());
        self.filter_q = p.filter_q;
        self.eq_qs = Some(p.eq_qs);
        self.volume_leveling = p.volume_leveling;
        self.crossfeed = p.crossfeed;
        self.loudness_match = p.loudness_match;
        self.balance = p.balance;
        self.master_gain_db = p.master_gain_db;
    }

    pub fn engine_mode(&self) -> EngineMode {
        match self.mode.as_str() {
            "route" => EngineMode::EnhanceRoute,
            "audition" => EngineMode::TestTone,
            _ => EngineMode::LoopbackMonitor,
        }
    }

    pub fn set_engine_mode(&mut self, mode: EngineMode) {
        self.mode = match mode {
            EngineMode::LoopbackMonitor => "loopback".into(),
            EngineMode::EnhanceRoute => "route".into(),
            EngineMode::TestTone => "audition".into(),
        };
    }
}

/// Parses `--preset=gaming`, `--power=1`, `--output=AirPods Pro`, `--mode=route`, `--minimized`.
pub fn parse_cli() -> (CliCommand, bool) {
    let mut cmd = CliCommand::default();
    let mut has_flags = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let (k, v_opt) = match arg.split_once('=') {
            Some((k, v)) => (k, Some(v.trim_matches('"').to_string())),
            None => (arg.as_str(), None),
        };
        match k {
            "--preset" => {
                has_flags = true;
                cmd.preset = v_opt.or_else(|| args.next());
            }
            "--power" => {
                has_flags = true;
                let v = v_opt.or_else(|| args.next()).unwrap_or_default().to_lowercase();
                cmd.power = Some(matches!(v.as_str(), "1" | "on" | "true"));
            }
            "--output" => {
                has_flags = true;
                cmd.output = v_opt.or_else(|| args.next());
            }
            "--mode" => {
                has_flags = true;
                cmd.mode = v_opt.or_else(|| args.next());
            }
            "--minimized" | "--run_minimized" => {
                has_flags = true;
                cmd.minimized = true;
            }
            "--theme" => {
                has_flags = true;
                cmd.theme = v_opt.or_else(|| args.next());
            }
            "--show-themes" => {
                has_flags = true;
                cmd.show_themes = true;
            }
            _ => {}
        }
    }
    (cmd, has_flags)
}
