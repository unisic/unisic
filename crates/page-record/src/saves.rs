//! The saves in flight for the header's Saving pill (AppContext::setSaveProgress): a
//! recording written out, a clip, a kept session, a trimmed copy.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering::Relaxed},
};

// Per mille plus one each; 0 while that save cannot tell.
static SAVES: Mutex<Vec<Arc<AtomicU32>>> = Mutex::new(Vec::new());

/// One save, counted until it is dropped.
pub(crate) struct Save(Arc<AtomicU32>);

impl Save {
    pub(crate) fn begin() -> Self {
        let save = Arc::new(AtomicU32::new(0));
        SAVES.lock().unwrap_or_else(|e| e.into_inner()).push(save.clone());
        unisic_upload::activity::begin();
        Save(save)
    }

    pub(crate) fn set(&self, done: f32) {
        self.0.store((done.clamp(0., 1.) * 1000.) as u32 + 1, Relaxed);
    }
}

impl Drop for Save {
    fn drop(&mut self) {
        SAVES.lock().unwrap_or_else(|e| e.into_inner()).retain(|s| !Arc::ptr_eq(s, &self.0));
    }
}

/// None while nothing is saved, else the save furthest from done, Some(None) while
/// none of them can tell.
pub fn saving() -> Option<Option<f32>> {
    furthest(&SAVES.lock().unwrap_or_else(|e| e.into_inner()))
}

fn furthest(saves: &[Arc<AtomicU32>]) -> Option<Option<f32>> {
    let known = saves.iter().filter_map(|s| s.load(Relaxed).checked_sub(1)).min();
    (!saves.is_empty()).then(|| known.map(|p| p as f32 / 1000.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_shows_the_save_furthest_from_done() {
        let save = |p| Arc::new(AtomicU32::new(p));
        assert_eq!(furthest(&[]), None);
        assert_eq!(furthest(&[save(0)]), Some(None));
        assert_eq!(furthest(&[save(0), save(901), save(301)]), Some(Some(0.3)));
        let one = Save::begin();
        one.set(0.5);
        assert!(SAVES.lock().unwrap().iter().any(|s| s.load(Relaxed) == 501));
        drop(one);
        assert!(!SAVES.lock().unwrap().iter().any(|s| s.load(Relaxed) == 501));
    }
}
