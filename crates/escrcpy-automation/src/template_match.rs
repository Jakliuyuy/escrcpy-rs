use std::cmp::Ordering;

use base64::Engine as _;
use image::{DynamicImage, GrayImage};
use serde::{Deserialize, Serialize};

use crate::{AutomationError, Result};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct TemplateMatchResult {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub score: f32,
}

struct IntegralGray {
    stride: usize,
    sat: Vec<u64>,
    sat_sq: Vec<u64>,
}

impl IntegralGray {
    fn from_luma(img: &GrayImage) -> Self {
        let w = img.width() as usize;
        let h = img.height() as usize;
        let stride = w + 1;
        let mut sat = vec![0u64; stride * (h + 1)];
        let mut sat_sq = vec![0u64; stride * (h + 1)];
        let raw = img.as_raw();

        for y in 0..h {
            let row = &raw[y * w..(y + 1) * w];
            let mut row_sum = 0u64;
            let mut row_sq = 0u64;
            let prev_base = y * stride;
            let cur_base = (y + 1) * stride;
            for x in 0..w {
                let p = row[x] as u64;
                row_sum += p;
                row_sq += p * p;
                sat[cur_base + x + 1] = sat[prev_base + x + 1] + row_sum;
                sat_sq[cur_base + x + 1] = sat_sq[prev_base + x + 1] + row_sq;
            }
        }

        Self {
            stride,
            sat,
            sat_sq,
        }
    }

    #[inline]
    fn rect_sum_and_sq(&self, x: usize, y: usize, w: usize, h: usize) -> (u64, u64) {
        let x2 = x + w;
        let y2 = y + h;
        let r1 = y * self.stride;
        let r2 = y2 * self.stride;
        let sum = self.sat[r2 + x2] + self.sat[r1 + x] - self.sat[r1 + x2] - self.sat[r2 + x];
        let sum_sq =
            self.sat_sq[r2 + x2] + self.sat_sq[r1 + x] - self.sat_sq[r1 + x2] - self.sat_sq[r2 + x];
        (sum, sum_sq)
    }
}

struct TemplateStats {
    w: usize,
    h: usize,
    n: f64,
    var_t: f64,
    zero_mean: Vec<f32>,
}

impl TemplateStats {
    fn from_luma(tpl: &GrayImage) -> Self {
        let w = tpl.width() as usize;
        let h = tpl.height() as usize;
        let raw = tpl.as_raw();
        let n = (w * h) as f64;
        if w == 0 || h == 0 {
            return Self {
                w,
                h,
                n: 0.0,
                var_t: 0.0,
                zero_mean: Vec::new(),
            };
        }

        let sum: u64 = raw.iter().map(|&p| p as u64).sum();
        let mean = sum as f64 / n;
        let mut var_t = 0.0f64;
        let mut zero_mean = Vec::with_capacity(raw.len());
        for &p in raw {
            let d = p as f64 - mean;
            var_t += d * d;
            zero_mean.push(d as f32);
        }

        Self {
            w,
            h,
            n,
            var_t,
            zero_mean,
        }
    }
}

#[inline]
fn ncc_at(
    search_raw: &[u8],
    search_w: usize,
    integral: &IntegralGray,
    tpl: &TemplateStats,
    x: usize,
    y: usize,
) -> f32 {
    if tpl.var_t <= 1e-12 {
        return 0.0;
    }

    let (sum_p, sum_p2) = integral.rect_sum_and_sq(x, y, tpl.w, tpl.h);
    let sum_p_f = sum_p as f64;
    let var_p = (sum_p2 as f64) - (sum_p_f * sum_p_f) / tpl.n;
    if var_p <= 0.0 {
        return 0.0;
    }

    let denom = (var_p * tpl.var_t).sqrt();
    if !denom.is_finite() || denom <= 1e-6 {
        return 0.0;
    }

    let mut dot = 0.0f64;
    for row in 0..tpl.h {
        let s_off = (y + row) * search_w + x;
        let t_off = row * tpl.w;
        let s_slice = &search_raw[s_off..s_off + tpl.w];
        let t_slice = &tpl.zero_mean[t_off..t_off + tpl.w];
        let (s_chunks, s_rem) = s_slice.as_chunks::<4>();
        let (t_chunks, t_rem) = t_slice.as_chunks::<4>();
        let mut row_dot = 0.0f32;
        for (sc, tc) in s_chunks.iter().zip(t_chunks.iter()) {
            row_dot += (sc[0] as f32) * tc[0]
                + (sc[1] as f32) * tc[1]
                + (sc[2] as f32) * tc[2]
                + (sc[3] as f32) * tc[3];
        }
        for (&s, &t) in s_rem.iter().zip(t_rem.iter()) {
            row_dot += (s as f32) * t;
        }
        dot += row_dot as f64;
    }

    let score = (dot / denom).clamp(-1.0, 1.0) as f32;
    if score.is_finite() { score } else { 0.0 }
}

/// 2x box-averaged grayscale downsampling.
fn downsample_2x_luma(img: &GrayImage) -> GrayImage {
    let w = img.width() as usize;
    let h = img.height() as usize;
    let out_w = w / 2;
    let out_h = h / 2;
    let src = img.as_raw();
    let mut dst = Vec::with_capacity(out_w * out_h);

    for y in 0..out_h {
        let r0 = (2 * y) * w;
        let r1 = (2 * y + 1) * w;
        for x in 0..out_w {
            let x2 = 2 * x;
            let sum = src[r0 + x2] as u16
                + src[r0 + x2 + 1] as u16
                + src[r1 + x2] as u16
                + src[r1 + x2 + 1] as u16;
            dst.push(((sum + 2) / 4) as u8);
        }
    }

    GrayImage::from_raw(out_w as u32, out_h as u32, dst)
        .expect("downsampled buffer size matches dimensions")
}

/// Pure-Rust normalized cross-correlation (NCC) template matcher.
///
/// Converts both images to `luma8`, applies optional ROI `(x, y, width, height)` crop,
/// uses 2x pyramid coarse search (`stride = 2`) followed by fine NCC (`±4px`) refinement,
/// and returns `Ok(Some(result))` when `best.score >= threshold`.
///
/// Guards:
/// - Empty or oversized template (relative to search/ROI) returns `Ok(None)`.
/// - Zero-variance / uniform patches (`denom <= 1e-6`) yield score `0.0` (never `NaN`/`inf`).
pub fn match_template(
    search: &DynamicImage,
    template: &DynamicImage,
    roi: Option<(u32, u32, u32, u32)>,
    threshold: f32,
) -> Result<Option<TemplateMatchResult>> {
    match find_best_template_match(search, template, roi)? {
        Some(best) if best.score >= threshold => Ok(Some(best)),
        _ => Ok(None),
    }
}

/// Runs NCC template matching without filtering by a threshold, returning the highest-scoring
/// match (or `Ok(None)` if template/ROI dimensions are empty or oversized).
pub fn find_best_template_match(
    search: &DynamicImage,
    template: &DynamicImage,
    roi: Option<(u32, u32, u32, u32)>,
) -> Result<Option<TemplateMatchResult>> {
    let search_luma = search.to_luma8();
    let tpl_luma = template.to_luma8();

    let tw = tpl_luma.width();
    let th = tpl_luma.height();
    if tw == 0 || th == 0 || search_luma.width() == 0 || search_luma.height() == 0 {
        return Ok(None);
    }

    let (roi_x, roi_y, roi_img) = match roi {
        Some((rx, ry, rw, rh)) => {
            if rx >= search_luma.width() || ry >= search_luma.height() || rw == 0 || rh == 0 {
                return Ok(None);
            }
            let clamped_w = rw.min(search_luma.width() - rx);
            let clamped_h = rh.min(search_luma.height() - ry);
            let cropped =
                image::imageops::crop_imm(&search_luma, rx, ry, clamped_w, clamped_h).to_image();
            (rx, ry, cropped)
        }
        None => (0, 0, search_luma),
    };

    let sw = roi_img.width();
    let sh = roi_img.height();
    if tw > sw || th > sh {
        return Ok(None);
    }

    let tpl_stats = TemplateStats::from_luma(&tpl_luma);
    if tpl_stats.var_t <= 1e-12 {
        return Ok(Some(TemplateMatchResult {
            x: roi_x,
            y: roi_y,
            width: tw,
            height: th,
            score: 0.0,
        }));
    }

    let max_x = (sw - tw) as usize;
    let max_y = (sh - th) as usize;

    let roi_integral = IntegralGray::from_luma(&roi_img);
    let roi_raw = roi_img.as_raw();
    let sw_usize = sw as usize;

    let use_pyramid = tw >= 4 && th >= 4 && sw >= 16 && sh >= 16;

    let (best_lx, best_ly, best_score) = if use_pyramid {
        let coarse_roi = downsample_2x_luma(&roi_img);
        let coarse_tpl = downsample_2x_luma(&tpl_luma);
        let c_tpl_stats = TemplateStats::from_luma(&coarse_tpl);

        if coarse_tpl.width() >= 2
            && coarse_tpl.height() >= 2
            && coarse_roi.width() >= coarse_tpl.width()
            && coarse_roi.height() >= coarse_tpl.height()
            && c_tpl_stats.var_t > 1e-12
        {
            let c_sw = coarse_roi.width() as usize;
            let c_max_x = (coarse_roi.width() - coarse_tpl.width()) as usize;
            let c_max_y = (coarse_roi.height() - coarse_tpl.height()) as usize;
            let c_integral = IntegralGray::from_luma(&coarse_roi);
            let c_raw = coarse_roi.as_raw();

            const TOP_K: usize = 24;
            let mut top: Vec<(f32, usize, usize)> = Vec::with_capacity(TOP_K + 1);

            let mut cy = 0usize;
            loop {
                let mut cx = 0usize;
                loop {
                    let s = ncc_at(c_raw, c_sw, &c_integral, &c_tpl_stats, cx, cy);
                    if top.len() < TOP_K || s > top.last().map(|v| v.0).unwrap_or(-2.0) {
                        top.push((s, cx, cy));
                        top.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
                        if top.len() > TOP_K {
                            top.pop();
                        }
                    }
                    if cx >= c_max_x {
                        break;
                    }
                    cx = (cx + 2).min(c_max_x);
                }
                if cy >= c_max_y {
                    break;
                }
                cy = (cy + 2).min(c_max_y);
            }

            // Fine search ±4px around top coarse candidates using a compact bitset to avoid re-eval.
            let grid_w = max_x + 1;
            let grid_h = max_y + 1;
            let mut visited = vec![0u64; (grid_w * grid_h).div_ceil(64)];

            let mut best_score = f32::NEG_INFINITY;
            let mut best_x = 0usize;
            let mut best_y = 0usize;

            for &(_c_score, cx, cy) in &top {
                let fx = (cx * 2).min(max_x);
                let fy = (cy * 2).min(max_y);
                let x_start = fx.saturating_sub(4);
                let x_end = (fx + 4).min(max_x);
                let y_start = fy.saturating_sub(4);
                let y_end = (fy + 4).min(max_y);

                for y in y_start..=y_end {
                    let row_base = y * grid_w;
                    for x in x_start..=x_end {
                        let bit_idx = row_base + x;
                        let word = &mut visited[bit_idx >> 6];
                        let mask = 1u64 << (bit_idx & 63);
                        if (*word & mask) != 0 {
                            continue;
                        }
                        *word |= mask;

                        let s = ncc_at(roi_raw, sw_usize, &roi_integral, &tpl_stats, x, y);
                        if s > best_score {
                            best_score = s;
                            best_x = x;
                            best_y = y;
                        }
                    }
                }
            }

            if !best_score.is_finite() {
                (0, 0, 0.0)
            } else {
                (best_x, best_y, best_score)
            }
        } else {
            full_res_search(roi_raw, sw_usize, &roi_integral, &tpl_stats, max_x, max_y)
        }
    } else {
        full_res_search(roi_raw, sw_usize, &roi_integral, &tpl_stats, max_x, max_y)
    };

    Ok(Some(TemplateMatchResult {
        x: roi_x + best_lx as u32,
        y: roi_y + best_ly as u32,
        width: tw,
        height: th,
        score: if best_score.is_finite() {
            best_score.clamp(-1.0, 1.0)
        } else {
            0.0
        },
    }))
}

fn full_res_search(
    roi_raw: &[u8],
    sw: usize,
    integral: &IntegralGray,
    tpl: &TemplateStats,
    max_x: usize,
    max_y: usize,
) -> (usize, usize, f32) {
    let mut best_score = f32::NEG_INFINITY;
    let mut best_x = 0usize;
    let mut best_y = 0usize;

    for y in 0..=max_y {
        for x in 0..=max_x {
            let s = ncc_at(roi_raw, sw, integral, tpl, x, y);
            if s > best_score {
                best_score = s;
                best_x = x;
                best_y = y;
            }
        }
    }

    if !best_score.is_finite() {
        (0, 0, 0.0)
    } else {
        (best_x, best_y, best_score)
    }
}

/// Decodes raw image bytes (PNG/JPEG) and runs [`match_template`].
pub fn match_template_bytes(
    search_bytes: &[u8],
    template_bytes: &[u8],
    roi: Option<(u32, u32, u32, u32)>,
    threshold: f32,
) -> Result<Option<TemplateMatchResult>> {
    let search_img = image::load_from_memory(search_bytes)
        .map_err(|e| AutomationError::Image(format!("failed to decode search image: {e}")))?;
    let template_img = image::load_from_memory(template_bytes)
        .map_err(|e| AutomationError::Image(format!("failed to decode template image: {e}")))?;
    match_template(&search_img, &template_img, roi, threshold)
}

/// Decodes a base64-encoded PNG/JPEG template (optionally prefixed with `data:image/...;base64,`)
/// and matches it against raw screenshot bytes.
pub fn match_template_base64(
    search_bytes: &[u8],
    template_base64: &str,
    roi: Option<(u32, u32, u32, u32)>,
    threshold: f32,
) -> Result<Option<TemplateMatchResult>> {
    let b64_payload = template_base64
        .trim()
        .split_once("base64,")
        .map(|(_, rest)| rest)
        .unwrap_or(template_base64.trim());
    let tpl_bytes = base64::engine::general_purpose::STANDARD
        .decode(b64_payload)
        .map_err(|e| AutomationError::Image(format!("invalid template base64: {e}")))?;
    match_template_bytes(search_bytes, &tpl_bytes, roi, threshold)
}
