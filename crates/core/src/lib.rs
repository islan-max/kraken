//! Shared pieces for every tentacle: the tentacle contract, logging and small Win32 helpers.

pub mod config;
pub mod log;
pub mod names;
pub mod quiet;
pub mod win;

/// Version of kraken as a whole.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Held by the watcher while it looks after kraken.
pub const WATCHER_MUTEX: &str = "kraken-vigia";

/// The mark of kraken, until it gets a better one.
pub const OCTOPUS: [&str; 13] = [
    "...#######...",
    "..#########..",
    ".###########.",
    ".###########.",
    ".##..###..##.",
    ".##..###..##.",
    ".###########.",
    "..#########..",
    ".###########.",
    "##.##.#.##.##",
    "#..#..#..#..#",
    "#.##.###.##.#",
    "..#..#.#..#..",
];

/// Contract every tentacle follows.
///
/// `enable` takes over from the native Windows piece (hides or disables it);
/// `disable` hands control back to the native piece. The head calls `disable`
/// on exit and when a tentacle fails, so the user is never left without it.
pub trait Tentacle {
    /// Short name used in logs and in the settings app.
    fn name(&self) -> &'static str;
    /// Start the tentacle and turn the native piece off.
    fn enable(&mut self) -> windows::core::Result<()>;
    /// Stop the tentacle and turn the native piece back on.
    fn disable(&mut self);
}
