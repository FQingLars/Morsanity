use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaderboardEntry {
    pub name: String,
    pub language: String,
    pub score: u64,
    pub time_seconds: u64,
    pub date: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Leaderboard {
    pub entries: Vec<LeaderboardEntry>,
}

impl Leaderboard {
    pub fn load() -> Self {
        let path = Self::path();
        if let Ok(data) = fs::read_to_string(&path) {
            if let Ok(board) = serde_json::from_str(&data) {
                return board;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        if let Some(dir) = Self::path().parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(data) = serde_json::to_string_pretty(self) {
            let _ = fs::write(Self::path(), data);
        }
    }

    pub fn add(&mut self, entry: LeaderboardEntry) {
        self.entries.push(entry);
        // Sort by score descending, then time ascending
        self.entries.sort_by(|a, b| {
            b.score.cmp(&a.score).then_with(|| a.time_seconds.cmp(&b.time_seconds))
        });
        // Keep top 20
        self.entries.truncate(20);
        self.save();
    }

    pub fn formatted_time(d: Duration) -> String {
        let secs = d.as_secs();
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }

    pub fn current_date() -> String {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        let secs = now.as_secs();
        let days = secs / 86400;
        let y = 1970 + days / 365;
        let m = (days % 365) / 30 + 1;
        let d = (days % 365) % 30 + 1;
        format!("{:04}-{:02}-{:02}", y, m, d)
    }

    fn path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Morsenity")
            .join("leaderboard.json")
    }
}
