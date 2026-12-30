//! Shortcuts for installed apps. The Apps folder is the source of truth. A
//! shortcut to a package that is gone is dropped, and an app without one
//! gets a place in the Applications group. Stock layouts never look.
use super::*;
use crate::apps::{self, AppId};

const GROUP: &str = "Applications";

impl Manager {
    pub(super) fn sync_apps(&mut self) {
        let generation = apps::generation();
        if self.apps_seen.is_none_or(|seen| seen == generation) {
            return;
        }
        self.apps_seen = Some(generation);
        let installed = apps::list();
        let app = |t: &Shortcut| match t.target {
            Target::Native(Kind::App(id)) => Some(id),
            _ => None,
        };
        for id in (0..self.groups.len()).rev() {
            let items = &mut self.groups[id].items;
            let before = items.len();
            items.retain(|t| app(t).is_none_or(|id| installed.iter().any(|a| a.id == id)));
            let changed = items.len() != before;
            self.apps_changed |= changed;
            if changed && items.is_empty() && self.groups[id].name == GROUP && self.groups.len() > 1
            {
                self.remove_group(id);
            }
        }
        let mut target = None;
        for a in &installed {
            if self.shortcuts(a.id) > 0 {
                continue;
            }
            let id = match self.groups.iter().position(|g| g.name == GROUP) {
                Some(id) => id,
                None if self.groups.len() < 40 => {
                    self.groups.push(Group::new(GROUP));
                    self.stack.push(self.groups.len() - 1);
                    self.groups.len() - 1
                }
                None => break,
            };
            if self.groups[id].items.len() >= 50 {
                break;
            }
            let (w, h) = self.client_size;
            let group = &mut self.groups[id];
            let frame = fit(group.frame.unwrap_or_else(|| cascade(id, w, h)), w, h);
            let mut item = Shortcut::new(Target::Native(Kind::App(a.id)));
            (item.x, item.y) = group.vacant(frame);
            group.items.push(item);
            target = Some(id);
        }
        if let Some(id) = target {
            self.apps_changed = true;
            self.restore(id);
        }
    }

    pub(super) fn remove_group(&mut self, id: usize) {
        self.groups.remove(id);
        self.stack.retain(|&index| index != id);
        for index in &mut self.stack {
            if *index > id {
                *index -= 1
            }
        }
    }

    fn shortcuts(&self, id: AppId) -> usize {
        self.groups
            .iter()
            .flat_map(|g| &g.items)
            .filter(|t| t.target == Target::Native(Kind::App(id)))
            .count()
    }

    /// Deleting the last shortcut to an app uninstalls it.
    pub(super) fn last_shortcut(&self) -> Option<AppId> {
        let item = self.groups[self.active()].items.first()?;
        match item.target {
            Target::Native(Kind::App(id)) if self.has_item() && self.shortcuts(id) == 1 => Some(id),
            _ => None,
        }
    }
}
