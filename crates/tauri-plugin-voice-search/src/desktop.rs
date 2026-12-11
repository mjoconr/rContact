use serde::de::DeserializeOwned;
use tauri::{ipc::Channel, plugin::PluginApi, AppHandle, Runtime};

use crate::{Availability, Error, Result, VoiceEvent};

pub fn init<R: Runtime, C: DeserializeOwned>(
    app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> VoiceSearch<R> {
    VoiceSearch(app.clone())
}

/// Desktop stub: voice search is iPhone-only, so the app hides its mic button.
pub struct VoiceSearch<R: Runtime>(#[allow(dead_code)] AppHandle<R>);

impl<R: Runtime> VoiceSearch<R> {
    pub fn available(&self) -> Result<Availability> {
        Ok(Availability::unavailable(
            "Voice search is only available in the iPhone app.",
        ))
    }

    pub fn start(&self, _on_event: Channel<VoiceEvent>) -> Result<()> {
        Err(Error(
            "Voice search is only available in the iPhone app.".into(),
        ))
    }

    pub fn stop(&self) -> Result<()> {
        Ok(())
    }
}
