// NOTICE (TOK-NCCL 1.2, section 4.5): this file was changed by the Keter HaSefer project from TypesetOK 0.36.1 (commit 7f00164).
// The changes are described in engine/ENGINE_PATCHES.md. Changed on: 2026-11-29, 2026-11-30, 2026-12-01, 2026-12-03.

//! Continuous multi-column pagination engine & 5-stage deterministic balance solver.
//!
//! Computes multi-column geometry (with RTL column 0 on the right side), handles
//! mixed `ColumnSpanMode::SpanAllColumns` bands, coordinates bottom footnotes
//! via `DynamicFootnotePaginator`, aligns column bottoms using a 5-stage `Mpt`
//! solver + `SharedColumnHeightBalancer`, emits `column_rules`, and reports
//! structured `LayoutDiagnostic` warnings when residual balance delta exceeds `2.0 pt`.

use crate::co_pagination::{BalanceTargetMode, HeightBalanceConfig, SharedColumnHeightBalancer};
use crate::diagnostics::{DiagnosticSeverity, LayoutDiagnostic};
use crate::footnote_paginator::{DynamicFootnotePaginator, FootnotePaginatorConfig};
use crate::gematria::GematriaEngine;
use crate::geometry::{
    LineBox, PageLayoutBox, PhysicalRect, PlacedImageBox, PlacedOrnamentBox, TextFrameBox,
};
use crate::mpt::Mpt;
use crate::SpreadSide;
use tok_core::id::NodeId;
use tok_core::model::{ImageAttachment, OrnamentRef};
use tok_core::overrides::PageBreakMode;
use tok_core::styles::{Color, ColumnDistributionMode, ColumnSpanMode, TextAlignment};

/// Minimum permitted physical width (pt) per column before column count is automatically reduced.
pub const MIN_COLUMN_WIDTH_PT: f32 = 36.0;

/// Tolerance threshold (2.0 pt = 2000 mpt) for column bottom balance verification.
pub const COLUMN_BALANCE_TOLERANCE_MPT: Mpt = Mpt(2_000);
/// The cost of ending a column on a heading that was allowed to (see
/// `ColumnParagraphInput::may_end_column`): more than a gap within the
/// tolerance, far less than a line.
pub const HEADING_AT_COLUMN_END_MPT: Mpt = Mpt(3_000);

/// Info marker for a band where the text ends with one line more in the
/// earlier columns than in the later ones (an odd line count). Its message is
/// the band's frame id prefix (`frame_{page}_b{band}`), so later passes do
/// not spread those columns (the uneven end is reported on its own).
pub const COLUMN_CLOSING_ODD: &str = "COLUMN_CLOSING_ODD";

/// Info marker for a band of balanced columns where the text ends (the end
/// of a section, or before a heading across the columns). Its message is the
/// band's frame id prefix, like [`COLUMN_CLOSING_ODD`].
pub const COLUMN_CLOSING: &str = "COLUMN_CLOSING";

/// Warning on a page where a footnote referenced on it could not start on it
/// (it starts on a later page).
pub const FOOTNOTE_DEFERRED: &str = "FOOTNOTE_DEFERRED";

/// The footnote lines one page takes.
struct NotePlan {
    /// Lines taken from each footnote carried over (in `open` order).
    open_take: Vec<usize>,
    /// Lines taken from each footnote referenced up to this page and not
    /// begun yet; 0 for the ones that wait.
    new_take: Vec<usize>,
    /// How many footnotes are referenced up to this page and not begun yet.
    eligible: usize,
    /// Every such footnote starts here.
    starts_ok: bool,
    /// The lines, in the order they are set: the carried over first.
    lines: Vec<LineBox>,
    /// Height of `lines`, with the space between footnotes.
    height: f32,
    /// Every footnote carried over or due here is set to its end.
    complete: bool,
}

struct BodyBuild {
    frames: Vec<TextFrameBox>,
    rules: Vec<(f32, f32, f32, f32)>,
    diags: Vec<LayoutDiagnostic>,
    images: Vec<PlacedImageBox>,
    ornaments: Vec<PlacedOrnamentBox>,
    end: usize,
}

/// Pure geometric helper for continuous multi-column grids.
pub struct ColumnGeometry;

impl ColumnGeometry {
    /// Returns effective column count in `1..=6` ensuring each column is at least
    /// [`MIN_COLUMN_WIDTH_PT`] wide (whenever `total_width_pt >= MIN_COLUMN_WIDTH_PT`).
    pub fn effective_column_count(
        total_width_pt: f32,
        requested_columns: u8,
        gutter_pt: f32,
    ) -> usize {
        let mut n = requested_columns.clamp(1, 6) as usize;
        let g = gutter_pt.max(0.0);
        while n > 1 {
            let col_w = (total_width_pt - g * (n - 1) as f32) / n as f32;
            if col_w >= MIN_COLUMN_WIDTH_PT {
                break;
            }
            n -= 1;
        }
        n.max(1)
    }

    /// Computes column rectangles inside `area`.
    ///
    /// - When `is_rtl == true`, column `0` is rightmost and column `n - 1` is leftmost.
    /// - When `is_rtl == false`, column `0` is leftmost and column `n - 1` is rightmost.
    pub fn compute(
        area: PhysicalRect,
        column_count: u8,
        gutter_pt: f32,
        is_rtl: bool,
    ) -> Vec<PhysicalRect> {
        let n = Self::effective_column_count(area.width, column_count, gutter_pt);
        let gutter = if n > 1 { gutter_pt.max(0.0) } else { 0.0 };
        let col_w = ((area.width - gutter * (n - 1) as f32) / n as f32).max(1.0);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let x = if is_rtl {
                area.x + area.width - ((i + 1) as f32 * col_w) - (i as f32 * gutter)
            } else {
                area.x + (i as f32) * (col_w + gutter)
            };
            out.push(PhysicalRect::new(x, area.y, col_w, area.height));
        }
        out
    }

    /// Computes `(x1, y1, x2, y2)` vertical separator rule lines centered in each gutter
    /// between consecutive columns `[0..active_cols]` spanning `[band_top, band_bottom]`.
    pub fn gutter_rules(
        col_rects: &[PhysicalRect],
        active_cols: usize,
        band_top: f32,
        band_bottom: f32,
    ) -> Vec<(f32, f32, f32, f32)> {
        if col_rects.len() < 2 || active_cols < 2 || band_bottom <= band_top {
            return Vec::new();
        }
        let pairs = active_cols.min(col_rects.len()) - 1;
        let mut rules = Vec::with_capacity(pairs);
        for i in 0..pairs {
            let a = col_rects[i];
            let b = col_rects[i + 1];
            let (left, right) = if a.x <= b.x { (a, b) } else { (b, a) };
            let x_mid = (left.x + left.width + right.x) * 0.5;
            rules.push((x_mid, band_top, x_mid, band_bottom));
        }
        rules
    }
}

/// Shaped paragraph input supplied by `TypesettingEngine` into `ContinuousColumnPaginator`.
#[derive(Debug, Clone)]
pub struct ColumnParagraphInput {
    pub section_idx: usize,
    pub paragraph_idx: usize,
    pub paragraph_id: Option<NodeId>,
    pub flow_id: String,
    pub lines: Vec<LineBox>,
    pub space_before_pt: f32,
    pub space_after_pt: f32,
    pub keep_with_next: bool,
    pub keep_together: bool,
    /// A heading allowed at the bottom of a column (not of a page) when the
    /// columns cannot be balanced otherwise.
    pub may_end_column: bool,
    pub orphan_control: u8,
    /// The first `orphan_control` lines may never be cut off, even when the
    /// balancer relaxes widow/orphan rules (an empty window under the first word).
    pub hard_orphan: bool,
    pub widow_control: u8,
    pub break_before: PageBreakMode,
    pub force_odd_page: bool,
    pub column_span: ColumnSpanMode,
    pub is_rtl: bool,
    pub alignment: TextAlignment,
    pub image: Option<ImageAttachment>,
    pub ornament: Option<OrnamentRef>,
}

/// Flattened line item with integer `Mpt` metrics and attachment metadata.
#[derive(Debug, Clone)]
pub struct ColumnLineItem {
    pub line: LineBox,
    pub para_idx: usize,
    pub line_idx_in_para: usize,
    pub para_line_count: usize,
    pub base_height_mpt: Mpt,
    pub advance_before_mpt: Mpt,
    pub advance_after_mpt: Mpt,
    pub keep_with_next: bool,
    pub keep_together: bool,
    pub may_end_column: bool,
    pub orphan_lines: usize,
    pub hard_orphan: bool,
    pub widow_lines: usize,
    pub break_before: PageBreakMode,
    pub force_odd_page: bool,
    pub column_span: ColumnSpanMode,
    pub alignment: TextAlignment,
    pub image: Option<ImageAttachment>,
    pub ornament: Option<OrnamentRef>,
}

/// Section-level configuration passed to `ContinuousColumnPaginator`.
#[derive(Debug, Clone)]
pub struct ColumnFlowConfig {
    pub section_idx: usize,
    pub start_page_num: usize,
    pub flow_id: String,
    pub page_dimensions: PhysicalRect,
    pub column_count: u8,
    pub column_gutter_pt: f32,
    pub column_distribution: ColumnDistributionMode,
    pub draw_column_rule: bool,
    pub is_rtl: bool,
    pub footnote_flow_id: String,
    pub footnote_config: FootnotePaginatorConfig,
    /// Footnote paragraph -> (paragraph holding its reference, byte offset of
    /// the reference in that paragraph). A footnote is placed on the page
    /// where its reference is.
    pub footnote_anchors: std::collections::HashMap<NodeId, (NodeId, u32)>,
    /// Height kept for the body text on a page with footnotes, in points.
    pub footnote_min_body_pt: f32,
    /// Space between two footnote streams' bands, in points (None: the
    /// footnote config's `separator_gap_pt`).
    pub footnote_stream_gap_pt: Option<f32>,
}

impl Default for ColumnFlowConfig {
    fn default() -> Self {
        Self {
            section_idx: 0,
            start_page_num: 1,
            flow_id: "main".to_string(),
            page_dimensions: PhysicalRect::a4_portrait(),
            column_count: 2,
            column_gutter_pt: 12.0,
            column_distribution: ColumnDistributionMode::Balanced,
            draw_column_rule: false,
            is_rtl: true,
            footnote_flow_id: "notes".to_string(),
            footnote_config: FootnotePaginatorConfig::default(),
            footnote_anchors: Default::default(),
            footnote_min_body_pt: 0.0,
            footnote_stream_gap_pt: None,
        }
    }
}

/// Prefix sums in integer millipoints enabling `O(1)` column height queries.
struct PrefixMetrics {
    cum_full: Vec<Mpt>,
    adv_before: Vec<Mpt>,
    adv_after: Vec<Mpt>,
}

impl PrefixMetrics {
    fn new(items: &[ColumnLineItem]) -> Self {
        let n = items.len();
        let mut cum_full = Vec::with_capacity(n + 1);
        let mut adv_before = Vec::with_capacity(n);
        let mut adv_after = Vec::with_capacity(n);
        cum_full.push(Mpt::ZERO);
        let mut acc = Mpt::ZERO;
        for item in items {
            adv_before.push(item.advance_before_mpt);
            adv_after.push(item.advance_after_mpt);
            acc += item.advance_before_mpt + item.base_height_mpt + item.advance_after_mpt;
            cum_full.push(acc);
        }
        Self {
            cum_full,
            adv_before,
            adv_after,
        }
    }

    /// Exact vertical height occupied by `items[start..end]` when placed as a contiguous column
    /// (top `space_before` collapses at column top; trailing `space_after` collapses at column bottom).
    #[inline]
    fn range_height(&self, start: usize, end: usize) -> Mpt {
        if start >= end {
            return Mpt::ZERO;
        }
        self.cum_full[end] - self.cum_full[start] - self.adv_before[start] - self.adv_after[end - 1]
    }
}

#[derive(Debug, Clone)]
pub struct ColumnSolveOutcome {
    pub frames: Vec<TextFrameBox>,
    pub placed_images: Vec<PlacedImageBox>,
    pub placed_ornaments: Vec<PlacedOrnamentBox>,
    pub diagnostics: Vec<LayoutDiagnostic>,
    pub band_height_pt: f32,
    pub active_cols: usize,
    pub residual_delta_mpt: Mpt,
}

/// 5-stage deterministic solver for balancing `SingleColumn` items across `N` columns on a page/band.
pub struct ColumnBalanceSolver;

#[derive(Clone, Debug)]
struct SplitCandidate {
    /// Length `num_cols + 1`, starts at `0`, ends at `items.len()`.
    bounds: Vec<usize>,
    delta: Mpt,
    penalty: Mpt,
    relaxed_wo: bool,
}

impl ColumnBalanceSolver {
    /// Evaluates penalty of splitting right before `idx` (`0 < idx < items.len()`).
    /// Returns `None` if forbidden under the current strictness mode.
    fn boundary_penalty(
        items: &[ColumnLineItem],
        idx: usize,
        allow_relaxed_wo: bool,
    ) -> Option<(Mpt, bool)> {
        if idx == 0 || idx >= items.len() {
            return Some((Mpt::ZERO, false));
        }
        let prev = &items[idx - 1];
        let next = &items[idx];
        let same_para = prev.para_idx == next.para_idx;

        if same_para {
            // A heading (kept with the next paragraph) is never split
            // between columns: half a heading is worse than uneven columns.
            if prev.keep_together || prev.keep_with_next {
                return None;
            }
            let orphan_min = next.orphan_lines.min(next.para_line_count);
            let widow_min = next.widow_lines.min(next.para_line_count);
            let lines_before_split = next.line_idx_in_para;
            let lines_after_split = next.para_line_count.saturating_sub(next.line_idx_in_para);
            let wo_broken = (orphan_min > 1 && lines_before_split < orphan_min)
                || (widow_min > 1 && lines_after_split < widow_min);
            let hard_broken = next.hard_orphan && orphan_min > 1 && lines_before_split < orphan_min;
            if wo_broken {
                if allow_relaxed_wo && !hard_broken {
                    return Some((Mpt(8_000), true));
                } else {
                    return None;
                }
            }
            // Slight preference for paragraph boundaries over intra-paragraph splits when heights tie.
            Some((Mpt(200), false))
        } else if prev.keep_with_next && prev.may_end_column {
            // Allowed by hand on a page whose columns end unevenly otherwise:
            // a small cost, so even columns without it still win.
            Some((HEADING_AT_COLUMN_END_MPT, false))
        } else if prev.keep_with_next {
            // A heading left at the bottom of a column is never better than
            // uneven columns.
            Some((Mpt(10_000_000), false))
        } else {
            Some((Mpt::ZERO, false))
        }
    }

    fn compute_split_delta(
        prefix: &PrefixMetrics,
        bounds: &[usize],
        total_items: usize,
        num_cols: usize,
    ) -> Mpt {
        let mut min_h = Mpt(i64::MAX);
        let mut max_h = Mpt::ZERO;
        let consider_empty = total_items >= num_cols;
        let mut counted = 0usize;
        for c in 0..num_cols {
            let a = bounds[c];
            let b = bounds[c + 1];
            if a == b && !consider_empty {
                continue;
            }
            let h = prefix.range_height(a, b);
            min_h = min_h.min(h);
            max_h = max_h.max(h);
            counted += 1;
        }
        if counted < 2 {
            Mpt::ZERO
        } else {
            max_h.saturating_sub(min_h)
        }
    }

    /// Stage 1: Greedy equal-height split (`total_mpt / num_cols`).
    fn stage1_greedy(
        items: &[ColumnLineItem],
        prefix: &PrefixMetrics,
        num_cols: usize,
        col_max_h: Mpt,
    ) -> Option<SplitCandidate> {
        let m = items.len();
        let total_h = prefix.range_height(0, m);
        let ideal = total_h / num_cols as i64;
        let mut bounds = Vec::with_capacity(num_cols + 1);
        bounds.push(0);
        let mut cur = 0usize;
        let mut total_penalty = Mpt::ZERO;

        for c in 0..(num_cols - 1) {
            let remaining_cols = num_cols - 1 - c;
            if cur >= m {
                bounds.push(m);
                continue;
            }
            // Pick split end >= cur maximizing proximity to ideal target while fitting col_max_h.
            let mut best_end: Option<(usize, Mpt, Mpt)> = None;
            let max_end = if m >= num_cols {
                m.saturating_sub(remaining_cols).max(cur)
            } else {
                m
            };
            for e in (cur + 1)..=max_end {
                let h = prefix.range_height(cur, e);
                if h > col_max_h {
                    break;
                }
                let Some((pen, _)) = Self::boundary_penalty(items, e, false) else {
                    continue;
                };
                let score = h.abs_diff(ideal) + pen;
                if best_end.is_none_or(|(_, b_score, _)| score < b_score) {
                    best_end = Some((e, score, pen));
                }
            }
            if let Some((e, _, pen)) = best_end {
                cur = e;
                total_penalty += pen;
                bounds.push(cur);
            } else {
                // Allow keeping all remaining in current col or empty trailing col
                let mut e = cur;
                while e < m && prefix.range_height(cur, e + 1) <= col_max_h {
                    e += 1;
                }
                cur = e;
                bounds.push(cur);
            }
        }
        if prefix.range_height(cur, m) > col_max_h {
            return None;
        }
        bounds.push(m);
        let delta = Self::compute_split_delta(prefix, &bounds, m, num_cols);
        Some(SplitCandidate {
            bounds,
            delta,
            penalty: total_penalty,
            relaxed_wo: false,
        })
    }

    /// Stage 2 & Stage 3: Bounded branch-and-bound split search over `items[0..m]`.
    fn bounded_search(
        items: &[ColumnLineItem],
        prefix: &PrefixMetrics,
        num_cols: usize,
        col_max_h: Mpt,
        allow_relaxed_wo: bool,
    ) -> Option<SplitCandidate> {
        let m = items.len();
        let total_h = prefix.range_height(0, m);

        #[allow(clippy::too_many_arguments)]
        fn dfs_exact(
            items: &[ColumnLineItem],
            prefix: &PrefixMetrics,
            col_idx: usize,
            start: usize,
            num_cols: usize,
            col_max_h: Mpt,
            total_h: Mpt,
            allow_relaxed_wo: bool,
            cur_min: Mpt,
            cur_max: Mpt,
            cur_pen: Mpt,
            cur_relaxed: bool,
            bounds: &mut Vec<usize>,
            best: &mut Option<SplitCandidate>,
            states: &mut usize,
        ) {
            const MAX_STATES: usize = 8192;
            const MAX_BRANCHES: usize = 12;

            if *states >= MAX_STATES {
                return;
            }
            *states += 1;

            let m = items.len();
            if col_idx + 1 == num_cols {
                let h = prefix.range_height(start, m);
                if h > col_max_h {
                    return;
                }
                bounds.push(m);
                let delta = ColumnBalanceSolver::compute_split_delta(prefix, bounds, m, num_cols);
                let cand = SplitCandidate {
                    bounds: bounds.clone(),
                    delta,
                    penalty: cur_pen,
                    relaxed_wo: cur_relaxed,
                };
                bounds.pop();
                let cost = cand.delta + cand.penalty;
                if best.as_ref().is_none_or(|b| cost < b.delta + b.penalty) {
                    *best = Some(cand);
                }
                return;
            }

            if cur_max.0 >= cur_min.0 {
                let lb = (cur_max - cur_min) + cur_pen;
                if let Some(ref b) = best {
                    if lb >= b.delta + b.penalty {
                        return;
                    }
                }
            }

            let ideal_cum = (total_h * (col_idx as i64 + 1)) / num_cols as i64;
            let target_h = ideal_cum.saturating_sub(prefix.range_height(0, start));

            let mut cands: Vec<(usize, Mpt, Mpt, Mpt, bool)> = Vec::new();
            for e in start..=m {
                if e == start && m >= num_cols {
                    continue;
                }
                let h = prefix.range_height(start, e);
                if h > col_max_h {
                    break;
                }
                let (pen, rel) = if e == m {
                    (Mpt::ZERO, false)
                } else {
                    match ColumnBalanceSolver::boundary_penalty(items, e, allow_relaxed_wo) {
                        Some(v) => v,
                        None => continue,
                    }
                };
                let sort_key = h.abs_diff(target_h) + pen;
                cands.push((e, h, pen, sort_key, rel));
            }
            cands.sort_by_key(|c| c.3);
            cands.truncate(MAX_BRANCHES);

            for (e, h, pen, _, rel) in cands {
                let (next_min, next_max) = if e == start && m < num_cols {
                    (cur_min, cur_max)
                } else {
                    (cur_min.min(h), cur_max.max(h))
                };
                bounds.push(e);
                dfs_exact(
                    items,
                    prefix,
                    col_idx + 1,
                    e,
                    num_cols,
                    col_max_h,
                    total_h,
                    allow_relaxed_wo,
                    next_min,
                    next_max,
                    cur_pen + pen,
                    cur_relaxed || rel,
                    bounds,
                    best,
                    states,
                );
                bounds.pop();
            }
        }

        let mut bounds = vec![0];
        let mut best = None;
        let mut states = 0usize;
        dfs_exact(
            items,
            prefix,
            0,
            0,
            num_cols,
            col_max_h,
            total_h,
            allow_relaxed_wo,
            Mpt(i64::MAX),
            Mpt::ZERO,
            Mpt::ZERO,
            false,
            &mut bounds,
            &mut best,
            &mut states,
        );
        best
    }

    /// Fallback greedy split ignoring strict constraints only when even Stage 3 cannot fit within `col_max_h`.
    fn fallback_fit_split(
        items: &[ColumnLineItem],
        prefix: &PrefixMetrics,
        num_cols: usize,
        col_max_h: Mpt,
    ) -> SplitCandidate {
        let m = items.len();
        let total_h = prefix.range_height(0, m);
        let ideal = total_h / num_cols as i64;
        let mut bounds = vec![0];
        let mut cur = 0usize;
        for c in 0..(num_cols - 1) {
            let remaining = m.saturating_sub(cur);
            if remaining == 0 {
                bounds.push(m);
                continue;
            }
            let min_take = usize::from(remaining > (num_cols - 1 - c));
            let mut end = (cur + min_take).min(m);
            while end < m {
                let next_h = prefix.range_height(cur, end + 1);
                if next_h > col_max_h {
                    break;
                }
                let cur_h = prefix.range_height(cur, end);
                if end > cur && next_h.abs_diff(ideal) > cur_h.abs_diff(ideal) {
                    break;
                }
                end += 1;
            }
            // Never end a column on a heading, nor in the middle of one, if
            // the next column can take it.
            let mut back = end;
            while back > cur + 1 && back < m && items[back - 1].keep_with_next && !items[back - 1].may_end_column {
                let p_idx = items[back - 1].para_idx;
                back -= 1;
                while back > cur && items[back - 1].para_idx == p_idx {
                    back -= 1;
                }
            }
            if back > cur && back < end && (c + 2 < num_cols || prefix.range_height(back, m) <= col_max_h) {
                end = back;
            }
            cur = end;
            bounds.push(cur);
        }
        bounds.push(m);
        let delta = Self::compute_split_delta(prefix, &bounds, m, num_cols);
        SplitCandidate {
            bounds,
            delta,
            penalty: Mpt(50_000),
            relaxed_wo: true,
        }
    }

    /// A split whose columns differ by one line, with a later column the
    /// longer one, given back with the same line counts in falling order
    /// when that split is allowed (no broken paragraph rule, no heading at
    /// the bottom of a column) and about as even.
    fn earlier_columns_longer(
        items: &[ColumnLineItem],
        prefix: &PrefixMetrics,
        chosen: SplitCandidate,
        col_max_h: Mpt,
    ) -> SplitCandidate {
        let counts: Vec<usize> = chosen.bounds.windows(2).map(|w| w[1] - w[0]).collect();
        let (mx, mn) = (counts.iter().copied().max().unwrap_or(0), counts.iter().copied().min().unwrap_or(0));
        if mx != mn + 1 || counts.windows(2).all(|w| w[0] >= w[1]) {
            return chosen;
        }
        let mut sorted = counts.clone();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        let mut bounds = vec![0usize];
        for c in &sorted {
            bounds.push(bounds.last().copied().unwrap_or(0) + c);
        }
        let mut penalty = Mpt::ZERO;
        for &b in &bounds[1..bounds.len() - 1] {
            match Self::boundary_penalty(items, b, false) {
                Some((p, _)) if p < Mpt(10_000_000) => penalty += p,
                _ => return chosen,
            }
        }
        if bounds.windows(2).any(|w| prefix.range_height(w[0], w[1]) > col_max_h) {
            return chosen;
        }
        let delta = Self::compute_split_delta(prefix, &bounds, items.len(), counts.len());
        if delta > chosen.delta + COLUMN_BALANCE_TOLERANCE_MPT {
            return chosen;
        }
        SplitCandidate { bounds, delta, penalty, relaxed_wo: false }
    }

    /// Builds `TextFrameBox`es and attached images/ornaments from chosen column ranges,
    /// then runs Stage 4 (`SharedColumnHeightBalancer`) and Stage 5 (`LayoutDiagnostic`).
    #[allow(clippy::too_many_arguments)]
    pub fn solve_and_build(
        items: &[ColumnLineItem],
        col_rects: &[PhysicalRect],
        distribution: ColumnDistributionMode,
        page_index: usize,
        page_num: usize,
        band_idx: usize,
        flow_id: &str,
        y_top: f32,
        avail_h_pt: f32,
        closing: bool,
    ) -> ColumnSolveOutcome {
        let num_cols = col_rects.len().max(1);
        let prefix = PrefixMetrics::new(items);
        let col_max_h = Mpt::from_pt(avail_h_pt);
        let mut diagnostics = Vec::new();

        // Determine split ranges per column.
        let chosen: SplitCandidate = if distribution == ColumnDistributionMode::Sequential
            || num_cols == 1
        {
            let mut bounds = vec![0];
            let mut cur = 0usize;
            for _ in 0..(num_cols - 1) {
                let mut end = cur;
                while end < items.len() && prefix.range_height(cur, end + 1) <= col_max_h {
                    end += 1;
                }
                // Backtrack across keep_together/keep_with_next boundaries if we don't empty the column
                let mut safe_end = end;
                while safe_end > cur + 1 && safe_end < items.len() {
                    if Self::boundary_penalty(items, safe_end, false).is_some()
                        && items[safe_end - 1].para_idx != items[safe_end].para_idx
                        && !items[safe_end - 1].keep_with_next
                    {
                        break;
                    }
                    if Self::boundary_penalty(items, safe_end, false).is_some() {
                        break;
                    }
                    safe_end -= 1;
                }
                cur = if safe_end > cur { safe_end } else { end };
                bounds.push(cur);
            }
            bounds.push(items.len());
            let delta = Self::compute_split_delta(&prefix, &bounds, items.len(), num_cols);
            SplitCandidate {
                bounds,
                delta,
                penalty: Mpt::ZERO,
                relaxed_wo: false,
            }
        } else {
            // Stage 1: Greedy equal-height target
            let s1 = Self::stage1_greedy(items, &prefix, num_cols, col_max_h);
            if let Some(ref c1) = s1 {
                if c1.delta <= COLUMN_BALANCE_TOLERANCE_MPT && c1.penalty == Mpt::ZERO {
                    c1.clone()
                } else {
                    // Stage 2: Bounded strict branch-and-bound
                    let s2 = Self::bounded_search(items, &prefix, num_cols, col_max_h, false);
                    let best_strict = match (s1, s2) {
                        (Some(a), Some(b)) => {
                            if b.delta + b.penalty < a.delta + a.penalty {
                                Some(b)
                            } else {
                                Some(a)
                            }
                        }
                        (a, b) => a.or(b),
                    };
                    if let Some(ref bs) = best_strict {
                        if bs.delta <= COLUMN_BALANCE_TOLERANCE_MPT {
                            bs.clone()
                        } else {
                            // Stage 3: Relaxed widow/orphan search
                            let s3 =
                                Self::bounded_search(items, &prefix, num_cols, col_max_h, true);
                            match (best_strict, s3) {
                                (Some(a), Some(b))
                                    if b.delta + b.penalty + Mpt(1_000) < a.delta + a.penalty =>
                                {
                                    b
                                }
                                (Some(a), _) => a,
                                (None, Some(b)) => b,
                                (None, None) => {
                                    Self::fallback_fit_split(items, &prefix, num_cols, col_max_h)
                                }
                            }
                        }
                    } else {
                        Self::bounded_search(items, &prefix, num_cols, col_max_h, true)
                            .unwrap_or_else(|| {
                                Self::fallback_fit_split(items, &prefix, num_cols, col_max_h)
                            })
                    }
                }
            } else {
                let s2 = Self::bounded_search(items, &prefix, num_cols, col_max_h, false);
                if let Some(b2) = s2 {
                    if b2.delta <= COLUMN_BALANCE_TOLERANCE_MPT {
                        b2
                    } else {
                        Self::bounded_search(items, &prefix, num_cols, col_max_h, true)
                            .filter(|b3| b3.delta + b3.penalty + Mpt(1_000) < b2.delta + b2.penalty)
                            .unwrap_or(b2)
                    }
                } else {
                    Self::bounded_search(items, &prefix, num_cols, col_max_h, true).unwrap_or_else(
                        || Self::fallback_fit_split(items, &prefix, num_cols, col_max_h),
                    )
                }
            }
        };

        // Where the text ends, columns left more than a line apart because a
        // paragraph may not be split there (a strict minimum of lines at the
        // foot of a column) are split anyway, as long as two lines stay on
        // each side: a short closing band with one column far longer than
        // the other is the worse fault.
        let chosen = if closing && distribution == ColumnDistributionMode::Balanced && num_cols >= 2 {
            let line = items.iter().map(|it| it.base_height_mpt + it.advance_before_mpt).max().unwrap_or(Mpt::ZERO);
            if chosen.delta > line + COLUMN_BALANCE_TOLERANCE_MPT {
                let soft: Vec<ColumnLineItem> = items
                    .iter()
                    .cloned()
                    .map(|mut it| {
                        it.orphan_lines = it.orphan_lines.min(2);
                        it.widow_lines = it.widow_lines.min(2);
                        it.hard_orphan = false;
                        it
                    })
                    .collect();
                let p2 = PrefixMetrics::new(&soft);
                match Self::bounded_search(&soft, &p2, num_cols, col_max_h, false) {
                    Some(c) if c.delta + c.penalty < chosen.delta + chosen.penalty => c,
                    _ => chosen,
                }
            } else {
                chosen
            }
        } else {
            chosen
        };

        // Where the text ends with lines that do not divide evenly, the
        // earlier columns take the extra line, not the later ones.
        let chosen = if closing && distribution == ColumnDistributionMode::Balanced && num_cols >= 2 {
            Self::earlier_columns_longer(items, &prefix, chosen, col_max_h)
        } else {
            chosen
        };

        if chosen.relaxed_wo {
            diagnostics.push(LayoutDiagnostic {
                code: "COLUMN_WIDOW_ORPHAN_RELAXED".to_string(),
                severity: DiagnosticSeverity::Info,
                message: format!(
                    "Page {}: relaxed widow/orphan rule to improve column balance",
                    page_num
                ),
                page_index,
                bottom_delta_pt: Some(chosen.delta.to_pt()),
                waiver: None,
            });
        }

        // Materialize frames & track which item indices map into each column line for image/ornament attachment.
        let mut frames = Vec::with_capacity(num_cols);
        let mut frame_item_refs: Vec<Vec<usize>> = Vec::with_capacity(num_cols);
        for (c, &col_rect) in col_rects.iter().enumerate().take(num_cols) {
            let start = chosen.bounds[c];
            let end = chosen.bounds[c + 1];
            let mut y_cursor_mpt = Mpt::ZERO;
            let mut lines = Vec::with_capacity(end.saturating_sub(start));
            let mut item_indices = Vec::with_capacity(end.saturating_sub(start));

            for (local_i, idx) in (start..end).enumerate() {
                let item = &items[idx];
                if local_i > 0 {
                    y_cursor_mpt += item.advance_before_mpt;
                }
                let baseline_mpt = y_cursor_mpt + item.base_height_mpt;
                let mut line = item.line.clone();
                line.baseline_y = baseline_mpt.to_pt();
                lines.push(line);
                item_indices.push(idx);
                y_cursor_mpt = baseline_mpt;
                if idx + 1 < end {
                    y_cursor_mpt += item.advance_after_mpt;
                }
            }

            frames.push(TextFrameBox {
                frame_id: format!("frame_{}_b{}_col_{}", page_num, band_idx, c),
                flow_id: flow_id.to_string(),
                rect: PhysicalRect::new(
                    col_rect.x,
                    y_top,
                    col_rect.width,
                    y_cursor_mpt.to_pt().max(0.0),
                ),
                lines,
            });
            frame_item_refs.push(item_indices);
        }

        // The text ends in this band (the end of a section, or before a
        // heading across the columns) and its lines do not divide evenly:
        // the earlier columns take one line more than the later ones. The
        // columns keep their lines on the same baselines rather than
        // spreading the shorter one; the uneven end is still reported, to be
        // fixed by a paragraph one line shorter or longer.
        let closing_odd = closing && distribution == ColumnDistributionMode::Balanced && num_cols >= 2 && {
            let counts: Vec<usize> = frames.iter().map(|f| f.lines.len()).collect();
            let (mx, mn) = (counts.iter().copied().max().unwrap_or(0), counts.iter().copied().min().unwrap_or(0));
            // ...and the gap is that one line, not a tall block.
            let bottoms: Vec<f32> = frames.iter().filter_map(|f| f.lines.last().map(|l| l.baseline_y)).collect();
            let gap = bottoms.iter().copied().fold(f32::MIN, f32::max) - bottoms.iter().copied().fold(f32::MAX, f32::min);
            // The tallest step between lines of the first column (a paragraph
            // gap counts in it).
            let ls = &frames[0].lines;
            let line = ls.windows(2).map(|w| w[1].baseline_y - w[0].baseline_y).fold(ls.first().map_or(0.0, |l| l.baseline_y), f32::max);
            // (A gap of a few points, from the space between paragraphs, is
            // closed like any other.)
            mx == mn + 1 && counts.windows(2).all(|w| w[0] >= w[1]) && gap > line / 2.0 && gap <= line + COLUMN_BALANCE_TOLERANCE_MPT.to_pt()
        };
        if closing && distribution == ColumnDistributionMode::Balanced && num_cols >= 2 {
            diagnostics.push(LayoutDiagnostic {
                code: COLUMN_CLOSING.to_string(),
                severity: DiagnosticSeverity::Info,
                message: format!("frame_{}_b{}", page_num, band_idx),
                page_index,
                bottom_delta_pt: None,
                waiver: None,
            });
        }
        if closing_odd {
            diagnostics.push(LayoutDiagnostic {
                code: COLUMN_CLOSING_ODD.to_string(),
                severity: DiagnosticSeverity::Info,
                message: format!("frame_{}_b{}", page_num, band_idx),
                page_index,
                bottom_delta_pt: None,
                waiver: None,
            });
        }

        // Stage 4: Micro-leading alignment when Balanced across >= 2 populated columns.
        let populated_for_balance = frames.iter().filter(|f| f.lines.len() >= 2).count();
        if distribution == ColumnDistributionMode::Balanced
            && num_cols >= 2
            && populated_for_balance >= 2
            && !closing_odd
        {
            SharedColumnHeightBalancer::balance_page_frames(
                &mut frames,
                &HeightBalanceConfig {
                    max_line_expansion_pt: 2.0,
                    max_paragraph_expansion_pt: 4.0,
                    min_lines_for_balance: 2,
                    target_mode: BalanceTargetMode::TallestColumn,
                },
            );
            for frame in &mut frames {
                if let Some(last) = frame.lines.last() {
                    frame.rect.height = frame.rect.height.max(last.baseline_y);
                }
            }
        }

        // Measure band height and residual column balance delta in Mpt.
        let mut min_col_mpt = Mpt(i64::MAX);
        let mut max_col_mpt = Mpt::ZERO;
        let mut active_cols = 0usize;
        let mut empty_present_when_enough = false;

        for frame in &frames {
            if let Some(last) = frame.lines.last() {
                active_cols += 1;
                let col_bottom = Mpt::from_pt(last.baseline_y.max(frame.rect.height));
                min_col_mpt = min_col_mpt.min(col_bottom);
                max_col_mpt = max_col_mpt.max(col_bottom);
            } else if items.len() >= num_cols {
                empty_present_when_enough = true;
                min_col_mpt = Mpt::ZERO;
            }
        }
        let residual_delta_mpt =
            if active_cols >= 2 || (active_cols >= 1 && empty_present_when_enough) {
                max_col_mpt.saturating_sub(min_col_mpt)
            } else {
                Mpt::ZERO
            };

        // Stage 5: Emit structured warning if residual delta > 2.0 pt (Balanced multi-column).
        if distribution == ColumnDistributionMode::Balanced
            && num_cols >= 2
            && items.len() >= 2
            && residual_delta_mpt > COLUMN_BALANCE_TOLERANCE_MPT
        {
            let delta_pt = residual_delta_mpt.to_pt();
            diagnostics.push(LayoutDiagnostic {
                code: "COLUMN_BALANCE_DELTA_EXCEEDED".to_string(),
                severity: DiagnosticSeverity::Warning,
                message: format!(
                    "Page {}: residual column bottom delta is {:.2}pt (threshold 2.00pt)",
                    page_num, delta_pt
                ),
                page_index,
                bottom_delta_pt: Some(delta_pt),
                waiver: None,
            });
        }

        // Build placed images and ornaments using finalized frame coordinates.
        let mut placed_images = Vec::new();
        let mut placed_ornaments = Vec::new();
        for (frame, item_indices) in frames.iter().zip(frame_item_refs.iter()) {
            for (line, &item_idx) in frame.lines.iter().zip(item_indices.iter()) {
                let item = &items[item_idx];
                let line_top = (frame.rect.y + line.baseline_y - line.height).max(frame.rect.y);
                if let Some(img) = &item.image {
                    let w = img.width_pt.min(frame.rect.width).max(1.0);
                    let h = if img.width_pt > 0.0 && w < img.width_pt {
                        img.height_pt * (w / img.width_pt)
                    } else {
                        img.height_pt.max(1.0)
                    };
                    let x = align_box_x(
                        frame.rect.x,
                        frame.rect.width,
                        w,
                        img.alignment,
                        item.line.is_rtl,
                    );
                    placed_images.push(PlacedImageBox {
                        asset_path: img.asset_path.clone(),
                        rect: PhysicalRect::new(x, line_top, w, h),
                        intrinsic_width_px: img.intrinsic_width_px,
                        intrinsic_height_px: img.intrinsic_height_px,
                        effective_dpi_x: if w > 0.0 {
                            img.intrinsic_width_px as f32 * 72.0 / w
                        } else {
                            0.0
                        },
                        effective_dpi_y: if h > 0.0 {
                            img.intrinsic_height_px as f32 * 72.0 / h
                        } else {
                            0.0
                        },
                        paragraph_id: item.line.paragraph_id,
                    });
                }
                if let Some(orn) = &item.ornament {
                    let w = orn.width_pt.min(frame.rect.width).max(1.0);
                    let h = orn.height_pt.max(1.0);
                    let x = align_box_x(
                        frame.rect.x,
                        frame.rect.width,
                        w,
                        TextAlignment::Center,
                        item.line.is_rtl,
                    );
                    placed_ornaments.push(PlacedOrnamentBox {
                        ornament_id: orn.ornament_id.clone(),
                        asset_path: orn.asset_path.clone(),
                        rect: PhysicalRect::new(x, line_top, w, h),
                        color: orn.color.clone().unwrap_or_else(Color::default),
                    });
                }
            }
        }

        // Remove empty trailing frames so UI/PDF don't emit blank overlays.
        let retained_frames: Vec<TextFrameBox> =
            frames.into_iter().filter(|f| !f.lines.is_empty()).collect();

        let band_height_pt = max_col_mpt.to_pt().max(0.0);

        ColumnSolveOutcome {
            frames: retained_frames,
            placed_images,
            placed_ornaments,
            diagnostics,
            band_height_pt,
            active_cols,
            residual_delta_mpt,
        }
    }
}

#[inline]
fn align_box_x(
    container_x: f32,
    container_w: f32,
    box_w: f32,
    alignment: TextAlignment,
    is_rtl: bool,
) -> f32 {
    match alignment {
        TextAlignment::Center => container_x + (container_w - box_w).max(0.0) * 0.5,
        TextAlignment::Left => container_x,
        TextAlignment::Right => container_x + (container_w - box_w).max(0.0),
        TextAlignment::Justified => {
            if is_rtl {
                container_x + (container_w - box_w).max(0.0)
            } else {
                container_x
            }
        }
    }
}

/// Paginator for sections with `column_count > 1` or mixed `ColumnSpanMode::SpanAllColumns`.
pub struct ContinuousColumnPaginator;

impl ContinuousColumnPaginator {
    /// Converts structured paragraphs into flat [`ColumnLineItem`]s with integer `Mpt` metrics.
    pub fn flatten_paragraphs(paragraphs: &[ColumnParagraphInput]) -> Vec<ColumnLineItem> {
        let mut items = Vec::new();
        for (p_idx, p) in paragraphs.iter().enumerate() {
            let line_count = p.lines.len();
            let before_orn = p.ornament.as_ref().is_some_and(|o| {
                o.placement == tok_core::model::OrnamentPlacement::BeforeParagraph
            });
            let after_orn = p.ornament.is_some() && !before_orn;
            let orn_line_idx = if before_orn && line_count > 0 {
                Some(0)
            } else if after_orn && line_count > 0 {
                Some(line_count - 1)
            } else {
                None
            };
            let img_line_idx = if p.image.is_some() && line_count > 0 {
                if after_orn && line_count >= 2 {
                    Some(line_count - 2)
                } else {
                    Some(line_count - 1)
                }
            } else {
                None
            };

            for (l_idx, line) in p.lines.iter().enumerate() {
                let advance_before_mpt = if l_idx == 0 {
                    Mpt::from_pt(p.space_before_pt.max(0.0))
                } else {
                    Mpt::ZERO
                };
                let advance_after_mpt = if l_idx + 1 == line_count {
                    Mpt::from_pt(p.space_after_pt.max(0.0))
                } else {
                    Mpt::ZERO
                };
                items.push(ColumnLineItem {
                    line: line.clone(),
                    para_idx: p_idx,
                    line_idx_in_para: l_idx,
                    para_line_count: line_count,
                    base_height_mpt: Mpt::from_pt(line.height.max(1.0)),
                    advance_before_mpt,
                    advance_after_mpt,
                    keep_with_next: p.keep_with_next,
                    keep_together: p.keep_together,
                    may_end_column: p.may_end_column,
                    orphan_lines: p.orphan_control.max(1) as usize,
                    hard_orphan: p.hard_orphan,
                    widow_lines: p.widow_control.max(1) as usize,
                    break_before: if l_idx == 0 {
                        p.break_before
                    } else {
                        PageBreakMode::Auto
                    },
                    force_odd_page: l_idx == 0 && p.force_odd_page,
                    column_span: p.column_span,
                    alignment: p.alignment,
                    image: if img_line_idx == Some(l_idx) {
                        p.image.clone()
                    } else {
                        None
                    },
                    ornament: if orn_line_idx == Some(l_idx) {
                        p.ornament.clone()
                    } else {
                        None
                    },
                });
            }
        }
        items
    }

    /// Computes how many items from `slice` can fit across `num_cols` columns of height `col_max_h`,
    /// stopping at any forced page break after index 0.
    /// The height a paragraph spanning the columns that holds nothing but an
    /// ornament (the end of a section) takes at `at`, with the space before
    /// it; None when `at` is not such a paragraph.
    fn trailing_ornament_height(items: &[ColumnLineItem], at: usize) -> Option<f32> {
        let first = items.get(at)?;
        if first.column_span != ColumnSpanMode::SpanAllColumns || at == 0 {
            return None;
        }
        let lines: Vec<&ColumnLineItem> = items[at..].iter().take_while(|x| x.para_idx == first.para_idx).collect();
        if !lines.iter().any(|x| x.ornament.is_some()) || lines.iter().any(|x| !x.line.glyphs.is_empty()) {
            return None;
        }
        let h: f32 = lines.iter().map(|x| x.base_height_mpt.to_pt()).sum();
        Some(h + (items[at - 1].advance_after_mpt + first.advance_before_mpt).to_pt())
    }

    fn greedy_page_capacity(
        slice: &[ColumnLineItem],
        prefix: &PrefixMetrics,
        num_cols: usize,
        col_max_h: Mpt,
    ) -> usize {
        if slice.is_empty() {
            return 0;
        }
        let mut cur = 0usize;
        for col in 0..num_cols {
            let col_start = cur;
            while cur < slice.len() {
                if cur > 0
                    && (slice[cur].force_odd_page || slice[cur].break_before != PageBreakMode::Auto)
                {
                    break;
                }
                let h = prefix.range_height(col_start, cur + 1);
                if h > col_max_h {
                    if cur == col_start && col == 0 {
                        // Force at least one line forward to guarantee termination
                        cur += 1;
                    }
                    break;
                }
                cur += 1;
            }
            // A paragraph cut at the end of a column keeps at least its orphan
            // lines before the cut and its widow lines after it.
            if cur > col_start && cur < slice.len() && slice[cur - 1].para_idx == slice[cur].para_idx {
                let next = &slice[cur];
                let orphan_min = next.orphan_lines.min(next.para_line_count);
                let widow_min = next.widow_lines.min(next.para_line_count);
                let before = next.line_idx_in_para;
                let after = next.para_line_count.saturating_sub(before);
                if orphan_min > 1 && before < orphan_min {
                    let p_idx = next.para_idx;
                    let mut p_start = cur;
                    while p_start > col_start && slice[p_start - 1].para_idx == p_idx {
                        p_start -= 1;
                    }
                    if p_start > col_start {
                        cur = p_start;
                    }
                } else if widow_min > 1 && after < widow_min {
                    let back = widow_min - after;
                    if before >= back + orphan_min.max(1) && cur > col_start + back {
                        cur -= back;
                    }
                }
            }
            // A heading (keep with next) never ends a column: it moves on with
            // the text it introduces. One allowed to end a column still never
            // ends the page.
            while cur > col_start
                && cur < slice.len()
                && slice[cur - 1].keep_with_next
                && !(slice[cur - 1].may_end_column && col + 1 < num_cols)
                && slice[cur - 1].para_idx != slice[cur].para_idx
            {
                let p_idx = slice[cur - 1].para_idx;
                let mut p_start = cur - 1;
                while p_start > col_start && slice[p_start - 1].para_idx == p_idx {
                    p_start -= 1;
                }
                if p_start == col_start {
                    break;
                }
                cur = p_start;
            }
            // Don't leave orphan/widow or break inside keep_together between columns unless at last column/page
            if cur > col_start && cur < slice.len() && col + 1 == num_cols {
                // Keep_together paragraph rollback on page boundary if it fits on next page
                let p_idx = slice[cur].para_idx;
                if slice[cur - 1].para_idx == p_idx && slice[cur].keep_together {
                    let mut p_start = cur;
                    while p_start > col_start && slice[p_start - 1].para_idx == p_idx {
                        p_start -= 1;
                    }
                    if p_start > col_start {
                        cur = p_start;
                    }
                }
            }
            if cur >= slice.len()
                || (cur > 0
                    && (slice[cur].force_odd_page
                        || slice[cur].break_before != PageBreakMode::Auto))
            {
                break;
            }
        }
        cur.max(1).min(slice.len())
    }



    /// For every footnote line, the index of the body item (line) holding the
    /// footnote's reference; 0 for a footnote without a known reference.
    fn footnote_anchor_items(
        items: &[ColumnLineItem],
        fn_lines: &[LineBox],
        anchors: &std::collections::HashMap<NodeId, (NodeId, u32)>,
    ) -> Vec<usize> {
        let mut by_par: std::collections::HashMap<NodeId, Vec<(usize, u32)>> = Default::default();
        for (i, it) in items.iter().enumerate() {
            if let Some(pid) = it.line.paragraph_id {
                let first = it.line.glyphs.iter().map(|g| g.cluster).min().unwrap_or(0);
                by_par.entry(pid).or_default().push((i, first));
            }
        }
        fn_lines
            .iter()
            .map(|l| {
                l.paragraph_id
                    .and_then(|fid| anchors.get(&fid))
                    .and_then(|(par, off)| {
                        by_par.get(par).map(|v| {
                            let mut best = v[0].0;
                            for (i, first) in v {
                                if *first <= *off {
                                    best = *i;
                                }
                            }
                            best
                        })
                    })
                    .unwrap_or(0)
            })
            .collect()
    }

    /// The end (exclusive) of the group of headings starting at `at`: the
    /// headings kept with the next paragraph, one after the other, and the
    /// first lines of the paragraph they introduce (its orphan lines, at
    /// least one). Such a group is never cut between pages.
    fn heading_group_end(items: &[ColumnLineItem], at: usize) -> usize {
        let mut end = at;
        while end < items.len() && items[end].keep_with_next {
            end += 1;
        }
        if end < items.len() {
            let first = &items[end];
            let need = first.orphan_lines.min(first.para_line_count).max(1);
            let mut taken = 0;
            while end < items.len() && items[end].para_idx == first.para_idx && taken < need {
                end += 1;
                taken += 1;
            }
        }
        end
    }

    /// The height the group of headings at `at` (see `heading_group_end`)
    /// takes stacked in one column, with the space above it.
    fn heading_group_height(items: &[ColumnLineItem], at: usize) -> f32 {
        let end = Self::heading_group_end(items, at);
        let mut h = Mpt::ZERO;
        for (i, it) in items[at..end].iter().enumerate() {
            if i > 0 || at > 0 {
                h += it.advance_before_mpt;
            }
            if i == 0 && at > 0 {
                h += items[at - 1].advance_after_mpt;
            }
            h += it.base_height_mpt;
            if at + i + 1 < end {
                h += it.advance_after_mpt;
            }
        }
        h.to_pt()
    }

    /// Whether a group of headings starts at `at`: a heading's first line
    /// that is not itself the continuation of a group above it.
    fn starts_heading_group(items: &[ColumnLineItem], at: usize) -> bool {
        let it = &items[at];
        it.keep_with_next && it.line_idx_in_para == 0 && (at == 0 || !items[at - 1].keep_with_next)
    }

    /// Places body lines from `start` on one page with `main_budget_h` of height.
    #[allow(clippy::too_many_arguments)]
    fn build_body(
        items: &[ColumnLineItem],
        start: usize,
        area: PhysicalRect,
        main_budget_h: f32,
        config: &ColumnFlowConfig,
        page_idx: usize,
        current_page_num: usize,
    ) -> BodyBuild {
        let mut cursor = start;
        let mut page_frames = Vec::new();
        let mut page_rules = Vec::new();
        let mut page_diags = Vec::new();
        let mut page_images = Vec::new();
        let mut page_ornaments = Vec::new();
    let page_bottom_y = area.y + main_budget_h;
        let mut y_cursor = area.y;
        let mut band_idx = 0usize;
        let col_rects_full = ColumnGeometry::compute(
            area,
            config.column_count,
            config.column_gutter_pt,
            config.is_rtl,
        );
        let col_count = col_rects_full.len();

        let mut placed_any_on_page = false;
        while cursor < items.len() {
            // Forced break strictly after previous placed item opens a new page.
            if placed_any_on_page
                && (items[cursor].force_odd_page
                    || items[cursor].break_before != PageBreakMode::Auto)
            {
                break;
            }

            let avail_h = (page_bottom_y - y_cursor).max(0.0);
            if avail_h < items[cursor].line.height && placed_any_on_page {
                break;
            }
            // A group of headings (for example a siman, its subject and a
            // sub-heading) moves to the next page whole, with the first lines
            // of its text, when it does not fit under what is already here.
            if placed_any_on_page
                && Self::starts_heading_group(items, cursor)
                && y_cursor + Self::heading_group_height(items, cursor) > page_bottom_y + 0.5
            {
                break;
            }

            let is_span_all =
                items[cursor].column_span == ColumnSpanMode::SpanAllColumns || col_count == 1;

            if is_span_all {
                // Find contiguous span-all items ending before next SingleColumn or forced break
                let mut run_end = cursor + 1;
                while run_end < items.len()
                    && (items[run_end].column_span == ColumnSpanMode::SpanAllColumns
                        || col_count == 1)
                    && !items[run_end].force_odd_page
                    && items[run_end].break_before == PageBreakMode::Auto
                {
                    run_end += 1;
                }
                // A band spanning the columns keeps the space between it and
                // the text above it (heights inside a band leave out its edges).
                if placed_any_on_page && cursor > 0 {
                    y_cursor += (items[cursor - 1].advance_after_mpt + items[cursor].advance_before_mpt).to_pt();
                }
                let avail_h = (page_bottom_y - y_cursor).max(0.0);
                if avail_h < items[cursor].line.height && placed_any_on_page {
                    break;
                }
                let slice = &items[cursor..run_end];
                let prefix = PrefixMetrics::new(slice);
                let mut take = Self::greedy_page_capacity(
                    slice,
                    &prefix,
                    1,
                    Mpt::from_pt(avail_h.max(items[cursor].line.height)),
                );
                // A group of headings at the end of the band, after other
                // lines, goes to the next page when the group does not fit
                // under them.
                if take == slice.len() && run_end < items.len() {
                    let mut g = run_end;
                    while g > cursor && items[g - 1].keep_with_next {
                        g -= 1;
                    }
                    while g < run_end && items[g].line_idx_in_para != 0 {
                        g += 1;
                    }
                    if g > cursor && g < run_end {
                        let above = prefix.range_height(0, g - cursor).to_pt();
                        if y_cursor + above + Self::heading_group_height(items, g) > page_bottom_y + 0.5 {
                            take = g - cursor;
                        }
                    }
                }
                let full_band_rect = PhysicalRect::new(area.x, y_cursor, area.width, avail_h);
                let outcome = ColumnBalanceSolver::solve_and_build(
                    &slice[..take],
                    &[full_band_rect],
                    ColumnDistributionMode::Sequential,
                    page_idx,
                    current_page_num,
                    band_idx,
                    &config.flow_id,
                    y_cursor,
                    avail_h.max(items[cursor].line.height),
                    false,
                );
                let span_h = outcome.band_height_pt;
                page_frames.extend(outcome.frames);
                page_images.extend(outcome.placed_images);
                page_ornaments.extend(outcome.placed_ornaments);
                page_diags.extend(outcome.diagnostics);
                y_cursor += span_h;
                cursor += take;
                // ...and the space between it and the text below it.
                if take > 0 && cursor < items.len() && take == slice.len() {
                    y_cursor += (items[cursor - 1].advance_after_mpt + items[cursor].advance_before_mpt).to_pt();
                }
                band_idx += 1;
                placed_any_on_page = true;
                // If slice overflowed this band, page is full.
                if take < slice.len() {
                    break;
                }
            } else {
                // Contiguous SingleColumn run up to next SpanAllColumns or forced break.
                let mut run_end = cursor + 1;
                while run_end < items.len()
                    && items[run_end].column_span == ColumnSpanMode::SingleColumn
                    && !items[run_end].force_odd_page
                    && items[run_end].break_before == PageBreakMode::Auto
                {
                    run_end += 1;
                }
                let slice = &items[cursor..run_end];
                let prefix = PrefixMetrics::new(slice);
                let eff_avail = avail_h.max(items[cursor].line.height);
                let mut take = Self::greedy_page_capacity(
                    slice,
                    &prefix,
                    col_count,
                    Mpt::from_pt(eff_avail),
                );
                let band_rects: Vec<PhysicalRect> = col_rects_full
                    .iter()
                    .map(|r| PhysicalRect::new(r.x, y_cursor, r.width, eff_avail))
                    .collect();
                let solve = |take: usize| {
                    ColumnBalanceSolver::solve_and_build(
                        &slice[..take],
                        &band_rects,
                        config.column_distribution,
                        page_idx,
                        current_page_num,
                        band_idx,
                        &config.flow_id,
                        y_cursor,
                        eff_avail,
                        take == slice.len(),
                    )
                };
                let mut outcome = solve(take);
                // An ornament on a line of its own across the columns, right
                // after this text (the end of a section), is never left alone
                // at the top of the next page: when it does not fit under the
                // text, the last lines of the text go over with it.
                let orn_need = Self::trailing_ornament_height(items, run_end);
                if let Some(need) = orn_need {
                    if take == slice.len()
                        && y_cursor + outcome.band_height_pt + need > page_bottom_y + 0.5
                        && eff_avail > need
                    {
                        let less = Self::greedy_page_capacity(slice, &prefix, col_count, Mpt::from_pt(eff_avail - need));
                        if less > 0 && less < take {
                            take = less;
                            outcome = solve(take);
                        }
                    }
                }
                let band_h = outcome.band_height_pt;
                if config.draw_column_rule && outcome.active_cols >= 2 && band_h > 0.0 {
                    page_rules.extend(ColumnGeometry::gutter_rules(
                        &band_rects,
                        outcome.active_cols,
                        y_cursor,
                        y_cursor + band_h,
                    ));
                }
                page_frames.extend(outcome.frames);
                page_images.extend(outcome.placed_images);
                page_ornaments.extend(outcome.placed_ornaments);
                page_diags.extend(outcome.diagnostics);
                y_cursor += band_h;
                cursor += take;
                band_idx += 1;
                placed_any_on_page = true;
                // Only continue on same page if a SpanAllColumns block immediately follows!
                if cursor >= items.len()
                    || items[cursor].column_span != ColumnSpanMode::SpanAllColumns
                    || (page_bottom_y - y_cursor) < items[cursor].line.height
                {
                    break;
                }
            }
        }


        BodyBuild {
            frames: page_frames,
            rules: page_rules,
            diags: page_diags,
            images: page_images,
            ornaments: page_ornaments,
            end: cursor,
        }
    }

    /// The footnote lines a page takes within `band`: first the opening
    /// lines (`orphan_control`, the whole footnote when it is that short) of
    /// every footnote referenced before `limit_item` and not begun yet, then
    /// as much as fits of the footnotes carried over, oldest first, then the
    /// rest of the new ones. A footnote cut here leaves at least
    /// `widow_control` lines for the next page; one that stops leaves the
    /// ones after it waiting, so the order is kept.
    ///
    /// `stream_of` gives the stream (band) of every line of `fl`. Each
    /// stream is set as its own band, one under the other, `band_gap` apart;
    /// the space between footnotes counts only within a band.
    #[allow(clippy::too_many_arguments)]
    fn plan_notes(
        fl: &[LineBox],
        stream_of: &[usize],
        band_gap: f32,
        notes: &[(usize, usize, usize)],
        open: &[(usize, usize)],
        next_note: usize,
        limit_item: usize,
        band: f32,
        cfg: &FootnotePaginatorConfig,
    ) -> NotePlan {
        let gap = cfg.para_gap_pt.max(0.0);
        let need = (cfg.orphan_control as usize).max(1);
        let widow = (cfg.widow_control as usize).max(1);
        let eligible = notes[next_note..].iter().take_while(|n| n.2 < limit_item).count();
        let mut open_take = vec![0usize; open.len()];
        let mut new_take = vec![0usize; eligible];
        let mut h = 0.0f32;
        let streams = stream_of.iter().copied().max().map_or(1, |m| m + 1);
        // Footnotes (parts) on the page so far, per stream.
        let mut parts = vec![0usize; streams];
        // Height of `fl[from..from + n]` added to a footnote with `taken`
        // lines already on the page: the space after the footnote before it
        // in its band, or, as the first in its band, the space between bands.
        let cost = |from: usize, n: usize, taken: usize, parts: &[usize]| {
            let lines: f32 = fl[from..from + n].iter().map(|l| l.height).sum();
            let extra = if taken == 0 && n > 0 {
                let st = stream_of.get(from).copied().unwrap_or(0);
                if parts.get(st).copied().unwrap_or(0) > 0 {
                    gap
                } else if parts.iter().any(|p| *p > 0) {
                    band_gap
                } else {
                    0.0
                }
            } else {
                0.0
            };
            lines + extra
        };
        let bump = |parts: &mut [usize], from: usize| {
            let st = stream_of.get(from).copied().unwrap_or(0);
            if let Some(p) = parts.get_mut(st) {
                *p += 1;
            }
        };
        // The most lines of `fl[from..end]` that fit in `room`, leaving the
        // next page `widow` lines or none.
        let fit = |from: usize, end: usize, taken: usize, parts: &[usize], room: f32| {
            let rem = end - from;
            let mut n = 0;
            while n < rem && cost(from, n + 1, taken, parts) <= room + 0.01 {
                n += 1;
            }
            if n < rem && rem - n < widow {
                n = n.saturating_sub(widow - (rem - n));
            }
            n
        };

        let mut starts_ok = true;
        for k in 0..eligible {
            let (s, e, _) = notes[next_note + k];
            let len = e - s;
            let want = if len < need + widow { len } else { need };
            let c = cost(s, want, 0, &parts);
            if h + c > band + 0.01 {
                starts_ok = false;
                break;
            }
            h += c;
            bump(&mut parts, s);
            new_take[k] = want;
        }
        let mut all_done = true;
        for (i, &(cur, end)) in open.iter().enumerate() {
            let n = fit(cur, end, 0, &parts, band - h);
            if n > 0 {
                h += cost(cur, n, 0, &parts);
                bump(&mut parts, cur);
            }
            open_take[i] = n;
            if cur + n < end {
                all_done = false;
                break;
            }
        }
        if all_done {
            for k in 0..eligible {
                let t = new_take[k];
                if t == 0 {
                    break;
                }
                let (s, e, _) = notes[next_note + k];
                let n = fit(s + t, e, t, &parts, band - h);
                h += cost(s + t, n, t, &parts);
                new_take[k] = t + n;
                if t + n < e - s {
                    break;
                }
            }
        }

        let mut lines = Vec::new();
        for (&(cur, _), &n) in open.iter().zip(open_take.iter()) {
            lines.extend_from_slice(&fl[cur..cur + n]);
        }
        for (k, &n) in new_take.iter().enumerate() {
            let s = notes[next_note + k].0;
            lines.extend_from_slice(&fl[s..s + n]);
        }
        let complete = open.iter().zip(open_take.iter()).all(|(o, t)| o.0 + t >= o.1)
            && (0..eligible).all(|k| new_take[k] >= notes[next_note + k].1 - notes[next_note + k].0);
        NotePlan { open_take, new_take, eligible, starts_ok, lines, height: h, complete }
    }

    /// Paginates `paragraphs` (and optional footnote lines) across one or more [`PageLayoutBox`]es.
    pub fn paginate_section(
        paragraphs: &[ColumnParagraphInput],
        footnote_lines: &[LineBox],
        config: &ColumnFlowConfig,
        content_rect_for_side: impl Fn(SpreadSide) -> PhysicalRect,
    ) -> Vec<PageLayoutBox> {
        Self::paginate_section_streams(
            paragraphs,
            &[(config.footnote_flow_id.as_str(), footnote_lines)],
            config,
            content_rect_for_side,
        )
    }

    /// Like [`Self::paginate_section`], with several footnote streams (for
    /// example expansions and sources). Each stream is its own band at the
    /// foot of the page, in the given order from the top down, with its own
    /// frame (flow id = the stream's id). Every footnote of every stream
    /// starts on the page of its reference.
    pub fn paginate_section_streams(
        paragraphs: &[ColumnParagraphInput],
        streams: &[(&str, &[LineBox])],
        config: &ColumnFlowConfig,
        content_rect_for_side: impl Fn(SpreadSide) -> PhysicalRect,
    ) -> Vec<PageLayoutBox> {
        let items = Self::flatten_paragraphs(paragraphs);
        // Each stream's footnotes: (start, end) of its lines and the body
        // item of its reference.
        let mut per_stream: Vec<Vec<(usize, usize, usize)>> = Vec::new();
        for (_, lines) in streams {
            let anchor = Self::footnote_anchor_items(&items, lines, &config.footnote_anchors);
            let mut v = Vec::new();
            let mut i = 0;
            while i < lines.len() {
                let pid = lines[i].paragraph_id;
                let mut j = i + 1;
                while pid.is_some() && j < lines.len() && lines[j].paragraph_id == pid {
                    j += 1;
                }
                v.push((i, j, anchor[i]));
                i = j;
            }
            per_stream.push(v);
        }
        // All footnotes in one sequence, by the place of their reference;
        // each stream keeps its own order. `footnote_lines` holds their
        // lines in that sequence, `stream_of` the stream of every line.
        let mut footnote_lines: Vec<LineBox> = Vec::new();
        let mut stream_of: Vec<usize> = Vec::new();
        let mut notes: Vec<(usize, usize, usize)> = Vec::new();
        let mut heads = vec![0usize; per_stream.len()];
        loop {
            let pick = (0..per_stream.len())
                .filter(|&k| heads[k] < per_stream[k].len())
                .min_by_key(|&k| (per_stream[k][heads[k]].2, k));
            let Some(k) = pick else { break };
            let (s, e, a) = per_stream[k][heads[k]];
            heads[k] += 1;
            let start = footnote_lines.len();
            footnote_lines.extend_from_slice(&streams[k].1[s..e]);
            stream_of.extend(std::iter::repeat_n(k, e - s));
            notes.push((start, footnote_lines.len(), a));
        }
        let footnote_lines = &footnote_lines[..];
        let band_gap = config.footnote_stream_gap_pt.unwrap_or(config.footnote_config.separator_gap_pt).max(0.0);
        let mut pages: Vec<PageLayoutBox> = Vec::new();
        let mut cursor = 0usize;
        // Footnotes begun on an earlier page and not finished (next line,
        // end), oldest first, and the first footnote not begun yet.
        let mut open: Vec<(usize, usize)> = Vec::new();
        let mut next_note = 0usize;
        let mut current_page_num = config.start_page_num.max(1);

        if items.is_empty() && footnote_lines.is_empty() {
            return pages;
        }

        while cursor < items.len() || !open.is_empty() || next_note < notes.len() {
            // Check forced odd/even parity before opening the page
            if let Some(next_item) = items.get(cursor) {
                let want_odd =
                    next_item.force_odd_page || next_item.break_before == PageBreakMode::OddPage;
                let want_even = next_item.break_before == PageBreakMode::EvenPage;
                if (want_odd && current_page_num.is_multiple_of(2))
                    || (want_even && !current_page_num.is_multiple_of(2))
                {
                    let page_idx = current_page_num - 1;
                    pages.push(PageLayoutBox::blank(
                        page_idx,
                        GematriaEngine::to_hebrew_numeral(current_page_num),
                        config.page_dimensions,
                    ));
                    current_page_num += 1;
                }
            }

            let page_idx = current_page_num - 1;
            let side = if current_page_num % 2 == 1 {
                SpreadSide::Recto
            } else {
                SpreadSide::Verso
            };
            let area = content_rect_for_side(side);

            // Every footnote starts on the page of its reference (Word does
            // the same). Footnotes carried over from earlier pages come first
            // and give way: they are cut shorter so that the footnotes
            // referenced on this page start here. The band the footnotes need
            // shrinks the body, which can move references to the next page,
            // so the page is built again until body and band agree.
            let sep = config.footnote_config.separator_gap_pt;
            let ratio = config.footnote_config.max_height_ratio;
            let cap = if cursor >= items.len() {
                area.height
            } else {
                let by_ratio = if ratio >= 0.999 { area.height } else { area.height * ratio.max(0.0) };
                by_ratio.min(area.height - config.footnote_min_body_pt.max(0.0) - sep).max(0.0)
            };
            let plan_for = |body_end: usize, band: f32| {
                Self::plan_notes(footnote_lines, &stream_of, band_gap, &notes, &open, next_note, body_end.max(cursor + 1), band, &config.footnote_config)
            };
            let mut guess = 0.0f32;
            let mut build: Option<BodyBuild> = None;
            let mut plan: Option<NotePlan> = None;
            let mut settled = false;
            for _ in 0..6 {
                let main_budget_h = if guess > 0.0 {
                    (area.height - guess - sep).max(18.0)
                } else {
                    area.height
                };
                let body = Self::build_body(&items, cursor, area, main_budget_h, config, page_idx, current_page_num);
                let pl = plan_for(body.end, cap);
                let used = pl.height;
                build = Some(body);
                plan = Some(pl);
                if used <= guess + 0.01 {
                    settled = true;
                    break;
                }
                guess = used;
            }
            // The space kept for footnotes can push their references to the
            // next page and leave the band (nearly) empty, or a footnote
            // referenced on the page may find no room to start on it. Then
            // look for the most body the page can take while every footnote
            // referenced on it starts on it; when none fits, the line of the
            // reference moves to the next page.
            let first_ok = plan.as_ref().is_some_and(|p| p.starts_ok);
            let used_now = plan.as_ref().map_or(0.0, |p| p.height);
            let reserved = if guess > 0.0 { guess + sep } else { 0.0 };
            let band_used = if used_now > 0.0 { used_now + sep } else { 0.0 };
            if !settled || !first_ok || reserved - band_used > 4.0 {
                let floor = if first_ok {
                    (area.height - reserved).max(18.0)
                } else {
                    config.footnote_min_body_pt.max(18.0).min(area.height)
                };
                // Like Word, the footnotes come before the body lines after
                // the last reference on the page: those lines are added only
                // while every footnote line due here fits, or the band has
                // reached its limit.
                let try_budget = |budget: f32| {
                    let body = Self::build_body(&items, cursor, area, budget, config, page_idx, current_page_num);
                    let room = (area.height - budget - sep).max(0.0);
                    let band = room.min(cap);
                    let pl = plan_for(body.end, band);
                    let last_ref = notes[next_note..next_note + pl.eligible].iter().map(|n| n.2).filter(|a| *a >= cursor).max();
                    let notes_first = pl.complete || room >= cap - 0.01 || last_ref.is_some_and(|r| body.end <= r + 1);
                    (pl.starts_ok && pl.height <= band + 0.01 && notes_first).then_some((body, pl))
                };
                let mut best = if settled && first_ok { None } else { try_budget(floor) };
                let (mut lo, mut hi) = (floor, area.height);
                if let Some(r) = try_budget(hi) {
                    best = Some(r);
                } else {
                    while hi - lo > 2.0 {
                        let mid = (lo + hi) / 2.0;
                        match try_budget(mid) {
                            Some(r) => {
                                best = Some(r);
                                lo = mid;
                            }
                            None => hi = mid,
                        }
                    }
                }
                if let Some((body, pl)) = best {
                    if !settled || !first_ok || body.end > build.as_ref().map_or(0, |b| b.end) {
                        build = Some(body);
                        plan = Some(pl);
                    }
                }
            }
            let body = build.expect("page built at least once");
            let mut plan = plan.expect("page built at least once");
            // A page with no body left to place and no footnote line on it
            // would repeat for ever: give the footnotes the whole page.
            if body.end == cursor && plan.lines.is_empty() {
                plan = plan_for(body.end, area.height);
            }
            // Still none: a footnote line taller than the page (a picture
            // too large). It goes on alone, past the page's foot, rather
            // than never.
            if body.end == cursor && plan.lines.is_empty() {
                if let Some(&(cur, _)) = open.first() {
                    plan.open_take = vec![0; open.len()];
                    plan.open_take[0] = 1;
                    plan.lines = vec![footnote_lines[cur].clone()];
                } else if next_note < notes.len() {
                    plan.eligible = plan.eligible.max(1);
                    plan.new_take = vec![0; plan.eligible];
                    plan.new_take[0] = 1;
                    plan.lines = vec![footnote_lines[notes[next_note].0].clone()];
                }
                plan.height = plan.lines.iter().map(|l| l.height).sum();
            }
            let mut page_diags = body.diags;
            // Footnotes referenced on this page that could not start on it.
            let started = plan.new_take.iter().filter(|t| **t > 0).count();
            if notes[next_note + started..next_note + plan.eligible]
                .iter()
                .any(|n| n.2 >= cursor && n.2 < body.end)
            {
                page_diags.push(LayoutDiagnostic {
                    code: FOOTNOTE_DEFERRED.to_string(),
                    severity: DiagnosticSeverity::Warning,
                    message: "A footnote referenced on this page starts on a later page.".to_string(),
                    page_index: page_idx,
                    bottom_delta_pt: None,
                    waiver: None,
                });
            }
            // `plan.lines` holds the carried over first, then the new ones:
            // the place of each in `footnote_lines`, for its stream.
            let mut origin: Vec<usize> = Vec::new();
            for (&(cur, _), &n) in open.iter().zip(plan.open_take.iter()) {
                origin.extend(cur..cur + n);
            }
            for (k, &n) in plan.new_take.iter().enumerate() {
                let s = notes[next_note + k].0;
                origin.extend(s..s + n);
            }
            for (o, t) in open.iter_mut().zip(plan.open_take.iter()) {
                o.0 += t;
            }
            for (k, t) in plan.new_take.iter().take(started).enumerate() {
                let (s, e, _) = notes[next_note + k];
                open.push((s + t, e));
            }
            open.retain(|o| o.0 < o.1);
            next_note += started;
            // One frame per stream that has lines here, from the top down,
            // ending at the foot of the page.
            let mut fn_frames: Vec<TextFrameBox> = Vec::new();
            if !plan.lines.is_empty() {
                let mut by_stream: Vec<Vec<LineBox>> = vec![Vec::new(); streams.len().max(1)];
                for (idx, line) in plan.lines.iter().enumerate() {
                    let st = origin.get(idx).and_then(|o| stream_of.get(*o)).copied().unwrap_or(0);
                    let last = by_stream.len() - 1;
                    by_stream[st.min(last)].push(line.clone());
                }
                let gap = config.footnote_config.para_gap_pt.max(0.0);
                let heights: Vec<f32> = by_stream
                    .iter()
                    .map(|ls| DynamicFootnotePaginator::stacked_height(ls, gap))
                    .collect();
                let filled = heights.iter().filter(|h| **h > 0.0).count();
                let total: f32 = heights.iter().sum::<f32>() + band_gap * filled.saturating_sub(1) as f32;
                let mut y = area.y + area.height - total;
                for (st, ls) in by_stream.into_iter().enumerate() {
                    if ls.is_empty() {
                        continue;
                    }
                    let h = heights[st];
                    let id = streams.get(st).map_or(config.footnote_flow_id.as_str(), |s| s.0);
                    let sl = DynamicFootnotePaginator::slice_for_allocated_band(&ls, f32::MAX, &config.footnote_config);
                    fn_frames.push(TextFrameBox {
                        frame_id: format!("frame_{}_footnote_{}", current_page_num, id),
                        flow_id: id.to_string(),
                        rect: PhysicalRect::new(area.x, y, area.width, h),
                        lines: sl.placed_lines,
                    });
                    y += h + band_gap;
                }
            }
            cursor = body.end;
            let mut page_frames = body.frames;
            let page_rules = body.rules;
            let page_images = body.images;
            let page_ornaments = body.ornaments;

            page_frames.extend(fn_frames);

            let mut page = PageLayoutBox::new(
                page_idx,
                GematriaEngine::to_hebrew_numeral(current_page_num),
                config.page_dimensions,
                page_frames,
                None,
            );
            page.column_rules = page_rules;
            page.diagnostics = page_diags;
            page.images = page_images;
            page.ornaments = page_ornaments;
            pages.push(page);
            current_page_num += 1;
        }

        pages
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::LineBox;

    fn make_line(idx: usize, para_id: NodeId, h: f32, text: &str) -> LineBox {
        LineBox {
            line_index: idx,
            paragraph_id: Some(para_id),
            baseline_y: h,
            height: h,
            width: 150.0,
            x_offset: 0.0,
            is_drop_cap: false,
            glyphs: Vec::new(),
            text: text.to_string(),
            is_rtl: true,
            fonts: vec!["Noto Serif Hebrew".to_string()],
            ..Default::default()
        }
    }

    fn make_para(p_idx: usize, lines_count: usize, line_h: f32) -> ColumnParagraphInput {
        let pid = NodeId::new();
        let lines = (0..lines_count)
            .map(|i| make_line(i, pid, line_h, "שורה לדוגמה בעמודה"))
            .collect();
        ColumnParagraphInput {
            section_idx: 0,
            paragraph_idx: p_idx,
            paragraph_id: Some(pid),
            flow_id: "main".to_string(),
            lines,
            space_before_pt: 0.0,
            space_after_pt: 0.0,
            keep_with_next: false,
            keep_together: false,
            may_end_column: false,
            orphan_control: 2,
            hard_orphan: false,
            widow_control: 2,
            break_before: PageBreakMode::Auto,
            force_odd_page: false,
            column_span: ColumnSpanMode::SingleColumn,
            is_rtl: true,
            alignment: TextAlignment::Right,
            image: None,
            ornament: None,
        }
    }


    #[test]
    fn a_group_of_headings_is_never_cut_between_pages() {
        // A siman, its subject and a sub-heading, at every height near the
        // bottom of the page, with every mix of headings across the columns:
        // the headings and the first lines of their text share one page.
        let area = PhysicalRect::new(40.0, 40.0, 340.0, 200.0);
        let span_mixes = [[true, true, false], [false, false, false], [true, false, false], [true, true, true]];
        for filler in 16..30 {
            for cols in [1u8, 2] {
                for span_above in [false, true] {
                    for spans in span_mixes {
                        let mut above = make_para(0, filler, 14.0);
                        if span_above {
                            above = make_para(0, filler / 2, 14.0);
                            above.column_span = ColumnSpanMode::SpanAllColumns;
                        }
                        let mut paras = vec![above];
                        for (i, span) in spans.iter().enumerate() {
                            let mut h = make_para(1 + i, 1, 20.0);
                            h.keep_with_next = true;
                            h.space_before_pt = 6.0;
                            if *span {
                                h.column_span = ColumnSpanMode::SpanAllColumns;
                            }
                            paras.push(h);
                        }
                        paras.push(make_para(4, 12, 14.0));
                        let cfg = ColumnFlowConfig {
                            column_count: cols,
                            column_gutter_pt: 16.0,
                            column_distribution: ColumnDistributionMode::Balanced,
                            ..Default::default()
                        };
                        let pages = ContinuousColumnPaginator::paginate_section(&paras, &[], &cfg, |_| area);
                        let page_of = |id: Option<NodeId>| {
                            pages
                                .iter()
                                .position(|pg| pg.frames.iter().any(|f| f.lines.iter().any(|l| l.paragraph_id == id)))
                                .unwrap()
                        };
                        let first = page_of(paras[1].paragraph_id);
                        for p in &paras[2..] {
                            assert_eq!(page_of(p.paragraph_id), first, "filler {filler}, {cols} cols, spans {spans:?}, span above {span_above}");
                        }
                        let text_lines = pages[first]
                            .frames
                            .iter()
                            .flat_map(|f| f.lines.iter())
                            .filter(|l| l.paragraph_id == paras[4].paragraph_id)
                            .count();
                        assert!(text_lines >= 2, "filler {filler}, {cols} cols, spans {spans:?}: {text_lines} text lines under the headings");
                    }
                }
            }
        }
    }

    #[test]
    fn rtl_column_zero_is_rightmost_and_enforces_min_width() {
        let area = PhysicalRect::new(40.0, 50.0, 320.0, 500.0);
        let rtl_cols = ColumnGeometry::compute(area, 2, 20.0, true);
        assert_eq!(rtl_cols.len(), 2);
        assert!(
            rtl_cols[0].x > rtl_cols[1].x,
            "In RTL, column 0 must be to the right of column 1: {:?}",
            rtl_cols
        );
        assert!((rtl_cols[0].width - 150.0).abs() < 1e-3);

        let ltr_cols = ColumnGeometry::compute(area, 2, 20.0, false);
        assert!(ltr_cols[0].x < ltr_cols[1].x);

        // Request 6 columns on 120pt -> reduced so each column >= 36pt
        let narrow =
            ColumnGeometry::compute(PhysicalRect::new(0.0, 0.0, 120.0, 400.0), 6, 12.0, true);
        assert!(narrow.len() < 6);
        assert!(narrow[0].width >= MIN_COLUMN_WIDTH_PT - 1e-3);
    }

    #[test]
    fn sequential_vs_balanced_column_distribution() {
        let paras = vec![make_para(0, 6, 14.0)];
        let area = PhysicalRect::new(40.0, 40.0, 340.0, 400.0);

        // Sequential puts all 6 lines into column 0 because column 0 can hold 400pt
        let seq_cfg = ColumnFlowConfig {
            column_count: 2,
            column_gutter_pt: 16.0,
            column_distribution: ColumnDistributionMode::Sequential,
            draw_column_rule: true,
            ..Default::default()
        };
        let seq_pages =
            ContinuousColumnPaginator::paginate_section(&paras, &[], &seq_cfg, |_| area);
        assert_eq!(seq_pages.len(), 1);
        assert_eq!(seq_pages[0].frames.len(), 1);
        assert_eq!(seq_pages[0].frames[0].lines.len(), 6);

        // Balanced splits evenly (3 + 3) across column 0 and column 1 within 2.0pt delta
        let bal_cfg = ColumnFlowConfig {
            column_count: 2,
            column_gutter_pt: 16.0,
            column_distribution: ColumnDistributionMode::Balanced,
            draw_column_rule: true,
            ..Default::default()
        };
        let bal_pages =
            ContinuousColumnPaginator::paginate_section(&paras, &[], &bal_cfg, |_| area);
        assert_eq!(bal_pages.len(), 1);
        assert_eq!(bal_pages[0].frames.len(), 2);
        assert_eq!(bal_pages[0].frames[0].lines.len(), 3);
        assert_eq!(bal_pages[0].frames[1].lines.len(), 3);
        assert!(bal_pages[0]
            .diagnostics
            .iter()
            .all(|d| d.severity == DiagnosticSeverity::Info));
        assert_eq!(bal_pages[0].column_rules.len(), 1);
    }

    #[test]
    fn balance_solver_micro_leads_under_2pt_and_warns_above_2pt() {
        let area = PhysicalRect::new(40.0, 40.0, 340.0, 400.0);
        // Case 1: Unequal line heights (14, 14, 15.5) vs (14, 14, 14) -> raw delta 1.5pt <= 2pt, Stage 4 aligns without error warning
        let pid_a = NodeId::new();
        let pid_b = NodeId::new();
        let p_a = ColumnParagraphInput {
            lines: vec![
                make_line(0, pid_a, 14.0, "א"),
                make_line(1, pid_a, 14.0, "ב"),
                make_line(2, pid_a, 15.5, "ג"),
            ],
            ..make_para(0, 0, 14.0)
        };
        let p_b = ColumnParagraphInput {
            lines: vec![
                make_line(0, pid_b, 14.0, "ד"),
                make_line(1, pid_b, 14.0, "ה"),
                make_line(2, pid_b, 14.0, "ו"),
            ],
            ..make_para(1, 0, 14.0)
        };
        let cfg = ColumnFlowConfig {
            column_count: 2,
            column_gutter_pt: 16.0,
            column_distribution: ColumnDistributionMode::Balanced,
            ..Default::default()
        };
        let pages_ok =
            ContinuousColumnPaginator::paginate_section(&[p_a, p_b], &[], &cfg, |_| area);
        assert_eq!(pages_ok.len(), 1);
        assert!(
            !pages_ok[0]
                .diagnostics
                .iter()
                .any(|d| d.code == "COLUMN_BALANCE_DELTA_EXCEEDED"),
            "Delta <= 2pt must not trigger exceeded diagnostic: {:?}",
            pages_ok[0].diagnostics
        );

        // Case 2: Large keep-together block (40pt * 3 = 120pt) + short 2nd paragraph (14pt * 2 = 28pt) -> delta >> 2pt -> diagnostic
        let mut big = make_para(0, 3, 40.0);
        big.keep_together = true;
        let mut small = make_para(1, 2, 14.0);
        small.keep_together = true;
        let pages_warn =
            ContinuousColumnPaginator::paginate_section(&[big, small], &[], &cfg, |_| area);
        assert!(
            pages_warn[0]
                .diagnostics
                .iter()
                .any(|d| d.code == "COLUMN_BALANCE_DELTA_EXCEEDED"
                    && d.severity == DiagnosticSeverity::Warning),
            "Expected COLUMN_BALANCE_DELTA_EXCEEDED warning when residual delta > 2.0pt"
        );
    }

    #[test]
    fn closing_band_with_odd_lines_is_not_spread_but_flagged() {
        // Five lines that end the text, in two columns: three and two. The
        // second column keeps its lines on the first one's baselines.
        let area = PhysicalRect::new(40.0, 40.0, 340.0, 400.0);
        let cfg = ColumnFlowConfig {
            column_count: 2,
            column_gutter_pt: 16.0,
            column_distribution: ColumnDistributionMode::Balanced,
            ..Default::default()
        };
        let pages = ContinuousColumnPaginator::paginate_section(&[make_para(0, 5, 14.0)], &[], &cfg, |_| area);
        assert_eq!(pages.len(), 1);
        let f = &pages[0].frames;
        assert_eq!((f[0].lines.len(), f[1].lines.len()), (3, 2));
        for (a, b) in f[0].lines.iter().zip(f[1].lines.iter()) {
            assert!((a.baseline_y - b.baseline_y).abs() < 0.01, "baselines differ: {} vs {}", a.baseline_y, b.baseline_y);
        }
        let d = &pages[0].diagnostics;
        assert!(d.iter().any(|d| d.code == "COLUMN_BALANCE_DELTA_EXCEEDED"), "{d:?}");
        assert!(d.iter().any(|d| d.code == COLUMN_CLOSING_ODD), "{d:?}");
    }

    #[test]
    fn closing_band_splits_a_strict_paragraph_rather_than_leave_columns_far_apart() {
        // 3 + 4 + 2 lines that end the text; the middle paragraph asks for
        // three lines at the foot of a column, which would leave 3 and 6.
        let area = PhysicalRect::new(40.0, 40.0, 340.0, 400.0);
        let cfg = ColumnFlowConfig {
            column_count: 2,
            column_gutter_pt: 16.0,
            column_distribution: ColumnDistributionMode::Balanced,
            ..Default::default()
        };
        let mut mid = make_para(1, 4, 14.0);
        mid.orphan_control = 3;
        mid.hard_orphan = true;
        let pages = ContinuousColumnPaginator::paginate_section(&[make_para(0, 3, 14.0), mid, make_para(2, 2, 14.0)], &[], &cfg, |_| area);
        let f = &pages[0].frames;
        assert_eq!((f[0].lines.len(), f[1].lines.len()), (5, 4));
    }

    #[test]
    fn mixed_span_all_columns_and_footnotes_compose_on_same_page() {
        let area = PhysicalRect::new(40.0, 40.0, 360.0, 420.0);
        let mut title = make_para(0, 1, 24.0);
        title.column_span = ColumnSpanMode::SpanAllColumns;
        let body = make_para(1, 4, 14.0);
        let tail = make_para(2, 1, 18.0);
        let mut tail_span = tail;
        tail_span.column_span = ColumnSpanMode::SpanAllColumns;

        let fn_pid = NodeId::new();
        let fn_lines = vec![
            make_line(0, fn_pid, 11.0, "הערה א"),
            make_line(1, fn_pid, 11.0, "הערה ב"),
        ];

        let cfg = ColumnFlowConfig {
            column_count: 2,
            column_gutter_pt: 16.0,
            column_distribution: ColumnDistributionMode::Balanced,
            draw_column_rule: true,
            ..Default::default()
        };
        let pages = ContinuousColumnPaginator::paginate_section(
            &[title, body, tail_span],
            &fn_lines,
            &cfg,
            |_| area,
        );
        assert_eq!(pages.len(), 1);
        // Should contain: full-width header + 2 balanced body columns + full-width footer + footnote frame = 5 frames!
        assert_eq!(pages[0].frames.len(), 5);
        assert!((pages[0].frames[0].rect.width - 360.0).abs() < 1e-3);
        assert!(pages[0].frames[1].rect.x > pages[0].frames[2].rect.x);
        assert!((pages[0].frames[3].rect.width - 360.0).abs() < 1e-3);
        assert!(pages[0].frames[3].rect.y > pages[0].frames[1].rect.y);
        assert!(pages[0].frames[4].frame_id.contains("_footnote_notes"));
        // Column rule should cover only the 2-column middle band (not the SpanAllColumns header!)
        assert_eq!(pages[0].column_rules.len(), 1);
        let rule = pages[0].column_rules[0];
        assert!(rule.1 >= pages[0].frames[1].rect.y - 0.1);
        assert!(rule.3 <= pages[0].frames[3].rect.y + 0.1);
    }

    #[test]
    fn a_footnote_line_taller_than_the_page_still_comes_out() {
        // A footnote's picture higher than the whole page: it is set on a
        // page of its own, past the page's foot, instead of never.
        let area = PhysicalRect::new(40.0, 40.0, 300.0, 200.0);
        let anchor = make_para(0, 3, 10.0);
        let anchor_pid = anchor.paragraph_id.unwrap();
        let fn_pid = NodeId::new();
        let fn_lines = vec![make_line(0, fn_pid, 10.0, "הערה"), make_line(1, fn_pid, 500.0, ""), make_line(2, fn_pid, 10.0, "")];
        let mut cfg = ColumnFlowConfig { column_count: 1, ..Default::default() };
        cfg.footnote_anchors.insert(fn_pid, (anchor_pid, 0));
        let pages = ContinuousColumnPaginator::paginate_section(&[anchor], &fn_lines, &cfg, |_| area);
        assert!(pages.len() <= 6, "{} pages", pages.len());
        let total_notes: usize = pages.iter().flat_map(|p| &p.frames).filter(|f| f.flow_id == "notes").map(|f| f.lines.len()).sum();
        assert_eq!(total_notes, 3, "every line of the footnote is set");
    }

    #[test]
    fn space_kept_for_a_long_footnote_does_not_empty_the_page() {
        // A long footnote referenced near the bottom of the page: keeping its
        // band moves the reference to the next page, and the page used to be
        // left with an empty band at its bottom.
        let area = PhysicalRect::new(40.0, 40.0, 300.0, 200.0);
        let before = make_para(0, 16, 10.0);
        let anchor = make_para(1, 1, 10.0);
        let after = make_para(2, 30, 10.0);
        let anchor_pid = anchor.paragraph_id.unwrap();
        let fn_pid = NodeId::new();
        let fn_lines: Vec<LineBox> = (0..20).map(|i| make_line(i, fn_pid, 10.0, "הערה ארוכה")).collect();
        let mut cfg = ColumnFlowConfig { column_count: 1, ..Default::default() };
        cfg.footnote_anchors.insert(fn_pid, (anchor_pid, 0));
        let pages = ContinuousColumnPaginator::paginate_section(&[before, anchor, after], &fn_lines, &cfg, |_| area);
        let first = &pages[0];
        let body_lines: usize = first.frames.iter().filter(|f| f.flow_id != "notes").map(|f| f.lines.len()).sum();
        let notes = first.frames.iter().find(|f| f.flow_id == "notes").expect("the footnote starts on the page of its reference");
        assert!(body_lines >= 17, "the reference stays on the first page, got {body_lines} body lines");
        assert!(notes.lines.len() >= 2 && notes.lines.len() < 20, "the footnote continues on the next page: {} body, {} note lines, {} pages", body_lines, notes.lines.len(), pages.len());
        let used = body_lines as f32 * 10.0 + notes.rect.height;
        assert!(used >= 180.0, "the page is (nearly) full, used {used} of 200");
        let body_bottom = first.frames.iter().filter(|f| f.flow_id != "notes").map(|f| f.rect.y + f.lines.len() as f32 * 10.0).fold(0.0f32, f32::max);
        assert!(body_bottom <= notes.rect.y + 0.01, "body and footnotes do not overlap");
        let total_notes: usize = pages.iter().flat_map(|p| &p.frames).filter(|f| f.flow_id == "notes").map(|f| f.lines.len()).sum();
        assert_eq!(total_notes, 20);
    }

    #[test]
    fn every_footnote_starts_on_the_page_of_its_reference() {
        // Three long footnotes referenced close to each other: each starts on
        // the page of its reference, the ones carried over come first and
        // give way, and every line is set once, in order.
        let area = PhysicalRect::new(40.0, 40.0, 300.0, 200.0);
        for (ratio, min_body, note_len, refs) in [
            (1.0f32, 40.0f32, 30usize, [1usize, 9, 17]),
            (1.0, 40.0, 50, [2, 6, 10]),
            (0.4, 0.0, 30, [1, 13, 25]),
            (0.5, 0.0, 12, [3, 4, 5]),
        ] {
            let paras: Vec<ColumnParagraphInput> = (0..60).map(|i| make_para(i, 1, 10.0)).collect();
            let mut cfg = ColumnFlowConfig { column_count: 1, footnote_min_body_pt: min_body, ..Default::default() };
            cfg.footnote_config.max_height_ratio = ratio;
            let mut fn_lines = Vec::new();
            let mut fn_ids = Vec::new();
            for r in refs {
                let fid = NodeId::new();
                cfg.footnote_anchors.insert(fid, (paras[r].paragraph_id.unwrap(), 0));
                fn_ids.push(fid);
                fn_lines.extend((0..note_len).map(|i| make_line(i, fid, 10.0, &format!("{i}"))));
            }
            let pages = ContinuousColumnPaginator::paginate_section(&paras, &fn_lines, &cfg, |_| area);
            let page_of = |pid: NodeId, notes: bool| {
                pages.iter().position(|p| p.frames.iter().any(|f| (f.flow_id == "notes") == notes && f.lines.iter().any(|l| l.paragraph_id == Some(pid))))
            };
            for (k, r) in refs.iter().enumerate() {
                let ref_page = page_of(paras[*r].paragraph_id.unwrap(), false);
                assert_eq!(page_of(fn_ids[k], true), ref_page, "ratio {ratio}, note {k} starts on the page of its reference");
            }
            for fid in &fn_ids {
                let texts: Vec<String> = pages.iter().flat_map(|p| &p.frames).filter(|f| f.flow_id == "notes").flat_map(|f| &f.lines).filter(|l| l.paragraph_id == Some(*fid)).map(|l| l.text.clone()).collect();
                let want: Vec<String> = (0..note_len).map(|i| format!("{i}")).collect();
                assert_eq!(texts, want, "ratio {ratio}: every line once, in order");
            }
            for p in &pages {
                let body: usize = p.frames.iter().filter(|f| f.flow_id != "notes").map(|f| f.lines.len()).sum();
                if let Some(n) = p.frames.iter().find(|f| f.flow_id == "notes") {
                    assert!(body as f32 * 10.0 <= n.rect.y - area.y + 0.01, "ratio {ratio}: body and footnotes do not overlap on page {}", p.page_index);
                    if p.page_index + 1 < pages.len() && body > 0 {
                        assert!(n.rect.height <= area.height * ratio + 0.01, "ratio {ratio}: the band keeps its limit");
                    }
                }
            }
            let body_total: usize = pages.iter().flat_map(|p| &p.frames).filter(|f| f.flow_id != "notes").map(|f| f.lines.len()).sum();
            assert_eq!(body_total, 60);
        }
    }

    #[test]
    fn two_footnote_streams_each_start_on_the_page_of_their_reference() {
        // Expansions and sources: each footnote of each stream starts on the
        // page of its reference, the expansions band sits above the sources
        // band, every line is set once in order, nothing overlaps, and the
        // body columns stay even.
        let area = PhysicalRect::new(40.0, 40.0, 300.0, 300.0);
        for (cols, a_len, b_len, a_refs, b_refs) in [
            (1u8, 6usize, 3usize, [2usize, 20, 41], [2usize, 21, 60]),
            (2, 14, 4, [5, 30, 31], [6, 30, 90]),
            (2, 40, 25, [3, 50, 51], [4, 52, 100]),
        ] {
            let paras: Vec<ColumnParagraphInput> = (0..120).map(|i| make_para(i, 1, 10.0)).collect();
            let mut cfg = ColumnFlowConfig { column_count: cols, ..Default::default() };
            cfg.footnote_config.separator_gap_pt = 6.0;
            cfg.footnote_config.para_gap_pt = 2.0;
            let mut streams_lines: Vec<(Vec<LineBox>, Vec<NodeId>)> = Vec::new();
            for (refs, len) in [(a_refs, a_len), (b_refs, b_len)] {
                let mut lines = Vec::new();
                let mut ids = Vec::new();
                for r in refs {
                    let fid = NodeId::new();
                    cfg.footnote_anchors.insert(fid, (paras[r].paragraph_id.unwrap(), 0));
                    ids.push(fid);
                    lines.extend((0..len).map(|i| make_line(i, fid, 10.0, &format!("{i}"))));
                }
                streams_lines.push((lines, ids));
            }
            let streams: Vec<(&str, &[LineBox])> = vec![("notes", &streams_lines[0].0[..]), ("sources", &streams_lines[1].0[..])];
            let pages = ContinuousColumnPaginator::paginate_section_streams(&paras, &streams, &cfg, |_| area);
            let is_note = |id: &str| id == "notes" || id == "sources";
            let page_of = |pid: NodeId, flow: Option<&str>| {
                pages.iter().position(|p| {
                    p.frames.iter().any(|f| match flow {
                        Some(fl) => f.flow_id == fl,
                        None => !is_note(&f.flow_id),
                    } && f.lines.iter().any(|l| l.paragraph_id == Some(pid)))
                })
            };
            for (si, (flow, refs, len)) in [("notes", a_refs, a_len), ("sources", b_refs, b_len)].into_iter().enumerate() {
                for (k, r) in refs.iter().enumerate() {
                    let fid = streams_lines[si].1[k];
                    assert_eq!(page_of(fid, Some(flow)), page_of(paras[*r].paragraph_id.unwrap(), None), "cols {cols}: {flow} {k} starts on the page of its reference");
                    let texts: Vec<String> = pages.iter().flat_map(|p| &p.frames).filter(|f| f.flow_id == flow).flat_map(|f| &f.lines).filter(|l| l.paragraph_id == Some(fid)).map(|l| l.text.clone()).collect();
                    assert_eq!(texts, (0..len).map(|i| format!("{i}")).collect::<Vec<_>>(), "cols {cols}: {flow} {k} every line once, in order");
                }
            }
            for p in &pages {
                let a = p.frames.iter().find(|f| f.flow_id == "notes");
                let b = p.frames.iter().find(|f| f.flow_id == "sources");
                let body_bottom = p.frames.iter().filter(|f| !is_note(&f.flow_id)).map(|f| f.rect.y + f.lines.len() as f32 * 10.0).fold(area.y, f32::max);
                let top = [a, b].iter().flatten().map(|f| f.rect.y).fold(f32::MAX, f32::min);
                assert!(body_bottom <= top + 0.01, "cols {cols}: body above the notes on page {}", p.page_index);
                if let (Some(a), Some(b)) = (a, b) {
                    assert!(a.rect.y + a.rect.height + 6.0 <= b.rect.y + 0.01, "cols {cols}: expansions above sources, apart");
                }
                if let Some(last) = [a, b].iter().flatten().map(|f| f.rect.y + f.rect.height).reduce(f32::max) {
                    assert!((last - (area.y + area.height)).abs() < 0.01, "cols {cols}: the notes end at the foot of the page");
                }
                if cols == 2 && p.page_index + 1 < pages.len() {
                    let body: Vec<usize> = p.frames.iter().filter(|f| !is_note(&f.flow_id)).map(|f| f.lines.len()).collect();
                    if body.len() == 2 {
                        assert!(body[0].abs_diff(body[1]) <= 1, "cols {cols}: even columns on page {}: {body:?}", p.page_index);
                    }
                }
            }
            let body_total: usize = pages.iter().flat_map(|p| &p.frames).filter(|f| !is_note(&f.flow_id)).map(|f| f.lines.len()).sum();
            assert_eq!(body_total, 120);
        }
    }

    /// A heading that falls at the bottom of the first column moves to the
    /// second and leaves the first a line short. Allowed to end the column,
    /// it stays there and both columns end on the same line.
    #[test]
    fn heading_allowed_to_end_a_column_keeps_columns_even() {
        let area = PhysicalRect::new(40.0, 40.0, 340.0, 100.0);
        let cfg = ColumnFlowConfig {
            column_count: 2,
            column_gutter_pt: 16.0,
            column_distribution: ColumnDistributionMode::Balanced,
            ..Default::default()
        };
        let run = |allow: bool| {
            let before = make_para(0, 9, 10.0);
            let mut head = make_para(1, 1, 10.0);
            head.keep_with_next = true;
            head.may_end_column = allow;
            let after = make_para(2, 30, 10.0);
            let head_id = head.paragraph_id;
            let pages = ContinuousColumnPaginator::paginate_section(&[before, head, after], &[], &cfg, |_| area);
            let counts: Vec<usize> = pages[0].frames.iter().map(|f| f.lines.len()).collect();
            let first_ends_on_head = pages[0].frames[0].lines.last().and_then(|l| l.paragraph_id) == head_id;
            (counts, first_ends_on_head)
        };
        let (counts, on_head) = run(false);
        assert_eq!(counts, vec![9, 10], "by default the heading opens the second column");
        assert!(!on_head);
        let (counts, on_head) = run(true);
        assert_eq!(counts, vec![10, 10], "allowed, the heading ends the first column");
        assert!(on_head);
    }

    /// Allowed to end a column, a heading still never ends a page.
    #[test]
    fn heading_allowed_to_end_a_column_never_ends_the_page() {
        let area = PhysicalRect::new(40.0, 40.0, 340.0, 100.0);
        let cfg = ColumnFlowConfig {
            column_count: 2,
            column_gutter_pt: 16.0,
            column_distribution: ColumnDistributionMode::Balanced,
            ..Default::default()
        };
        let before = make_para(0, 19, 10.0);
        let mut head = make_para(1, 1, 10.0);
        head.keep_with_next = true;
        head.may_end_column = true;
        let head_id = head.paragraph_id;
        let after = make_para(2, 30, 10.0);
        let pages = ContinuousColumnPaginator::paginate_section(&[before, head, after], &[], &cfg, |_| area);
        let last = pages[0].frames.iter().filter(|f| !f.lines.is_empty()).last().unwrap();
        assert_ne!(last.lines.last().and_then(|l| l.paragraph_id), head_id);
    }
}
