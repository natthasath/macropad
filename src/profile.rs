//! Portable JSON profiles. Passwords are deliberately left out so a shared
//! profile never leaks them.

use serde::{Deserialize, Serialize};

use crate::device::Snapshot;
use crate::protocol::{Key, Light, Text};

#[derive(Debug, Serialize, Deserialize)]
pub struct Profile {
    pub format: u32,
    pub device: String,
    pub keys: Vec<Key>,
    pub lights: Vec<Light>,
    pub texts: Vec<Text>,
}

impl Profile {
    pub fn from_snapshot(s: &Snapshot) -> Self {
        Self {
            format: 1,
            device: s.name.clone(),
            keys: s.keys.clone(),
            lights: s.lights.clone(),
            texts: s.texts.iter().filter(|t| !t.content.is_empty()).cloned().collect(),
        }
    }

    /// Returns the device entries that differ from this profile, already
    /// merged (device geometry and key types are kept).
    pub fn changes_for(&self, s: &Snapshot) -> (Vec<Key>, Vec<Light>, Vec<Text>) {
        let keys = s
            .keys
            .iter()
            .filter_map(|cur| {
                let p = self.keys.iter().find(|k| k.id == cur.id)?;
                let mut merged = cur.clone();
                for (slot, f) in merged.functions.iter_mut().zip(&p.functions) {
                    *slot = *f;
                }
                (merged != *cur).then_some(merged)
            })
            .collect();
        let lights = s
            .lights
            .iter()
            .filter_map(|cur| {
                let p = self.lights.iter().find(|l| l.id == cur.id)?;
                let mut merged = cur.clone();
                for (slot, step) in merged.steps.iter_mut().zip(&p.steps) {
                    *slot = step.clone();
                }
                (merged != *cur).then_some(merged)
            })
            .collect();
        // Slots missing from the profile were empty when it was exported.
        let texts = s
            .texts
            .iter()
            .filter_map(|cur| {
                let content = self
                    .texts
                    .iter()
                    .find(|t| t.id == cur.id)
                    .map(|t| t.content.clone())
                    .unwrap_or_default();
                (content != cur.content).then(|| Text { id: cur.id, content })
            })
            .collect();
        (keys, lights, texts)
    }
}
