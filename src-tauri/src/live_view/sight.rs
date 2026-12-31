//! Which windows the person can see, asked from the operating system and never
//! from a page.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// One top level window. `area` is left, top, right, bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
  pub pid: u32,
  pub area: Area,
  pub minimized: bool,
  /// Changes when the window shows another tab, where the system tells.
  pub title: Option<String>,
}

pub type Area = (i32, i32, i32, i32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sight {
  Visible,
  Covered,
  Minimized,
  /// The process has no window, or the system does not tell.
  Unknown,
}

/// A window smaller than this is a menu or a helper.
const SMALLEST: i32 = 100;
/// A window of which less than this share shows counts as covered.
const LEAST_SHOWN: f64 = 0.05;

fn size((left, top, right, bottom): Area) -> i64 {
  i64::from((right - left).max(0)) * i64::from((bottom - top).max(0))
}

/// What is left of `area` when `cover` lies over it.
fn cut(area: Area, cover: Area) -> Vec<Area> {
  let (left, top, right, bottom) = area;
  let over = (
    left.max(cover.0),
    top.max(cover.1),
    right.min(cover.2),
    bottom.min(cover.3),
  );
  if over.0 >= over.2 || over.1 >= over.3 {
    return vec![area];
  }
  [
    (left, top, right, over.1),
    (left, over.3, right, bottom),
    (left, over.1, over.0, over.3),
    (over.2, over.1, right, over.3),
  ]
  .into_iter()
  .filter(|part| size(*part) > 0)
  .collect()
}

/// Whether the person sees the windows of `pid`. `windows` is front to back.
/// One window out of sight is enough for a no: which of them holds the page
/// is not known here.
pub fn of_process(pid: u32, windows: &[Window]) -> Sight {
  let large = |window: &Window| {
    let (left, top, right, bottom) = window.area;
    window.minimized || (right - left >= SMALLEST && bottom - top >= SMALLEST)
  };
  let mut seen = Sight::Unknown;
  for (index, window) in windows.iter().enumerate() {
    if window.pid != pid || !large(window) {
      continue;
    }
    if window.minimized {
      return Sight::Minimized;
    }
    let mut parts = vec![window.area];
    for above in windows[..index].iter().filter(|above| !above.minimized) {
      parts = parts
        .into_iter()
        .flat_map(|part| cut(part, above.area))
        .collect();
    }
    let shown: i64 = parts.into_iter().map(size).sum();
    if (shown as f64) < size(window.area) as f64 * LEAST_SHOWN {
      return Sight::Covered;
    }
    seen = Sight::Visible;
  }
  seen
}

/// The titles of the windows of `pid`, for telling that a tab changed.
pub fn titles(pid: u32, windows: &[Window]) -> Vec<&str> {
  let mut titles: Vec<&str> = windows
    .iter()
    .filter(|window| window.pid == pid)
    .filter_map(|window| window.title.as_deref())
    .collect();
  titles.sort_unstable();
  titles
}

/// The windows on the screen, front to back. `None` when the system does not
/// tell.
pub fn windows() -> Option<Vec<Window>> {
  system::windows()
}

static LAST: Mutex<Option<(Instant, Vec<Window>)>> = Mutex::new(None);

/// The windows as they were at most `age` ago, so that many tiles ask the
/// system once. Empty when it does not tell.
pub fn recent(age: Duration) -> Vec<Window> {
  let mut last = LAST
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  if let Some((at, windows)) = last.as_ref() {
    if at.elapsed() <= age {
      return windows.clone();
    }
  }
  let now = windows().unwrap_or_default();
  *last = Some((Instant::now(), now.clone()));
  now
}

#[cfg(target_os = "linux")]
mod system {
  use super::Window;
  use std::sync::Mutex;
  use x11rb::connection::Connection;
  use x11rb::protocol::xproto::{AtomEnum, ConnectionExt};
  use x11rb::rust_connection::RustConnection;

  struct Display {
    connection: RustConnection,
    root: u32,
    stacking: u32,
    pid: u32,
    state: u32,
    hidden: u32,
    name: u32,
    utf8: u32,
  }

  static DISPLAY: Mutex<Option<Display>> = Mutex::new(None);

  fn open() -> Option<Display> {
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    let atom = |name: &str| {
      connection
        .intern_atom(false, name.as_bytes())
        .ok()?
        .reply()
        .ok()
        .map(|reply| reply.atom)
    };
    Some(Display {
      root,
      stacking: atom("_NET_CLIENT_LIST_STACKING")?,
      pid: atom("_NET_WM_PID")?,
      state: atom("_NET_WM_STATE")?,
      hidden: atom("_NET_WM_STATE_HIDDEN")?,
      name: atom("_NET_WM_NAME")?,
      utf8: atom("UTF8_STRING")?,
      connection,
    })
  }

  impl Display {
    fn numbers(&self, window: u32, property: u32, kind: AtomEnum) -> Option<Vec<u32>> {
      let reply = self
        .connection
        .get_property(false, window, property, kind, 0, 4096)
        .ok()?
        .reply()
        .ok()?;
      reply.value32().map(Iterator::collect)
    }

    fn window(&self, window: u32) -> Option<Window> {
      let pid = *self
        .numbers(window, self.pid, AtomEnum::CARDINAL)?
        .first()?;
      let minimized = self
        .numbers(window, self.state, AtomEnum::ATOM)
        .is_some_and(|states| states.contains(&self.hidden));
      let shape = self.connection.get_geometry(window).ok()?.reply().ok()?;
      let at = self
        .connection
        .translate_coordinates(window, self.root, 0, 0)
        .ok()?
        .reply()
        .ok()?;
      let title = self
        .connection
        .get_property(false, window, self.name, self.utf8, 0, 256)
        .ok()?
        .reply()
        .ok()
        .map(|reply| String::from_utf8_lossy(&reply.value).into_owned());
      let (left, top) = (i32::from(at.dst_x), i32::from(at.dst_y));
      Some(Window {
        pid,
        area: (
          left,
          top,
          left + i32::from(shape.width),
          top + i32::from(shape.height),
        ),
        minimized,
        title,
      })
    }
  }

  pub fn windows() -> Option<Vec<Window>> {
    let mut display = DISPLAY
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    if display.is_none() {
      *display = open();
    }
    let listed = {
      let display = display.as_ref()?;
      display
        .numbers(display.root, display.stacking, AtomEnum::WINDOW)
        .map(|stack| {
          stack
            .into_iter()
            .rev()
            .filter_map(|window| display.window(window))
            .collect()
        })
    };
    if listed.is_none() {
      // The X server went, or runs no window manager that lists its windows.
      *display = None;
    }
    listed
  }
}

#[cfg(target_os = "macos")]
mod system {
  use super::Window;
  use core_foundation::array::{CFArray, CFArrayRef};
  use core_foundation::base::{CFType, TCFType};
  use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
  use core_foundation::number::CFNumber;
  use core_foundation::string::CFString;

  const ON_SCREEN_ONLY: u32 = 1;
  const NO_DESKTOP: u32 = 1 << 4;

  #[link(name = "CoreGraphics", kind = "framework")]
  extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFArrayRef;
  }

  type Entry = CFDictionary<CFString, CFType>;

  fn number(entry: &Entry, key: &str) -> Option<f64> {
    entry
      .find(CFString::new(key))?
      .downcast::<CFNumber>()?
      .to_f64()
  }

  fn window(entry: &Entry) -> Option<Window> {
    // Menus, the Dock and overlays are on other layers.
    if number(entry, "kCGWindowLayer")? != 0.0 || number(entry, "kCGWindowAlpha")? < 1.0 {
      return None;
    }
    let bounds = entry
      .find(CFString::new("kCGWindowBounds"))?
      .downcast::<CFDictionary>()?;
    let bounds: Entry =
      unsafe { TCFType::wrap_under_get_rule(bounds.as_concrete_TypeRef() as CFDictionaryRef) };
    let (left, top) = (number(&bounds, "X")? as i32, number(&bounds, "Y")? as i32);
    Some(Window {
      pid: number(entry, "kCGWindowOwnerPID")? as u32,
      area: (
        left,
        top,
        left + number(&bounds, "Width")? as i32,
        top + number(&bounds, "Height")? as i32,
      ),
      // A minimized window, or one in another space, is not in the list.
      minimized: false,
      // Reading it needs the screen recording permission.
      title: None,
    })
  }

  pub fn windows() -> Option<Vec<Window>> {
    let list = unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | NO_DESKTOP, 0) };
    if list.is_null() {
      return None;
    }
    let list: CFArray<Entry> = unsafe { TCFType::wrap_under_create_rule(list) };
    Some(list.iter().filter_map(|entry| window(&entry)).collect())
  }
}

#[cfg(windows)]
mod system {
  use super::Window;
  use windows::core::BOOL;
  use windows::Win32::Foundation::{HWND, LPARAM, RECT};
  use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
  };
  use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TRANSPARENT,
  };

  fn attribute<T: Default>(
    window: HWND,
    name: windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE,
  ) -> Option<T> {
    let mut value = T::default();
    unsafe {
      DwmGetWindowAttribute(
        window,
        name,
        std::ptr::from_mut(&mut value).cast(),
        std::mem::size_of::<T>() as u32,
      )
    }
    .ok()?;
    Some(value)
  }

  fn read(window: HWND) -> Option<Window> {
    unsafe {
      if !IsWindowVisible(window).as_bool() {
        return None;
      }
      // Overlays that let the desktop show through cover nothing.
      let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
      if style & (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0) != 0 {
        return None;
      }
      let mut pid = 0;
      GetWindowThreadProcessId(window, Some(&mut pid));
      let area: RECT = attribute(window, DWMWA_EXTENDED_FRAME_BOUNDS)?;
      let mut title = [0_u16; 256];
      let length = GetWindowTextW(window, &mut title).max(0) as usize;
      Some(Window {
        pid,
        area: (area.left, area.top, area.right, area.bottom),
        // A cloaked window is on another virtual desktop.
        minimized: IsIconic(window).as_bool()
          || attribute::<u32>(window, DWMWA_CLOAKED).is_some_and(|cloaked| cloaked != 0),
        title: Some(String::from_utf16_lossy(&title[..length])),
      })
    }
  }

  unsafe extern "system" fn collect(window: HWND, found: LPARAM) -> BOOL {
    let found = unsafe { &mut *(found.0 as *mut Vec<Window>) };
    found.extend(read(window));
    true.into()
  }

  pub fn windows() -> Option<Vec<Window>> {
    let mut found: Vec<Window> = Vec::new();
    unsafe {
      EnumWindows(
        Some(collect),
        LPARAM(std::ptr::from_mut(&mut found) as isize),
      )
    }
    .ok()?;
    Some(found)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn window(pid: u32, area: Area) -> Window {
    Window {
      pid,
      area,
      minimized: false,
      title: None,
    }
  }

  #[test]
  fn a_window_in_front_is_visible_and_the_one_under_it_is_covered() {
    let windows = [
      window(1, (0, 0, 1000, 800)),
      window(2, (100, 100, 900, 700)),
    ];
    assert_eq!(of_process(1, &windows), Sight::Visible);
    assert_eq!(of_process(2, &windows), Sight::Covered);
    assert_eq!(of_process(3, &windows), Sight::Unknown);
  }

  #[test]
  fn several_windows_cover_one_together() {
    let below = window(3, (0, 0, 1000, 800));
    let halves = [
      window(1, (0, 0, 500, 800)),
      window(2, (500, 0, 1000, 800)),
      below.clone(),
    ];
    assert_eq!(of_process(3, &halves), Sight::Covered);
    let gap = [
      window(1, (0, 0, 400, 800)),
      window(2, (500, 0, 1000, 800)),
      below,
    ];
    assert_eq!(of_process(3, &gap), Sight::Visible);
  }

  #[test]
  fn an_edge_that_shows_is_not_enough() {
    let windows = [window(1, (0, 0, 990, 800)), window(2, (0, 0, 1000, 800))];
    assert_eq!(of_process(2, &windows), Sight::Covered);
  }

  #[test]
  fn one_minimized_window_of_the_browser_is_enough() {
    let mut minimized = window(1, (0, 0, 0, 0));
    minimized.minimized = true;
    let windows = [window(1, (0, 0, 1000, 800)), minimized];
    assert_eq!(of_process(1, &windows), Sight::Minimized);
  }

  #[test]
  fn a_menu_of_the_browser_does_not_count() {
    let windows = [
      window(2, (0, 0, 500, 500)),
      window(1, (10, 10, 80, 60)),
      window(1, (400, 400, 1400, 1200)),
    ];
    assert_eq!(of_process(1, &windows), Sight::Visible);
  }
}
