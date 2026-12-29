use std::path::PathBuf;

/// Lista slika iz foldera i trenutni indeks. Bez UI zavisnosti (lako se testira).
#[derive(Default)]
pub struct ViewerState {
    pub images: Vec<PathBuf>,
    pub index: usize,
}

impl ViewerState {
    pub fn load_images(&mut self, paths: Vec<PathBuf>, start: usize) {
        self.images = paths;
        self.index = start.min(self.images.len().saturating_sub(1));
    }

    pub fn len(&self) -> usize {
        self.images.len()
    }

    pub fn current_path(&self) -> Option<&PathBuf> {
        self.images.get(self.index)
    }

    pub fn neighbor(&self, delta: isize) -> Option<usize> {
        let n = self.images.len() as isize;
        if n == 0 {
            return None;
        }
        Some((self.index as isize + delta).rem_euclid(n) as usize)
    }

    pub fn goto(&mut self, idx: usize) -> Option<&PathBuf> {
        if idx < self.images.len() {
            self.index = idx;
        }
        self.current_path()
    }

    /// Uklanja trenutnu sliku iz liste (nakon brisanja). Indeks ostaje na "sledećoj".
    pub fn remove_current(&mut self) -> Option<PathBuf> {
        if self.images.is_empty() {
            return None;
        }
        let removed = self.images.remove(self.index);
        if self.index >= self.images.len() {
            self.index = self.images.len().saturating_sub(1);
        }
        Some(removed)
    }

    pub fn replace_current(&mut self, new_path: PathBuf) {
        if let Some(p) = self.images.get_mut(self.index) {
            *p = new_path;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(n: usize) -> ViewerState {
        let mut s = ViewerState::default();
        s.load_images((0..n).map(|i| PathBuf::from(format!("{i}.png"))).collect(), 0);
        s
    }

    #[test]
    fn wraps_around() {
        let s = st(3);
        assert_eq!(s.neighbor(-1), Some(2));
        assert_eq!(s.neighbor(3), Some(0));
    }

    #[test]
    fn remove_last_moves_back() {
        let mut s = st(2);
        s.goto(1);
        s.remove_current();
        assert_eq!(s.index, 0);
        assert_eq!(s.len(), 1);
    }
}
