use std::{
  ffi::OsStr,
  os::windows::ffi::OsStrExt,
  sync::{Mutex, OnceLock},
};

use windows::{
  core::PCWSTR,
  Win32::{
    Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
    Graphics::Gdi::{
      CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC,
      DeleteObject, DrawTextW, GetDC, ReleaseDC, SelectObject, SetBkMode,
      SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER,
      BI_RGB, BLENDFUNCTION, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
      DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
      FW_BOLD, OUT_DEFAULT_PRECIS, TRANSPARENT,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
      CreateWindowExW, DefWindowProcW, RegisterClassW, SetWindowPos,
      ShowWindow, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST,
      SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE,
      ULW_ALPHA, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
      WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    },
  },
};

use crate::{StackBadgeSpec, StackShadowSpec};

const OVERLAY_CLASS_NAME: &str = "GlazeWmCascadeOverlayClass";
const SHADOW_SPREAD: i32 = 14;
const SHADOW_OFFSET_X: i32 = 4;
const SHADOW_OFFSET_Y: i32 = 6;

struct OverlayPool {
  class_registered: bool,
  badge_hwnds: Vec<isize>,
  shadow_hwnds: Vec<isize>,
}

impl Default for OverlayPool {
  fn default() -> Self {
    Self {
      class_registered: false,
      badge_hwnds: Vec::new(),
      shadow_hwnds: Vec::new(),
    }
  }
}

static POOL: OnceLock<Mutex<OverlayPool>> = OnceLock::new();

fn pool() -> &'static Mutex<OverlayPool> {
  POOL.get_or_init(|| Mutex::new(OverlayPool::default()))
}

fn to_wide(s: &str) -> Vec<u16> {
  OsStr::new(s)
    .encode_wide()
    .chain(std::iter::once(0))
    .collect()
}

unsafe extern "system" fn overlay_wnd_proc(
  hwnd: HWND,
  msg: u32,
  wparam: WPARAM,
  lparam: LPARAM,
) -> LRESULT {
  DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn ensure_class_registered(pool: &mut OverlayPool) -> bool {
  if pool.class_registered {
    return true;
  }

  let class_name = to_wide(OVERLAY_CLASS_NAME);
  let hinstance = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
  let wc = WNDCLASSW {
    style: CS_HREDRAW | CS_VREDRAW,
    lpfnWndProc: Some(overlay_wnd_proc),
    hInstance: hinstance.into(),
    lpszClassName: PCWSTR(class_name.as_ptr()),
    ..Default::default()
  };

  unsafe {
    let _ = RegisterClassW(&wc);
  }
  pool.class_registered = true;
  true
}

fn create_overlay_hwnd(topmost: bool) -> Option<HWND> {
  let class_name = to_wide(OVERLAY_CLASS_NAME);
  let hinstance = unsafe { GetModuleHandleW(None) }.ok()?;
  let mut ex_style =
    WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
  if topmost {
    ex_style |= WS_EX_TOPMOST;
  }

  let hwnd = unsafe {
    CreateWindowExW(
      ex_style,
      PCWSTR(class_name.as_ptr()),
      PCWSTR::null(),
      WS_POPUP,
      0,
      0,
      1,
      1,
      HWND(0),
      None,
      hinstance,
      None,
    )
  };

  if hwnd.0 == 0 {
    None
  } else {
    Some(hwnd)
  }
}

/// Renders a rounded pill `+N` badge into `hwnd` using per-pixel alpha.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn render_badge(hwnd: HWND, spec: &StackBadgeSpec) {
  let text = format!("+{}", spec.count);
  let width: i32 = if spec.count >= 10 { 48 } else { 40 };
  let height: i32 = 24;
  let radius: f32 = 8.0;

  unsafe {
    let screen_dc = GetDC(HWND(0));
    let mem_dc = CreateCompatibleDC(screen_dc);

    let bmi = BITMAPINFO {
      bmiHeader: BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height, // top-down DIB
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
      },
      ..Default::default()
    };

    let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let hbm = CreateDIBSection(
      mem_dc,
      &bmi,
      DIB_RGB_COLORS,
      &raw mut bits_ptr,
      None,
      0,
    );

    let Ok(hbm) = hbm else {
      let _ = DeleteDC(mem_dc);
      let _ = ReleaseDC(HWND(0), screen_dc);
      return;
    };

    if bits_ptr.is_null() {
      let _ = DeleteObject(hbm);
      let _ = DeleteDC(mem_dc);
      let _ = ReleaseDC(HWND(0), screen_dc);
      return;
    }

    let old_bm = SelectObject(mem_dc, hbm);
    let pixel_count = (width * height) as usize;
    let pixels = std::slice::from_raw_parts_mut(
      bits_ptr.cast::<u32>(),
      pixel_count,
    );

    // 1. Draw rounded pill background & subtle border.
    let w_f = width as f32;
    let h_f = height as f32;
    for y in 0..height {
      for x in 0..width {
        let px = x as f32 + 0.5;
        let py = y as f32 + 0.5;
        let cx = px.clamp(radius, w_f - radius);
        let cy = py.clamp(radius, h_f - radius);
        let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
        let idx = (y * width + x) as usize;

        if dist <= radius - 1.2 {
          // Dark slate pill interior (#1E222B)
          pixels[idx] = 0x001E_222B;
        } else if dist <= radius {
          // Subtle light border (#5E687E)
          pixels[idx] = 0x005E_687E;
        } else {
          pixels[idx] = 0;
        }
      }
    }

    // 2. Draw crisp white `+N` text via GDI on top of the pill interior.
    let font_name = to_wide("Segoe UI");
    let font = CreateFontW(
      -14,
      0,
      0,
      0,
      FW_BOLD.0 as i32,
      0,
      0,
      0,
      DEFAULT_CHARSET.0.into(),
      OUT_DEFAULT_PRECIS.0.into(),
      CLIP_DEFAULT_PRECIS.0.into(),
      CLEARTYPE_QUALITY.0.into(),
      0,
      PCWSTR(font_name.as_ptr()),
    );
    let old_font = SelectObject(mem_dc, font);
    SetBkMode(mem_dc, TRANSPARENT);
    SetTextColor(mem_dc, COLORREF(0x00FF_FFFF));

    let mut text_wide = to_wide(&text);
    // Remove trailing null for DrawTextW length.
    let text_len = text_wide.len().saturating_sub(1);
    let mut rc = RECT {
      left: 0,
      top: 0,
      right: width,
      bottom: height,
    };
    DrawTextW(
      mem_dc,
      &mut text_wide[..text_len],
      &raw mut rc,
      DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    // 3. Apply premultiplied alpha mask according to rounded-pill SDF.
    for y in 0..height {
      for x in 0..width {
        let px = x as f32 + 0.5;
        let py = y as f32 + 0.5;
        let cx = px.clamp(radius, w_f - radius);
        let cy = py.clamp(radius, h_f - radius);
        let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
        let idx = (y * width + x) as usize;

        let alpha: u32 = if dist <= radius - 0.5 {
          235
        } else if dist <= radius + 0.5 {
          let t = (radius + 0.5 - dist).clamp(0.0, 1.0);
          (235.0 * t) as u32
        } else {
          0
        };

        if alpha == 0 {
          pixels[idx] = 0;
        } else {
          let rgb = pixels[idx];
          let r = ((rgb >> 16) & 0xFF) * alpha / 255;
          let g = ((rgb >> 8) & 0xFF) * alpha / 255;
          let b = (rgb & 0xFF) * alpha / 255;
          pixels[idx] = (alpha << 24) | (r << 16) | (g << 8) | b;
        }
      }
    }

    let dst_pt = POINT {
      x: spec.x + 8,
      y: spec.y + 8,
    };
    let size = SIZE {
      cx: width,
      cy: height,
    };
    let src_pt = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
      BlendOp: AC_SRC_OVER as u8,
      BlendFlags: 0,
      SourceConstantAlpha: 255,
      AlphaFormat: AC_SRC_ALPHA as u8,
    };

    let _ = UpdateLayeredWindow(
      hwnd,
      screen_dc,
      Some(&dst_pt),
      Some(&size),
      mem_dc,
      Some(&src_pt),
      COLORREF(0),
      Some(&blend),
      ULW_ALPHA,
    );

    let _ = SetWindowPos(
      hwnd,
      HWND_TOPMOST,
      0,
      0,
      0,
      0,
      SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );

    SelectObject(mem_dc, old_font);
    let _ = DeleteObject(font);
    SelectObject(mem_dc, old_bm);
    let _ = DeleteObject(hbm);
    let _ = DeleteDC(mem_dc);
    let _ = ReleaseDC(HWND(0), screen_dc);
  }
}

/// Renders a soft outer drop-shadow overlay immediately behind `spec.target_window`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn render_shadow(hwnd: HWND, spec: &StackShadowSpec) {
  let width = spec.rect.width() + SHADOW_SPREAD * 2;
  let height = spec.rect.height() + SHADOW_SPREAD * 2;
  if width <= 0 || height <= 0 || width > 8192 || height > 8192 {
    return;
  }

  unsafe {
    let screen_dc = GetDC(HWND(0));
    let mem_dc = CreateCompatibleDC(screen_dc);

    let bmi = BITMAPINFO {
      bmiHeader: BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
      },
      ..Default::default()
    };

    let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let Ok(hbm) = CreateDIBSection(
      mem_dc,
      &bmi,
      DIB_RGB_COLORS,
      &raw mut bits_ptr,
      None,
      0,
    ) else {
      let _ = DeleteDC(mem_dc);
      let _ = ReleaseDC(HWND(0), screen_dc);
      return;
    };

    if bits_ptr.is_null() {
      let _ = DeleteObject(hbm);
      let _ = DeleteDC(mem_dc);
      let _ = ReleaseDC(HWND(0), screen_dc);
      return;
    }

    let old_bm = SelectObject(mem_dc, hbm);
    let pixels = std::slice::from_raw_parts_mut(
      bits_ptr.cast::<u32>(),
      (width * height) as usize,
    );
    pixels.fill(0);

    let spread_f = SHADOW_SPREAD as f32;
    let inner_left = SHADOW_SPREAD;
    let inner_top = SHADOW_SPREAD;
    let inner_right = width - SHADOW_SPREAD;
    let inner_bottom = height - SHADOW_SPREAD;

    // Only compute shadow pixels in the border ring around the window for speed.
    for y in 0..height {
      let dy = if y < inner_top {
        inner_top - y
      } else if y >= inner_bottom {
        y - inner_bottom + 1
      } else {
        0
      };

      for x in 0..width {
        if dy == 0 && x >= inner_left && x < inner_right {
          continue;
        }
        let dx = if x < inner_left {
          inner_left - x
        } else if x >= inner_right {
          x - inner_right + 1
        } else {
          0
        };

        let dist = ((dx * dx + dy * dy) as f32).sqrt();
        if dist < spread_f {
          let t = 1.0 - dist / spread_f;
          // Smooth quadratic falloff, max alpha ~95 (subtle dark shadow).
          let alpha = (95.0 * t * t) as u32;
          // Premultiplied black (RGB = 0, only alpha channel set).
          pixels[(y * width + x) as usize] = alpha << 24;
        }
      }
    }

    let dst_pt = POINT {
      x: spec.rect.x() - SHADOW_SPREAD + SHADOW_OFFSET_X,
      y: spec.rect.y() - SHADOW_SPREAD + SHADOW_OFFSET_Y,
    };
    let size = SIZE {
      cx: width,
      cy: height,
    };
    let src_pt = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
      BlendOp: AC_SRC_OVER as u8,
      BlendFlags: 0,
      SourceConstantAlpha: 255,
      AlphaFormat: AC_SRC_ALPHA as u8,
    };

    let _ = UpdateLayeredWindow(
      hwnd,
      screen_dc,
      Some(&dst_pt),
      Some(&size),
      mem_dc,
      Some(&src_pt),
      COLORREF(0),
      Some(&blend),
      ULW_ALPHA,
    );

    // Place the shadow immediately behind its target window in z-order.
    let _ = SetWindowPos(
      hwnd,
      HWND(spec.target_window.0),
      0,
      0,
      0,
      0,
      SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );

    SelectObject(mem_dc, old_bm);
    let _ = DeleteObject(hbm);
    let _ = DeleteDC(mem_dc);
    let _ = ReleaseDC(HWND(0), screen_dc);
  }
}

pub(crate) fn sync_stack_overlays(
  badges: &[StackBadgeSpec],
  shadows: &[StackShadowSpec],
) {
  let Ok(mut guard) = pool().lock() else {
    return;
  };
  ensure_class_registered(&mut guard);

  // Ensure enough shadow windows exist in pool.
  while guard.shadow_hwnds.len() < shadows.len() {
    if let Some(hwnd) = create_overlay_hwnd(false) {
      guard.shadow_hwnds.push(hwnd.0);
    } else {
      break;
    }
  }
  for (idx, shadow) in shadows.iter().enumerate() {
    if let Some(&raw) = guard.shadow_hwnds.get(idx) {
      render_shadow(HWND(raw), shadow);
    }
  }
  for &raw in guard.shadow_hwnds.iter().skip(shadows.len()) {
    unsafe {
      let _ = ShowWindow(HWND(raw), SW_HIDE);
    }
  }

  // Ensure enough badge windows exist in pool.
  while guard.badge_hwnds.len() < badges.len() {
    if let Some(hwnd) = create_overlay_hwnd(true) {
      guard.badge_hwnds.push(hwnd.0);
    } else {
      break;
    }
  }
  for (idx, badge) in badges.iter().enumerate() {
    if let Some(&raw) = guard.badge_hwnds.get(idx) {
      render_badge(HWND(raw), badge);
    }
  }
  for &raw in guard.badge_hwnds.iter().skip(badges.len()) {
    unsafe {
      let _ = ShowWindow(HWND(raw), SW_HIDE);
    }
  }
}

pub(crate) fn clear_stack_overlays() {
  let Ok(guard) = pool().lock() else {
    return;
  };
  for &raw in guard.badge_hwnds.iter().chain(&guard.shadow_hwnds) {
    unsafe {
      let _ = ShowWindow(HWND(raw), SW_HIDE);
    }
  }
}
