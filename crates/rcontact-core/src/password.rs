//! Friendly password and passphrase generator.
//!
//! * [`generate_password`] – the original one-click generator (look-alike
//!   characters removed, at least one of each class).
//! * [`generate`] with [`PasswordOptions`] – the "⚙ Options" generator:
//!   random characters with per-class toggles, or an easy-to-type passphrase
//!   built from a small embedded English word list.

use rand::{seq::SliceRandom, RngExt};

use crate::crypto::sys_rng;
use serde::{Deserialize, Serialize};

const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
/// Default symbol set.
pub const SYMBOLS: &str = "!@#$%&*?-_+=";
/// Characters that are easily confused when read off a screen.
pub const AMBIGUOUS: &str = "0Oo1lI";

/// Random characters or a passphrase of words.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasswordMode {
    #[default]
    Random,
    Passphrase,
}

/// Generator settings. Every field has a sensible default, so the UI can send
/// only what it changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PasswordOptions {
    pub mode: PasswordMode,
    // --- Random ---
    /// Clamped to 8..=64.
    pub length: usize,
    pub uppercase: bool,
    pub lowercase: bool,
    pub numbers: bool,
    pub symbols: bool,
    /// Leave out `0 O o 1 l I`.
    pub avoid_ambiguous: bool,
    /// Replace the default symbol set (whitespace is ignored).
    pub custom_symbols: Option<String>,
    // --- Passphrase ---
    /// Clamped to 3..=8.
    pub word_count: usize,
    pub separator: String,
    pub include_number: bool,
    pub capitalize: bool,
}

impl Default for PasswordOptions {
    fn default() -> Self {
        Self {
            mode: PasswordMode::Random,
            length: 16,
            uppercase: true,
            lowercase: true,
            numbers: true,
            symbols: true,
            avoid_ambiguous: true,
            custom_symbols: None,
            word_count: 4,
            separator: "-".into(),
            include_number: true,
            capitalize: true,
        }
    }
}

/// Generate a random password that avoids look-alike characters (0/O, 1/l/I)
/// so it is easy to read off the screen. Always contains at least one
/// lowercase, uppercase, digit (and symbol when enabled).
pub fn generate_password(length: usize, symbols: bool) -> String {
    generate(&PasswordOptions {
        length,
        symbols,
        ..Default::default()
    })
}

/// Generate a password or passphrase according to `opts`.
pub fn generate(opts: &PasswordOptions) -> String {
    match opts.mode {
        PasswordMode::Random => random_password(opts),
        PasswordMode::Passphrase => passphrase(opts),
    }
}

fn filtered(set: &str, avoid_ambiguous: bool) -> Vec<char> {
    let mut out: Vec<char> = Vec::new();
    for c in set.chars() {
        if c.is_whitespace() || (avoid_ambiguous && AMBIGUOUS.contains(c)) || out.contains(&c) {
            continue;
        }
        out.push(c);
    }
    out
}

/// The character classes enabled by `opts` (never empty).
pub fn character_classes(opts: &PasswordOptions) -> Vec<Vec<char>> {
    let symbols = opts
        .custom_symbols
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(SYMBOLS);
    let mut sets = Vec::new();
    for (on, set) in [
        (opts.lowercase, LOWER),
        (opts.uppercase, UPPER),
        (opts.numbers, DIGITS),
        (opts.symbols, symbols),
    ] {
        if on {
            let f = filtered(set, opts.avoid_ambiguous);
            if !f.is_empty() {
                sets.push(f);
            }
        }
    }
    if sets.is_empty() {
        sets.push(filtered(LOWER, opts.avoid_ambiguous));
    }
    sets
}

fn random_password(opts: &PasswordOptions) -> String {
    let length = opts.length.clamp(8, 64);
    let sets = character_classes(opts);
    let all: Vec<char> = sets.iter().flatten().copied().collect();
    let mut rng = sys_rng();
    // One from every enabled class first, then fill, then shuffle.
    let mut out: Vec<char> = sets
        .iter()
        .map(|s| s[rng.random_range(0..s.len())])
        .collect();
    while out.len() < length {
        out.push(all[rng.random_range(0..all.len())]);
    }
    out.shuffle(&mut rng);
    out.into_iter().collect()
}

fn passphrase(opts: &PasswordOptions) -> String {
    let count = opts.word_count.clamp(3, 8);
    let mut rng = sys_rng();
    let mut words: Vec<String> = (0..count)
        .map(|_| {
            let w = WORDS[rng.random_range(0..WORDS.len())];
            if opts.capitalize {
                let mut c = w.chars();
                c.next()
                    .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                    .unwrap_or_default()
            } else {
                w.to_string()
            }
        })
        .collect();
    if opts.include_number {
        let i = rng.random_range(0..words.len());
        words[i].push(char::from(b'0' + rng.random_range(2..10u8)));
    }
    let sep: String = opts.separator.chars().take(3).collect();
    words.join(&sep)
}

/// Built-in list of short, common, easy-to-type English words.
pub const WORDS: &[&str] = &[
    "able", "acid", "acorn", "actor", "admit", "adobe", "adult", "after", "again", "agent",
    "agree", "ahead", "aim", "air", "alarm", "album", "alert", "alien", "alley", "allow", "alpha",
    "amber", "amble", "ample", "angle", "ankle", "apple", "april", "apron", "arch", "arena",
    "argue", "arrow", "art", "aside", "atlas", "atom", "attic", "audio", "aunt", "autumn", "avoid",
    "awake", "award", "baby", "back", "bacon", "badge", "bagel", "baker", "balmy", "bamboo",
    "banjo", "barn", "basin", "basket", "beach", "beam", "bean", "bear", "beef", "bell", "belt",
    "bench", "berry", "bike", "bird", "blank", "blaze", "blend", "bloom", "blue", "board", "boat",
    "bonus", "book", "boost", "booth", "boots", "bowl", "brave", "bread", "brick", "brief",
    "bring", "brisk", "brook", "brush", "bucket", "buddy", "bugle", "bunch", "cabin", "cable",
    "cactus", "cake", "camel", "camp", "candle", "candy", "canoe", "cargo", "carpet", "carrot",
    "cart", "castle", "cedar", "chair", "chalk", "charm", "cheek", "cherry", "chess", "chief",
    "chimp", "chips", "cider", "cinema", "circle", "city", "clam", "clay", "clean", "clerk",
    "cliff", "cloak", "clock", "cloud", "clover", "coach", "coast", "cobra", "cocoa", "comet",
    "coral", "corn", "couch", "cousin", "cover", "cozy", "crab", "crane", "crisp", "crown", "cube",
    "cupid", "curly", "daisy", "dance", "dawn", "deer", "delta", "denim", "desk", "dial", "diary",
    "dime", "diner", "dish", "dock", "dolphin", "donut", "door", "dove", "dragon", "drama",
    "dream", "drum", "duck", "dune", "eagle", "early", "earth", "easel", "echo", "elbow", "elm",
    "ember", "empty", "enjoy", "equal", "error", "event", "exact", "fable", "fair", "falcon",
    "fancy", "farm", "feast", "fence", "ferry", "field", "fig", "film", "finch", "flag", "flame",
    "flute", "focus", "foggy", "forest", "fork", "fossil", "fox", "frame", "fresh", "frog",
    "frost", "fruit", "fudge", "gala", "garden", "gecko", "gift", "ginger", "glad", "glass",
    "globe", "glove", "goat", "gold", "goose", "grape", "grass", "gravy", "green", "grin", "guide",
    "guitar", "habit", "hammer", "happy", "harbor", "harp", "hazel", "heart", "hedge", "helmet",
    "hero", "hiker", "hill", "hobby", "honey", "hood", "hope", "horse", "hotel", "humble", "husky",
    "icon", "igloo", "inch", "index", "ink", "island", "ivory", "jacket", "jam", "jazz", "jelly",
    "jewel", "jog", "jolly", "judge", "juice", "jumbo", "jungle", "kayak", "kettle", "kite",
    "kitten", "koala", "ladder", "lake", "lamp", "lane", "laser", "lemon", "lens", "level",
    "lilac", "lime", "linen", "lion", "lobby", "lucky", "lunar", "lunch", "magic", "mango",
    "maple", "marble", "market", "meadow", "melon", "mint", "mirror", "mocha", "model", "moose",
    "motor", "mouse", "muffin", "music", "navy", "nest", "noble", "noodle", "north", "nutmeg",
    "oasis", "ocean", "olive", "onion", "opal", "orbit", "otter", "oven", "owl", "paddle", "panda",
    "paper", "parade", "parrot", "pasta", "peach", "pearl", "pebble", "pencil", "pepper", "piano",
    "pickle", "pilot", "pine", "pizza", "planet", "plum", "poem", "polar", "pony", "poppy",
    "potato", "prism", "pumpkin", "puppy", "quail", "quest", "quiet", "quilt", "rabbit", "radar",
    "radio", "rain", "ranch", "raven", "reef", "ribbon", "river", "robin", "rocket", "rose",
    "ruby", "saddle", "salad", "salmon", "sandal", "scarf", "scout", "shell", "shore", "silver",
    "sketch", "sky", "slope", "snow", "socks", "sofa", "solar", "spark", "spice", "spoon",
    "spring", "stamp", "star", "stone", "storm", "sugar", "summer", "sunny", "swan", "table",
    "tango", "teapot", "tiger", "toast", "token", "tomato", "topaz", "torch", "tower", "tractor",
    "trail", "train", "tulip", "tuna", "turtle", "umbrella", "unicorn", "valley", "velvet",
    "violet", "violin", "wagon", "walnut", "water", "wave", "whale", "wheat", "willow", "window",
    "winter", "wizard", "wombat", "wool", "yacht", "yarn", "yellow", "yogurt", "zebra", "zesty",
    "zinc",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_requested_classes() {
        for _ in 0..50 {
            let p = generate_password(16, true);
            assert_eq!(p.chars().count(), 16);
            assert!(p.chars().any(|c| c.is_ascii_lowercase()));
            assert!(p.chars().any(|c| c.is_ascii_uppercase()));
            assert!(p.chars().any(|c| c.is_ascii_digit()));
            assert!(p.chars().any(|c| SYMBOLS.contains(c)));
            assert!(!p.contains(['0', 'O', 'o', '1', 'l', 'I']));
        }
        let p = generate_password(4, false);
        assert_eq!(p.len(), 8);
        assert!(!p.chars().any(|c| SYMBOLS.contains(c)));
        assert_ne!(generate_password(20, true), generate_password(20, true));
    }

    #[test]
    fn random_rules_are_respected() {
        let opts = PasswordOptions {
            length: 200, // clamped
            uppercase: false,
            lowercase: true,
            numbers: true,
            symbols: false,
            avoid_ambiguous: false,
            ..Default::default()
        };
        for _ in 0..50 {
            let p = generate(&opts);
            assert_eq!(p.len(), 64);
            assert!(p
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
            assert!(p.chars().any(|c| c.is_ascii_digit()));
            assert!(p.chars().any(|c| c.is_ascii_lowercase()));
        }
        let short = generate(&PasswordOptions {
            length: 1,
            ..Default::default()
        });
        assert_eq!(short.chars().count(), 8);
    }

    #[test]
    fn every_enabled_class_appears_even_when_short() {
        let opts = PasswordOptions {
            length: 8,
            custom_symbols: Some("^~ ".into()),
            ..Default::default()
        };
        for _ in 0..200 {
            let p = generate(&opts);
            assert!(p.chars().any(|c| c.is_ascii_uppercase()), "{p}");
            assert!(p.chars().any(|c| c.is_ascii_lowercase()), "{p}");
            assert!(p.chars().any(|c| c.is_ascii_digit()), "{p}");
            assert!(p.chars().any(|c| c == '^' || c == '~'), "{p}");
            assert!(!p.contains(' '));
            assert!(
                !p.chars().any(|c| SYMBOLS.contains(c)),
                "custom symbols replace defaults"
            );
        }
    }

    #[test]
    fn avoid_ambiguous_excludes_lookalikes() {
        let opts = PasswordOptions {
            length: 64,
            symbols: false,
            avoid_ambiguous: true,
            ..Default::default()
        };
        for _ in 0..100 {
            assert!(!generate(&opts).contains(['0', 'O', 'o', '1', 'l', 'I']));
        }
        let classes = character_classes(&PasswordOptions {
            avoid_ambiguous: false,
            ..Default::default()
        });
        assert!(classes.iter().flatten().any(|c| *c == '0'));
    }

    #[test]
    fn no_classes_falls_back_to_lowercase() {
        let p = generate(&PasswordOptions {
            uppercase: false,
            lowercase: false,
            numbers: false,
            symbols: false,
            ..Default::default()
        });
        assert_eq!(p.len(), 16);
        assert!(p.chars().all(|c| c.is_ascii_lowercase()));
    }

    #[test]
    fn passphrase_mode() {
        let opts = PasswordOptions {
            mode: PasswordMode::Passphrase,
            ..Default::default()
        };
        for _ in 0..50 {
            let p = generate(&opts);
            let parts: Vec<&str> = p.split('-').collect();
            assert_eq!(parts.len(), 4, "{p}");
            assert!(parts
                .iter()
                .all(|w| w.chars().next().unwrap().is_ascii_uppercase()));
            assert_eq!(p.chars().filter(|c| c.is_ascii_digit()).count(), 1, "{p}");
        }
        let plain = generate(&PasswordOptions {
            mode: PasswordMode::Passphrase,
            word_count: 20,
            separator: " ".into(),
            include_number: false,
            capitalize: false,
            ..Default::default()
        });
        let parts: Vec<&str> = plain.split(' ').collect();
        assert_eq!(parts.len(), 8);
        assert!(parts.iter().all(|w| WORDS.contains(w)));
        let few = generate(&PasswordOptions {
            mode: PasswordMode::Passphrase,
            word_count: 1,
            ..Default::default()
        });
        assert_eq!(few.split('-').count(), 3);
    }

    #[test]
    fn wordlist_is_clean() {
        assert!(WORDS.len() >= 256);
        let mut sorted = WORDS.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), WORDS.len(), "duplicate words");
        assert!(WORDS
            .iter()
            .all(|w| (3..=8).contains(&w.len()) && w.chars().all(|c| c.is_ascii_lowercase())));
    }

    #[test]
    fn options_deserialize_with_defaults() {
        let o: PasswordOptions =
            serde_json::from_str(r#"{"mode":"passphrase","word_count":5}"#).unwrap();
        assert_eq!(o.mode, PasswordMode::Passphrase);
        assert_eq!(o.word_count, 5);
        assert_eq!(o.length, 16);
        assert_eq!(o.separator, "-");
    }
}
