use tao::window::Window;
use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{CreateRectRgn, DeleteObject, SetWindowRgn, HRGN},
};
use wry::{
    dpi::{PhysicalPosition, PhysicalSize},
    Rect, WebView, WebViewExtWindows,
};

#[path = "drawer_geometry.rs"]
mod geometry;
pub use geometry::DrawerSide;

pub fn layout(
    win: &Window,
    ui: &WebView,
    page: Option<&WebView>,
    drawer: Option<DrawerSide>,
    left: Option<&WebView>,
    vertical: bool,
    sidebar: bool,
) {
    let size = win.inner_size();
    if size.width == 0 || size.height == 0 {
        return;
    }
    let _ = ui.set_bounds(Rect {
        position: PhysicalPosition::new(0, 0).into(),
        size: size.into(),
    });
    let Some(p) = page else { return };
    let scale = win.scale_factor();
    let (split, active) = geometry::panes(
        size.width as i32, size.height as i32, scale, sidebar, vertical, left.is_some(),
    );
    let clip = geometry::drawer_clip(drawer, size.width as i32, scale, sidebar);
    if let (Some(view), Some(pane)) = (left, split) {
        position(view, pane, clip);
    }
    position(p, active, clip);
}
fn position(p: &WebView, pane: geometry::Pane, clip: Option<geometry::DrawerClip>) {
    let geometry::Pane {x, y, width: w, height: h} = pane;
    let _ = p.set_bounds(Rect {
        position: PhysicalPosition::new(x, y).into(),
        size: PhysicalSize::new(w, h).into(),
    });
    // Clip only the native child HWND. The WebView2 viewport and page zoom do
    // not change, even when both halves of a split view intersect the drawer.
    unsafe {
        let mut hwnd = HWND::default();
        if p.controller().ParentWindow(&mut hwnd).is_ok() && !hwnd.0.is_null() {
            if let Some((start, end)) = clip.and_then(|clip| clip.pane_bounds(x, w)) {
                let region = CreateRectRgn(start, 0, end, h);
                // On success Windows owns the region.
                if !region.0.is_null() && SetWindowRgn(hwnd, region, true) == 0 {
                    let _ = DeleteObject(region);
                }
            } else {
                // In particular, clear the old side's region on close or switch.
                let _ = SetWindowRgn(hwnd, HRGN::default(), true);
            }
        }
    }
}
pub fn navigate(view: &WebView, cmd: &str) {
    unsafe {
        if let Ok(core) = view.controller().CoreWebView2() {
            let _ = match cmd {
                "back" => core.GoBack(),
                "forward" => core.GoForward(),
                _ => core.Reload(),
            };
        }
    }
}

// Accelerator callbacks must return before more WebView work is scheduled.
pub fn shortcuts(view: &WebView, tab: u64, proxy: crate::Proxy) -> windows::core::Result<()> {
    use webview2_com::{
        AcceleratorKeyPressedEventHandler,
        Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
            COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
            COREWEBVIEW2_PHYSICAL_KEY_STATUS,
        },
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    unsafe {
        let mut token = Default::default();
        view.controller().add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = Default::default();
                args.KeyEventKind(&mut kind)?;
                let down = |key| GetKeyState(key) < 0;
                if !matches!(kind, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    | COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN)
                    || !down(VK_CONTROL.0 as i32)
                    || down(VK_MENU.0 as i32)
                    || down(VK_LWIN.0 as i32)
                    || down(VK_RWIN.0 as i32)
                {
                    return Ok(());
                }
                let mut key = 0;
                args.VirtualKey(&mut key)?;
                let shift = down(VK_SHIFT.0 as i32);
                if key == u32::from(b'W') && !shift {
                    // Handle auto-repeat too, but don't close additional tabs.
                    let mut physical = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                    args.PhysicalKeyStatus(&mut physical)?;
                    args.SetHandled(true)?;
                    if !physical.WasKeyDown.as_bool() {
                        let _ = proxy.send_event(serde_json::json!(["closeActiveTab", tab, null]));
                    }
                } else if tab != 0
                    && ((!shift && matches!(key, 72 | 76 | 84 | 74 | 9))
                        || (shift && matches!(key, 9 | 65 | 70 | 78 | 84)))
                {
                    args.SetHandled(true)?;
                    if shift && key == u32::from(b'F') {
                        let mut physical = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                        args.PhysicalKeyStatus(&mut physical)?;
                        if physical.WasKeyDown.as_bool() {
                            return Ok(());
                        }
                    }
                    let _ = proxy.send_event(serde_json::json!(["shortcut", tab, key, shift]));
                }
                Ok(())
            })),
            &mut token,
        )
    }
}
