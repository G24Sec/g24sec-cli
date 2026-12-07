//! Terminal output vocabulary, kept in one place.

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
