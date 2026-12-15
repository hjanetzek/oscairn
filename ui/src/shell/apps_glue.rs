// SPDX-License-Identifier: AGPL-3.0-or-later
//! The shell's glue for apps that run as programs of their own (RFC 0022, apps/): a screen's requests for an app sent
//! through the host, made the first time one is needed, and its answers handed back on the UI thread as
//! `oscairn.app.answered` events through the same path as the engine's; what the host reports of an app (it crashed,
//! hung, used too much memory) as `oscairn.app.stopped`, said in the top bar.

use super::*;

/// The event an app's answer comes back as (never the engine's: its methods have no `oscairn.` prefix).
pub(super) const ANSWERED: &str = "oscairn.app.answered";
pub(super) const STOPPED: &str = "oscairn.app.stopped";

/// The shell's way to the UI thread, shared by the engine's client and the apps' host.
pub(super) type Post = Arc<std::sync::Mutex<Box<dyn Fn(Event<Request>) + Send>>>;

pub(super) fn post(p: &Post, e: Event<Request>) {
    (p.lock().unwrap_or_else(|e| e.into_inner()))(e)
}

impl App {
    /// Sends the Library's requests for apps.
    pub(super) fn send_to_apps(&mut self) {
        for (app, action, argument, token) in std::mem::take(&mut self.library.to_apps) {
            self.ask_app(app, action, &argument, token);
        }
    }

    #[cfg(unix)]
    fn ask_app(&mut self, app: crate::apps::Manifest, action: &str, argument: &str, token: u64) {
        let host = self.apps_host.get_or_insert_with(|| {
            let (p, r) = (self.post.clone(), self.post.clone());
            let answered = move |token, answer: crate::apps::host::Answer| {
                let params = match answer {
                    Ok(result) => json!({"token": token, "result": result}),
                    Err(error) => json!({"token": token, "error": error}),
                };
                post(&p, Event::Notification { method: ANSWERED.into(), params });
            };
            let stopped = move |report: crate::apps::host::Report| {
                post(&r, Event::Notification { method: STOPPED.into(), params: json!({"app": report.app, "text": report.text, "details": report.details}) });
            };
            crate::apps::host::Host::start(self.socket.clone(), crate::settings::data_dir(), crate::apps::Registry::found, answered, stopped)
        });
        host.ask(app, action, argument, token);
    }

    // shortcut: Windows has no descriptor passing for apps.connect (docs/control-protocol.md), so no app runs as a
    // process there yet (RFC 0041, #167).
    #[cfg(not(unix))]
    fn ask_app(&mut self, app: crate::apps::Manifest, _action: &str, _argument: &str, token: u64) {
        let _ = app;
        self.on_library(|l| l.app_answered(token, Err("apps run as programs of their own only on macOS and Linux".into())));
    }

    /// An app's answer, to the screen that asked.
    pub(super) fn app_answered(&mut self, params: &Value) {
        let Some(token) = params["token"].as_u64() else { return };
        let answer = match params["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(params["result"].as_str().unwrap_or_default().to_string()),
        };
        self.on_library(|l| l.app_answered(token, answer));
    }
}
