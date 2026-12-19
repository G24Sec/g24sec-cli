//! Terminal output vocabulary, kept in one place.

use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use owo_colors::OwoColorize;

pub fn ok(msg: &str) {
    println!("{} {}", "✓".green().bold(), msg);
}
pub fn info(msg: &str) {
    println!("{} {}", "»".cyan().bold(), msg);
}
pub fn warn(msg: &str) {
    println!("{} {}", "!".yellow().bold(), msg);
}
pub fn err(msg: &str) {
    eprintln!("{} {}", "✗".red().bold(), msg);
}

fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    format!("{v:.1} {}", UNITS[u])
}

/// A live transfer line: spinner, bar, rate and bytes sent. It is written to
/// stderr so that stdout stays pipeable, and it animates only on a terminal;
/// elsewhere one closing line per transfer is reported.
pub struct Progress {
    sent: Arc<AtomicU64>,
    total: u64,
    label: String,
    animated: bool,
    ticker: Option<tokio::task::JoinHandle<()>>,
}

impl Progress {
    pub fn start(label: &str, total: u64) -> Self {
        let animated = std::io::stderr().is_terminal();
        let sent = Arc::new(AtomicU64::new(0));
        let ticker = if animated {
            let sent = sent.clone();
            let label = label.to_string();
            Some(tokio::spawn(async move {
                const FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
                let started = Instant::now();
                let mut i = 0usize;
                loop {
                    let done = sent.load(Ordering::Relaxed);
                    let frac = if total == 0 { 1.0 } else { done as f64 / total as f64 };
                    let cells = (frac * 24.0).round() as usize;
                    let rate = done as f64 / started.elapsed().as_secs_f64().max(0.001);
                    eprint!(
                        "\r{} {label} [{}{}] {:>3}% {} at {}/s\x1b[K",
                        FRAMES[i % FRAMES.len()],
                        "█".repeat(cells),
                        "░".repeat(24 - cells),
                        (frac * 100.0) as u32,
                        human_bytes(done),
                        human_bytes(rate as u64),
                    );
                    let _ = std::io::stderr().flush();
                    i += 1;
                    tokio::time::sleep(Duration::from_millis(120)).await;
                }
            }))
        } else {
            None
        };
        Self { sent, total, label: label.to_string(), animated, ticker }
    }

    /// Bytes confirmed by the server so far.
    pub fn set(&self, sent: u64) {
        self.sent.store(sent, Ordering::Relaxed);
    }

    /// Stop the animation and print the closing line.
    pub fn finish(mut self, ok: bool) {
        if let Some(t) = self.ticker.take() {
            t.abort();
        }
        if self.animated {
            eprint!("\r\x1b[K");
        }
        if ok {
            eprintln!("{} {} ({}) uploaded", "✓".green().bold(), self.label, human_bytes(self.total));
        } else {
            eprintln!(
                "{} {} failed after {} of {}",
                "✗".red().bold(),
                self.label,
                human_bytes(self.sent.load(Ordering::Relaxed)),
                human_bytes(self.total),
            );
        }
    }
}
