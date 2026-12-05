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
