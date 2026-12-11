//! Voice search for rContact's search box.
//!
//! * **iOS:** a small Swift plugin (`ios/Sources/VoiceSearchPlugin.swift`) using Apple's
//!   Speech framework (`SFSpeechRecognizer`) and `AVAudioEngine`. It streams partial and
//!   final transcriptions to a [`Channel`] supplied by the caller and stops by itself after
//!   a short pause in speech.
//! * **Everywhere else:** [`VoiceSearch::available`] reports `available: false`, so the app
//!   simply hides its mic button. No native code is compiled for desktop builds.

use serde::{Deserialize, Serialize};
use tauri::{
    plugin::{Builder, TauriPlugin},
    Manager, Runtime,
};

#[cfg(mobile)]
mod mobile;
#[cfg(mobile)]
pub use mobile::VoiceSearch;

#[cfg(desktop)]
mod desktop;
#[cfg(desktop)]
pub use desktop::VoiceSearch;

/// Whether voice search can be offered on this device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    pub available: bool,
    /// Why it is not available (unsupported platform, no recognizer for the language…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Availability {
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            available: false,
            reason: Some(reason.into()),
        }
    }
}

/// Events streamed to the [`Channel`] given to [`VoiceSearch::start`].
///
/// Serialized as `{ "type": "result", "text": "…", "isFinal": false }` or
/// `{ "type": "state", "listening": false, "error": "…", "errorCode": "permissionDenied" }`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum VoiceEvent {
    #[serde(rename_all = "camelCase")]
    Result { text: String, is_final: bool },
    #[serde(rename_all = "camelCase")]
    State {
        listening: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error_code: Option<String>,
    },
}

/// Errors from the native plugin (permission denied, recognizer unavailable…).
#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

#[cfg(mobile)]
impl From<tauri::plugin::mobile::PluginInvokeError> for Error {
    fn from(e: tauri::plugin::mobile::PluginInvokeError) -> Self {
        use tauri::plugin::mobile::PluginInvokeError as E;
        match e {
            E::InvokeRejected(r) => {
                Error(r.message.unwrap_or_else(|| "Voice search failed.".into()))
            }
            other => Error(other.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Convenience accessor: `app.voice_search()`.
pub trait VoiceSearchExt<R: Runtime> {
    fn voice_search(&self) -> &VoiceSearch<R>;
}

impl<R: Runtime, T: Manager<R>> VoiceSearchExt<R> for T {
    fn voice_search(&self) -> &VoiceSearch<R> {
        self.state::<VoiceSearch<R>>().inner()
    }
}

/// Register the plugin (safe to call on every platform).
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("voice-search")
        .setup(|app, api| {
            #[cfg(mobile)]
            let vs = mobile::init(app, api)?;
            #[cfg(desktop)]
            let vs = desktop::init(app, api);
            app.manage(vs);
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_match_the_swift_payloads() {
        let r: VoiceEvent =
            serde_json::from_str(r#"{"type":"result","text":"jo smith","isFinal":true}"#).unwrap();
        assert_eq!(
            r,
            VoiceEvent::Result {
                text: "jo smith".into(),
                is_final: true
            }
        );
        let s: VoiceEvent = serde_json::from_str(
            r#"{"type":"state","listening":false,"error":"denied","errorCode":"permissionDenied"}"#,
        )
        .unwrap();
        assert_eq!(
            s,
            VoiceEvent::State {
                listening: false,
                error: Some("denied".into()),
                error_code: Some("permissionDenied".into())
            }
        );
    }

    #[test]
    fn unavailable_serializes_camel_case() {
        let a = Availability::unavailable("desktop");
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            r#"{"available":false,"reason":"desktop"}"#
        );
    }
}
