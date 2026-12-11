use serde::{de::DeserializeOwned, Serialize};
use tauri::{
    ipc::Channel,
    plugin::{PluginApi, PluginHandle},
    AppHandle, Runtime,
};

use crate::{Availability, Result, VoiceEvent};

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_voice_search);

pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    api: PluginApi<R, C>,
) -> std::result::Result<VoiceSearch<R>, Box<dyn std::error::Error>> {
    #[cfg(target_os = "ios")]
    {
        let handle = api.register_ios_plugin(init_plugin_voice_search)?;
        Ok(VoiceSearch(Some(handle)))
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = api;
        Ok(VoiceSearch(None))
    }
}

/// Native voice search. `None` on Android (not implemented: reported as unavailable).
pub struct VoiceSearch<R: Runtime>(Option<PluginHandle<R>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartArgs {
    on_event: Channel<VoiceEvent>,
}

impl<R: Runtime> VoiceSearch<R> {
    /// Speech recognizer present for the device language (does not prompt for permission).
    pub fn available(&self) -> Result<Availability> {
        match &self.0 {
            Some(h) => h.run_mobile_plugin("available", ()).map_err(Into::into),
            None => Ok(Availability::unavailable(
                "Voice search is not available on this platform.",
            )),
        }
    }

    /// Ask for microphone + speech permission if needed, then start listening.
    /// Transcriptions and state changes arrive on `on_event`.
    pub fn start(&self, on_event: Channel<VoiceEvent>) -> Result<()> {
        match &self.0 {
            Some(h) => h
                .run_mobile_plugin::<()>("startListening", StartArgs { on_event })
                .map_err(Into::into),
            None => Err(crate::Error(
                "Voice search is not available on this platform.".into(),
            )),
        }
    }

    /// Stop listening now (keeps the text heard so far as the final result).
    pub fn stop(&self) -> Result<()> {
        match &self.0 {
            Some(h) => h
                .run_mobile_plugin::<()>("stopListening", ())
                .map_err(Into::into),
            None => Ok(()),
        }
    }
}
