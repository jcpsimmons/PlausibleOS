//! Help > Check for Updates. Network work runs on its own thread and the
//! result waits for an idle desktop. A desktop without a feed, which includes
//! every headless one, never touches the network.
use super::*;
use crate::update::{Feed, Manifest, VERSION};
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
};

enum Reply {
    Checked(Result<Option<Manifest>, String>),
    Installed(String, Result<(), String>),
}

#[derive(Default)]
pub(super) struct Updates {
    feed: Option<Arc<dyn Feed>>,
    job: Option<Receiver<Reply>>,
    offer: Option<Manifest>,
    installed: Option<String>,
}

impl Desktop {
    pub fn attach_updates(&mut self, feed: Arc<dyn Feed>) {
        self.updates.feed = Some(feed);
    }

    pub(super) fn check_updates(&mut self) {
        if let Some(version) = &self.updates.installed {
            let text = format!("PlausibleOS {version} is installed. Quit and open it again.");
            return self.update_message(text);
        }
        if self.updates.job.is_some() || self.updates.offer.is_some() {
            return;
        }
        let Some(feed) = self.updates.feed.clone() else {
            return self.update_message("Updates are unavailable in this session.".into());
        };
        self.update_job(move || Reply::Checked(feed.check()));
    }

    fn update_job(&mut self, work: impl FnOnce() -> Reply + Send + 'static) {
        let (send, receive) = channel();
        self.updates.job = Some(receive);
        thread::spawn(move || {
            let _ = send.send(work());
        });
    }

    pub(super) fn answer_update(&mut self, install: bool) {
        let Some(update) = self.updates.offer.take() else {
            return;
        };
        if install && let Some(feed) = self.updates.feed.clone() {
            self.update_job(move || {
                let result = feed.install(&update);
                Reply::Installed(update.version, result)
            });
        }
    }

    fn update_message(&mut self, text: String) {
        self.message("Software Update".into(), text)
    }

    /// Returns true when a result put a dialog on screen.
    pub(super) fn poll_updates(&mut self) -> bool {
        // Never take the keyboard from a dialog, menu or drag in progress.
        if self.dialog.is_some()
            || self.file_dialog.is_some()
            || self.picker.is_some()
            || self.task_list.is_some()
            || self.popup.is_some()
            || self.menu_focus.is_some()
            || self.tracker.is_some()
            || self.capture.is_some()
        {
            return false;
        }
        let Some(job) = &self.updates.job else {
            return false;
        };
        let reply = match job.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                self.updates.job = None;
                return false;
            }
        };
        self.updates.job = None;
        match reply {
            Reply::Checked(Ok(Some(update))) => {
                let text = format!(
                    "PlausibleOS {} is available. You have {VERSION}.\n\nDownload and install it now?",
                    update.version
                );
                self.updates.offer = Some(update);
                self.dialog = Some(Dialog::update_offer(text, self.bounds()));
            }
            Reply::Checked(Ok(None)) => {
                self.update_message(format!("PlausibleOS {VERSION} is up to date."))
            }
            Reply::Checked(Err(error)) => {
                self.update_message(format!("Could not check for updates.\n{error}"))
            }
            Reply::Installed(version, Ok(())) => {
                self.update_message(format!(
                    "PlausibleOS {version} is installed. Quit and open it again."
                ));
                self.updates.installed = Some(version);
            }
            Reply::Installed(_, Err(error)) => {
                self.update_message(format!("The update was not installed.\n{error}"))
            }
        }
        true
    }
}
