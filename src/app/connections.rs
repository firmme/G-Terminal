//! Connection targets, serial workers and session replacement.
use super::*;

impl App {
    /// Puts a tab on screen before its connection is attempted, so the
    /// connection's own notices and failures have a console that clearly
    /// belongs to this session.
    pub(super) fn open_connecting_tab(&mut self, kind: SessionKind) -> (u64, u64) {
        self.next_id += 1;
        let pane = Pane::new(
            self.next_id,
            Session::connecting(kind, self.settings.scrollback),
        );
        let ids = (pane.id, pane.id);
        self.tabs.push(Tab {
            id: pane.id,
            panes: vec![pane],
            focused: 0,
            layout: PaneLayout::Leaf(0),
            seen_output: 0,
        });
        self.active = self.tabs.len() - 1;
        ids
    }

    /// A new destination can use the focused disconnected pane. Keep the tab's
    /// identity and split tree, but start a fresh screen for the new host.
    pub(super) fn new_connection_target(&mut self, kind: SessionKind, reuse: bool) -> (u64, u64) {
        if reuse
            && let Some(tab) = self.tabs.get_mut(self.active)
            && tab.panes.is_empty()
        {
            self.next_id += 1;
            tab.panes.push(Pane::new(
                self.next_id,
                Session::connecting(kind, self.settings.scrollback),
            ));
            return (tab.id, self.next_id);
        }
        if reuse
            && !matches!(kind, SessionKind::Local(_))
            && let Some(tab) = self.tabs.get_mut(self.active)
            && let Some(pane) = tab.panes.get_mut(tab.focused)
            && !pane.session.pending()
            && pane.session.link() != SessionStatus::Live
            && !self
                .serial_probes
                .iter()
                .any(|p| p.tab == tab.id && p.pane == pane.id)
            && self.login_target != Some((tab.id, pane.id))
        {
            let ids = (tab.id, pane.id);
            *pane = Pane::new(pane.id, Session::connecting(kind, self.settings.scrollback));
            tab.seen_output = tab_output(tab);
            return ids;
        }
        self.open_connecting_tab(kind)
    }

    pub(super) fn new_session(&mut self, kind: SessionKind, ctx: &egui::Context, reuse: bool) {
        if let Some(key) = recent_connection_key(&kind) {
            self.recent_profiles
                .retain(|profile| recent_connection_key(profile).as_ref() != Some(&key));
            self.recent_profiles.insert(0, kind.clone());
            self.recent_profiles.truncate(8);
            self.settings
                .recent_connections
                .retain(|saved| saved != &key);
            self.settings.recent_connections.insert(0, key);
            self.settings.recent_connections.truncate(8);
            self.persist();
        }
        let (tab_id, pane_id) = self.new_connection_target(kind.clone(), reuse);
        match kind {
            SessionKind::Ssh(profile) | SessionKind::Sftp(profile) => {
                self.login_target = Some((tab_id, pane_id));
                self.announce(
                    tab_id,
                    pane_id,
                    Some(&format!("{}:{}", profile.destination(), profile.port)),
                );
                self.login = Some(Login::new(profile, self.terminal_of(tab_id, pane_id)));
            }
            kind => self.connect_pane(tab_id, pane_id, kind, ctx),
        }
    }

    pub(super) fn recent_connection(&self, key: &str) -> Option<SessionKind> {
        self.recent_profiles
            .iter()
            .cloned()
            .chain(
                self.settings
                    .profiles
                    .iter()
                    .chain(&self.settings.ssh_config_profiles)
                    .cloned()
                    .map(SessionKind::Ssh),
            )
            .chain(
                self.settings
                    .serial_profiles
                    .iter()
                    .cloned()
                    .map(SessionKind::Serial),
            )
            .find(|kind| recent_connection_key(kind).as_deref() == Some(key))
            .or_else(|| quick_connect::from_recent_key(key))
    }
    /// States what is about to be connected to, after blank lines that keep it
    /// apart from the previous run of output. A screen with nothing on it is
    /// left alone, so a brand new pane does not start with empty lines.
    pub(super) fn announce(&self, tab_id: u64, pane_id: u64, target: Option<&str>) {
        let Some(terminal) = self.terminal_of(tab_id, pane_id) else {
            return;
        };
        let mut terminal = terminal.locked();
        if !terminal.parser.screen().contents().trim().is_empty() {
            terminal.separator();
        }
        if let Some(target) = target {
            terminal.note(&format!("connect to {target}"));
        }
    }
    /// Writes a red line on a pane's screen: a cancelled or failed step.
    pub(super) fn note_error(&self, tab_id: u64, pane_id: u64, line: &str) {
        if let Some(terminal) = self.terminal_of(tab_id, pane_id) {
            terminal.locked().note_error(line);
        }
    }
    /// Starts a session, optionally inheriting the screen of the one it
    /// replaces so a reconnect keeps the previous output.
    pub(super) fn respawn(
        &mut self,
        kind: SessionKind,
        previous: Option<Arc<Mutex<Terminal>>>,
        ctx: &egui::Context,
    ) -> Option<Pane> {
        match Session::spawn_reusing(
            kind,
            self.settings.scrollback,
            remote_ui::wake(ctx),
            previous.clone(),
        ) {
            Ok(s) => {
                self.next_id += 1;
                Some(Pane::new(self.next_id, s))
            }
            Err(e) => {
                let message = format!("{e:#}");
                match &previous {
                    // The failure belongs to the console of the pane it is
                    // about, not to a status line shared by every session.
                    Some(terminal) => terminal
                        .locked()
                        .note_error(&format!("[错误] connect failed: {message}")),
                    None => self.error = Some(message),
                }
                None
            }
        }
    }
    /// Connects into a pane that already exists, writing the outcome into that
    /// pane's own console.
    pub(super) fn connect_pane(
        &mut self,
        tab_id: u64,
        pane_id: u64,
        kind: SessionKind,
        ctx: &egui::Context,
    ) {
        let previous = self.terminal_of(tab_id, pane_id);
        let target = connect_target(&kind);
        self.announce(tab_id, pane_id, target.as_deref());
        if let SessionKind::Serial(profile) = kind {
            if self
                .serial_probes
                .iter()
                .any(|p| p.tab == tab_id && p.pane == pane_id)
            {
                return;
            }
            self.serial_probes.push(SerialProbe::start(
                tab_id,
                pane_id,
                profile,
                previous,
                self.settings.scrollback,
                ctx,
            ));
            return;
        }
        match self.respawn(kind.clone(), previous, ctx) {
            Some(pane) => {
                if let Some((tab, index)) = self.locate(tab_id, pane_id) {
                    self.tabs[tab].panes[index] = pane;
                    self.tabs[tab].focused = index;
                    self.active = tab;
                }
            }
            None => self.fail_pane(tab_id, pane_id, kind),
        }
    }

    /// Replaces a pane whose connection did not happen with one that offers a
    /// retry, keeping whatever the console already said.
    fn fail_pane(&mut self, tab_id: u64, pane_id: u64, kind: SessionKind) {
        if let Some((tab, index)) = self.locate(tab_id, pane_id) {
            let terminal = self.tabs[tab].panes[index].session.terminal.clone();
            self.tabs[tab].panes[index] = Pane::new(
                pane_id,
                Session::disconnected_reusing(kind, self.settings.scrollback, Some(terminal)),
            );
            self.tabs[tab].focused = index;
            self.active = tab;
        }
    }

    pub(super) fn poll_serial_probe(&mut self, ctx: &egui::Context) {
        for probe in std::mem::take(&mut self.serial_probes) {
            let Some((tab, index)) = self.locate(probe.tab, probe.pane) else {
                continue;
            };
            let result = match probe.result.try_recv() {
                Ok(result) => result,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.serial_probes.push(probe);
                    continue;
                }
                Err(_) => Err("串口连接线程已退出".into()),
            };
            match result {
                Ok(mut session) => {
                    session.kind = SessionKind::Serial(probe.profile);
                    session.note("connected");
                    self.next_id += 1;
                    self.tabs[tab].panes[index] = Pane::new(self.next_id, session);
                }
                Err(error) => {
                    self.note_error(
                        probe.tab,
                        probe.pane,
                        &format!("[错误] connect failed: {error}"),
                    );
                    if self.port_owner.is_none() && g_terminal::port_owner::SUPPORTED {
                        self.port_owner =
                            Some(PortOwnerWindow::new(probe.profile.port.clone(), true, ctx));
                    }
                    self.fail_pane(probe.tab, probe.pane, SessionKind::Serial(probe.profile));
                }
            }
        }
    }
    pub(super) fn add_connection(&mut self, connection: Arc<Connection>, ctx: &egui::Context) {
        // A reconnect reuses the pane's screen, so the output seen before the
        // drop stays in the scrollback. `login_target` names the pane the new
        // session is about to replace.
        let previous = self
            .login_target
            .and_then(|(tab_id, pane_id)| self.terminal_of(tab_id, pane_id));
        self.next_id += 1;
        let pane = Pane::new(
            self.next_id,
            Session::from_remote(
                connection,
                self.settings.scrollback,
                remote_ui::wake(ctx),
                previous,
            ),
        );
        if let Some((tab_id, pane_id)) = self.login_target.take()
            && let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab_id)
            && let Some(index) = t.panes.iter().position(|p| p.id == pane_id)
        {
            t.panes[index] = pane;
            t.focused = index;
            t.panes[index].session.note("connected");
            return;
        }
        self.tabs.push(Tab {
            id: pane.id,
            panes: vec![pane],
            focused: 0,
            layout: PaneLayout::Leaf(0),
            seen_output: 0,
        });
        self.active = self.tabs.len() - 1;
    }
}
