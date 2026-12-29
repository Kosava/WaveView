use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub recent: Vec<String>,
    /// 0 = isključene, 1 = dole, 2 = levo
    pub thumbs_pos: i32,
    pub show_info: bool,
    pub slideshow_secs: u32,
    /// 0 = tamna, 1 = siva, 2 = bela
    pub bg_mode: i32,
    pub screenshot_delay: i32,
    pub screenshot_cursor: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recent: Vec::new(),
            thumbs_pos: 1,
            show_info: false,
            slideshow_secs: 3,
            bg_mode: 0,
            screenshot_delay: 0,
            screenshot_cursor: false,
        }
    }
}

impl Settings {
    fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("waveview").join("settings.json"))
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|p| {
                let path = if p.try_exists().unwrap_or(true) {
                    p
                } else {
                    dirs::config_dir()?.join("image-viewer").join("settings.json")
                };
                std::fs::read_to_string(path).ok()
            })
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(p) = Self::path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, s);
        }
    }

    pub fn push_recent(&mut self, path: &std::path::Path) {
        let s = path.to_string_lossy().to_string();
        self.recent.retain(|r| r != &s);
        self.recent.insert(0, s);
        self.recent.truncate(10);
    }
}
