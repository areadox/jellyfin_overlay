//! Warteschlange und Wiedergabezustand des internen Players.

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::sources::Track;

pub fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    Off,
    All,
    One,
}

pub struct Player {
    pub queue: Vec<Track>,
    pub index: Option<usize>,
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
    pub volume: f64,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub seek_seq: u64,
    pub seek_to: f64,
    pub load_seq: u64,
    pub updated: u128,
    pub error_streak: u32,
}

impl Player {
    pub fn new(volume: f64) -> Self {
        Player {
            queue: vec![],
            index: None,
            playing: false,
            position: 0.0,
            duration: 0.0,
            volume,
            shuffle: false,
            repeat: Repeat::Off,
            seek_seq: 0,
            seek_to: 0.0,
            load_seq: 0,
            updated: now_ms(),
            error_streak: 0,
        }
    }

    pub fn current(&self) -> Option<&Track> {
        self.index.and_then(|i| self.queue.get(i))
    }

    pub fn next_track(&self) -> Option<&Track> {
        self.queue.get(self.index.map(|i| i + 1).unwrap_or(0))
    }

    pub fn start(&mut self, idx: usize) {
        if idx >= self.queue.len() {
            return self.stop();
        }
        self.index = Some(idx);
        self.duration = self.queue[idx].duration;
        self.position = 0.0;
        self.playing = true;
        self.load_seq += 1;
    }

    pub fn stop(&mut self) {
        self.index = None;
        self.playing = false;
        self.position = 0.0;
        self.duration = 0.0;
        self.load_seq += 1;
    }

    pub fn seek(&mut self, to: f64) {
        self.seek_to = to.max(0.0);
        self.position = self.seek_to;
        self.seek_seq += 1;
    }

    /// `auto` = Titel ist von selbst zu Ende gelaufen (dann greift „Titel wiederholen“)
    pub fn next(&mut self, auto: bool) {
        let len = self.queue.len();
        match self.index {
            None if len > 0 => self.start(0),
            None => self.stop(),
            Some(i) if auto && self.repeat == Repeat::One => self.start(i),
            Some(i) if i + 1 < len => self.start(i + 1),
            Some(_) if self.repeat != Repeat::Off && len > 0 => self.start(0),
            Some(_) => self.stop(),
        }
    }

    pub fn prev(&mut self) {
        match self.index {
            Some(i) if self.position <= 3.0 && i > 0 => self.start(i - 1),
            Some(0) if self.position <= 3.0 && self.repeat == Repeat::All => self.start(self.queue.len() - 1),
            Some(_) => self.seek(0.0),
            None => {}
        }
    }

    /// Offene (noch nicht gespielte) Einträge ab dem nächsten Titel
    pub fn upcoming(&self) -> std::ops::Range<usize> {
        let from = self.index.map(|i| i + 1).unwrap_or(0).min(self.queue.len());
        from..self.queue.len()
    }
}
