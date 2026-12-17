//! The customizable ASCII art backdrop behind every page.

use super::*;
use crate::marketplace::{AsciiAnimate, AsciiArtMode, AsciiOrigin, AsciiPattern, AsciiThemeConfig};

/// Default character ramp (density 0..max).
pub(super) const DEFAULT_ASCII_RAMP: &str = " .:-=+*x#%@";

/// Fallback cell width ratio when the text system cannot report a glyph advance.
pub(super) const ASCII_CELL_RATIO: f32 = 0.6;

/// Default ink opacity at the corner the field starts from.
pub(super) const ASCII_ALPHA: f32 = 0.09;

/// Alpha multiplier on the OLED theme, where the field would otherwise vanish.
pub(super) const ASCII_OLED_GAIN: f32 = 2.2;

/// The field slides back in from the right whenever the theme changes.
pub(super) const ASCII_SWEEP_MS: u64 = 520;

/// How far a row starts to the right of its resting place, in px.
pub(super) const ASCII_SWEEP_OFFSET: f32 = 220.0;

/// Share of the sweep spent waiting for the wave to reach the last row, so
/// rows arrive top-down instead of all at once.
pub(super) const ASCII_SWEEP_STAGGER: f32 = 0.55;

/// Number of alpha bands per row; each is its own text run.
pub(super) const ASCII_BANDS: usize = 6;

/// Fallback custom art shown when `pattern == Custom` and no art has been supplied yet.
pub(super) const DEFAULT_CUSTOM_ART: &str = "\
   .---.\n\
  /  |  \\\n\
 |   |   |\n\
 |  (_)  |\n\
 |       |\n\
 |       |\n\
  \\     /\n\
   '---'";

/// Anchor point `(ox, oy)` in normalized `[0, 1]` viewport coordinates.
fn origin_point(origin: AsciiOrigin) -> (f32, f32) {
    match origin {
        AsciiOrigin::TopRight => (1.0, 0.0),
        AsciiOrigin::TopLeft => (0.0, 0.0),
        AsciiOrigin::BottomRight => (1.0, 1.0),
        AsciiOrigin::BottomLeft => (0.0, 1.0),
        AsciiOrigin::Center | AsciiOrigin::Full => (0.5, 0.5),
    }
}

/// Smooth falloff from the configured origin (`u` left->right, `v` top->bottom; returns `0..=1`).
pub(super) fn ascii_falloff_for(u: f32, v: f32, origin: AsciiOrigin, reach: f32) -> f32 {
    if origin == AsciiOrigin::Full {
        return 1.0;
    }
    let (ox, oy) = origin_point(origin);
    let dx = u - ox;
    let dy = v - oy;
    let scale = if origin == AsciiOrigin::Center { 1.45 } else { 1.0 };
    let distance = ((dx * dx + dy * dy * 0.8).sqrt()) * scale;
    let reach = reach.clamp(0.2, 2.0);
    let s = (1.0 - distance / reach).clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

/// Ink opacity for one cell region.
pub(super) fn ascii_cell_alpha_for(u: f32, v: f32, config: &AsciiThemeConfig) -> f32 {
    let base = config.opacity.unwrap_or(ASCII_ALPHA).clamp(0.0, 1.0);
    base * ascii_falloff_for(u, v, config.origin, config.reach).sqrt()
}

/// Deterministic lattice hash -> 0..1.
pub(super) fn ascii_hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Smooth value noise, 0..1.
pub(super) fn ascii_value_noise(x: f32, y: f32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (x - xi, y - yi);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (xi, yi) = (xi as i32, yi as i32);
    let top = ascii_hash(xi, yi) + (ascii_hash(xi + 1, yi) - ascii_hash(xi, yi)) * sx;
    let bottom = ascii_hash(xi, yi + 1) + (ascii_hash(xi + 1, yi + 1) - ascii_hash(xi, yi + 1)) * sx;
    top + (bottom - top) * sy
}

/// Three-octave fractal noise, 0..1.
pub(super) fn ascii_fbm(x: f32, y: f32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for octave in 0..3 {
        let o = octave as f32 * 17.0;
        sum += amp * ascii_value_noise(x * freq + o, y * freq - o);
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

/// Interleaved gradient noise, 0..1.
pub(super) fn ascii_dither(x: usize, y: usize) -> f32 {
    (52.982_92 * ((0.067_110_56 * x as f32 + 0.005_837_15 * y as f32).fract())).fract()
}

/// Per-launch default seed so clouds vary across runs but stay steady on resize.
pub(super) fn ascii_launch_seed() -> (f32, f32) {
    static SEED: std::sync::OnceLock<(f32, f32)> = std::sync::OnceLock::new();
    *SEED.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u32);
        let hash = |salt: i32| ascii_hash(nanos as i32, salt) * 1000.0;
        (hash(1), hash(2))
    })
}

fn resolved_seed(config: &AsciiThemeConfig) -> (f32, f32) {
    match config.seed {
        Some(seed) => (
            ascii_hash(seed as i32, 11) * 1000.0,
            ascii_hash(seed as i32, 29) * 1000.0,
        ),
        None => ascii_launch_seed(),
    }
}

fn resolved_ramp(config: &AsciiThemeConfig) -> Vec<char> {
    let raw = config
        .chars
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_ASCII_RAMP);
    let chars: Vec<char> = raw.chars().filter(|&c| c != '\n' && c != '\r').collect();
    if chars.len() >= 2 {
        chars
    } else if chars.len() == 1 {
        vec![' ', chars[0]]
    } else {
        DEFAULT_ASCII_RAMP.chars().collect()
    }
}

/// Evaluates the normalized intensity `0.0..=1.0` for one procedural pattern cell.
fn sample_pattern(
    x: usize,
    y: usize,
    u: f32,
    v: f32,
    config: &AsciiThemeConfig,
    seed_x: f32,
    seed_y: f32,
) -> f32 {
    let falloff = ascii_falloff_for(u, v, config.origin, config.reach);
    if falloff <= 0.001 {
        return 0.0;
    }
    let s = config.scale.clamp(0.3, 3.0);
    let xf = x as f32;
    let yf = y as f32;
    let raw = match config.pattern {
        AsciiPattern::Clouds => {
            let cloud = ascii_fbm(xf * 0.07 * s + seed_x, yf * 0.14 * s + seed_y);
            (falloff * (0.3 + 1.2 * cloud)).clamp(0.0, 1.0).powf(1.25)
        }
        AsciiPattern::Matrix => {
            let col_seed = (seed_x * 13.0) as i32;
            let col = (xf / (2.0 / s).max(1.0)).floor() as i32;
            let active = ascii_hash(col, col_seed + 3);
            if active < 0.36 {
                return 0.0;
            }
            let period = 10.0 + ascii_hash(col, col_seed + 7) * 18.0;
            let phase = ascii_hash(col, col_seed + 19) * period;
            let trail = ((yf * s + phase).rem_euclid(period)) / period;
            // Bright head at bottom of streak, trailing off upward.
            let streak = trail.powf(2.2);
            let jitter = 0.72 + 0.28 * ascii_hash(x as i32, y as i32 + col_seed);
            (falloff * streak * jitter).clamp(0.0, 1.0)
        }
        AsciiPattern::Waves => {
            let w1 = (xf * 0.16 * s + yf * 0.24 * s + seed_x * 0.1).sin();
            let w2 = (xf * 0.07 * s - yf * 0.36 * s + seed_y * 0.1).sin();
            let w3 = ((xf * 0.11 - yf * 0.09) * s + (seed_x + seed_y) * 0.05).cos();
            let wave = ((w1 * 0.45 + w2 * 0.35 + w3 * 0.20) * 0.5 + 0.5).clamp(0.0, 1.0);
            (falloff * wave.powf(1.35)).clamp(0.0, 1.0)
        }
        AsciiPattern::Grid => {
            let step_x = (6.0 / s).round().max(2.0) as usize;
            let step_y = (3.0 / s).round().max(2.0) as usize;
            let on_x = x % step_x == 0;
            let on_y = y % step_y == 0;
            let base = if on_x && on_y {
                1.0
            } else if on_x || on_y {
                0.35
            } else {
                0.0
            };
            let mod_noise = 0.55 + 0.45 * ascii_fbm(xf * 0.05 + seed_x, yf * 0.10 + seed_y);
            (falloff * base * mod_noise).clamp(0.0, 1.0)
        }
        AsciiPattern::Rings => {
            let (ox, oy) = origin_point(config.origin);
            let dx = u - ox;
            let dy = (v - oy) * 0.85;
            let dist = (dx * dx + dy * dy).sqrt();
            let ring = (dist * 28.0 * s + seed_x * 0.03).sin() * 0.5 + 0.5;
            let crisp = ring.powf(2.4);
            (falloff * crisp).clamp(0.0, 1.0)
        }
        AsciiPattern::Topo => {
            let elev = ascii_fbm(xf * 0.055 * s + seed_x, yf * 0.11 * s + seed_y);
            let bands = (elev * 6.0 * s).fract();
            let ridge = 1.0 - (bands - 0.5).abs() * 2.0;
            let contour = if ridge > 0.72 {
                ((ridge - 0.72) / 0.28).powf(0.8)
            } else {
                0.0
            };
            (falloff * contour).clamp(0.0, 1.0)
        }
        AsciiPattern::Stars => {
            let salt = (seed_x * 7.0) as i32;
            let h = ascii_hash(x as i32 + salt, y as i32 - salt);
            let threshold = (0.945 - (s - 1.0) * 0.025).clamp(0.84, 0.975);
            if h < threshold {
                0.0
            } else {
                let sparkle = (h - threshold) / (1.0 - threshold);
                (falloff * (0.35 + 0.65 * sparkle)).clamp(0.0, 1.0)
            }
        }
        AsciiPattern::Custom => 0.0,
    };
    raw
}

pub(crate) struct AsciiBand {
    pub text: SharedString,
    pub base_alpha: f32,
    pub start_col: usize,
}

pub(crate) struct AsciiRow {
    pub position: f32,
    pub bands: Vec<AsciiBand>,
}

pub(crate) struct ShapedAsciiRow {
    pub row_index: usize,
    pub position: f32,
    pub x_offset: f32,
    pub line: ShapedLine,
}

/// Builds a character grid for `AsciiPattern::Custom` from user-supplied multi-line ASCII art.
fn custom_art_rows(cols: usize, rows: usize, config: &AsciiThemeConfig) -> Vec<Vec<char>> {
    let raw_art = config
        .custom_art
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(DEFAULT_CUSTOM_ART);
    let art_lines: Vec<Vec<char>> = raw_art.lines().map(|l| l.chars().collect()).collect();
    if art_lines.is_empty() {
        return vec![vec![' '; cols]; rows];
    }
    let art_h = art_lines.len();
    let art_w = art_lines.iter().map(|l| l.len()).max().unwrap_or(1).max(1);

    let mut grid = vec![vec![' '; cols]; rows];
    match config.custom_art_mode {
        AsciiArtMode::Tile => {
            let pad_x = 4usize;
            let pad_y = 2usize;
            let stride_x = art_w + pad_x;
            let stride_y = art_h + pad_y;
            for y in 0..rows {
                let ay = y % stride_y;
                if ay >= art_h {
                    continue;
                }
                let src = &art_lines[ay];
                for x in 0..cols {
                    let ax = x % stride_x;
                    if ax < src.len() {
                        grid[y][x] = src[ax];
                    }
                }
            }
        }
        AsciiArtMode::Single => {
            let margin_x = 3usize.min(cols / 6);
            let margin_y = 2usize.min(rows / 6);
            let start_x = match config.origin {
                AsciiOrigin::TopLeft | AsciiOrigin::BottomLeft => margin_x,
                AsciiOrigin::TopRight | AsciiOrigin::BottomRight => {
                    cols.saturating_sub(art_w + margin_x)
                }
                AsciiOrigin::Center | AsciiOrigin::Full => cols.saturating_sub(art_w) / 2,
            };
            let start_y = match config.origin {
                AsciiOrigin::TopLeft | AsciiOrigin::TopRight => margin_y,
                AsciiOrigin::BottomLeft | AsciiOrigin::BottomRight => {
                    rows.saturating_sub(art_h + margin_y)
                }
                AsciiOrigin::Center | AsciiOrigin::Full => rows.saturating_sub(art_h) / 2,
            };
            for (dy, src) in art_lines.iter().enumerate() {
                let y = start_y + dy;
                if y >= rows {
                    break;
                }
                for (dx, &ch) in src.iter().enumerate() {
                    let x = start_x + dx;
                    if x >= cols {
                        break;
                    }
                    grid[y][x] = ch;
                }
            }
        }
    }
    grid
}

/// Generates pre-split rows and alpha bands for the viewport grid.
/// UTF-8 safe: slices by character index, supporting Unicode ramps (`░▒▓█`, Braille, etc.).
pub(super) fn ascii_background_rows(
    cols: usize,
    rows: usize,
    config: &AsciiThemeConfig,
) -> std::sync::Arc<Vec<AsciiRow>> {
    std::sync::Arc::new(ascii_rows_at(cols, rows, config, 0))
}

pub(crate) fn ascii_rows_at(cols: usize, rows: usize, config: &AsciiThemeConfig, tick: u32) -> Vec<AsciiRow> {
    if !config.enabled || cols == 0 || rows == 0 {
        return Vec::new();
    }

    let ramp = resolved_ramp(config);
    let last = (ramp.len() - 1) as f32;
    let (mut seed_x, seed_y) = resolved_seed(config);
    let mut y_shift = 0;
    match config.pattern {
        AsciiPattern::Clouds => seed_x += 0.025 * tick as f32,
        AsciiPattern::Rings => seed_x -= 0.35 * tick as f32 / 0.03,
        AsciiPattern::Matrix => y_shift = (4 - (tick / 2) % 4) % 4,
        _ => {}
    }
    let twinkle = tick > 0 && config.pattern == AsciiPattern::Stars;
    let custom_grid = (config.pattern == AsciiPattern::Custom)
        .then(|| custom_art_rows(cols, rows, config));
    let use_dither = matches!(
        config.pattern,
        AsciiPattern::Clouds | AsciiPattern::Waves | AsciiPattern::Rings
    );

    let mut out = Vec::with_capacity(rows);
    for y in 0..rows {
        let position = (y as f32 + 0.5) / rows as f32;
        let line_chars: Vec<char> = if let Some(ref grid) = custom_grid {
            grid[y].clone()
        } else {
            let mut chars = Vec::with_capacity(cols);
            for x in 0..cols {
                let u = (x as f32 + 0.5) / cols as f32;
                let t = sample_pattern(x, y + y_shift as usize, u, position, config, seed_x, seed_y);
                let val = if use_dither {
                    t * last + (ascii_dither(x, y) - 0.5) * 0.9
                } else {
                    t * last
                };
                let mut index = val.round().clamp(0.0, last) as usize;
                if twinkle && index > 0 && ascii_hash(x as i32 * 7 + y as i32 * 131, tick as i32 * 977 + 41) < 0.25 {
                    index = (index + 2).max(6).min(last as usize);
                }
                chars.push(ramp[index]);
            }
            chars
        };

        if line_chars.iter().all(|&c| c == ' ') {
            out.push(AsciiRow { position, bands: Vec::new() });
            continue;
        }

        let mut bands = Vec::with_capacity(ASCII_BANDS);
        let len = line_chars.len();
        for band in 0..ASCII_BANDS {
            let start = band * len / ASCII_BANDS;
            let end = (band + 1) * len / ASCII_BANDS;
            if start == end {
                continue;
            }
            let u = ((start + end) as f32 * 0.5) / len as f32;
            let base_alpha = if config.pattern == AsciiPattern::Custom
                && config.custom_art_mode == AsciiArtMode::Single
            {
                config.opacity.unwrap_or(ASCII_ALPHA).clamp(0.0, 1.0)
            } else {
                ascii_cell_alpha_for(u, position, config)
            };
            let slice_text: String = line_chars[start..end].iter().collect();
            if base_alpha <= 0.001 || slice_text.chars().all(|c| c == ' ') {
                continue;
            }
            bands.push(AsciiBand {
                text: SharedString::from(slice_text),
                base_alpha,
                start_col: start,
            });
        }
        out.push(AsciiRow { position, bands });
    }
    out
}

/// Compact string lines for the Theme Studio live preview mockup.
pub(super) fn ascii_preview_lines(config: &AsciiThemeConfig, cols: usize, rows: usize) -> Vec<String> {
    if !config.enabled || cols == 0 || rows == 0 {
        return Vec::new();
    }
    if config.pattern == AsciiPattern::Custom {
        return custom_art_rows(cols, rows, config)
            .into_iter()
            .map(|row| row.into_iter().collect())
            .collect();
    }
    let ramp = resolved_ramp(config);
    let last = (ramp.len() - 1) as f32;
    let (seed_x, seed_y) = resolved_seed(config);
    let mut lines = Vec::with_capacity(rows);
    for y in 0..rows {
        let v = (y as f32 + 0.5) / rows as f32;
        let mut line = String::with_capacity(cols);
        for x in 0..cols {
            let u = (x as f32 + 0.5) / cols as f32;
            let t = sample_pattern(x, y, u, v, config, seed_x, seed_y);
            let idx = (t * last).round().clamp(0.0, last) as usize;
            line.push(ramp[idx]);
        }
        lines.push(line);
    }
    lines
}

pub(crate) struct AsciiGrid {
    pub font_family: SharedString,
    pub font_size: Pixels,
    pub line_height: f32,
    pub cell_width: f32,
    pub cols: usize,
    pub rows: usize,
}

pub(crate) fn ascii_grid(config: &AsciiThemeConfig, area: Size<Pixels>, window: &Window, cx: &App) -> AsciiGrid {
    let font_size = config
        .font_size
        .map(px)
        .unwrap_or(cx.theme().mono_font_size);
    let line_height = font_size.as_f32().max(8.0);
    let font_family = cx.theme().mono_font_family.clone();
    let font_id = window.text_system().resolve_font(&gpui::font(font_family.clone()));
    let cell_width = window
        .text_system()
        .advance(font_id, font_size, 'M')
        .map(|a| a.width.as_f32())
        .ok()
        .filter(|w| w.is_finite() && *w > 1.0)
        .unwrap_or_else(|| line_height * ASCII_CELL_RATIO);
    AsciiGrid {
        cols: ((area.width.as_f32() / cell_width).floor() as usize).max(1),
        rows: ((area.height.as_f32() / line_height).ceil() as usize).max(1),
        font_family,
        font_size,
        line_height,
        cell_width,
    }
}

pub(crate) fn shape_ascii_rows(
    rows: &[AsciiRow],
    grid: &AsciiGrid,
    color: Hsla,
    gain: f32,
    window: &Window,
) -> Vec<ShapedAsciiRow> {
    let font = gpui::font(grid.font_family.clone());
    let mut shaped = Vec::new();
    for (row_index, row) in rows.iter().enumerate() {
        if row.bands.is_empty() {
            continue;
        }
        let first_col = row.bands[0].start_col;
        let mut text = String::new();
        let mut runs = Vec::with_capacity(row.bands.len() * 2);
        let mut col_cursor = first_col;
        for band in &row.bands {
            if band.start_col > col_cursor {
                let gap = band.start_col - col_cursor;
                for _ in 0..gap {
                    text.push(' ');
                }
                runs.push(TextRun {
                    len: gap,
                    font: font.clone(),
                    color: Hsla { a: 0.0, ..color },
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
                col_cursor = band.start_col;
            }
            let slice = band.text.as_ref();
            text.push_str(slice);
            runs.push(TextRun {
                len: slice.len(),
                font: font.clone(),
                color: Hsla {
                    a: (band.base_alpha * gain).min(1.0),
                    ..color
                },
                background_color: None,
                underline: None,
                strikethrough: None,
            });
            col_cursor += slice.chars().count();
        }
        let line = window
            .text_system()
            .shape_line(SharedString::from(text), grid.font_size, &runs, None);
        shaped.push(ShapedAsciiRow {
            row_index,
            position: row.position,
            x_offset: first_col as f32 * grid.cell_width,
            line,
        });
    }
    shaped
}

pub(crate) fn paint_ascii_rows(
    shaped: std::sync::Arc<Vec<ShapedAsciiRow>>,
    line_height: f32,
    delta: Option<f32>,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let lh = px(line_height);
            for row in shaped.iter() {
                let sweep_dx = match delta {
                    Some(d) => {
                        let local = ((d - row.position * ASCII_SWEEP_STAGGER)
                            / (1.0 - ASCII_SWEEP_STAGGER))
                            .clamp(0.0, 1.0);
                        let eased = 1.0 - (1.0 - local).powi(3);
                        (1.0 - eased) * ASCII_SWEEP_OFFSET
                    }
                    None => 0.0,
                };
                let origin = point(
                    bounds.origin.x + px(row.x_offset + sweep_dx),
                    bounds.origin.y + px(row.row_index as f32 * line_height),
                );
                let _ = row
                    .line
                    .paint(origin, lh, TextAlign::Left, None, window, cx);
            }
        },
    )
    .size_full()
}

impl AppView {
    /// Customizable ASCII art backdrop behind the shell. Rows and bands are cached
    /// by `(cols, rows, config_fingerprint)` so theme edits regenerate cleanly.
    pub(super) fn render_ascii_background(&mut self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let style = crate::theme::active_style();
        let config = &style.ascii;
        if !config.enabled {
            return div().into_any_element();
        }

        let grid = ascii_grid(config, window.viewport_size(), window, cx);
        let (cols, grid_rows) = (grid.cols, grid.rows);
        let fingerprint = config.grid_fingerprint();
        if self.ascii_dims != (cols, grid_rows) || self.ascii_fingerprint != fingerprint {
            self.ascii_rows = ascii_background_rows(cols, grid_rows, config);
            self.ascii_dims = (cols, grid_rows);
            self.ascii_fingerprint = fingerprint;
        }
        let color = config.color.unwrap_or(cx.theme().primary);
        // Apply OLED gain only when the theme hasn't explicitly overridden opacity.
        let gain = if config.opacity.is_none() && cx.theme().background.l < 0.03 {
            ASCII_OLED_GAIN
        } else {
            1.0
        };

        // Re-shape lines only when grid content, font, size, or colour changes.
        let shape_key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            cols.hash(&mut hasher);
            grid_rows.hash(&mut hasher);
            fingerprint.hash(&mut hasher);
            grid.font_family.hash(&mut hasher);
            grid.font_size.as_f32().to_bits().hash(&mut hasher);
            grid.cell_width.to_bits().hash(&mut hasher);
            color.h.to_bits().hash(&mut hasher);
            color.s.to_bits().hash(&mut hasher);
            color.l.to_bits().hash(&mut hasher);
            color.a.to_bits().hash(&mut hasher);
            gain.to_bits().hash(&mut hasher);
            hasher.finish()
        };
        if self.ascii_shape_key != shape_key {
            self.ascii_shaped = std::sync::Arc::new(shape_ascii_rows(&self.ascii_rows, &grid, color, gain, window));
            self.ascii_shape_key = shape_key;
        }

        let shaped = std::sync::Arc::clone(&self.ascii_shaped);
        let line_height = grid.line_height;
        let animate = config.animate == AsciiAnimate::Sweep && !cx.reduce_motion();
        let paint_rows = move |delta: Option<f32>| paint_ascii_rows(std::sync::Arc::clone(&shaped), line_height, delta);

        let container = div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w_full()
            .h_full()
            .overflow_hidden();

        if !animate {
            return container.child(paint_rows(None)).into_any_element();
        }

        container
            .with_animation(
                format!("ascii-field-{}", self.theme_seq),
                Animation::new(Duration::from_millis(ASCII_SWEEP_MS)),
                move |field, delta| field.child(paint_rows(Some(delta))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{ascii_background_rows, ascii_rows_at, AsciiRow};
    use crate::marketplace::{AsciiPattern, AsciiThemeConfig};

    fn text(rows: &[AsciiRow]) -> Vec<String> {
        rows.iter()
            .map(|r| r.bands.iter().map(|b| format!("{}:{}", b.start_col, b.text)).collect())
            .collect()
    }

    #[test]
    fn weather_ticks_move_the_field_and_tick_zero_is_the_backdrop() {
        for pattern in [AsciiPattern::Clouds, AsciiPattern::Matrix, AsciiPattern::Rings, AsciiPattern::Stars] {
            let config = AsciiThemeConfig { pattern, seed: Some(7), scale: 3.0, reach: 2.0, ..Default::default() };
            let rest = text(&ascii_rows_at(53, 6, &config, 0));
            assert_eq!(rest, text(&ascii_background_rows(53, 6, &config)));
            assert!((1..16).any(|tick| text(&ascii_rows_at(53, 6, &config, tick)) != rest), "{pattern:?} never moves");
        }
    }
}
