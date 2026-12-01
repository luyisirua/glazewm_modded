use crate::{Rect, WindowId};

/// Specification for a `+N` overflow badge drawn at the top-left of a
/// stacked column when more than `max_stack_layers` windows exist in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackBadgeSpec {
  pub x: i32,
  pub y: i32,
  pub count: usize,
  pub anchor_window: WindowId,
}

/// Specification for a drop-shadow overlay placed immediately behind a
/// stacked window to emphasize layering depth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackShadowSpec {
  pub rect: Rect,
  pub target_window: WindowId,
}

/// Synchronizes all visible `+N` overflow badges and drop-shadow overlays.
pub fn sync_stack_overlays(
  badges: &[StackBadgeSpec],
  shadows: &[StackShadowSpec],
) {
  #[cfg(target_os = "windows")]
  crate::platform_impl::sync_stack_overlays(badges, shadows);

  #[cfg(not(target_os = "windows"))]
  {
    let _ = (badges, shadows);
  }
}

/// Hides and clears all active stack overlays.
pub fn clear_stack_overlays() {
  #[cfg(target_os = "windows")]
  crate::platform_impl::clear_stack_overlays();
}
