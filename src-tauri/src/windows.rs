//! Which windows have a task, and which of them the user closed during the task.

use std::collections::HashSet;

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
