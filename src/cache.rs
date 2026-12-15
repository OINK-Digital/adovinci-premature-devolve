//! A playback worker owns a clone of this handle. Replacing it isolates stale workers
//! when the project, selected source, proxy preference or requested size changes.
use crate::render::Frames;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct FrameCache {
    limit: usize,
    inner: Arc<Mutex<Contents>>,
}
#[derive(Default)]
struct Contents {
    chunks: VecDeque<Arc<Frames>>,
    bytes: usize,
}
fn weight(data: &Frames) -> usize {
    data.rgb.capacity() + data.samples.capacity() * std::mem::size_of::<f32>()
}
impl FrameCache {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            inner: Default::default(),
        }
    }
    pub fn insert(&self, data: Arc<Frames>) {
        let bytes = weight(&data);
        if bytes > self.limit || data.count == 0 {
            return;
        }
        let mut inner = self.inner.lock().unwrap();
        while inner.bytes + bytes > self.limit {
            let Some(old) = inner.chunks.pop_front() else {
                break;
            };
            inner.bytes -= weight(&old);
        }
        inner.bytes += bytes;
        inner.chunks.push_back(data)
    }
    pub fn lookup(&self, first: i64, count: i64, playback: bool) -> Option<Arc<Frames>> {
        let mut inner = self.inner.lock().unwrap();
        let i = inner.chunks.iter().rposition(|data| {
            if playback {
                data.first == first && data.count as i64 == count && !data.samples.is_empty()
            } else {
                first >= data.first && first < data.first + data.count as i64
            }
        })?;
        let hit = inner.chunks.remove(i)?;
        inner.chunks.push_back(hit.clone());
        Some(hit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chunk(first: i64, audio: bool) -> Arc<Frames> {
        Arc::new(Frames {
            inputs: vec![],
            first,
            count: 2,
            size: [2, 2],
            rgb: vec![0; 24],
            samples: if audio { vec![0.; 2] } else { vec![] },
        })
    }
    #[test]
    fn seek_reuses_playback_but_never_substitutes_silent_frames() {
        let cache = FrameCache::new(64);
        let a = chunk(0, true);
        cache.insert(a.clone());
        cache.insert(chunk(2, false));
        assert!(Arc::ptr_eq(&a, &cache.lookup(1, 1, false).unwrap()));
        assert!(cache.lookup(2, 2, true).is_none());
        assert!(cache.lookup(1, 2, true).is_none());
        cache.insert(chunk(4, true));
        assert!(cache.lookup(2, 1, false).is_none());
        assert!(cache.lookup(0, 2, true).is_some());
        assert!(cache.lookup(4, 2, true).is_some());
        assert!(FrameCache::new(64).lookup(4, 2, true).is_none());
    }
}

/// Return at most 80 ms from the audible stereo mix, retaining L/R order in reverse.
pub fn snippet(samples: &[f32], index: usize, count: usize, reverse: bool) -> Vec<f32> {
    let frames = samples.len() / 2;
    if count == 0 || index >= count || frames == 0 {
        return vec![];
    }
    let pivot = frames * (index + usize::from(reverse)) / count;
    let n = 3840.min(if reverse { pivot } else { frames - pivot });
    let mut result = Vec::with_capacity(n * 2);
    for i in 0..n {
        let j = if reverse { pivot - 1 - i } else { pivot + i };
        let envelope = (i.min(n - i - 1) as f32 / 120.).min(1.);
        result.extend([samples[2 * j] * envelope, samples[2 * j + 1] * envelope]);
    }
    result
}
