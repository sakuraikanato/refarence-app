//! Tab names, ordering and membership. Native window handles live outside this module.

pub const MAX_TABS: usize = 20;
pub const MAX_WINDOWS: usize = 16;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WindowId(u64);

pub struct Tab {
    number: usize,
    pub name: String,
    pub windows: Vec<WindowId>,
}

impl Tab {
    pub fn title(&self) -> String {
        if self.name.trim().is_empty() {
            format!("タブ（{}）", self.number)
        } else {
            self.name.trim().to_owned()
        }
    }
}

#[derive(Default)]
pub struct Workspace {
    tabs: Vec<Tab>,
    selected: usize,
    next_window: u64,
}

impl Workspace {
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active_index(&self) -> usize {
        self.selected
    }

    pub fn active(&self) -> Option<&Tab> {
        self.tabs.get(self.selected)
    }

    pub fn select(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.selected = index;
        }
    }

    pub fn rename(&mut self, name: &str) {
        if let Some(tab) = self.tabs.get_mut(self.selected) {
            tab.name = name.trim().chars().take(32).collect();
        }
    }

    pub fn add_tab(&mut self) {
        if self.tabs.len() == MAX_TABS {
            return;
        }
        let number = (1..=MAX_TABS)
            .find(|n| self.tabs.iter().all(|tab| tab.number != *n))
            .expect("at least one free tab number");
        self.selected = self.tabs.len();
        self.tabs.push(Tab {
            number,
            name: String::new(),
            windows: Vec::new(),
        });
    }

    pub fn remove_active(&mut self) -> Option<Tab> {
        self.active()?;
        let removed = self.tabs.remove(self.selected);
        self.selected = self.selected.min(self.tabs.len().saturating_sub(1));
        Some(removed)
    }

    pub fn add_window(&mut self) -> Option<WindowId> {
        if self.tabs.is_empty() {
            self.add_tab();
        }
        let tab = &mut self.tabs[self.selected];
        if tab.windows.len() == MAX_WINDOWS {
            return None;
        }
        self.next_window += 1;
        let id = WindowId(self.next_window);
        tab.windows.push(id);
        Some(id)
    }

    pub fn close_window(&mut self, id: WindowId) {
        for tab in &mut self.tabs {
            tab.windows.retain(|item| *item != id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_keep_independent_windows_even_with_duplicate_titles() {
        let mut ws = Workspace::default();
        let first = ws.add_window().unwrap();
        assert_eq!(ws.active().unwrap().title(), "タブ（1）");
        ws.rename(" 人物 ");
        ws.add_tab();
        let second = ws.add_window().unwrap();
        ws.rename("人物");
        ws.select(0);
        assert_eq!(ws.active().unwrap().windows, [first]);
        ws.close_window(second);
        assert_eq!(ws.remove_active().unwrap().windows, [first]);
        assert!(ws.active().unwrap().windows.is_empty());
        ws.rename("  ");
        assert_eq!(ws.active().unwrap().title(), "タブ（2）");
        ws.add_tab();
        assert_eq!(ws.active().unwrap().title(), "タブ（1）");
        assert_ne!(ws.add_window().unwrap(), first);
    }

    #[test]
    fn limits_and_deleting_last_tab() {
        let mut ws = Workspace::default();
        for _ in 0..MAX_WINDOWS {
            ws.add_window().unwrap();
        }
        assert!(ws.add_window().is_none());
        for _ in 0..MAX_TABS {
            ws.add_tab();
        }
        assert_eq!(ws.tabs().len(), MAX_TABS);
        for _ in 0..MAX_TABS {
            ws.remove_active().unwrap();
        }
        assert!(ws.active().is_none());
        assert!(ws.add_window().is_some());
    }
}
