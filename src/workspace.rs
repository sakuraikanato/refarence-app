//! Tab names, ordering and membership. Native window handles live outside this module.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_TABS: usize = 20;
pub const MAX_WINDOWS: usize = 16;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct WindowId(u64);

#[derive(Clone, Serialize, Deserialize)]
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

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Workspace {
    tabs: Vec<Tab>,
    selected: usize,
    next_window: u64,
}

impl Workspace {
    pub fn valid(&self, ids: BTreeSet<WindowId>) -> bool {
        let mut numbers = BTreeSet::new();
        let mut windows = BTreeSet::new();
        self.tabs.len() <= MAX_TABS
            && self.selected < self.tabs.len().max(1)
            && self.next_window < u64::MAX - 1000000
            && self.tabs.iter().all(|t| {
                (1..=MAX_TABS).contains(&t.number)
                    && numbers.insert(t.number)
                    && t.name.chars().count() <= 32
                    && t.windows.len() <= MAX_WINDOWS
                    && t.windows
                        .iter()
                        .all(|&id| id.0 > 0 && id.0 <= self.next_window && windows.insert(id))
            })
            && ids == windows
    }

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

    pub fn reorder(&mut self, from: usize, to: usize) {
        if from == to || from >= self.tabs.len() || to >= self.tabs.len() {
            return;
        }
        let selected = self.tabs[self.selected].number;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.selected = self.tabs.iter().position(|t| t.number == selected).unwrap();
    }

    pub fn move_window(&mut self, id: WindowId, to: usize) -> Result<(), &'static str> {
        let Some(tab) = self.tabs.get(to) else {
            return Err("移動先のタブがありません。");
        };
        if tab.windows.contains(&id) {
            return Ok(());
        }
        if tab.windows.len() >= MAX_WINDOWS {
            return Err("移動先のタブにはすでに16枚あります。別のタブを選んでください。");
        }
        if !self.tabs.iter().any(|tab| tab.windows.contains(&id)) {
            return Err("移動するウィンドウが見つかりません。");
        }
        self.close_window(id);
        self.tabs[to].windows.push(id);
        Ok(())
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
    fn reorder_preserves_selection_and_move_is_atomic() {
        let mut ws = Workspace::default();
        let id = ws.add_window().unwrap();
        ws.add_tab();
        ws.add_tab();
        ws.reorder(2, 0);
        assert_eq!(ws.active_index(), 0);
        ws.reorder(1, 0);
        assert_eq!(ws.active_index(), 1);
        ws.move_window(id, 1).unwrap();
        assert!(ws.tabs()[0].windows.is_empty());
        for _ in 0..MAX_WINDOWS - 1 {
            ws.add_window().unwrap();
        }
        ws.select(2);
        let last = ws.add_window().unwrap();
        assert!(ws.move_window(last, 1).is_err());
        assert_eq!(ws.active().unwrap().windows, [last]);
        assert_eq!(ws.tabs()[1].windows[0], id);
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
