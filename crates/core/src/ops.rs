//! Editing operations on a sequence. All of them keep the invariants checked by [`Sequence::validate`].
use crate::{ids::*, project::*, time::Time};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Start,
    End,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaceMode {
    /// Replaces whatever is underneath.
    Overwrite,
    /// Pushes everything after it, in all unlocked tracks.
    Insert,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum OpError {
    NotFound,
    Locked,
    WrongTrack,
    NoRoom,
}
impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            OpError::NotFound => "No se encontró el clip o la pista",
            OpError::Locked => "La pista está bloqueada",
            OpError::WrongTrack => "Ese clip no va en ese tipo de pista",
            OpError::NoRoom => "No hay espacio para hacerlo",
        })
    }
}
impl std::error::Error for OpError {}
type R<T = ()> = Result<T, OpError>;

fn accepts(kind: TrackKind, s: &Source) -> bool {
    match kind {
        TrackKind::Video => true,
        TrackKind::Audio => matches!(s, Source::Media(_) | Source::Sequence(_)),
    }
}

impl Track {
    fn insert_sorted(&mut self, c: Clip) {
        let i = self.clips.partition_point(|x| x.start < c.start);
        self.clips.insert(i, c);
    }
    /// Make `[from, to)` empty, trimming or splitting what is there.
    fn carve(&mut self, from: Time, to: Time) {
        if to <= from {
            return;
        }
        let old = std::mem::take(&mut self.clips);
        for mut c in old {
            if c.end() <= from || c.start >= to {
                self.clips.push(c);
                continue;
            }
            if c.end() > to {
                let mut right = c.clone();
                right.id = ClipId::new();
                right.cut_start(to);
                if c.start < from {
                    c.cut_end(from);
                    self.clips.push(c);
                    right.link = None;
                } else {
                    right.id = c.id;
                }
                self.clips.push(right);
            } else if c.start < from {
                c.cut_end(from);
                self.clips.push(c);
            }
        }
    }
    fn free(&self, from: Time, to: Time) -> bool {
        !self.clips.iter().any(|c| c.start < to && c.end() > from)
    }
}

impl Clip {
    /// Move the beginning to `t` keeping the picture under every instant. Also works outwards.
    fn cut_start(&mut self, t: Time) {
        let d = t - self.start;
        self.source_in += self.source_advance(d);
        self.shift_keys(-d);
        self.start = t;
        self.duration -= d;
        if d.0 > 0 {
            self.transition_in = None;
            self.audio.fade_in = Time::ZERO;
        }
    }
    fn cut_end(&mut self, t: Time) {
        if t < self.end() {
            self.transition_out = None;
            self.audio.fade_out = Time::ZERO;
        }
        self.duration = t - self.start;
    }
    /// How much longer the same material lasts at another constant speed.
    fn speed_ratio(&self, speed: f64) -> f64 {
        let used = self.source_advance(self.duration).0.abs() as f64;
        if used == 0.0 { 1.0 } else { used / speed.abs() / self.duration.0 as f64 }
    }
    /// Earliest start the source material allows.
    fn min_start(&self) -> Time {
        let Some(len) = self.source_len else { return Time(i64::MIN / 4) };
        if self.speed.is_animated() {
            return self.start;
        }
        let v = self.speed.base;
        if v > 0.0 {
            self.start - self.source_in.scale(1.0 / v)
        } else if v < 0.0 {
            self.start - (len - self.source_in).scale(-1.0 / v)
        } else {
            Time(i64::MIN / 4)
        }
    }
    /// Latest end the source material allows.
    fn max_end(&self) -> Time {
        let Some(len) = self.source_len else { return Time::MAX };
        if self.speed.is_animated() {
            return self.end();
        }
        let v = self.speed.base;
        if v > 0.0 {
            self.start + (len - self.source_in).scale(1.0 / v)
        } else if v < 0.0 {
            self.start + self.source_in.scale(-1.0 / v)
        } else {
            Time::MAX
        }
    }
}

impl Sequence {
    /// The given clips plus everything linked to them.
    pub fn with_links(&self, ids: &[ClipId]) -> Vec<ClipId> {
        let links: BTreeSet<_> =
            self.clips().filter(|c| ids.contains(&c.id)).filter_map(|c| c.link).collect();
        self.clips()
            .filter(|c| ids.contains(&c.id) || c.link.is_some_and(|l| links.contains(&l)))
            .map(|c| c.id)
            .collect()
    }
    fn unlocked(&self, ids: &[ClipId]) -> R {
        for id in ids {
            if self.track_of(*id).ok_or(OpError::NotFound)?.locked {
                return Err(OpError::Locked);
            }
        }
        Ok(())
    }

    /// Put a clip on a track at its own `start`.
    pub fn place(&mut self, track: TrackId, mut clip: Clip, mode: PlaceMode) -> R<ClipId> {
        let t = self.track(track).ok_or(OpError::NotFound)?;
        if t.locked {
            return Err(OpError::Locked);
        }
        if !accepts(t.kind, &clip.source) {
            return Err(OpError::WrongTrack);
        }
        clip.start = clip.start.max(Time::ZERO);
        if clip.duration.0 <= 0 {
            return Err(OpError::NoRoom);
        }
        if mode == PlaceMode::Insert {
            self.open_gap(clip.start, clip.duration);
        }
        let id = clip.id;
        let t = self.track_mut(track).ok_or(OpError::NotFound)?;
        t.carve(clip.start, clip.end());
        t.insert_sorted(clip);
        Ok(id)
    }
    /// Place picture and sound of a media item together. Creates an audio track when needed.
    pub fn place_pair(
        &mut self,
        video: Option<(TrackId, Clip)>,
        audio: Option<(TrackId, Clip)>,
        mode: PlaceMode,
    ) -> R<Vec<ClipId>> {
        let locked = |t: &Option<(TrackId, Clip)>| {
            t.as_ref().is_some_and(|(t, _)| self.track(*t).is_some_and(|t| t.locked))
        };
        if locked(&video) || locked(&audio) {
            return Err(OpError::Locked);
        }
        if mode == PlaceMode::Insert
            && let Some((_, c)) = video.as_ref().or(audio.as_ref())
        {
            self.open_gap(c.start.max(Time::ZERO), c.duration);
        }
        [video, audio].into_iter().flatten().map(|(t, c)| self.place(t, c, PlaceMode::Overwrite)).collect()
    }
    /// Push everything from `at` on by `d`, splitting clips that straddle it.
    pub fn open_gap(&mut self, at: Time, d: Time) {
        let ids: Vec<_> = self
            .tracks()
            .filter(|t| !t.locked)
            .filter_map(|t| t.clip_at(at))
            .filter(|c| c.start < at)
            .map(|c| c.id)
            .collect();
        self.split_raw(&ids, at);
        for t in self.tracks_mut().filter(|t| !t.locked) {
            for c in &mut t.clips {
                if c.start >= at {
                    c.start += d;
                }
            }
        }
        for m in &mut self.markers {
            if m.t >= at {
                m.t += d;
            }
        }
    }

    fn split_raw(&mut self, ids: &[ClipId], at: Time) -> Vec<ClipId> {
        let mut links: BTreeMap<LinkId, LinkId> = BTreeMap::new();
        let mut out = vec![];
        for t in self.tracks_mut() {
            let Some(i) = t.clips.iter().position(|c| ids.contains(&c.id) && c.start < at && at < c.end())
            else {
                continue;
            };
            let mut right = t.clips[i].clone();
            right.id = ClipId::new();
            right.link = right.link.map(|l| *links.entry(l).or_insert_with(LinkId::new));
            right.cut_start(at);
            t.clips[i].cut_end(at);
            out.push(right.id);
            t.clips.insert(i + 1, right);
        }
        out
    }
    /// Cut clips (and their linked partners) at `at`. Returns the new right halves.
    pub fn split(&mut self, ids: &[ClipId], at: Time) -> R<Vec<ClipId>> {
        let ids = self.with_links(ids);
        self.unlocked(&ids)?;
        Ok(self.split_raw(&ids, at))
    }
    /// Cut everything under the playhead in unlocked tracks.
    pub fn split_all(&mut self, at: Time) -> Vec<ClipId> {
        let ids: Vec<_> =
            self.tracks().filter(|t| !t.locked).filter_map(|t| t.clip_at(at)).map(|c| c.id).collect();
        self.split_raw(&ids, at)
    }

    /// Drag an edge to `to`. Stops at neighbours, at the end of the source and at one frame of length.
    /// With `ripple`, later clips follow so no gap is left. Linked clips follow when they share that edge.
    pub fn trim(&mut self, id: ClipId, edge: Edge, to: Time, ripple: bool) -> R<Time> {
        let c = self.clip(id).ok_or(OpError::NotFound)?;
        let (start, end) = (c.start, c.end());
        let ids: Vec<_> = self
            .with_links(&[id])
            .into_iter()
            .filter(|i| {
                self.clip(*i).is_some_and(|c| match edge {
                    Edge::Start => c.start == start,
                    Edge::End => c.end() == end,
                })
            })
            .collect();
        self.unlocked(&ids)?;
        let one = self.settings.fps.frame_duration();
        let (mut lo, mut hi) = (Time::ZERO, Time::MAX);
        for i in &ids {
            let t = self.track_of(*i).ok_or(OpError::NotFound)?;
            let k = t.clips.iter().position(|c| c.id == *i).ok_or(OpError::NotFound)?;
            let c = &t.clips[k];
            match edge {
                Edge::Start => {
                    hi = hi.min(c.end() - one);
                    lo = lo.max(c.min_start());
                    if !ripple && k > 0 {
                        lo = lo.max(t.clips[k - 1].end());
                    }
                }
                Edge::End => {
                    lo = lo.max(c.start + one);
                    hi = hi.min(c.max_end());
                    if !ripple && let Some(n) = t.clips.get(k + 1) {
                        hi = hi.min(n.start);
                    }
                }
            }
        }
        if ripple && edge == Edge::Start {
            lo = lo.min(start);
            let min =
                ids.iter().filter_map(|i| self.clip(*i)).map(|c| c.min_start()).max().unwrap_or(Time::ZERO);
            lo = lo.max(min).min(start);
            if min < Time::ZERO {
                lo = min
            }
        }
        if lo > hi {
            return Ok(if edge == Edge::Start { start } else { end });
        }
        let to = to.clamp(lo, hi);
        for i in &ids {
            let c = self.clip_mut(*i).ok_or(OpError::NotFound)?;
            match edge {
                Edge::Start => c.cut_start(to),
                Edge::End => c.cut_end(to),
            }
        }
        if ripple {
            let (pivot, d) = match edge {
                Edge::Start => (end, start - to),
                Edge::End => (end, to - end),
            };
            if edge == Edge::Start {
                for i in &ids {
                    if let Some(c) = self.clip_mut(*i) {
                        c.start = start;
                    }
                }
            }
            let d = self.ripple_room(pivot, d, &ids);
            for t in self.tracks_mut().filter(|t| !t.locked) {
                for c in &mut t.clips {
                    if c.start >= pivot && !ids.contains(&c.id) {
                        c.start += d;
                    }
                }
            }
            for m in &mut self.markers {
                if m.t >= pivot {
                    m.t += d;
                }
            }
        }
        Ok(to)
    }
    /// How much of a negative shift fits without making later clips collide with earlier ones.
    fn ripple_room(&self, pivot: Time, d: Time, moving: &[ClipId]) -> Time {
        if d.0 >= 0 {
            return d;
        }
        let mut room = -d;
        for t in self.tracks().filter(|t| !t.locked) {
            let Some(first) = t.clips.iter().find(|c| c.start >= pivot && !moving.contains(&c.id)) else {
                continue;
            };
            let before = t
                .clips
                .iter()
                .filter(|c| c.start < pivot || moving.contains(&c.id))
                .map(|c| c.end())
                .max()
                .unwrap_or(Time::ZERO);
            room = room.min((first.start - before).max(Time::ZERO));
        }
        -room
    }

    /// Move clips by `dt` and `dtrack` rows (positive is up for video, down for audio). Linked clips follow in time only.
    /// Lands over other clips, replacing them. Returns the shift really applied.
    pub fn move_clips(&mut self, ids: &[ClipId], dt: Time, dtrack: i32) -> R<Time> {
        let all = self.with_links(ids);
        if all.is_empty() {
            return Err(OpError::NotFound);
        }
        self.unlocked(&all)?;
        let first = all.iter().filter_map(|i| self.clip(*i)).map(|c| c.start).min().unwrap_or(Time::ZERO);
        let dt = dt.max(-first);
        // Work out targets first so that a refused move changes nothing.
        let main_kind = ids.first().and_then(|i| self.track_of(*i)).map(|t| t.kind);
        let mut targets = vec![];
        for (list, kind) in [(&self.video, TrackKind::Video), (&self.audio, TrackKind::Audio)] {
            for (ti, t) in list.iter().enumerate() {
                for c in t.clips.iter().filter(|c| all.contains(&c.id)) {
                    let row = if ids.contains(&c.id) && main_kind == Some(kind) {
                        ti as i32 + dtrack
                    } else {
                        ti as i32
                    };
                    let to = usize::try_from(row).ok().and_then(|r| list.get(r)).ok_or(OpError::NoRoom)?;
                    if to.locked {
                        return Err(OpError::Locked);
                    }
                    targets.push((c.id, to.id));
                }
            }
        }
        // Two of them on the same place would erase each other.
        let span = |i: &ClipId| self.clip(*i).map_or((Time::ZERO, Time::ZERO), |c| (c.start, c.end()));
        for (k, (a, ta)) in targets.iter().enumerate() {
            for (b, _) in targets[k + 1..].iter().filter(|(_, t)| t == ta) {
                let (x, y) = (span(a), span(b));
                if x.0 < y.1 && y.0 < x.1 {
                    return Err(OpError::NoRoom);
                }
            }
        }
        let mut lifted = vec![];
        for t in self.tracks_mut() {
            let (m, s) =
                std::mem::take(&mut t.clips).into_iter().partition::<Vec<_>, _>(|c| all.contains(&c.id));
            t.clips = s;
            lifted.extend(m);
        }
        for mut c in lifted {
            c.start += dt;
            let to = targets.iter().find(|x| x.0 == c.id).map(|x| x.1).ok_or(OpError::NotFound)?;
            let t = self.track_mut(to).ok_or(OpError::NotFound)?;
            t.carve(c.start, c.end());
            t.insert_sorted(c);
        }
        Ok(dt)
    }

    /// Delete clips and their links. With `ripple` the hole closes as far as other tracks allow.
    /// Whether every hole was closed, when asked to: something in another row may be in the way.
    pub fn delete(&mut self, ids: &[ClipId], ripple: bool) -> Result<bool, OpError> {
        let all = self.with_links(ids);
        self.unlocked(&all)?;
        let mut holes: Vec<(Time, Time)> =
            self.clips().filter(|c| all.contains(&c.id)).map(|c| (c.start, c.end())).collect();
        for t in self.tracks_mut() {
            t.clips.retain(|c| !all.contains(&c.id));
        }
        if ripple {
            holes.sort();
            let mut merged: Vec<(Time, Time)> = vec![];
            for h in holes {
                match merged.last_mut() {
                    Some(l) if h.0 <= l.1 => l.1 = l.1.max(h.1),
                    _ => merged.push(h),
                }
            }
            let mut closed = true;
            for (a, b) in merged.into_iter().rev() {
                let follows = self.clips().any(|c| c.start >= b);
                closed &= self.close_gap(a, b) || !follows;
            }
            return Ok(closed);
        }
        Ok(true)
    }
    /// Pull back everything after `to` by the free space in `[from, to)`. `false` if that space is not free in every row.
    pub fn close_gap(&mut self, from: Time, to: Time) -> bool {
        if !self.tracks().filter(|t| !t.locked).all(|t| t.free(from, to)) {
            return false;
        }
        let d = self.ripple_room(to, from - to, &[]);
        for t in self.tracks_mut().filter(|t| !t.locked) {
            for c in &mut t.clips {
                if c.start >= to {
                    c.start += d;
                }
            }
        }
        for m in &mut self.markers {
            if m.t >= to {
                m.t += d;
            }
        }
        true
    }

    /// Show another part of the source without moving the clip.
    pub fn slip(&mut self, id: ClipId, d: Time) -> R {
        let ids = self.with_links(&[id]);
        self.unlocked(&ids)?;
        // One shift for the whole group, or picture and sound would part.
        let (mut lo, mut hi) = (-Time::MAX, Time::MAX);
        for c in ids.iter().filter_map(|i| self.clip(*i)) {
            let Some(len) = c.source_len else { continue };
            let used = c.source_advance(c.duration);
            lo = lo.max(Time::ZERO.max(-used) - c.source_in);
            hi = hi.min(len - Time::ZERO.max(used) - c.source_in);
        }
        if lo > hi {
            return Ok(());
        }
        let d = d.clamp(lo, hi);
        for i in ids {
            if let Some(c) = self.clip_mut(i)
                && c.source_len.is_some()
            {
                c.source_in += d;
            }
        }
        Ok(())
    }

    /// Constant speed. The same material is shown, so the length changes; stops at the next clip.
    /// 0 freezes the picture and keeps the length. Negative plays backwards.
    pub fn set_speed(&mut self, id: ClipId, speed: f64) -> R {
        let ids = self.with_links(&[id]);
        self.unlocked(&ids)?;
        let one = self.settings.fps.frame_duration();
        let fps = self.settings.fps;
        // (clip, start, length with the new speed, where reading starts)
        let mut plan: Vec<(ClipId, Time, Time, Time)> = vec![];
        for i in &ids {
            let t = self.track_of(*i).ok_or(OpError::NotFound)?;
            let k = t.clips.iter().position(|c| c.id == *i).ok_or(OpError::NotFound)?;
            let c = &t.clips[k];
            let used = c.source_advance(c.duration);
            let (a, b) = if used.0 >= 0 {
                (c.source_in, c.source_in + used)
            } else {
                (c.source_in + used, c.source_in)
            };
            let from = if speed < 0.0 {
                b
            } else if used.0 < 0 {
                a
            } else {
                c.source_in
            };
            let full = if speed == 0.0 || used == Time::ZERO {
                c.duration
            } else {
                used.abs().scale(1.0 / speed.abs()).snap_to_frame(fps).max(one)
            };
            let room = t.clips.get(k + 1).map_or(Time::MAX, |n| n.start - c.start);
            plan.push((*i, c.start, full.min(room), from));
        }
        for (i, start, _, from) in &plan {
            // Picture and sound that start together stay equally long.
            let dur = plan.iter().filter(|p| p.1 == *start).map(|p| p.2).min().unwrap_or(one);
            let c = self.clip_mut(*i).ok_or(OpError::NotFound)?;
            let old = c.duration;
            let ratio = if speed == 0.0 { 1.0 } else { c.speed_ratio(speed) };
            c.source_in = *from;
            // A clip frozen at one end of the source needs at least one frame to play.
            if let Some(len) = c.source_len
                && speed != 0.0
            {
                let need = one.scale(speed.abs()).min(len);
                c.source_in = if speed > 0.0 { c.source_in.min(len - need) } else { c.source_in.max(need) };
            }
            c.speed = speed.into();
            c.duration = dur.min((c.max_end() - c.start).max(one.min(old)));
            c.stretch_keys(ratio);
        }
        Ok(())
    }

    pub fn unlink(&mut self, ids: &[ClipId]) {
        let all = self.with_links(ids);
        for i in all {
            if let Some(c) = self.clip_mut(i) {
                c.link = None;
            }
        }
    }
    pub fn link(&mut self, ids: &[ClipId]) {
        let l = LinkId::new();
        for i in ids {
            if let Some(c) = self.clip_mut(*i) {
                c.link = Some(l);
            }
        }
    }

    /// Copies, ready to be pasted: new ids, new links, times relative to the earliest clip.
    pub fn copy(&self, ids: &[ClipId]) -> Vec<(TrackId, Clip)> {
        let ids = self.with_links(ids);
        let first = self.clips().filter(|c| ids.contains(&c.id)).map(|c| c.start).min().unwrap_or(Time::ZERO);
        let mut links: BTreeMap<LinkId, LinkId> = BTreeMap::new();
        self.tracks()
            .flat_map(|t| t.clips.iter().map(move |c| (t.id, c)))
            .filter(|(_, c)| ids.contains(&c.id))
            .map(|(t, c)| {
                let mut c = c.clone();
                c.id = ClipId::new();
                c.start -= first;
                c.link = c.link.map(|l| *links.entry(l).or_insert_with(LinkId::new));
                for e in &mut c.effects {
                    e.id = EffectId::new();
                }
                (t, c)
            })
            .collect()
    }
    /// Puts copies back on the tracks they came from. Fails, changing nothing, if one of those tracks is gone or locked.
    pub fn paste(&mut self, clips: Vec<(TrackId, Clip)>, at: Time) -> R<Vec<ClipId>> {
        for (t, _) in &clips {
            if self.track(*t).ok_or(OpError::NotFound)?.locked {
                return Err(OpError::Locked);
            }
        }
        clips
            .into_iter()
            .map(|(t, mut c)| {
                c.start += at;
                c.id = ClipId::new();
                self.place(t, c, PlaceMode::Overwrite)
            })
            .collect()
    }

    pub fn add_track(&mut self, kind: TrackKind) -> TrackId {
        let (list, l) = match kind {
            TrackKind::Video => (&mut self.video, 'V'),
            TrackKind::Audio => (&mut self.audio, 'A'),
        };
        let n = (1..).find(|n| !list.iter().any(|t| t.name == format!("{l}{n}"))).unwrap_or(1);
        let t = Track::new(kind, format!("{l}{n}"));
        let id = t.id;
        list.push(t);
        id
    }
    /// The last track of each kind cannot be removed.
    pub fn remove_track(&mut self, id: TrackId) -> bool {
        for l in [&mut self.video, &mut self.audio] {
            if l.len() > 1
                && let Some(i) = l.iter().position(|t| t.id == id)
            {
                l.remove(i);
                return true;
            }
        }
        false
    }
    /// Swap with the neighbour. `up` is towards the top of the list as drawn on screen.
    pub fn move_track(&mut self, id: TrackId, up: bool) {
        for (l, dir) in [(&mut self.video, up), (&mut self.audio, !up)] {
            if let Some(i) = l.iter().position(|t| t.id == id) {
                let j = if dir { i + 1 } else { i.wrapping_sub(1) };
                if j < l.len() {
                    l.swap(i, j);
                }
            }
        }
    }
    /// First track of that kind that is free in the range, creating one when none is.
    pub fn free_track(&mut self, kind: TrackKind, from: Time, to: Time, above: usize) -> TrackId {
        let list = match kind {
            TrackKind::Video => &self.video,
            TrackKind::Audio => &self.audio,
        };
        let found = list.iter().skip(above).find(|t| !t.locked && t.free(from, to)).map(|t| t.id);
        found.unwrap_or_else(|| self.add_track(kind))
    }
    pub fn add_bus(&mut self, name: impl Into<String>) -> BusId {
        let b = Bus {
            id: BusId::new(),
            name: name.into(),
            muted: false,
            solo: false,
            mix: ChannelMix::default(),
        };
        let id = b.id;
        self.buses.push(b);
        id
    }
    pub fn remove_bus(&mut self, id: BusId) {
        self.buses.retain(|b| b.id != id);
        for t in self.tracks_mut() {
            if t.mix.output == Some(id) {
                t.mix.output = None;
            }
            t.mix.sends.retain(|s| s.bus != id);
        }
    }

    /// Instants worth snapping to: edges, markers, zero.
    pub fn snap_points(&self, except: &[ClipId]) -> Vec<Time> {
        let mut v: Vec<_> = std::iter::once(Time::ZERO)
            .chain(self.markers.iter().map(|m| m.t))
            .chain(self.clips().filter(|c| !except.contains(&c.id)).flat_map(|c| [c.start, c.end()]))
            .collect();
        v.sort();
        v.dedup();
        v
    }
    /// Previous or next cut, for the up and down keys.
    pub fn next_cut(&self, t: Time, forward: bool) -> Time {
        let p = self.snap_points(&[]);
        if forward {
            p.iter().copied().find(|x| *x > t).unwrap_or(t)
        } else {
            p.iter().rev().copied().find(|x| *x < t).unwrap_or(Time::ZERO)
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        for (l, kind) in [(&self.video, TrackKind::Video), (&self.audio, TrackKind::Audio)] {
            for t in l {
                if t.kind != kind {
                    return Err(format!("{}: wrong kind", t.name));
                }
                let mut end = Time::ZERO;
                for c in &t.clips {
                    if c.duration.0 <= 0 {
                        return Err(format!("{}: empty clip", t.name));
                    }
                    if c.start < end {
                        return Err(format!("{}: overlap at {:?}", t.name, c.start));
                    }
                    if !accepts(kind, &c.source) {
                        return Err(format!("{}: wrong source", t.name));
                    }
                    if !seen.insert(c.id) {
                        return Err("duplicate clip id".into());
                    }
                    end = c.end();
                }
            }
        }
        Ok(())
    }
}

/// Nearest snap point within `tolerance` for any of the given edges. Returns the correction and the point.
pub fn snap(edges: &[Time], points: &[Time], tolerance: Time) -> Option<(Time, Time)> {
    edges
        .iter()
        .flat_map(|e| {
            let i = points.partition_point(|p| p < e);
            points[i.saturating_sub(1)..(i + 1).min(points.len())].iter().map(move |p| (*p - *e, *p))
        })
        .filter(|(d, _)| d.abs() <= tolerance)
        .min_by_key(|(d, _)| d.abs())
}

impl Project {
    /// Replace clips by a new sequence that contains them. Returns the clip left in their place.
    pub fn make_compound(&mut self, ids: &[ClipId], name: &str) -> Option<ClipId> {
        let seq = self.seq_mut();
        let ids = seq.with_links(ids);
        seq.unlocked(&ids).ok()?;
        let clips = seq.copy(&ids);
        let start = seq.clips().filter(|c| ids.contains(&c.id)).map(|c| c.start).min()?;
        let mut inner = Sequence::new(name, seq.settings.clone());
        let rows = |l: &Vec<Track>| {
            l.iter()
                .enumerate()
                .filter(|(_, t)| clips.iter().any(|(id, _)| *id == t.id))
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        };
        let (v, a) = (rows(&seq.video), rows(&seq.audio));
        while inner.video.len() < v.len() {
            inner.add_track(TrackKind::Video);
        }
        while inner.audio.len() < a.len() {
            inner.add_track(TrackKind::Audio);
        }
        // Hidden or silenced tracks stay so inside. Levels and effects go inside too, unless the only track keeps them outside.
        let mixed = a.len() > 1
            && a.iter().any(|i| {
                seq.audio[*i].mix != ChannelMix::default() || seq.audio[*i].muted || seq.audio[*i].solo
            });
        let hidden = v.len() > 1 && v.iter().any(|i| seq.video[*i].muted);
        for (k, i) in v.iter().enumerate() {
            inner.video[k].muted = hidden && seq.video[*i].muted;
        }
        if mixed {
            inner.buses = seq.buses.clone();
            for (k, i) in a.iter().enumerate() {
                let t = &seq.audio[*i];
                (inner.audio[k].mix, inner.audio[k].muted, inner.audio[k].solo) =
                    (t.mix.clone(), t.muted, t.solo);
            }
        }
        for (t, c) in clips {
            let dst = if let Some(k) = v.iter().position(|i| seq.video[*i].id == t) {
                inner.video[k].id
            } else {
                inner.audio[a.iter().position(|i| seq.audio[*i].id == t)?].id
            };
            inner.place(dst, c, PlaceMode::Overwrite).ok()?;
        }
        let solo = mixed && a.iter().any(|i| seq.audio[*i].solo);
        seq.delete(&ids, false).ok()?;
        let end = start + inner.duration();
        // Something not selected may lie between the clips: the compound goes above it then, instead of erasing it.
        let vt = v.iter().copied().find(|i| !(hidden && seq.video[*i].muted)).map(|i| {
            if seq.video[i].free(start, end) {
                seq.video[i].id
            } else {
                seq.free_track(TrackKind::Video, start, end, i + 1)
            }
        });
        let at = a.first().map(|i| {
            if mixed {
                let id = seq.add_track(TrackKind::Audio);
                if let Some(t) = seq.track_mut(id) {
                    t.solo = solo;
                }
                id
            } else if seq.audio[*i].free(start, end) {
                seq.audio[*i].id
            } else {
                seq.free_track(TrackKind::Audio, start, end, i + 1)
            }
        });
        let mut c = Clip::new(name, Source::Sequence(inner.id), start, inner.duration());
        c.source_len = Some(inner.duration());
        if vt.is_some() && at.is_some() {
            c.link = Some(LinkId::new());
        }
        let mut first = None;
        for t in [vt, at].into_iter().flatten() {
            let mut c = c.clone();
            c.id = ClipId::new();
            let id = seq.place(t, c, PlaceMode::Overwrite).ok()?;
            first.get_or_insert(id);
        }
        self.sequences.push(inner);
        first
    }
    /// Remove a media item and every clip that uses it.
    pub fn remove_media(&mut self, id: MediaId) {
        self.media.retain(|m| m.id != id);
        for s in &mut self.sequences {
            for t in s.tracks_mut() {
                t.clips.retain(|c| c.source != Source::Media(id));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{history::Editor, time::FrameRate};
    use proptest::prelude::*;

    fn f(n: i64) -> Time {
        Time::from_frame(n, FrameRate::FPS_30)
    }
    fn media(start: i64, len: i64) -> Clip {
        let mut c = Clip::new("m", Source::Media(MediaId(1)), f(start), f(len));
        c.source_len = Some(f(len));
        c
    }
    fn seq() -> Sequence {
        Sequence::new("s", SequenceSettings::default())
    }

    #[test]
    fn split_keeps_source_continuous() {
        let mut s = seq();
        let v = s.video[0].id;
        let mut c = media(10, 100);
        c.transform.opacity = crate::anim::Animated::from(0.0)
            .with_key(f(0), 0.0, crate::anim::Interp::Linear)
            .with_key(f(100), 1.0, crate::anim::Interp::Linear);
        let orig = c.clone();
        let id = s.place(v, c, PlaceMode::Overwrite).unwrap();
        let r = s.split(&[id], f(40)).unwrap()[0];
        for n in [40, 70, 109] {
            let c = s.clip(r).unwrap();
            assert_eq!(c.source_time(f(n)), orig.source_time(f(n)));
            assert!(
                (c.transform.opacity.at(c.local(f(n))) - orig.transform.opacity.at(orig.local(f(n)))).abs()
                    < 1e-4
            );
        }
        assert_eq!(s.video[0].clips.len(), 2);
    }
    #[test]
    fn linked_clips_split_together() {
        let mut s = seq();
        let (v, a) = (s.video[0].id, s.audio[0].id);
        let (x, y) = (media(0, 60), media(0, 60));
        let ids = s.place_pair(Some((v, x)), Some((a, y)), PlaceMode::Overwrite).unwrap();
        s.link(&ids);
        let r = s.split(&ids[..1], f(20)).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(s.clip(r[0]).unwrap().link, s.clip(r[1]).unwrap().link);
        assert_ne!(s.clip(r[0]).unwrap().link, s.clip(ids[0]).unwrap().link);
    }
    #[test]
    fn trim_respects_source_and_neighbours() {
        let mut s = seq();
        let v = s.video[0].id;
        let a = s.place(v, media(0, 50), PlaceMode::Overwrite).unwrap();
        let b = s.place(v, media(80, 50), PlaceMode::Overwrite).unwrap();
        assert_eq!(s.trim(a, Edge::End, f(70), false).unwrap(), f(50));
        s.trim(a, Edge::End, f(30), false).unwrap();
        s.trim(b, Edge::Start, f(90), false).unwrap();
        assert_eq!(s.clip(b).unwrap().source_in, f(10));
        assert_eq!(s.trim(b, Edge::Start, f(0), false).unwrap(), f(80));
        s.trim(a, Edge::End, f(20), true).unwrap();
        assert_eq!(s.clip(b).unwrap().start, f(70));
        s.trim(a, Edge::Start, f(5), true).unwrap();
        assert_eq!(
            (s.clip(a).unwrap().start, s.clip(a).unwrap().source_in, s.clip(b).unwrap().start),
            (f(0), f(5), f(65))
        );
        // Ripple trim can give the material back.
        s.trim(a, Edge::Start, f(-5), true).unwrap();
        assert_eq!(
            (s.clip(a).unwrap().start, s.clip(a).unwrap().source_in, s.clip(b).unwrap().start),
            (f(0), f(0), f(70))
        );
    }
    #[test]
    fn insert_pushes_and_ripple_delete_closes() {
        let mut s = seq();
        let v = s.video[0].id;
        let a = s.place(v, media(0, 50), PlaceMode::Overwrite).unwrap();
        let b = s.place(v, media(20, 10), PlaceMode::Insert).unwrap();
        assert_eq!(
            s.video[0].clips.iter().map(|c| (c.start, c.duration)).collect::<Vec<_>>(),
            [(f(0), f(20)), (f(20), f(10)), (f(30), f(30))]
        );
        s.delete(&[b], true).unwrap();
        assert_eq!(s.duration(), f(50));
        assert_eq!(s.clip(a).unwrap().duration, f(20));
    }
    #[test]
    fn speed_changes_length_and_reverse_reads_backwards() {
        let mut s = seq();
        let v = s.video[0].id;
        let a = s.place(v, media(0, 60), PlaceMode::Overwrite).unwrap();
        s.set_speed(a, 2.0).unwrap();
        assert_eq!(s.clip(a).unwrap().duration, f(30));
        s.set_speed(a, -1.0).unwrap();
        let c = s.clip(a).unwrap();
        assert_eq!((c.duration, c.source_time(f(0)), c.source_time(f(60))), (f(60), f(60), f(0)));
        s.set_speed(a, 1.0).unwrap();
        assert_eq!(s.clip(a).unwrap().source_in, f(0));
    }
    #[test]
    fn speed_ramp_integrates() {
        let mut c = media(0, 100);
        c.speed = crate::anim::Animated::from(1.0).with_key(f(0), 1.0, crate::anim::Interp::Linear).with_key(
            f(60),
            3.0,
            crate::anim::Interp::Linear,
        );
        assert!((c.source_advance(f(60)).secs() - 4.0).abs() < 1e-3);
        assert!((c.source_advance(f(90)).secs() - 7.0).abs() < 1e-3);
    }
    #[test]
    fn transitions_mix_touching_clips() {
        let mut s = seq();
        let v = s.video[0].id;
        s.place(v, media(0, 50), PlaceMode::Overwrite).unwrap();
        let mut b = media(50, 50);
        b.transition_in = Some(Transition { kind: TransitionKind::Dissolve, duration: f(10) });
        s.place(v, b, PlaceMode::Overwrite).unwrap();
        match s.video[0].state_at(f(55)) {
            TrackState::Mix { from: Some(_), to: Some(_), progress, .. } => {
                assert!((progress - 0.5).abs() < 1e-5)
            }
            x => panic!("{x:?}"),
        }
        assert!(matches!(s.video[0].state_at(f(60)), TrackState::Clip(_)));
    }
    #[test]
    fn compound_keeps_layout() {
        let mut p = Project::default();
        let (v0, v1, a0) = (p.seq().video[0].id, p.seq().video[1].id, p.seq().audio[0].id);
        let s = p.seq_mut();
        let a = s.place(v0, media(30, 60), PlaceMode::Overwrite).unwrap();
        let b = s.place(v1, media(60, 60), PlaceMode::Overwrite).unwrap();
        let c = s.place(a0, media(30, 60), PlaceMode::Overwrite).unwrap();
        let id = p.make_compound(&[a, b, c], "Comp").unwrap();
        assert_eq!((p.seq().clip(id).unwrap().start, p.seq().clip(id).unwrap().duration), (f(30), f(90)));
        assert_eq!(p.sequences[1].video[1].clips[0].start, f(30));
        assert_eq!(p.seq().audio[0].clips.len(), 1);
        assert!(p.would_loop(p.sequences[1].id, p.sequences[0].id));
    }

    #[derive(Debug, Clone)]
    enum Op {
        Place(usize, i64, i64, bool),
        Split(i64),
        Trim(usize, bool, i64, bool),
        Move(usize, i64, i32),
        Delete(usize, bool),
        Speed(usize, f64),
        Slip(usize, i64),
        Gap(i64, i64),
        Link(usize, usize),
        Trans(usize),
        Dup(usize, i64),
    }
    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            (0usize..4, 0i64..300, 1i64..90, any::<bool>()).prop_map(|(a, b, c, d)| Op::Place(a, b, c, d)),
            (0i64..400).prop_map(Op::Split),
            (any::<usize>(), any::<bool>(), -20i64..400, any::<bool>())
                .prop_map(|(a, b, c, d)| Op::Trim(a, b, c, d)),
            (any::<usize>(), -200i64..200, -2i32..3).prop_map(|(a, b, c)| Op::Move(a, b, c)),
            (any::<usize>(), any::<bool>()).prop_map(|(a, b)| Op::Delete(a, b)),
            (any::<usize>(), prop_oneof![Just(0.5), Just(2.0), Just(-1.0), Just(0.0), Just(1.37)])
                .prop_map(|(a, b)| Op::Speed(a, b)),
            (any::<usize>(), -50i64..50).prop_map(|(a, b)| Op::Slip(a, b)),
            (0i64..300, 1i64..50).prop_map(|(a, b)| Op::Gap(a, b)),
            (any::<usize>(), any::<usize>()).prop_map(|(a, b)| Op::Link(a, b)),
            any::<usize>().prop_map(Op::Trans),
            (any::<usize>(), 0i64..300).prop_map(|(a, b)| Op::Dup(a, b)),
        ]
    }
    fn apply(s: &mut Sequence, op: &Op) {
        let pick = |s: &Sequence, i: usize| {
            let v: Vec<_> = s.clips().map(|c| c.id).collect();
            (!v.is_empty()).then(|| v[i % v.len()])
        };
        match *op {
            Op::Place(t, a, l, ins) => {
                let t = s.tracks().nth(t).unwrap().id;
                let _ = s.place(t, media(a, l), if ins { PlaceMode::Insert } else { PlaceMode::Overwrite });
            }
            Op::Split(t) => {
                s.split_all(f(t));
            }
            Op::Trim(i, e, t, r) => {
                if let Some(c) = pick(s, i) {
                    let _ = s.trim(c, if e { Edge::Start } else { Edge::End }, f(t), r);
                }
            }
            Op::Move(i, d, r) => {
                if let Some(c) = pick(s, i) {
                    let _ = s.move_clips(&[c], f(d), r);
                }
            }
            Op::Delete(i, r) => {
                if let Some(c) = pick(s, i) {
                    let _ = s.delete(&[c], r);
                }
            }
            Op::Speed(i, v) => {
                if let Some(c) = pick(s, i) {
                    let _ = s.set_speed(c, v);
                }
            }
            Op::Slip(i, d) => {
                if let Some(c) = pick(s, i) {
                    let _ = s.slip(c, f(d));
                }
            }
            Op::Gap(a, d) => s.open_gap(f(a), f(d)),
            Op::Link(a, b) => {
                if let (Some(a), Some(b)) = (pick(s, a), pick(s, b)) {
                    s.link(&[a, b]);
                }
            }
            Op::Trans(i) => {
                if let Some(c) = pick(s, i) {
                    s.clip_mut(c).unwrap().transition_in =
                        Some(Transition { kind: TransitionKind::Dissolve, duration: f(8) });
                }
            }
            Op::Dup(i, t) => {
                if let Some(c) = pick(s, i) {
                    let v = s.copy(&[c]);
                    let _ = s.paste(v, f(t));
                }
            }
        }
    }
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(400))]
        #[test]
        fn random_edits_stay_valid_and_undo_restores(ops in proptest::collection::vec(op(), 1..40)) {
            let mut e = Editor::new(Project::default());
            let first = e.project().clone();
            for o in &ops {
                e.edit("x", |p| apply(p.seq_mut(), o));
                let v = e.project().seq().validate();
                prop_assert!(v.is_ok(), "{:?} after {:?}", v, o);
                for c in e.project().seq().clips() {
                    if let (Some(len), false) = (c.source_len, c.speed.is_animated()) {
                        let (a, b) = (c.source_in, c.source_in + c.source_advance(c.duration));
                        let slack = f(1);
                        prop_assert!(a.min(b) >= -slack && a.max(b) <= len + slack, "source out of range {:?} {:?} {:?} after {:?}", a, b, len, o);
                    }
                }
            }
            let last = e.project().clone();
            while e.undo().is_some() {}
            prop_assert_eq!(&first, e.project());
            while e.redo().is_some() {}
            prop_assert_eq!(&last, e.project());
        }
    }
    #[test]
    fn linked_clips_do_not_erase_each_other() {
        let mut s = seq();
        s.add_track(TrackKind::Video);
        let (v1, v2) = (s.video[0].id, s.video[1].id);
        let a = s.place(v1, media(0, 50), PlaceMode::Overwrite).unwrap();
        let b = s.place(v2, media(0, 50), PlaceMode::Overwrite).unwrap();
        s.link(&[a, b]);
        let before = s.clone();
        assert_eq!(s.move_clips(&[a], Time::ZERO, 1), Err(OpError::NoRoom));
        assert_eq!(s, before);
    }
    #[test]
    fn slip_keeps_picture_and_sound_together() {
        let mut s = seq();
        let (v, a) = (s.video[0].id, s.audio[0].id);
        let clip = |len| {
            let mut c = media(0, 50);
            c.source_len = Some(f(len));
            c.source_in = f(10);
            c
        };
        let (x, y) = (
            s.place(v, clip(100), PlaceMode::Overwrite).unwrap(),
            s.place(a, clip(120), PlaceMode::Overwrite).unwrap(),
        );
        s.link(&[x, y]);
        s.slip(x, f(60)).unwrap();
        assert_eq!((s.clip(x).unwrap().source_in, s.clip(y).unwrap().source_in), (f(50), f(50)));
    }
    #[test]
    fn compound_respects_what_is_not_selected() {
        let mut p = Project::default();
        let (v, a) = (p.seq().video[0].id, p.seq().audio[0].id);
        let s = p.seq_mut();
        let ids: Vec<_> =
            (0..3).map(|i| s.place(v, media(i * 50, 50), PlaceMode::Overwrite).unwrap()).collect();
        let a2 = s.add_track(TrackKind::Audio);
        let sounds = [
            s.place(a, media(0, 50), PlaceMode::Overwrite).unwrap(),
            s.place(a2, media(0, 50), PlaceMode::Overwrite).unwrap(),
        ];
        s.track_mut(a2).unwrap().mix.volume_db = (-12.0).into();
        let c = p.make_compound(&[ids[0], ids[2], sounds[0], sounds[1]], "c").unwrap();
        let s = p.seq();
        assert!(s.clip(ids[1]).is_some() && s.clip(c).is_some());
        assert_ne!(s.track_of(c).unwrap().id, v);
        s.validate().unwrap();
        let inner = p.sequences.last().unwrap();
        assert_eq!(inner.audio.iter().map(|t| t.mix.volume_db.base).collect::<Vec<_>>(), [0.0, -12.0]);
        // The track outside is neutral, so nothing is lowered twice.
        assert!(s.audio.iter().filter(|t| !t.clips.is_empty()).all(|t| t.mix == ChannelMix::default()));
    }
    #[test]
    fn reversed_clip_shows_its_own_frames() {
        let mut s = seq();
        let v = s.video[0].id;
        let mut c = media(0, 60);
        (c.source_in, c.source_len) = (f(10), Some(f(100)));
        let id = s.place(v, c, PlaceMode::Overwrite).unwrap();
        s.set_speed(id, -1.0).unwrap();
        let c = s.clip(id).unwrap();
        let seen: Vec<_> = (0..60).map(|n| c.picture_time(f(n)).to_frame(FrameRate::FPS_30)).collect();
        assert_eq!(seen, (10..70).rev().collect::<Vec<_>>());
    }
}
