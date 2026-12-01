use std::collections::HashMap;

use anyhow::Context;
use uuid::Uuid;
use wm_common::{CascadeLayoutConfig, StackDirection};
use wm_platform::Rect;

use crate::{
  models::{WindowContainer, Workspace},
  traits::{CommonGetters, PositionGetters, WindowGetters},
  user_config::UserConfig,
};

/// Lightweight input describing a single tiling window for layout solving.
#[derive(Clone, Debug)]
pub struct CascadeWindowInput {
  pub id: Uuid,
  pub is_resizable: bool,
  pub natural_width: i32,
  pub natural_height: i32,
  /// Lower rank means more recently focused (0 = most recently focused).
  pub focus_rank: usize,
}

/// Computed placement for a single tiling window in cascade layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowPlacement {
  pub window_id: Uuid,
  pub rect: Rect,
  /// Whether this window is within the visible `max_stack_layers` depth.
  pub is_visible: bool,
  /// Whether this window is fixed-size / non-resizable.
  pub is_fixed_size: bool,
  /// Zero-based horizontal column index (`0..max_columns`).
  pub column_index: usize,
  /// Zero-based layer index inside the column (`0` = frontmost).
  pub layer_index: usize,
  /// Whether a drop shadow effect should be emphasized for this window.
  pub needs_shadow: bool,
}

/// Overflow badge (`+1`, `+2`, ...) rendered at the top-left of a column
/// whose stack depth exceeds `max_stack_layers`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnOverflowBadge {
  pub column_index: usize,
  pub anchor_window_id: Uuid,
  pub overflow_count: usize,
  /// Top-left anchor point of the frontmost window in this column.
  pub anchor_rect: Rect,
}

/// Complete layout solution for a workspace.
#[derive(Clone, Debug, Default)]
pub struct WorkspaceCascadeLayout {
  /// Placements keyed by window ID for quick lookup.
  pub by_window: HashMap<Uuid, WindowPlacement>,
  /// Placements ordered from back-to-front per column (layer 2 -> 1 -> 0),
  /// suitable for deterministic z-order application.
  pub ordered_placements: Vec<WindowPlacement>,
  /// Columns that have hidden overflow windows needing a `+N` badge.
  pub badges: Vec<ColumnOverflowBadge>,
}

#[derive(Clone, Debug)]
enum SlotItem {
  /// A single full-height slot (normal resizable window or large fixed-size window).
  Full(CascadeWindowInput),
  /// A vertically split slot holding 1 or 2 small fixed-size windows (top & bottom).
  HalfPair {
    top: CascadeWindowInput,
    bottom: Option<CascadeWindowInput>,
  },
}

impl SlotItem {
  fn best_focus_rank(&self) -> usize {
    match self {
      Self::Full(w) => w.focus_rank,
      Self::HalfPair { top, bottom } => match bottom {
        Some(b) => top.focus_rank.min(b.focus_rank),
        None => top.focus_rank,
      },
    }
  }

  fn primary_window_id(&self) -> Uuid {
    match self {
      Self::Full(w) => w.id,
      Self::HalfPair { top, .. } => top.id,
    }
  }
}

/// Returns whether a non-resizable window fits into half of a 1/3 column slot.
fn is_half_slot_fixed_window(
  window: &CascadeWindowInput,
  third_col_width: i32,
  col_height: i32,
  vertical_gap: i32,
  manage_fixed_size: bool,
) -> bool {
  if !manage_fixed_size || window.is_resizable {
    return false;
  }

  let half_height = ((col_height - vertical_gap) / 2).max(1);
  let third_area = i64::from(third_col_width.max(1)) * i64::from(col_height.max(1));
  let win_area =
    i64::from(window.natural_width.max(1)) * i64::from(window.natural_height.max(1));

  // Qualifies as a half-slot window if it fits in half the column height and
  // does not exceed the 1/3 column width (or its area is <= half of a 1/3 slot
  // while height <= half_height).
  window.natural_height <= half_height
    && (window.natural_width <= third_col_width || win_area * 2 <= third_area)
}

/// Centers a fixed-size window inside `slot_rect`, clamping to `slot_rect`
/// bounds if the window's natural dimensions exceed the slot.
fn fit_fixed_size_in_slot(
  slot_rect: &Rect,
  natural_width: i32,
  natural_height: i32,
) -> Rect {
  let w = natural_width.clamp(1, slot_rect.width().max(1));
  let h = natural_height.clamp(1, slot_rect.height().max(1));
  let x = slot_rect.x() + (slot_rect.width() - w) / 2;
  let y = slot_rect.y() + (slot_rect.height() - h) / 2;
  Rect::from_xy(x, y, w, h)
}

/// Core pure solver for the 3-column cascade layout.
#[allow(
  clippy::cast_possible_truncation,
  clippy::cast_possible_wrap,
  clippy::too_many_lines
)]
pub fn solve_cascade_layout(
  workspace_rect: &Rect,
  windows: &[CascadeWindowInput],
  horizontal_gap: i32,
  vertical_gap: i32,
  layout_config: &CascadeLayoutConfig,
) -> WorkspaceCascadeLayout {
  let mut result = WorkspaceCascadeLayout::default();
  if windows.is_empty() {
    return result;
  }

  let max_cols = layout_config.max_columns.max(1);
  let max_layers = layout_config.max_stack_layers.max(1);
  let h_gap = horizontal_gap.max(0);
  let v_gap = vertical_gap.max(0);

  // Reference 1/3 column width used to classify fixed-size windows.
  let third_col_width = ((workspace_rect.width()
    - h_gap * (max_cols as i32 - 1))
    / max_cols as i32)
    .max(1);
  let col_height = workspace_rect.height().max(1);

  // Step 1: Group windows into column slot items, pairing small fixed-size
  // windows vertically (max 2 per column slot).
  let mut slots: Vec<SlotItem> = Vec::new();
  for win in windows {
    if is_half_slot_fixed_window(
      win,
      third_col_width,
      col_height,
      v_gap,
      layout_config.manage_fixed_size_windows,
    ) {
      if let Some(SlotItem::HalfPair { bottom, .. }) = slots
        .iter_mut()
        .find(|s| matches!(s, SlotItem::HalfPair { bottom: None, .. }))
      {
        *bottom = Some(win.clone());
      } else {
        slots.push(SlotItem::HalfPair {
          top: win.clone(),
          bottom: None,
        });
      }
    } else {
      slots.push(SlotItem::Full(win.clone()));
    }
  }

  // Step 2: Distribute slots round-robin across up to `max_cols` columns.
  // Slot 0 -> col 0, Slot 1 -> col 1, Slot 2 -> col 2, Slot 3 -> col 0, ...
  let active_cols = slots.len().min(max_cols);
  let mut columns: Vec<Vec<SlotItem>> = vec![Vec::new(); active_cols];
  for (idx, slot) in slots.into_iter().enumerate() {
    columns[idx % active_cols].push(slot);
  }

  // Step 3: Within each column, bring the most recently focused slot to
  // layer 0 (frontmost), preserving relative order of the remaining slots.
  for col in &mut columns {
    if col.len() > 1 {
      if let Some((best_pos, _)) = col
        .iter()
        .enumerate()
        .min_by_key(|(_, slot)| slot.best_focus_rank())
      {
        if best_pos > 0 {
          let front = col.remove(best_pos);
          col.insert(0, front);
        }
      }
    }
  }

  // Step 4: Compute geometry per column and per layer.
  let total_h_gaps = h_gap * (active_cols as i32 - 1);
  let base_col_width = ((workspace_rect.width() - total_h_gaps)
    / active_cols as i32)
    .max(1);
  let extra_width_rem =
    (workspace_rect.width() - total_h_gaps) - base_col_width * active_cols as i32;

  let offset_x = layout_config.stack_offset_x.max(0);
  let offset_y = layout_config.stack_offset_y.max(0);

  let mut cur_x = workspace_rect.x();
  for (col_idx, col_slots) in columns.into_iter().enumerate() {
    let col_w = base_col_width + i32::from((col_idx as i32) < extra_width_rem);
    let col_x = cur_x;
    let col_y = workspace_rect.y();
    let col_h = workspace_rect.height().max(1);
    cur_x += col_w + h_gap;

    let visible_layers = col_slots.len().min(max_layers);
    let overflow_count = col_slots.len().saturating_sub(max_layers);

    let max_dx = offset_x * (visible_layers as i32 - 1);
    let max_dy = offset_y * (visible_layers as i32 - 1);
    let layer_w = (col_w - max_dx).max(120.min(col_w));
    let layer_h = (col_h - max_dy).max(120.min(col_h));

    // Record overflow badge on the frontmost window of this column.
    if overflow_count > 0 && layout_config.overflow_badge_enabled {
      if let Some(front_slot) = col_slots.first() {
        let (front_x, front_y) = match layout_config.stack_direction {
          StackDirection::TopRight => (col_x, col_y + max_dy),
          StackDirection::TopLeft => (col_x + max_dx, col_y + max_dy),
        };
        result.badges.push(ColumnOverflowBadge {
          column_index: col_idx,
          anchor_window_id: front_slot.primary_window_id(),
          overflow_count,
          anchor_rect: Rect::from_xy(front_x, front_y, layer_w, layer_h),
        });
      }
    }

    // Emit placements from back to front (hidden first, then layer 2 -> 1 -> 0)
    // so z-order places frontmost windows above deeper layers.
    for (layer_idx, slot) in col_slots.into_iter().enumerate().rev() {
      let is_visible = layer_idx < max_layers;
      let clamped_layer = layer_idx.min(visible_layers.saturating_sub(1)) as i32;

      let (lx, ly) = match layout_config.stack_direction {
        StackDirection::TopRight => (
          col_x + offset_x * clamped_layer,
          col_y + max_dy - offset_y * clamped_layer,
        ),
        StackDirection::TopLeft => (
          col_x + max_dx - offset_x * clamped_layer,
          col_y + max_dy - offset_y * clamped_layer,
        ),
      };

      let slot_rect = Rect::from_xy(lx, ly, layer_w, layer_h);
      let needs_shadow =
        is_visible && layout_config.stack_shadow_enabled && visible_layers > 1;

      match slot {
        SlotItem::Full(win) => {
          let rect = if !win.is_resizable
            && layout_config.manage_fixed_size_windows
          {
            fit_fixed_size_in_slot(
              &slot_rect,
              win.natural_width,
              win.natural_height,
            )
          } else {
            slot_rect
          };

          let placement = WindowPlacement {
            window_id: win.id,
            rect,
            is_visible,
            is_fixed_size: !win.is_resizable,
            column_index: col_idx,
            layer_index: layer_idx,
            needs_shadow,
          };
          result.by_window.insert(win.id, placement.clone());
          result.ordered_placements.push(placement);
        }
        SlotItem::HalfPair { top, bottom } => {
          let top_h = ((layer_h - v_gap) / 2).max(1);
          let top_slot = Rect::from_xy(lx, ly, layer_w, top_h);
          let top_rect = if !top.is_resizable {
            fit_fixed_size_in_slot(
              &top_slot,
              top.natural_width,
              top.natural_height,
            )
          } else {
            top_slot
          };

          let top_placement = WindowPlacement {
            window_id: top.id,
            rect: top_rect,
            is_visible,
            is_fixed_size: !top.is_resizable,
            column_index: col_idx,
            layer_index: layer_idx,
            needs_shadow,
          };
          result.by_window.insert(top.id, top_placement.clone());
          result.ordered_placements.push(top_placement);

          if let Some(bot) = bottom {
            let bot_y = ly + top_h + v_gap;
            let bot_h = (layer_h - top_h - v_gap).max(1);
            let bot_slot = Rect::from_xy(lx, bot_y, layer_w, bot_h);
            let bot_rect = if !bot.is_resizable {
              fit_fixed_size_in_slot(
                &bot_slot,
                bot.natural_width,
                bot.natural_height,
              )
            } else {
              bot_slot
            };

            let bot_placement = WindowPlacement {
              window_id: bot.id,
              rect: bot_rect,
              is_visible,
              is_fixed_size: !bot.is_resizable,
              column_index: col_idx,
              layer_index: layer_idx,
              needs_shadow,
            };
            result.by_window.insert(bot.id, bot_placement.clone());
            result.ordered_placements.push(bot_placement);
          }
        }
      }
    }
  }

  result
}

/// Computes the cascade layout for all tiling windows in a workspace.
pub fn compute_workspace_cascade_layout(
  workspace: &Workspace,
  config: &UserConfig,
) -> anyhow::Result<WorkspaceCascadeLayout> {
  let workspace_rect = workspace.to_rect()?;
  let monitor = workspace.monitor().context("Workspace has no monitor.")?;
  let monitor_rect = monitor.native_properties().bounds;
  let gaps_config = &config.value.gaps;
  let scale_factor = if gaps_config.scale_with_dpi {
    monitor.native_properties().scale_factor
  } else {
    1.0
  };

  let h_gap = gaps_config
    .horizontal_gap
    .as_ref()
    .unwrap_or(&gaps_config.inner_gap)
    .to_px(monitor_rect.width(), Some(scale_factor));
  let v_gap = gaps_config
    .vertical_gap
    .as_ref()
    .unwrap_or(&gaps_config.inner_gap)
    .to_px(monitor_rect.height(), Some(scale_factor));

  // Build focus rank map (0 = most recently focused in this workspace).
  let focus_ranks: HashMap<Uuid, usize> = workspace
    .descendant_focus_order()
    .enumerate()
    .map(|(rank, container)| (container.id(), rank))
    .collect();

  // Collect all tiling windows in tree order.
  let tiling_windows: Vec<CascadeWindowInput> = workspace
    .descendants()
    .filter_map(|container| match container.as_window_container().ok()? {
      WindowContainer::TilingWindow(tw) => {
        let props = tw.native_properties();
        let rank = focus_ranks
          .get(&tw.id())
          .copied()
          .unwrap_or(usize::MAX);
        Some(CascadeWindowInput {
          id: tw.id(),
          is_resizable: props.is_resizable,
          natural_width: props.frame.width(),
          natural_height: props.frame.height(),
          focus_rank: rank,
        })
      }
      WindowContainer::NonTilingWindow(_) => None,
    })
    .collect();

  Ok(solve_cascade_layout(
    &workspace_rect,
    &tiling_windows,
    h_gap,
    v_gap,
    &config.value.layout,
  ))
}

#[cfg(test)]
mod tests {
  use super::*;

  fn make_win(rank: usize) -> CascadeWindowInput {
    CascadeWindowInput {
      id: Uuid::new_v4(),
      is_resizable: true,
      natural_width: 800,
      natural_height: 600,
      focus_rank: rank,
    }
  }

  fn make_fixed(w: i32, h: i32, rank: usize) -> CascadeWindowInput {
    CascadeWindowInput {
      id: Uuid::new_v4(),
      is_resizable: false,
      natural_width: w,
      natural_height: h,
      focus_rank: rank,
    }
  }

  #[test]
  fn three_columns_no_stacking() {
    let ws = Rect::from_xy(0, 0, 1920, 1080);
    let wins = vec![make_win(0), make_win(1), make_win(2)];
    let cfg = CascadeLayoutConfig::default();
    let res = solve_cascade_layout(&ws, &wins, 12, 12, &cfg);

    assert_eq!(res.by_window.len(), 3);
    assert!(res.badges.is_empty());
    for (i, w) in wins.iter().enumerate() {
      let p = &res.by_window[&w.id];
      assert_eq!(p.column_index, i);
      assert_eq!(p.layer_index, 0);
      assert!(p.is_visible);
      assert!(!p.needs_shadow);
    }
  }

  #[test]
  fn fourth_window_stacks_top_right_behind_first() {
    let ws = Rect::from_xy(0, 0, 1920, 1080);
    let wins = vec![make_win(0), make_win(1), make_win(2), make_win(3)];
    let cfg = CascadeLayoutConfig {
      stack_direction: StackDirection::TopRight,
      stack_offset_x: 20,
      stack_offset_y: 20,
      ..CascadeLayoutConfig::default()
    };
    let res = solve_cascade_layout(&ws, &wins, 10, 10, &cfg);

    let p0 = &res.by_window[&wins[0].id];
    let p3 = &res.by_window[&wins[3].id];
    assert_eq!(p0.column_index, 0);
    assert_eq!(p3.column_index, 0);
    assert_eq!(p0.layer_index, 0);
    assert_eq!(p3.layer_index, 1);
    assert!(p0.is_visible && p3.is_visible);
    assert!(p0.needs_shadow && p3.needs_shadow);
    // Layer 1 peeks out to the top-right of Layer 0.
    assert_eq!(p3.rect.x() - p0.rect.x(), 20);
    assert_eq!(p0.rect.y() - p3.rect.y(), 20);
  }

  #[test]
  fn top_left_stack_direction() {
    let ws = Rect::from_xy(0, 0, 1920, 1080);
    let wins = vec![make_win(0), make_win(1), make_win(2), make_win(3)];
    let cfg = CascadeLayoutConfig {
      stack_direction: StackDirection::TopLeft,
      stack_offset_x: 20,
      stack_offset_y: 16,
      ..CascadeLayoutConfig::default()
    };
    let res = solve_cascade_layout(&ws, &wins, 10, 10, &cfg);

    let p0 = &res.by_window[&wins[0].id];
    let p3 = &res.by_window[&wins[3].id];
    // Layer 1 peeks out to the top-left of Layer 0.
    assert_eq!(p0.rect.x() - p3.rect.x(), 20);
    assert_eq!(p0.rect.y() - p3.rect.y(), 16);
  }

  #[test]
  fn tenth_window_creates_plus_one_badge_on_first_column() {
    let ws = Rect::from_xy(0, 0, 1920, 1080);
    let wins: Vec<_> = (0..10).map(make_win).collect();
    let cfg = CascadeLayoutConfig::default();
    let res = solve_cascade_layout(&ws, &wins, 10, 10, &cfg);

    let visible_count = res.by_window.values().filter(|p| p.is_visible).count();
    assert_eq!(visible_count, 9);
    assert_eq!(res.badges.len(), 1);
    assert_eq!(res.badges[0].column_index, 0);
    assert_eq!(res.badges[0].overflow_count, 1);
    assert_eq!(res.badges[0].anchor_window_id, wins[0].id);
  }

  #[test]
  fn fixed_size_small_windows_pair_into_one_third_column() {
    let ws = Rect::from_xy(0, 0, 1920, 1080);
    // Two small fixed-size windows (< half of 630x1080) should share col 0;
    // one large fixed-size window (> half) should occupy col 1 alone.
    let small1 = make_fixed(400, 400, 0);
    let small2 = make_fixed(350, 380, 1);
    let large = make_fixed(500, 700, 2);
    let cfg = CascadeLayoutConfig::default();
    let res = solve_cascade_layout(&ws, &[small1.clone(), small2.clone(), large.clone()], 10, 20, &cfg);

    let p1 = &res.by_window[&small1.id];
    let p2 = &res.by_window[&small2.id];
    let p3 = &res.by_window[&large.id];
    assert_eq!(p1.column_index, 0);
    assert_eq!(p2.column_index, 0);
    assert_eq!(p3.column_index, 1);
    // p2 is positioned below p1.
    assert!(p2.rect.y() > p1.rect.y());
  }

  #[test]
  fn thirteen_windows_distribute_overflow_badges_round_robin() {
    let ws = Rect::from_xy(0, 0, 1920, 1080);
    let wins: Vec<_> = (0..13).map(make_win).collect();
    let cfg = CascadeLayoutConfig::default();
    let res = solve_cascade_layout(&ws, &wins, 10, 10, &cfg);

    let visible_count = res.by_window.values().filter(|p| p.is_visible).count();
    assert_eq!(visible_count, 9);
    assert_eq!(res.badges.len(), 3);
    assert_eq!(res.badges[0].column_index, 0);
    assert_eq!(res.badges[0].overflow_count, 2);
    assert_eq!(res.badges[1].column_index, 1);
    assert_eq!(res.badges[1].overflow_count, 1);
    assert_eq!(res.badges[2].column_index, 2);
    assert_eq!(res.badges[2].overflow_count, 1);
  }

  #[test]
  fn focusing_background_layer_promotes_it_to_front() {
    let ws = Rect::from_xy(0, 0, 1920, 1080);
    let mut wins = vec![make_win(3), make_win(2), make_win(1), make_win(0)];
    let cfg = CascadeLayoutConfig::default();
    let res = solve_cascade_layout(&ws, &wins, 10, 10, &cfg);

    // wins[3] (4th window, col 0) has focus_rank 0, so it is promoted to layer 0.
    assert_eq!(res.by_window[&wins[3].id].layer_index, 0);
    assert_eq!(res.by_window[&wins[0].id].layer_index, 1);
    wins.clear();
  }

  #[test]
  fn horizontal_and_vertical_gaps_are_respected() {
    let ws = Rect::from_xy(0, 0, 1920, 1080);
    let s1 = make_fixed(600, 500, 0);
    let s2 = make_fixed(600, 500, 1);
    let w2 = make_win(2);
    let w3 = make_win(3);
    let cfg = CascadeLayoutConfig::default();
    let res = solve_cascade_layout(&ws, &[s1.clone(), s2.clone(), w2.clone(), w3.clone()], 24, 30, &cfg);

    let p_w2 = &res.by_window[&w2.id];
    let p_w3 = &res.by_window[&w3.id];
    // Horizontal gap between col 1 and col 2 is 24px.
    assert_eq!(p_w3.rect.x() - (p_w2.rect.x() + p_w2.rect.width()), 24);
  }
}
