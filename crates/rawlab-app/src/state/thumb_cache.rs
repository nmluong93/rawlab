//! Which grid thumbnails are loaded, loading or failed, and which to drop when too many are
//! loaded. Generic over the loaded value so it is tested without a window; the app stores
//! egui textures in it.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use rawlab_core::PhotoId;

/// Thumbnails kept loaded at most. At 320x213 RGBA that is about 55 MB of textures, a few
/// screens of grid, so scrolling back is instant without breaking the idle memory budget.
pub const THUMB_CACHE_CAPACITY: usize = 200;

/// One request to load a photo's thumbnail. Its result is kept only if no newer request for
/// the photo started meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThumbLoad {
    pub id: PhotoId,
    generation: u64,
}

enum Slot<T> {
    Loading(u64),
    Ready { value: T, used: u64 },
    Failed,
}

/// Loaded thumbnails, least recently drawn dropped first.
pub struct ThumbCache<T> {
    slots: HashMap<PhotoId, Slot<T>>,
    capacity: usize,
    clock: u64,
    loads: u64,
}

impl<T> ThumbCache<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            slots: HashMap::new(),
            capacity: capacity.max(1),
            clock: 0,
            loads: 0,
        }
    }

    /// The loaded thumbnail, marked as just used.
    pub fn get(&mut self, id: PhotoId) -> Option<&T> {
        self.clock += 1;
        match self.slots.get_mut(&id) {
            Some(Slot::Ready { value, used }) => {
                *used = self.clock;
                Some(value)
            }
            _ => None,
        }
    }

    /// Of `wanted`, the ids nobody has asked to load yet; they are marked loading, so each is
    /// requested once. Pass each returned load back to [`ThumbCache::finish`].
    pub fn start_loading(&mut self, wanted: &[PhotoId]) -> Vec<ThumbLoad> {
        let mut new = Vec::new();
        for &id in wanted {
            if let Entry::Vacant(e) = self.slots.entry(id) {
                self.loads += 1;
                e.insert(Slot::Loading(self.loads));
                new.push(ThumbLoad {
                    id,
                    generation: self.loads,
                });
            }
        }
        new
    }

    /// Store a load result (`None`: it failed, do not retry). The result of a load that was
    /// overtaken (the photo was invalidated, and maybe requested again) is dropped, so a stale
    /// thumbnail never replaces a newer one.
    pub fn finish(&mut self, load: ThumbLoad, value: Option<T>) {
        let id = load.id;
        if !matches!(self.slots.get(&id), Some(Slot::Loading(g)) if *g == load.generation) {
            return;
        }
        self.clock += 1;
        let slot = match value {
            Some(value) => Slot::Ready {
                value,
                used: self.clock,
            },
            None => Slot::Failed,
        };
        self.slots.insert(id, slot);
        self.evict();
    }

    /// Forget a photo's thumbnail so it is loaded again (it changed or was removed).
    pub fn invalidate(&mut self, id: PhotoId) {
        self.slots.remove(&id);
    }

    /// Whether the photo's load failed (it is not retried until invalidated).
    pub fn failed(&self, id: PhotoId) -> bool {
        matches!(self.slots.get(&id), Some(Slot::Failed))
    }

    /// Number of loaded thumbnails.
    pub fn loaded(&self) -> usize {
        self.slots
            .values()
            .filter(|s| matches!(s, Slot::Ready { .. }))
            .count()
    }

    fn evict(&mut self) {
        let excess = self.loaded().saturating_sub(self.capacity);
        if excess == 0 {
            return;
        }
        let mut ready: Vec<(u64, PhotoId)> = self
            .slots
            .iter()
            .filter_map(|(id, s)| match s {
                Slot::Ready { used, .. } => Some((*used, *id)),
                _ => None,
            })
            .collect();
        ready.sort_unstable();
        for (_, id) in ready.into_iter().take(excess) {
            self.slots.remove(&id);
        }
    }
}
