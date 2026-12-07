//! Which windows have a task, and which of them the user closed during the task.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Files for the main window.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Handoff {
    pub tool: Option<String>,
    /// The ID of a ring. Then `tool` is None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring: Option<String>,
    pub paths: Vec<String>,
}

impl Handoff {
    /// The main window did not take `waiting`. The result has all the files, so no files are lost.
    /// A later tool or ring replaces the earlier one.
    pub fn join(waiting: Option<Self>, mut new: Self) -> Self {
        let Some(mut waiting) = waiting.filter(|waiting| !waiting.paths.is_empty()) else {
            return new;
        };
        if new.paths.is_empty() {
            return waiting;
        }
        if new.tool.is_some() || new.ring.is_some() {
            (waiting.tool, waiting.ring) = (new.tool, new.ring);
        }
        waiting.paths.append(&mut new.paths);
        waiting
    }
}

#[test]
fn two_handoffs_keep_all_the_files() {
    let new = |tool: Option<&str>, paths: &[&str]| Handoff {
        tool: tool.map(str::to_owned),
        ring: None,
        paths: paths.iter().map(|path| path.to_string()).collect(),
    };
    let first = new(Some("merge"), &["a"]);
    assert_eq!(Handoff::join(None, first.clone()), first);
    assert_eq!(Handoff::join(Some(first.clone()), new(None, &[])), first);
    assert_eq!(
        Handoff::join(Some(first.clone()), new(Some("merge"), &["b"])),
        new(Some("merge"), &["a", "b"])
    );
    assert_eq!(
        Handoff::join(Some(first.clone()), new(Some("split"), &["b"])),
        new(Some("split"), &["a", "b"])
    );
    assert_eq!(
        Handoff::join(Some(first.clone()), new(None, &["b"])),
        new(Some("merge"), &["a", "b"])
    );
    let ring = Handoff {
        ring: Some("1".into()),
        ..new(None, &["b"])
    };
    assert_eq!(
        Handoff::join(Some(first), ring),
        Handoff {
            ring: Some("1".into()),
            ..new(None, &["a", "b"])
        }
    );
}

#[derive(Default)]
pub struct Windows {
    busy: HashSet<String>,
    hidden: HashSet<String>,
}

impl Windows {
    /// The user closes a window. True: hide it, because its task continues. False: destroy it.
    pub fn close(&mut self, label: &str) -> bool {
        let busy = self.busy.contains(label);
        if busy {
            self.hidden.insert(label.into());
        }
        busy
    }

    /// The task starts or ends. True: destroy the window, because the user closed it and all was correct.
    pub fn set_busy(&mut self, label: &str, busy: bool, failed: bool) -> bool {
        if busy {
            self.busy.insert(label.into());
        } else {
            self.busy.remove(label);
        }
        !busy && !failed && self.hidden.remove(label)
    }

    /// True if the window was hidden. The caller shows it.
    pub fn show(&mut self, label: &str) -> bool {
        self.hidden.remove(label)
    }

    pub fn destroyed(&mut self, label: &str) {
        self.busy.remove(label);
        self.hidden.remove(label);
    }
}

#[test]
fn a_busy_window_hides() {
    let mut windows = Windows::default();
    assert!(!windows.close("mini"));

    // The user closes it, and all the files are correct.
    assert!(!windows.set_busy("mini", true, false));
    assert!(!windows.close("main") && windows.close("mini"));
    assert!(windows.set_busy("mini", false, false));

    // One file fails: the window stays until the user sees it.
    windows.set_busy("mini", true, false);
    assert!(windows.close("mini"));
    assert!(!windows.set_busy("mini", false, true));
    assert!(windows.show("mini") && !windows.show("mini"));
    assert!(!windows.close("mini"));

    // The user opens it again during the task: it does not close at the end.
    windows.set_busy("mini", true, false);
    assert!(windows.close("mini") && windows.show("mini"));
    assert!(!windows.set_busy("mini", false, false));
}

/// A rectangle: x, y, width and height.
pub type Area = [f64; 4];

/// A monitor: its full area and its work area (without the menu bar and the taskbar), as Tauri gives them.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub monitor: Area,
    pub work: Area,
    pub scale: f64,
}

/// The position of the mini window: under the icon in the menu bar, or above the icon in the taskbar,
/// and always inside the work area. `size` is in logical units.
///
/// macOS (`points`): the icon rect and the monitors are points multiplied by the scale of their own screen,
/// so two screens with different scales do not share one space. Thus the calculation uses points, the pointer
/// (the place of the click, in points) selects the screen, and the result is in points.
/// The other systems have one physical space. Then all the values and the result are physical pixels.
pub fn mini_position(
    icon: Area,
    pointer: (f64, f64),
    screens: &[Screen],
    size: (f64, f64),
    points: bool,
) -> Option<(f64, f64)> {
    let unit = |screen: &Screen| if points { screen.scale } else { 1.0 };
    let inside = |area: Area, (x, y): (f64, f64)| {
        (area[0]..area[0] + area[2]).contains(&x) && (area[1]..area[1] + area[3]).contains(&y)
    };
    let center = |area: Area| (area[0] + area[2] / 2.0, area[1] + area[3] / 2.0);
    let screen = screens
        .iter()
        .find(|screen| inside(screen.monitor.map(|value| value / unit(screen)), pointer))
        .or_else(|| {
            let icon = |screen: &Screen| icon.map(|value| value / unit(screen));
            screens.iter().find(|screen| {
                inside(
                    screen.monitor.map(|value| value / unit(screen)),
                    center(icon(screen)),
                )
            })
        })?;
    let icon = icon.map(|value| value / unit(screen));
    let [left, top, width, height] = screen.work.map(|value| value / unit(screen));
    let (right, bottom) = (left + width, top + height);
    let scale = if points { 1.0 } else { screen.scale };
    let (width, height) = (size.0 * scale, size.1 * scale);
    let (x, y) = center(icon);
    // The menu bar is at the top. The taskbar of Windows is usually at the bottom.
    let y = if y < (top + bottom) / 2.0 {
        top
    } else {
        (bottom - height).max(top)
    };
    Some(((x - width / 2.0).min(right - width).max(left), y))
}

#[test]
fn the_mini_window_opens_at_the_icon() {
    let screen = |monitor, work, scale| Screen {
        monitor,
        work,
        scale,
    };
    let size = (360.0, 440.0);
    // macOS, scale 1: under the icon.
    let normal = [screen(
        [0.0, 0.0, 1440.0, 900.0],
        [0.0, 25.0, 1440.0, 875.0],
        1.0,
    )];
    let place = |icon, pointer, screens: &[Screen], points| {
        mini_position(icon, pointer, screens, size, points)
    };
    assert_eq!(
        place([700.0, 0.0, 30.0, 24.0], (715.0, 10.0), &normal, true),
        Some((535.0, 25.0))
    );
    // macOS, scale 2 (the reported error: 1800 x 1169 points). The icon is near the right edge.
    let retina = [screen(
        [0.0, 0.0, 3600.0, 2338.0],
        [0.0, 74.0, 3600.0, 2264.0],
        2.0,
    )];
    assert_eq!(
        place([3400.0, 0.0, 60.0, 74.0], (1715.0, 10.0), &retina, true),
        Some((1440.0, 37.0))
    );
    // Near the left edge, the window stays inside the screen.
    assert_eq!(
        place([4.0, 0.0, 60.0, 74.0], (5.0, 10.0), &retina, true),
        Some((0.0, 37.0))
    );
    // Windows, scale 2, taskbar at the bottom: above the icon, in physical pixels.
    let windows = [screen(
        [0.0, 0.0, 3840.0, 2160.0],
        [0.0, 0.0, 3840.0, 2064.0],
        2.0,
    )];
    assert_eq!(
        place(
            [3700.0, 2080.0, 48.0, 80.0],
            (3720.0, 2100.0),
            &windows,
            false
        ),
        Some((3120.0, 1184.0))
    );
    assert_eq!(
        place(
            [1000.0, 2080.0, 48.0, 80.0],
            (1020.0, 2100.0),
            &windows,
            false
        ),
        Some((664.0, 1184.0))
    );
    // macOS with two screens: a Retina screen and a screen with scale 1 at its right.
    let two = [
        retina[0],
        screen(
            [1800.0, 0.0, 1920.0, 1080.0],
            [1800.0, 25.0, 1920.0, 1055.0],
            1.0,
        ),
    ];
    assert_eq!(
        place([3500.0, 0.0, 30.0, 24.0], (3510.0, 10.0), &two, true),
        Some((3335.0, 25.0))
    );
    assert_eq!(
        place([3400.0, 0.0, 60.0, 74.0], (1715.0, 10.0), &two, true),
        Some((1440.0, 37.0))
    );
    // Windows with a second screen at the left, at negative coordinates.
    let left = [
        windows[0],
        screen(
            [-1920.0, 0.0, 1920.0, 1080.0],
            [-1920.0, 0.0, 1920.0, 1040.0],
            1.0,
        ),
    ];
    assert_eq!(
        place([-100.0, 1045.0, 24.0, 30.0], (-90.0, 1050.0), &left, false),
        Some((-360.0, 600.0))
    );
    // Without a screen at the icon, the window keeps its position.
    assert_eq!(
        place([9000.0, 0.0, 9.0, 9.0], (9000.0, 0.0), &normal, true),
        None
    );
}
