//! The RemixCloud logo in block letters: REMIX in the brand cyan, CLOUD in the electric accent.

/// The rows of REMIX.
pub const REMIX: [&str; 5] = [
    "████  █████ █   █ ███ █   █",
    "█   █ █     ██ ██  █   █ █ ",
    "████  ████  █ █ █  █    █  ",
    "█  █  █     █   █  █   █ █ ",
    "█   █ █████ █   █ ███ █   █",
];

/// The rows of CLOUD.
pub const CLOUD: [&str; 5] = [
    " ████ █      ███  █   █ ████ ",
    "█     █     █   █ █   █ █   █",
    "█     █     █   █ █   █ █   █",
    "█     █     █   █ █   █ █   █",
    " ████ █████  ███   ███  ████ ",
];

/// The space between the two words.
pub const GAP: &str = "  ";

/// The logo's width in columns.
pub fn measure() -> usize {
    REMIX[0].chars().count() + GAP.len() + CLOUD[0].chars().count()
}
