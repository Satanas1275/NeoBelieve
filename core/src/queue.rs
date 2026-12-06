use crate::model::Track;

/// File de lecture pure (sans I/O) : l'UI appelle `next()`, et quand `needs_refill()`
/// est vrai elle va chercher la radio du dernier titre et appelle `extend()`.
#[derive(Debug, Default, Clone)]
pub struct Queue {
    tracks: Vec<Track>,
    index: Option<usize>,
}

impl Queue {
    pub fn new() -> Self { Self::default() }

    pub fn set(&mut self, tracks: Vec<Track>, start: usize) {
        self.index = if tracks.is_empty() { None } else { Some(start.min(tracks.len() - 1)) };
        self.tracks = tracks;
    }

    pub fn current(&self) -> Option<&Track> { self.index.and_then(|i| self.tracks.get(i)) }
    pub fn tracks(&self) -> &[Track] { &self.tracks }
    pub fn index(&self) -> Option<usize> { self.index }
    pub fn len(&self) -> usize { self.tracks.len() }
    pub fn is_empty(&self) -> bool { self.tracks.is_empty() }

    pub fn next(&mut self) -> Option<&Track> {
        match self.index {
            Some(i) if i + 1 < self.tracks.len() => { self.index = Some(i + 1); self.current() }
            _ => None,
        }
    }

    pub fn prev(&mut self) -> Option<&Track> {
        match self.index {
            Some(i) if i > 0 => { self.index = Some(i - 1); self.current() }
            _ => None,
        }
    }

    pub fn jump(&mut self, i: usize) -> Option<&Track> {
        if i < self.tracks.len() { self.index = Some(i); self.current() } else { None }
    }

    /// Ajoute à la fin sans doublons (par id).
    pub fn extend(&mut self, new: Vec<Track>) {
        for t in new {
            if !self.tracks.iter().any(|x| x.id == t.id) { self.tracks.push(t); }
        }
    }

    /// Insère juste après le titre courant ("lire ensuite").
    pub fn play_next(&mut self, t: Track) {
        let pos = self.index.map_or(0, |i| i + 1);
        self.tracks.retain(|x| x.id != t.id);
        let pos = pos.min(self.tracks.len());
        self.tracks.insert(pos, t);
        if self.index.is_none() { self.index = Some(0); }
    }

    /// Reste-t-il moins de `threshold` titres à jouer ?
    pub fn needs_refill(&self, threshold: usize) -> bool {
        self.index.map_or(false, |i| self.tracks.len().saturating_sub(i + 1) < threshold)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(id: &str) -> Track {
        Track { id: id.into(), title: id.into(), artists: vec![], album: None, duration_secs: None, cover_url: None }
    }

    #[test]
    fn navigation_et_refill() {
        let mut q = Queue::new();
        q.set(vec![t("a"), t("b"), t("c")], 0);
        assert!(q.needs_refill(3));
        assert_eq!(q.next().unwrap().id, "b");
        assert_eq!(q.next().unwrap().id, "c");
        assert!(q.next().is_none());
        assert_eq!(q.prev().unwrap().id, "b");
    }

    #[test]
    fn extend_sans_doublon_et_play_next() {
        let mut q = Queue::new();
        q.set(vec![t("a"), t("b")], 0);
        q.extend(vec![t("b"), t("c")]);
        assert_eq!(q.len(), 3);
        q.play_next(t("z"));
        assert_eq!(q.tracks()[1].id, "z");
    }
}
