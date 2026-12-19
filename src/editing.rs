//! Timeline gestures resolve to ordinary operations in one revision.
use crate::model::*;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

impl Project {
    pub fn partners<'a>(&'a self, c: &Clip, linked: bool) -> Vec<&'a Clip> {
        self.clips
            .iter()
            .filter(|x| x.id == c.id || linked && !c.link.is_empty() && x.link == c.link)
            .collect()
    }

    pub fn sync_delta(&self, c: &Clip) -> Option<i64> {
        if c.link.is_empty() || c.speed == 0. || self.track(&c.track).ok()?.kind != "audio" {
            return None;
        }
        let take = &self.asset(&c.media).ok()?.studio_take;
        let video = self.clips.iter().find(|x| {
            x.link == c.link
                && (x.media == c.media
                    || (!take.is_empty()
                        && self.asset(&x.media).is_ok_and(|m| &m.studio_take == take)))
                && x.speed == c.speed
                && self.track(&x.track).is_ok_and(|t| t.kind == "video")
        })?;
        let origin = |x: &Clip| {
            x.start as f64 + if x.speed < 0. { x.len as f64 } else { 0. }
                - x.source * self.settings.fps / x.speed
        };
        Some((origin(c) - origin(video)).round() as i64)
    }
    pub fn resync(&self, c: &Clip) -> Result<Value> {
        let delta = self
            .sync_delta(c)
            .context("Select linked audio from the same recording")?;
        let start = c.start - delta;
        ensure!(
            start >= 0
                && !self.clips.iter().any(|x| x.track == c.track
                    && x.id != c.id
                    && x.start < start + c.len
                    && x.end() > start),
            "Cannot resync without overlapping another clip or crossing zero"
        );
        Ok(json!({"op":"move","id":c.id,"start":start}))
    }
    pub fn linked_resize(
        &self,
        c: &Clip,
        left: bool,
        delta: i64,
        linked: bool,
    ) -> Result<Vec<Value>> {
        let mut ops = vec![];
        for x in self.partners(c, linked) {
            let (lo, hi) = self.edge_bounds(x, left);
            let (a, b) = if left {
                (x.start + delta, x.end())
            } else {
                (x.start, x.end() + delta)
            };
            ensure!(
                (lo..=hi).contains(&if left { a } else { b }),
                "Trim blocked by source or neighbour on {}",
                x.track
            );
            ops.push(json!({"op":"resize","id":x.id,"start":a,"end":b}));
        }
        Ok(ops)
    }
    pub fn linked_split(
        &self,
        c: &Clip,
        frame: i64,
        linked: bool,
    ) -> Result<(Vec<Value>, Vec<String>)> {
        let members = self.partners(c, linked);
        let link = if members.len() > 1 {
            uid()
        } else {
            String::new()
        };
        let mut ops = vec![];
        let mut ids = vec![];
        for x in members {
            ensure!(
                x.start < frame && x.end() > frame,
                "Playhead outside linked clip on {}",
                x.track
            );
            let id = uid();
            ops.push(json!({"op":"split","id":x.id,"frame":frame,"new_link":link,"new_id":id}));
            if x.id == c.id {
                ids.insert(0, id)
            } else {
                ids.push(id)
            }
        }
        Ok((ops, ids))
    }
    pub fn gap_extract(&self, track: &str, a: i64, b: i64, linked: bool) -> Result<Vec<Value>> {
        let mut lanes = BTreeSet::from([track]);
        if linked
            && let Some(next) = self
                .clips
                .iter()
                .filter(|c| c.track == track && c.start >= b)
                .min_by_key(|c| c.start)
        {
            for partner in self.partners(next, true) {
                lanes.insert(&partner.track);
            }
        }
        let mut ops = vec![];
        for lane in lanes {
            self.safe_extract(lane, a, b, &BTreeSet::new())?;
            ops.push(json!({"op":"extract","track":lane,"start":a,"end":b}));
        }
        Ok(ops)
    }
    pub fn linked_ripple(
        &self,
        track: &str,
        frame: i64,
        previous: bool,
        linked: bool,
    ) -> Result<(Vec<Value>, i64)> {
        let (op, a) = self.ripple_to(track, frame, previous)?;
        let b = op["end"].as_i64().unwrap();
        let targets = self
            .clips
            .iter()
            .filter(|c| c.track == track && c.start < b && c.end() > a)
            .collect::<Vec<_>>();
        if targets.is_empty() {
            return Ok((self.gap_extract(track, a, b, linked)?, a));
        }
        ensure!(
            targets.len() == 1,
            "Ripple blocked by overlapping clips on {track}"
        );
        if !linked {
            return Ok((vec![op], a));
        }
        let mut ids = BTreeSet::new();
        let mut lanes = BTreeSet::new();
        for c in targets {
            for partner in self.partners(c, true) {
                ids.insert(partner.id.as_str());
                lanes.insert(partner.track.as_str());
            }
        }
        let mut ops = vec![];
        for lane in lanes {
            self.safe_extract(lane, a, b, &ids)?;
            ops.push(json!({"op":"extract","track":lane,"start":a,"end":b}));
        }
        Ok((ops, a))
    }
    fn safe_extract(&self, lane: &str, a: i64, b: i64, allowed: &BTreeSet<&str>) -> Result<()> {
        ensure!(
            !self.track(lane)?.locked,
            "Ripple blocked • {lane} is locked"
        );
        if let Some(c) = self.clips.iter().find(|x| {
            x.track == lane && x.start < b && x.end() > a && !allowed.contains(x.id.as_str())
        }) {
            anyhow::bail!("Ripple would cut unselected clip {} on {lane}", c.id)
        }
        Ok(())
    }
    pub fn ripple_selection(&self, clips: &[Clip], linked: bool) -> Result<Vec<Value>> {
        let mut intervals: BTreeMap<&str, Vec<(i64, i64)>> = BTreeMap::new();
        let mut allowed = BTreeSet::new();
        for c in clips {
            let members = self.partners(c, linked);
            for x in &members {
                allowed.insert(x.id.as_str());
                intervals
                    .entry(&x.track)
                    .or_default()
                    .extend(members.iter().map(|m| (m.start, m.end())));
            }
        }
        let mut ops = vec![];
        for (track, mut ranges) in intervals {
            ranges.sort_unstable();
            let mut combined: Vec<(i64, i64)> = vec![];
            for (a, b) in ranges {
                if let Some(last) = combined.last_mut()
                    && a <= last.1
                {
                    last.1 = last.1.max(b)
                } else {
                    combined.push((a, b))
                }
            }
            for (a, b) in combined.into_iter().rev() {
                self.safe_extract(track, a, b, &allowed)?;
                ops.push(json!({"op":"extract","track":track,"start":a,"end":b}))
            }
        }
        Ok(ops)
    }
}
