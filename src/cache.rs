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
    hits: u64,
    misses: u64,
}
fn weight(data: &Frames) -> usize {
    data.rgb.capacity() + data.samples.capacity() * std::mem::size_of::<f32>()
}
impl FrameCache {
    pub fn usage(&self) -> (usize, usize, u64, u64) {
        let state = self.inner.lock().unwrap();
        (state.bytes, self.limit, state.hits, state.misses)
    }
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
        // A completed playback block supersedes any single-frame seek it covers.
        if !data.samples.is_empty() {
            let end = data.first + data.count as i64;
            let mut reclaimed = 0;
            inner.chunks.retain(|entry| {
                let replace = entry.first >= data.first && entry.first + entry.count as i64 <= end;
                if replace {
                    reclaimed += weight(entry)
                }
                !replace
            });
            inner.bytes -= reclaimed;
        }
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
        });
        let Some(i) = i else {
            inner.misses += 1;
            return None;
        };
        inner.hits += 1;
        let hit = inner.chunks.remove(i)?;
        inner.chunks.push_back(hit.clone());
        Some(hit)
    }
    pub fn contains_playback(&self, first: i64, count: i64) -> bool {
        self.inner.lock().unwrap().chunks.iter().any(|d| {
            !d.samples.is_empty() && d.first <= first && d.first + d.count as i64 >= first + count
        })
    }
    /// After a seek, the first block may start inside a previously decoded interval.
    pub fn playback(&self, first: i64, count: i64, fps: f64) -> Option<Arc<Frames>> {
        let end = first + count;
        let hit = {
            let mut state = self.inner.lock().unwrap();
            let Some(i) = state.chunks.iter().rposition(|d| {
                !d.samples.is_empty() && d.first <= first && d.first + d.count as i64 >= end
            }) else {
                state.misses += 1;
                return None;
            };
            let data = state.chunks.remove(i)?;
            state.chunks.push_back(data.clone());
            state.hits += 1;
            data
        };
        if hit.first == first && hit.count as i64 == count {
            return Some(hit);
        }
        let stride = hit.size[0] * hit.size[1] * 3;
        let offset = (first - hit.first) as usize * stride;
        let sample = |frame| crate::render::sample_span(hit.first, frame, fps, 48000.) as usize * 2;
        Some(Arc::new(Frames {
            first,
            count: count as usize,
            size: hit.size,
            inputs: hit.inputs.clone(),
            rgb: hit
                .rgb
                .get(offset..offset + count as usize * stride)?
                .to_vec(),
            samples: hit.samples.get(sample(first)..sample(end))?.to_vec(),
        }))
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
