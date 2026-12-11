//! Vault lock rules shared by the app and its tests.
//!
//! Two tiers:
//! * **The vault** stays unlocked until the app quits and, by default, until a
//!   new local calendar day starts ([`LockMode::Daily`]). Users who prefer the
//!   old behaviour can pick an idle timeout of 1–240 minutes instead
//!   ([`LockMode::Idle`]).
//! * **Login passwords** need a fresh confirmation (Face ID / Touch ID / app
//!   PIN) each time they are shown or copied, or — on devices without those —
//!   the master password, which then lasts for `secret_unlock_minutes`.
//!
//! The settings live per vault and per device (encrypted in the local vault
//! file, never synced), see [`crate::Vault::lock_settings`].

use serde::{Deserialize, Serialize};

/// Smallest / largest minutes value for the idle lock and the password window.
pub const MIN_MINUTES: u32 = 1;
pub const MAX_MINUTES: u32 = 240;

/// Default idle timeout (minutes) when [`LockMode::Idle`] is picked.
pub const DEFAULT_AUTO_LOCK_MINUTES: u32 = 10;
/// Default master-password window (minutes) for login passwords.
pub const DEFAULT_SECRET_UNLOCK_MINUTES: u32 = 30;

/// A local calendar date `(year, month 1..=12, day 1..=31)`.
pub type LocalDay = (i32, u32, u32);

/// Daily lock rule: lock once the local calendar date differs from the one the
/// vault was unlocked on (past midnight, the next working day, or the clock /
/// time zone moved backwards).
pub fn is_new_day(unlocked_on: LocalDay, today: LocalDay) -> bool {
    unlocked_on != today
}

/// Clamp a minutes setting (idle lock or password window) to 1..=240.
pub fn clamp_minutes(minutes: u32) -> u32 {
    minutes.clamp(MIN_MINUTES, MAX_MINUTES)
}

/// How the whole vault locks itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LockMode {
    /// Stay unlocked until the app quits or a new local calendar day starts.
    #[default]
    Daily,
    /// Lock after `auto_lock_minutes` without activity.
    Idle,
}

/// Per-vault, per-device lock settings (Settings → Security).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockSettings {
    pub lock_mode: LockMode,
    /// Idle minutes before the vault locks when `lock_mode` is
    /// [`LockMode::Idle`] (1..=240).
    pub auto_lock_minutes: u32,
    /// Minutes that login passwords stay available after typing the master
    /// password, on devices without Face ID / Touch ID / an app PIN (1..=240).
    /// Devices with one of those confirm every access instead.
    pub secret_unlock_minutes: u32,
}

impl Default for LockSettings {
    fn default() -> Self {
        Self {
            lock_mode: LockMode::Daily,
            auto_lock_minutes: DEFAULT_AUTO_LOCK_MINUTES,
            secret_unlock_minutes: DEFAULT_SECRET_UNLOCK_MINUTES,
        }
    }
}

impl LockSettings {
    /// The same settings with both minute values clamped to 1..=240.
    pub fn clamped(self) -> Self {
        Self {
            lock_mode: self.lock_mode,
            auto_lock_minutes: clamp_minutes(self.auto_lock_minutes),
            secret_unlock_minutes: clamp_minutes(self.secret_unlock_minutes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_lock_triggers_on_a_new_calendar_day_only() {
        let day = (2026, 12, 12);
        assert!(!is_new_day(day, (2026, 12, 12)));
        assert!(is_new_day(day, (2026, 12, 13)), "past midnight");
        assert!(is_new_day(day, (2026, 12, 15)), "next working day");
        assert!(is_new_day((2026, 12, 31), (2027, 1, 1)), "new year");
        assert!(is_new_day(day, (2026, 12, 11)), "clock moved back");
    }

    #[test]
    fn minutes_are_clamped() {
        assert_eq!(clamp_minutes(0), 1);
        assert_eq!(clamp_minutes(30), 30);
        assert_eq!(clamp_minutes(1_000), 240);
        let s = LockSettings {
            lock_mode: LockMode::Idle,
            auto_lock_minutes: 0,
            secret_unlock_minutes: 9_999,
        }
        .clamped();
        assert_eq!(s.auto_lock_minutes, 1);
        assert_eq!(s.secret_unlock_minutes, 240);
        assert_eq!(s.lock_mode, LockMode::Idle);
    }

    #[test]
    fn defaults_and_wire_format() {
        let d = LockSettings::default();
        assert_eq!(d.lock_mode, LockMode::Daily);
        assert_eq!(d.auto_lock_minutes, 10);
        assert_eq!(d.secret_unlock_minutes, 30);
        let empty: LockSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, d);
        let partial: LockSettings = serde_json::from_str(r#"{"auto_lock_minutes":15}"#).unwrap();
        assert_eq!(partial.lock_mode, LockMode::Daily);
        assert_eq!(partial.auto_lock_minutes, 15);
        let idle = LockSettings {
            lock_mode: LockMode::Idle,
            ..Default::default()
        };
        let j = serde_json::to_string(&idle).unwrap();
        assert!(j.contains(r#""lock_mode":"idle""#), "{j}");
        assert_eq!(serde_json::from_str::<LockSettings>(&j).unwrap(), idle);
    }
}
