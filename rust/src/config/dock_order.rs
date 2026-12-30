use super::{CycleGroupConfig, ProfileConfig, RegionConfig};
use std::collections::HashSet;

// Replace only shared slots: never add a dock member to a hotkey group or
// move an unrelated/offline client out of its place in the preset.
pub(crate) fn project_order(current: &mut [String], desired: &[String]) {
    let mut seen = HashSet::new();
    let shared: Vec<_> = desired.iter().filter(|n| current.contains(n) && seen.insert(*n)).collect();
    let mut ordered = shared.iter();
    for name in current {
        if seen.contains(name) {
            if let Some(next) = ordered.next() { name.clone_from(next); }
        }
    }
}

fn remember(order: &mut Vec<String>, names: &[String]) {
    for name in names {
        if !order.contains(name) { order.push(name.clone()); }
    }
}

// A named preset owns its own order. For "all online", the first preset
// containing a title owns it, so overlapping hotkey groups stay independent.
fn owners(groups: &[CycleGroupConfig]) -> Vec<Vec<String>> {
    let mut seen = HashSet::new();
    groups.iter().map(|g| g.clients.iter().filter(|n| seen.insert(*n)).cloned().collect()).collect()
}

impl ProfileConfig {
    pub fn initialize_dock_order(&mut self) {
        let migrate = self.dock_order.is_empty();
        for group in &self.cycle_groups { remember(&mut self.dock_order, &group.clients); }
        for r in &mut self.regions {
            if migrate {
                // Old named docks have no ID link. Match only an unambiguous name + membership.
                let mut candidates = self.cycle_groups.iter().filter(|g| g.name == r.name && g.clients.len() == r.clients.len()
                    && r.clients.iter().all(|n| g.clients.contains(n)));
                if let (Some(g), None) = (candidates.next(), candidates.next()) {
                    r.source_cycle_id = Some(g.id.clone());
                }
                let preset = self.cycle_groups.iter().find(|g| Some(&g.id) == r.source_cycle_id.as_ref());
                let order = preset.map_or(&self.dock_order, |g| &g.clients);
                r.clients.sort_by_key(|n| order.iter().position(|t| t == n).unwrap_or(usize::MAX));
            }
            remember(&mut self.dock_order, &r.clients);
        }
    }

    pub fn order_for(&self, r: &RegionConfig) -> Vec<String> {
        let mut order = self.dock_order.clone();
        if let Some(g) = self.cycle_groups.iter().find(|g| Some(&g.id) == r.source_cycle_id.as_ref()) {
            remember(&mut order, &g.clients);
            project_order(&mut order, &g.clients);
        }
        order
    }

    pub fn sync_cycle_order(&mut self, previous: &[CycleGroupConfig]) {
        let old = owners(previous);
        let new = owners(&self.cycle_groups);
        for r in &mut self.regions {
            if r.source_cycle_id.as_ref().is_some_and(|id| !self.cycle_groups.iter().any(|g| &g.id == id)) {
                r.source_cycle_id = None;
            }
        }
        for (group, owned) in self.cycle_groups.iter().zip(new) {
            let before = previous.iter().position(|g| g.id == group.id);
            if before.is_some_and(|i| previous[i].clients == group.clients && old[i] == owned) { continue; }
            remember(&mut self.dock_order, &owned);
            project_order(&mut self.dock_order, &owned);
            for r in &mut self.regions {
                match &r.source_cycle_id {
                    Some(id) if id == &group.id => project_order(&mut r.clients, &group.clients),
                    None => project_order(&mut r.clients, &owned),
                    _ => (),
                }
            }
        }
    }

    // The roster can be filtered. Only move titles that the user actually saw,
    // leaving offline members and unrelated cycle presets in their own slots.
    pub fn reorder_clients(&mut self, titles: &[String]) {
        remember(&mut self.dock_order, titles);
        project_order(&mut self.dock_order, titles);
        let ownership = owners(&self.cycle_groups);
        for (group, owned) in self.cycle_groups.iter_mut().zip(ownership) {
            let linked = self.regions.iter().any(|r| r.source_cycle_id.as_ref() == Some(&group.id));
            if linked {
                project_order(&mut group.clients, titles);
            } else {
                let shared: Vec<_> = titles.iter().filter(|n| owned.contains(n)).cloned().collect();
                project_order(&mut group.clients, &shared);
            }
        }
        for r in &mut self.regions { project_order(&mut r.clients, titles); }
    }

    pub fn record_dock_order(&mut self, changed_id: Option<&str>) {
        for r in &self.regions { remember(&mut self.dock_order, &r.clients); }
        let Some(r) = self.regions.iter().find(|r| Some(r.id.as_str()) == changed_id) else { return };
        let ownership = owners(&self.cycle_groups);
        if let Some(id) = &r.source_cycle_id {
            if let Some(g) = self.cycle_groups.iter_mut().find(|g| &g.id == id) {
                project_order(&mut g.clients, &r.clients);
            }
            project_order(&mut self.dock_order, &r.clients);
            for owned in owners(&self.cycle_groups) { project_order(&mut self.dock_order, &owned); }
        } else {
            project_order(&mut self.dock_order, &r.clients);
            for (group, owned) in self.cycle_groups.iter_mut().zip(ownership) {
                let changed: Vec<_> = r.clients.iter().filter(|n| owned.contains(n)).cloned().collect();
                project_order(&mut group.clients, &changed);
            }
        }
    }
}
