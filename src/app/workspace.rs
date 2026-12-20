//! Persist window state and restore disconnected panes.
use super::*;

impl App {
    pub(super) fn snapshot(&mut self) {
        self.settings.workspace = self
            .tabs
            .iter()
            .filter(|t| !t.panes.is_empty())
            .map(|t| SavedTab {
                sessions: t.panes.iter().map(|p| p.session.kind.clone()).collect(),
                layout: t.layout.clone(),
                focused: t.focused,
            })
            .collect();
    }
    pub(super) fn persist(&mut self) {
        // Screenshot runs are disposable UI probes, including when a dialog is
        // exercised; they must never write the user's real settings.
        if self.screenshot.is_some() {
            return;
        }
        self.snapshot();
        // Never write test profiles to the real settings file.
        #[cfg(not(test))]
        {
            if let Err(e) = self.settings.save() {
                self.error = Some(format!("{e:#}"));
            } else {
                self.observe_saved_connections();
            }
        }
    }
    /// Rebuilds the saved tabs. Every pane, local included, is restored
    /// disconnected, so no shell starts and no host is contacted until the user
    /// asks for it.
    pub(super) fn restore(&mut self) {
        for saved in self.settings.workspace.clone().into_iter().take(32) {
            if saved.sessions.is_empty()
                || saved.sessions.len() > 32
                || !saved.layout.valid(saved.sessions.len())
            {
                continue;
            }
            let mut panes = vec![];
            for kind in saved.sessions {
                self.next_id += 1;
                panes.push(Pane::new(
                    self.next_id,
                    Session::disconnected(kind, self.settings.scrollback),
                ));
            }
            if !panes.is_empty() && saved.layout.valid(panes.len()) {
                self.tabs.push(Tab {
                    id: panes[0].id,
                    focused: saved.focused.min(panes.len() - 1),
                    panes,
                    layout: saved.layout,
                    seen_output: 0,
                });
            }
        }
    }
}
