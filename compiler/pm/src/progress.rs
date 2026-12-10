//! Human-facing registry output for one resolution, never part of a cached result.
use std::{
    collections::BTreeSet,
    io::{self, Write},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

use scoop_identity::ConeCoordinate;
use scoop_protocol::package::{PREPARE_PROGRESS_ENV, PREPARE_PROGRESS_PREFIX};

#[derive(Default)]
struct Totals {
    indexes: BTreeSet<String>,
    packages: BTreeSet<String>,
    archives: usize,
    bytes: u64,
    started: Option<Instant>,
}

pub struct Progress {
    interactive: bool,
    relay: bool,
    totals: Mutex<Totals>,
}

impl Progress {
    pub fn stderr() -> Self {
        Self {
            interactive: scoop_process::interactive_stderr(),
            relay: false,
            totals: Mutex::default(),
        }
    }

    pub fn for_prepare() -> Option<Self> {
        let interactive = match std::env::var(PREPARE_PROGRESS_ENV).as_deref() {
            Ok("tty") => true,
            Ok("plain") => false,
            _ => return None,
        };
        Some(Self {
            interactive,
            relay: true,
            totals: Mutex::default(),
        })
    }

    fn emit(&self, text: &str, transient: bool) {
        let mut output = io::stderr().lock();
        let prefix = if self.relay {
            PREPARE_PROGRESS_PREFIX
        } else {
            ""
        };
        let end = match (transient, self.relay) {
            (true, true) => "\r\n",
            (true, false) => "\r",
            (false, _) => "\n",
        };
        let _ = write!(output, "{prefix}{text}{end}").and_then(|()| output.flush());
    }

    fn totals(&self) -> MutexGuard<'_, Totals> {
        self.totals.lock().expect("download counters poisoned")
    }

    pub(crate) fn updating(&self, registry: &str) {
        if self.totals().indexes.insert(registry.to_owned()) {
            self.emit(&format!("    Updating {registry} index"), false);
        }
    }

    pub(crate) fn start<'a>(
        &'a self,
        coordinate: &'a ConeCoordinate,
        target: Option<&str>,
    ) -> Transfer<'a> {
        let target = target.map(|t| format!(" ({t})")).unwrap_or_default();
        self.emit(&format!(" Downloading {coordinate}{target}"), false);
        let now = Instant::now();
        self.totals().started.get_or_insert(now);
        Transfer {
            progress: self,
            coordinate,
            started: now,
            last: now,
            previous: 0,
            bytes: 0,
            total: None,
            width: 0,
        }
    }

    pub(crate) fn finish(self) {
        let totals = self.totals();
        if let Some(started) = totals.started {
            let count = totals.packages.len();
            self.emit(
                &format!(
                    "  Downloaded {count} package{} ({} archive{}, {}) in {:.2}s",
                    if count == 1 { "" } else { "s" },
                    totals.archives,
                    if totals.archives == 1 { "" } else { "s" },
                    size(totals.bytes as f64),
                    started.elapsed().as_secs_f64()
                ),
                false,
            );
        }
    }
}

pub(crate) struct Transfer<'a> {
    progress: &'a Progress,
    coordinate: &'a ConeCoordinate,
    started: Instant,
    last: Instant,
    previous: u64,
    bytes: u64,
    total: Option<u64>,
    width: usize,
}

impl Transfer<'_> {
    pub(crate) fn set_total(&mut self, total: Option<u64>) {
        self.total = total;
        if self.progress.interactive {
            self.draw(false);
        }
    }

    pub(crate) fn advance(&mut self, bytes: usize) {
        self.bytes += bytes as u64;
        let interval = if self.progress.interactive {
            Duration::from_millis(100)
        } else {
            Duration::from_secs(5)
        };
        if self.last.elapsed() >= interval {
            self.draw(false);
        }
    }

    fn draw(&mut self, done: bool) {
        let now = Instant::now();
        let (bytes, start) = if done {
            (self.bytes, self.started)
        } else {
            (self.bytes - self.previous, self.last)
        };
        let rate = bytes as f64 / now.duration_since(start).as_secs_f64().max(0.001);
        let line = status(
            self.bytes,
            self.total,
            rate,
            self.progress.interactive,
            done,
        );
        let transient = self.progress.interactive && !done;
        let width = self.width.max(line.len());
        self.progress.emit(&format!("{line:width$}"), transient);
        self.width = if transient { width } else { 0 };
        self.last = now;
        self.previous = self.bytes;
    }

    pub(crate) fn finish(mut self) {
        self.draw(true);
        let mut totals = self.progress.totals();
        totals.packages.insert(self.coordinate.to_string());
        totals.archives += 1;
        totals.bytes += self.bytes;
    }
}

impl Drop for Transfer<'_> {
    fn drop(&mut self) {
        if self.width > 0 {
            self.progress.emit("", false);
        }
    }
}

fn status(bytes: u64, total: Option<u64>, rate: f64, interactive: bool, done: bool) -> String {
    let mut line = String::from("  ");
    if let Some(total) = total {
        if interactive {
            let percent = if done {
                100
            } else {
                (bytes.saturating_mul(100) / total.max(1)).min(99) as usize
            };
            let filled = percent / 5;
            line.push_str(&format!(
                "[{}{}] {percent:>3}% ",
                "=".repeat(filled),
                " ".repeat(20 - filled)
            ));
        }
        line.push_str(&format!("{} / {}", size(bytes as f64), size(total as f64)));
    } else {
        line.push_str(&size(bytes as f64));
    }
    format!("{line}  {}/s", size(rate))
}

fn size(mut value: f64) -> String {
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if value < 1024.0 {
            return if unit == "B" {
                format!("{value:.0} B")
            } else {
                format!("{value:.1} {unit}")
            };
        }
        value /= 1024.0;
    }
    format!("{value:.1} TiB")
}

#[cfg(test)]
mod tests {
    use super::status;

    #[test]
    fn length_controls_totals_and_only_verified_terminal_transfers_reach_100_percent() {
        let line = status(1024, Some(2048), 512.0, true, false);
        assert!(line.contains("[==========          ]  50% 1.0 KiB / 2.0 KiB  512 B/s"));
        assert!(status(12, Some(12), 100.0, true, false).contains("99%"));
        assert!(status(12, Some(12), 100.0, true, true).contains("100%"));
        assert_eq!(
            status(512, None, 2048.0, true, false).trim(),
            "512 B  2.0 KiB/s"
        );
        assert_eq!(
            status(512, Some(512), 512.0, false, true).trim(),
            "512 B / 512 B  512 B/s"
        );
    }
}
