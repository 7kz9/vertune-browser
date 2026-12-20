#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrawerSide {
    Left,
    Right,
}

impl DrawerSide {
    pub fn from_ipc(value: Option<&str>) -> Option<Self> {
        match value {
            Some("left") => Some(Self::Left),
            Some("right") => Some(Self::Right),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DrawerClip {
    side: DrawerSide,
    edge: i32,
}

impl DrawerClip {
    // SetWindowRgn takes child-local coordinates. An empty rect hides a fully
    // covered pane. None means reset to the full window (no allocated region).
    pub fn pane_bounds(self, x: i32, width: i32) -> Option<(i32, i32)> {
        let edge = (self.edge - x).clamp(0, width);
        let visible = match self.side {
            DrawerSide::Left => (edge, width),
            DrawerSide::Right => (0, edge),
        };
        (visible != (0, width)).then_some(visible)
    }
}

// Keep in sync with ui/style.css's independent navigation and tab rails.
fn rail_width(visible: bool) -> f64 {
    if visible { 60. } else { 0. }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pane {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub fn panes(
    width: i32,
    height: i32,
    scale: f64,
    sidebar: bool,
    vertical: bool,
    split: bool,
) -> (Option<Pane>, Pane) {
    let px = |css: f64| (css * scale).round() as i32;
    let x = px(rail_width(sidebar) + if vertical { 164. } else { 0. });
    let y = px(100.);
    let total = (width - x - px(4.)).max(1);
    let height = (height - y - px(4.)).max(1);
    let cut = if split && total >= 2 { total / 2 } else { 0 };
    let left = (cut > 0).then(|| Pane {
        x,
        y,
        width: (cut - px(2.)).max(1),
        height,
    });
    let active = Pane { x: x + cut, y, width: total - cut, height };
    (left, active)
}

pub fn drawer_clip(side: Option<DrawerSide>, width: i32, scale: f64, sidebar: bool) -> Option<DrawerClip> {
    let side = side?;
    // Keep in sync with ui/style.css's 360 CSS px drawer and side insets.
    // The top/bottom match the existing native page geometry.
    let px = |css: f64| (css * scale).round() as i32;
    let edge = match side {
        DrawerSide::Left => px(rail_width(sidebar) + 360.),
        DrawerSide::Right => width - px(4. + 360.),
    }
    .clamp(0, width);
    Some(DrawerClip { side, edge })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_or_null_ipc_does_not_leave_a_clip() {
        assert_eq!(DrawerSide::from_ipc(None), None);
        assert_eq!(DrawerSide::from_ipc(Some("true")), None);
        assert_eq!(drawer_clip(None, 1280, 1.0, true), None);
    }

    #[test]
    fn viewport_stays_full_and_regions_are_child_local() {
        let left = drawer_clip(DrawerSide::from_ipc(Some("left")), 1280, 1.0, true).unwrap();
        let right = drawer_clip(DrawerSide::from_ipc(Some("right")), 1280, 1.0, true).unwrap();
        assert_eq!(left.pane_bounds(60, 1216), Some((360, 1216)));
        assert_eq!(right.pane_bounds(60, 1216), Some((0, 856)));
        assert_eq!(left.pane_bounds(668, 608), None);
        assert_eq!(right.pane_bounds(60, 606), None);
        assert_eq!(right.pane_bounds(668, 608), Some((0, 248)));
    }

    #[test]
    fn sidebar_does_not_hide_vertical_tabs_or_leave_a_native_gap() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let px = |css: f64| (css * scale).round() as i32;
            let (width, height) = (px(820.), px(560.));
            for sidebar in [true, false] {
                for vertical in [true, false] {
                    let rail = if sidebar { 60. } else { 0. };
                    let start = px(rail + if vertical { 164. } else { 0. });
                    let (left, full) = panes(width, height, scale, sidebar, vertical, false);
                    assert!(left.is_none());
                    assert_eq!(full.x, start);
                    assert_eq!(full.y, px(100.));
                    assert_eq!(full.x + full.width, width - px(4.));
                    assert_eq!(full.y + full.height, height - px(4.));
                    let (left, right) = panes(width, height, scale, sidebar, vertical, true);
                    let left = left.unwrap();
                    assert_eq!(left.x, full.x);
                    assert_eq!(right.x + right.width, full.x + full.width);
                    assert_eq!(right.x - left.x - left.width, px(2.));
                    for pane in [left, right, full] {
                        for side in [DrawerSide::Left, DrawerSide::Right] {
                            let clip = drawer_clip(Some(side), width, scale, sidebar).unwrap();
                            let edge = match side {
                                DrawerSide::Left => px(rail + 360.),
                                DrawerSide::Right => width - px(364.),
                            };
                            let local = (edge - pane.x).clamp(0, pane.width);
                            let expected = match side {
                                DrawerSide::Left => (local, pane.width),
                                DrawerSide::Right => (0, local),
                            };
                            assert_eq!(
                                clip.pane_bounds(pane.x, pane.width).unwrap_or((0, pane.width)),
                                expected,
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn narrow_vertical_split_and_fractional_dpi() {
        let scale = 1.25;
        let width = 1025; // 820 CSS px.
        let left = drawer_clip(Some(DrawerSide::Left), width, scale, true).unwrap();
        let right = drawer_clip(Some(DrawerSide::Right), width, scale, true).unwrap();
        assert_eq!(left.pane_bounds(280, 367), Some((245, 367)));
        assert_eq!(right.pane_bounds(280, 367), Some((0, 290)));
        assert_eq!(right.pane_bounds(650, 370), Some((0, 0)));
        assert_eq!(left.pane_bounds(650, 370), None);
    }
}
