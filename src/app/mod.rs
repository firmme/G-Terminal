use crate::{
    editing, icons,
    remote_ui::{self, Files, Login, format_size, hint},
    theme::{Palette, load_fonts},
    update,
    view::Pane,
};
use eframe::egui::{self, Align, Key, Layout, Rect, RichText, Sense};
use g_terminal::LockExt;
use g_terminal::{
    config::{
        BAUD_RATES, DEFAULT_BAUD, Forward, RemoteProfile, SEARCH_ENGINES, SerialProfile, Settings,
        TAG_COLORS, search_engine_label,
    },
    layout::{Axis, Layout as PaneLayout, SavedTab},
    remote::Connection,
    serial,
    session::{Session, SessionKind, SessionStatus, local_shells, shell_label},
    terminal::Terminal,
};
use std::sync::{Arc, Mutex};

/// The accelerator shown in menus and the help window. egui maps
/// `Modifiers::command` to Cmd on macOS and Ctrl elsewhere, so the label has to
/// follow the same split.
const ACCEL: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

/// Rewrites the Windows-style shortcut text in this file for display.
pub(crate) fn accel(shortcut: &str) -> String {
    if ACCEL == "Ctrl" {
        shortcut.to_string()
    } else {
        shortcut.replace("Ctrl", ACCEL)
    }
}

mod cloud_sync;
mod dialogs;
mod new_tab;
mod notifications;
mod panes;
mod port_owner;
use port_owner::*;
mod quick_connect;
mod screenshot_demo;
mod settings;
mod sidebar;
mod ssh_keys;
mod status;
mod titlebar;
mod transfer;
mod updates;
mod widgets;
use status::*;
use widgets::*;

fn recent_connection_key(kind: &SessionKind) -> Option<String> {
    match kind {
        SessionKind::Ssh(p) | SessionKind::Sftp(p) => {
            Some(format!("ssh:{}@{}:{}", p.user, p.host, p.port))
        }
        SessionKind::Serial(p) => Some(format!("serial:{}:{}", p.port, p.baud)),
        SessionKind::Local(_) => None,
    }
}

/// Plain text for sharing a connection without credentials or private key paths.
fn connection_info(kind: &SessionKind) -> String {
    match kind {
        SessionKind::Ssh(profile) | SessionKind::Sftp(profile) => {
            let protocol = if matches!(kind, SessionKind::Sftp(_)) {
                "SFTP"
            } else {
                "SSH"
            };
            let mut info = format!(
                "{protocol} | {} | {}:{}",
                profile.label(),
                profile.destination(),
                profile.port
            );
            if !profile.group.is_empty() {
                info.push_str(&format!(" | 分组: {}", profile.group));
            }
            info
        }
        SessionKind::Serial(profile) => {
            let mut info = format!(
                "串口 | {} | {} | {} bps",
                profile.label(),
                profile.port.trim(),
                profile.baud
            );
            if !profile.group.is_empty() {
                info.push_str(&format!(" | 分组: {}", profile.group));
            }
            info
        }
        SessionKind::Local(shell) => format!("本地 Shell | {}", shell_label(shell)),
    }
}

fn connection_list_info(settings: &Settings) -> String {
    let mut lines = Vec::new();
    for profile in &settings.profiles {
        lines.push(connection_info(&SessionKind::Ssh(profile.clone())));
    }
    for profile in &settings.serial_profiles {
        lines.push(connection_info(&SessionKind::Serial(profile.clone())));
    }
    for profile in &settings.ssh_config_profiles {
        lines.push(format!(
            "SSH config | {}",
            connection_info(&SessionKind::Ssh(profile.clone()))
        ));
    }
    lines.join("\n")
}

fn tab_info(tab: &Tab) -> String {
    let mut lines = vec![format!("选项卡 | {}", tab.label())];
    for (index, pane) in tab.panes.iter().enumerate() {
        lines.push(format!(
            "窗格 {}{} | {} | {}",
            index + 1,
            if index == tab.focused {
                "（当前）"
            } else {
                ""
            },
            connection_info(&pane.session.kind),
            pane.session.link().describe()
        ));
    }
    lines.join("\n")
}

struct Tab {
    id: u64,
    panes: Vec<Pane>,
    focused: usize,
    layout: PaneLayout,
    /// Bytes received by this tab's panes the last time it was on screen. A
    /// background tab whose panes have read more since is showing new output,
    /// which the strip underlines until it is looked at again.
    seen_output: u64,
}

impl Tab {
    fn focused_pane(&self) -> Option<&Pane> {
        self.panes.get(self.focused)
    }

    fn label(&self) -> String {
        self.focused_pane()
            .map_or_else(|| "新建标签页".into(), |pane| pane.session.kind.label())
    }
}

/// Bytes received by every pane of a tab, which only ever grows while a session
/// is live.
fn tab_output(tab: &Tab) -> u64 {
    use std::sync::atomic::Ordering;
    tab.panes
        .iter()
        .map(|pane| pane.session.traffic.down.load(Ordering::Relaxed))
        .sum()
}

/// Whether a tab holds output the user has not looked at yet. The active tab is
/// being looked at by definition, so it is never marked.
fn tab_updated(tab: &Tab, active: bool) -> bool {
    !active && tab_output(tab) > tab.seen_output
}
#[derive(Clone)]
enum Action {
    NewTab,
    New(SessionKind),
    QuickConnect(quick_connect::Target),
    SaveConnection(SessionKind),
    MoveConnection(sidebar::SavedConnection, Option<String>),
    /// Open another application window.
    NewWindow,
    /// Open a new tab with the same session as this tab's focused pane.
    DuplicateSession(usize),
    CopyTabInfo(usize),
    CopyConnectionInfo(SessionKind),
    CopyConnectionList,
    Split(Axis),
    CloseTab(usize),
    /// Close every tab except this one.
    CloseOtherTabs(usize),
    /// Close every tab whose sessions have all ended.
    CloseDisconnectedTabs,
    /// Look for a newer GitHub release.
    CheckUpdates,
    ClosePane,
    Restart,
    ReconnectTab(usize),
    ActivateTab(usize),
    Exit,
    Disconnect,
    Remote,
    Edit(usize),
    Remove(usize),
    /// Copy a saved SSH connection.
    Duplicate(usize),
    /// Copy a saved serial connection.
    DuplicateSerial(usize),
    SerialPicker,
    /// Look for the program holding a serial port.
    FindPortOwner(String),
    EditSerial(usize),
    RemoveSerial(usize),
    /// Copy a host imported from `~/.ssh/config` into the saved connections.
    AdoptSshConfig(RemoteProfile),
    Toolbox,
    Files,
}

/// Which protocol the connection form is editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProfileKind {
    Ssh,
    Serial,
}

/// State of the one-off serial picker opened from 本地 Shell.
struct SerialPicker {
    ports: Vec<serial::SerialPortInfo>,
    port: String,
    baud: u32,
}

impl SerialPicker {
    fn new() -> Self {
        let ports = serial::available_ports();
        let port = ports
            .first()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "auto".into());
        Self {
            ports,
            port,
            baud: DEFAULT_BAUD,
        }
    }

    /// Re-reads the device list, keeping the current choice when it is still
    /// attached.
    fn refresh(&mut self) {
        self.ports = serial::available_ports();
        // A manually typed device survives a refresh; only an empty field is
        // filled in from the list.
        if self.port.trim().is_empty() {
            self.port = self
                .ports
                .first()
                .map(|port| port.name.clone())
                .unwrap_or_else(|| "auto".into());
        }
    }
}

pub struct App {
    cloud_sync: cloud_sync::CloudSync,
    settings: Settings,
    palette: Palette,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    settings_open: bool,
    ssh_keys: ssh_keys::SshKeys,
    remote_open: bool,
    help_open: bool,
    groups_open: bool,
    remote: RemoteProfile,
    serial: SerialProfile,
    /// Ports detected when the connection form or the picker was opened.
    serial_ports: Vec<serial::SerialPortInfo>,
    /// Set while the 本地 Shell serial picker is open.
    serial_picker: Option<SerialPicker>,
    /// Set while the 串口占用排查 window is open.
    port_owner: Option<PortOwnerWindow>,
    /// A serial connect waiting on the owner check.
    serial_probe: Option<SerialProbe>,
    /// Set while the server toolbox is open.
    toolbox: Option<crate::toolbox::Toolbox>,
    /// Which tab of the 连接配置 window is in front.
    profile_kind: ProfileKind,
    editing_profile: Option<usize>,
    editing_serial: Option<usize>,
    new_group: String,
    connection_filter: String,
    connection_candidate: Option<usize>,
    recent_profiles: Vec<SessionKind>,
    new_tab_choice: usize,
    settings_dirty_at: Option<std::time::Instant>,
    search_open: bool,
    search: String,
    search_focus: bool,
    search_hits: Vec<(usize, u16)>,
    search_index: usize,
    /// A short message shown in the status bar, e.g. how much was copied.
    toast: Option<(String, std::time::Instant)>,
    rates: RateMeter,
    error: Option<String>,
    login: Option<Login>,
    login_target: Option<(u64, u64)>,
    files: Option<Files>,
    files_open: bool,
    split_chooser: Option<(u64, u64)>,
    screenshot: Option<std::path::PathBuf>,
    screenshot_delay: std::time::Duration,
    started: std::time::Instant,
    screenshot_requested: bool,
    /// In auto-hide mode, whether the bar has been pinned open by the topbar
    /// button instead of hiding until hovered.
    sidebar_pinned: bool,
    /// Whether the auto-hidden navigation bar is currently expanded.
    sidebar_reveal: bool,
    /// The floating navigation bar's rect from the last frame, so the pointer
    /// moving onto it keeps it open.
    sidebar_panel_rect: Option<Rect>,
    navigation_selection: Option<egui::Id>,
    /// The exit confirmation is on screen.
    confirm_exit: bool,
    /// The user has already agreed to close with sessions open.
    exit_confirmed: bool,
    /// What the 检查更新 window shows; written by its worker thread.
    update_status: Arc<Mutex<update::Status>>,
    update_open: bool,
    restart_for_update: bool,
    /// The current OS window title, so it is only sent when it changes.
    window_title: String,
}
impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot: Option<std::path::PathBuf>) -> Self {
        Self::new_context(&cc.egui_ctx, screenshot)
    }
    pub(crate) fn new_context(ctx: &egui::Context, screenshot: Option<std::path::PathBuf>) -> Self {
        let demo = screenshot.is_some()
            && std::env::var("GTERMINAL_SCREENSHOT_DEMO").as_deref() == Ok("1");
        let (settings, error) = if demo {
            (screenshot_demo::settings(), None)
        } else {
            match Settings::load() {
                Ok(s) => (s, None),
                Err(e) => (Settings::default(), Some(e.to_string())),
            }
        };
        #[cfg(target_os = "macos")]
        g_terminal::remote::agent::set_macos_1password(settings.ssh_agent_provider_1p);
        let app = Self::from_settings(ctx, settings, error, screenshot);
        if app.settings.auto_check_updates && app.screenshot.is_none() {
            app.start_update_check(ctx);
        }
        app
    }
    fn from_settings(
        ctx: &egui::Context,
        mut settings: Settings,
        error: Option<String>,
        screenshot: Option<std::path::PathBuf>,
    ) -> Self {
        // Visual smoke captures may choose a dialog/theme without changing the
        // saved preferences. These overrides apply only to --screenshot runs.
        let capture_view = screenshot
            .as_ref()
            .and_then(|_| std::env::var("GTERMINAL_SCREENSHOT_VIEW").ok());
        if screenshot.is_some() && std::env::var("GTERMINAL_SCREENSHOT_LIGHT").as_deref() == Ok("1")
        {
            settings.light_theme = true;
        }
        let palette = Palette::new(settings.light_theme);
        load_fonts(ctx);
        palette.apply(ctx, settings.light_theme);
        let mut app = Self {
            cloud_sync: cloud_sync::CloudSync::default(),
            settings,
            palette,
            tabs: vec![],
            active: 0,
            next_id: 0,
            settings_open: capture_view.as_deref() == Some("settings"),
            ssh_keys: ssh_keys::SshKeys::default(),
            remote_open: matches!(capture_view.as_deref(), Some("connection" | "serial")),
            help_open: capture_view.as_deref() == Some("help"),
            groups_open: capture_view.as_deref() == Some("groups"),
            remote: RemoteProfile::default(),
            serial: SerialProfile::default(),
            serial_ports: Vec::new(),
            serial_picker: (capture_view.as_deref() == Some("serial-picker"))
                .then(SerialPicker::new),
            port_owner: None,
            serial_probe: None,
            toolbox: None,
            profile_kind: if capture_view.as_deref() == Some("serial") {
                ProfileKind::Serial
            } else {
                ProfileKind::Ssh
            },
            editing_profile: None,
            editing_serial: None,
            new_group: String::new(),
            connection_filter: String::new(),
            connection_candidate: None,
            recent_profiles: vec![],
            new_tab_choice: 0,
            settings_dirty_at: None,
            search_open: false,
            search: String::new(),
            search_focus: false,
            search_hits: vec![],
            search_index: 0,
            toast: None,
            rates: RateMeter::default(),
            error,
            login: None,
            login_target: None,
            files: None,
            files_open: false,
            split_chooser: None,
            screenshot,
            screenshot_delay: std::time::Duration::from_secs(
                std::env::var("GTERMINAL_SCREENSHOT_DELAY_SECONDS")
                    .ok()
                    .and_then(|value| value.parse::<u64>().ok())
                    .unwrap_or(4)
                    .clamp(4, 3600),
            ),
            started: std::time::Instant::now(),
            screenshot_requested: false,
            sidebar_pinned: false,
            sidebar_reveal: false,
            sidebar_panel_rect: None,
            navigation_selection: None,
            confirm_exit: capture_view.as_deref() == Some("confirm"),
            exit_confirmed: false,
            update_status: Arc::new(Mutex::new(update::Status::Idle)),
            update_open: false,
            restart_for_update: false,
            window_title: String::new(),
        };
        if app.settings.restore_tabs && app.screenshot.is_none() {
            app.restore();
        }
        if app.screenshot.is_some()
            && std::env::var("GTERMINAL_SCREENSHOT_DEMO").as_deref() == Ok("1")
        {
            app.populate_screenshot_demo();
        }
        if app.tabs.is_empty() {
            app.execute(Action::NewTab, ctx);
        }
        if capture_view.as_deref() == Some("login") {
            let mut login = Login::new(
                RemoteProfile {
                    host: "192.0.2.1".into(),
                    ..RemoteProfile::default()
                },
                None,
            );
            login.prepare_quick(None, true);
            app.login = Some(login);
        }
        match capture_view.as_deref() {
            Some("error") => app.error = Some(
                "连接失败，请检查服务器地址或网络后重试。\n无法连接到 example.com:22：连接超时。"
                    .into(),
            ),
            Some("sync-error") => app.preview_cloud_status(true),
            Some("sync-off") => app.preview_cloud_status(false),
            _ => {}
        }
        app
    }
    fn spawn(&mut self, kind: SessionKind, ctx: &egui::Context) -> Option<Pane> {
        self.respawn(kind, None, ctx)
    }
    /// The pane with this id, if it still exists.
    fn locate(&self, tab_id: u64, pane_id: u64) -> Option<(usize, usize)> {
        let tab = self.tabs.iter().position(|t| t.id == tab_id)?;
        let pane = self.tabs[tab].panes.iter().position(|p| p.id == pane_id)?;
        Some((tab, pane))
    }
    fn terminal_of(&self, tab_id: u64, pane_id: u64) -> Option<Arc<Mutex<Terminal>>> {
        let (tab, pane) = self.locate(tab_id, pane_id)?;
        Some(self.tabs[tab].panes[pane].session.terminal.clone())
    }
    /// The profile and `user@host:port` of the focused pane, when it is a live
    /// SSH session — which is the only thing the server toolbox can act on.
    fn focused_ssh(&self) -> Option<(RemoteProfile, String)> {
        let tab = self.tabs.get(self.active)?;
        let session = &tab.panes.get(tab.focused)?.session;
        if session.remote.is_none() || session.link() != SessionStatus::Live {
            return None;
        }
        match &session.kind {
            SessionKind::Ssh(profile) => Some((
                profile.clone(),
                format!("{}:{}", profile.destination(), profile.port),
            )),
            _ => None,
        }
    }
    /// The link state of the focused pane, which is what the menu's
    /// disconnect / reconnect entry is chosen from.
    fn active_link(&self) -> Option<SessionStatus> {
        let tab = self.tabs.get(self.active)?;
        Some(tab.panes.get(tab.focused)?.session.link())
    }
    /// Whether the focused pane is a remote (SSH / SFTP) session. A live local
    /// shell can still be restarted, so the reconnect entry stays for it.
    fn active_is_remote(&self) -> bool {
        let Some(tab) = self.tabs.get(self.active) else {
            return false;
        };
        tab.panes
            .get(tab.focused)
            .is_some_and(|pane| pane.session.remote.is_some())
    }
    /// Whether any session is still running or connecting, which is what the
    /// exit confirmation protects.
    fn has_live_sessions(&self) -> bool {
        self.tabs.iter().any(|tab| {
            tab.panes
                .iter()
                .any(|pane| pane.session.pending() || pane.session.link() == SessionStatus::Live)
        })
    }
    /// Puts a tab on screen before its connection is attempted, so the
    /// connection's own notices and failures have a console that clearly
    /// belongs to this session.
    fn open_connecting_tab(&mut self, kind: SessionKind) -> (u64, u64) {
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
    fn new_connection_target(&mut self, kind: SessionKind, reuse: bool) -> (u64, u64) {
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
            && self.login_target != Some((tab.id, pane.id))
        {
            let ids = (tab.id, pane.id);
            *pane = Pane::new(pane.id, Session::connecting(kind, self.settings.scrollback));
            tab.seen_output = tab_output(tab);
            return ids;
        }
        self.open_connecting_tab(kind)
    }

    fn new_session(&mut self, kind: SessionKind, ctx: &egui::Context, reuse: bool) {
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

    fn recent_connection(&self, key: &str) -> Option<SessionKind> {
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
    fn announce(&self, tab_id: u64, pane_id: u64, target: Option<&str>) {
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
    /// Shows a short message in the status bar.
    fn notify(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), std::time::Instant::now()));
    }
    /// Whether any pane on screen is still waiting for its connection.
    fn connecting(&self) -> bool {
        self.tabs
            .iter()
            .any(|t| t.panes.iter().any(|p| p.session.pending()))
    }
    /// Feeds the focused pane's byte counters into the rate meter, returning
    /// whether the numbers still need frames to settle.
    fn sample_rates(&mut self) -> bool {
        use std::sync::atomic::Ordering;
        let Some(pane) = self
            .tabs
            .get(self.active)
            .and_then(|t| t.panes.get(t.focused))
        else {
            self.rates.clear();
            return false;
        };
        if pane.session.pending() {
            self.rates.clear();
            return false;
        }
        let up = pane.session.traffic.up.load(Ordering::Relaxed);
        let down = pane.session.traffic.down.load(Ordering::Relaxed);
        self.rates.sample(pane.id, up, down)
    }
    /// Writes a red line on a pane's screen: a cancelled or failed step.
    fn note_error(&self, tab_id: u64, pane_id: u64, line: &str) {
        if let Some(terminal) = self.terminal_of(tab_id, pane_id) {
            terminal.locked().note_error(line);
        }
    }
    /// Starts a session, optionally inheriting the screen of the one it
    /// replaces so a reconnect keeps the previous output.
    fn respawn(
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
    fn connect_pane(&mut self, tab_id: u64, pane_id: u64, kind: SessionKind, ctx: &egui::Context) {
        let previous = self.terminal_of(tab_id, pane_id);
        let target = connect_target(&kind);
        self.announce(tab_id, pane_id, target.as_deref());
        // A serial port may already be held by another program: Windows refuses
        // the second open, and macOS/Linux let it through and split the stream.
        // The port is checked first, but on a worker — the check opens the
        // device and on some platforms has to walk every handle in the system,
        // and doing that here used to freeze the window with nothing on screen.
        if matches!(kind, SessionKind::Serial(_)) && g_terminal::port_owner::SUPPORTED {
            self.serial_probe = Some(SerialProbe::start(tab_id, pane_id, kind, previous, ctx));
            return;
        }
        self.finish_connect(tab_id, pane_id, kind, previous, ctx);
    }

    /// Connects once any pre-check has cleared the pane, and leaves a retryable
    /// pane behind when the connection fails.
    fn finish_connect(
        &mut self,
        tab_id: u64,
        pane_id: u64,
        kind: SessionKind,
        previous: Option<Arc<Mutex<Terminal>>>,
        ctx: &egui::Context,
    ) {
        let target = connect_target(&kind);
        match self.respawn(kind.clone(), previous, ctx) {
            Some(pane) => {
                if let Some((tab, index)) = self.locate(tab_id, pane_id) {
                    self.tabs[tab].panes[index] = pane;
                    self.tabs[tab].focused = index;
                    // A shell starts a program rather than connecting, so there
                    // is nothing to call connected.
                    if target.is_some() {
                        self.tabs[tab].panes[index].session.note("connected");
                    }
                    self.active = tab;
                }
            }
            None => {
                // The failure is already in the console; leave a pane that
                // offers a retry instead of a dead one. A serial port that
                // would not open is very often another program holding it, so
                // the owner prompt comes up with the port already filled in.
                if let SessionKind::Serial(profile) = &kind
                    && self.port_owner.is_none()
                {
                    self.port_owner = Some(PortOwnerWindow::new(profile.port.clone(), true, ctx));
                }
                self.fail_pane(tab_id, pane_id, kind);
            }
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

    /// Acts on a finished serial pre-check: connects, or names the holder.
    pub(super) fn poll_serial_probe(&mut self, ctx: &egui::Context) {
        let Some(probe) = &self.serial_probe else {
            return;
        };
        let Some(free) = probe.take() else {
            return;
        };
        let probe = self.serial_probe.take().expect("just checked");
        let (tab_id, pane_id, kind, previous) = probe.parts();
        if free {
            self.finish_connect(tab_id, pane_id, kind, previous, ctx);
            return;
        }
        let port = match &kind {
            SessionKind::Serial(profile) => profile.port.clone(),
            _ => String::new(),
        };
        self.note_error(
            tab_id,
            pane_id,
            &format!("串口 {port} 已被其它程序占用，可在弹出的窗口里查看占用者"),
        );
        self.port_owner = Some(PortOwnerWindow::new(port, true, ctx));
        self.fail_pane(tab_id, pane_id, kind);
    }
    fn add_connection(&mut self, connection: Arc<Connection>, ctx: &egui::Context) {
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
    fn snapshot(&mut self) {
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
    fn persist(&mut self) {
        // Screenshot runs are disposable UI probes, including when a dialog is
        // exercised; they must never write the user's real settings.
        if self.screenshot.is_some() {
            return;
        }
        self.snapshot();
        // A test must never write the real settings file. An app test that adds
        // or removes a connection calls this, and without the guard it replaced
        // the user's saved profiles with the test's own defaults — which is
        // exactly how connections were lost. The guard is what keeps that from
        // happening again, so it stays even though tests do not check the file.
        #[cfg(not(test))]
        {
            if let Err(e) = self.settings.save() {
                self.error = Some(format!("{e:#}"));
            }
        }
    }
    /// Rebuilds the saved tabs. Every pane, local included, is restored
    /// disconnected, so no shell starts and no host is contacted until the user
    /// asks for it.
    fn restore(&mut self) {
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
    fn execute(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::ActivateTab(index) => {
                if index >= self.tabs.len() {
                    return;
                }
                let was_inactive = self.active != index;
                self.active = index;
                if self.tabs[index].panes.is_empty() {
                    self.new_tab_choice = 0;
                    self.search_open = false;
                    ctx.memory_mut(|memory| {
                        memory.surrender_focus(sidebar::connection_search_id())
                    });
                }
                if was_inactive
                    && self.tabs[index].panes.iter().any(|pane| {
                        matches!(pane.session.kind, SessionKind::Local(_))
                            && !pane.session.pending()
                            && pane.session.link() != SessionStatus::Live
                    })
                {
                    let focused = self.tabs[index]
                        .panes
                        .iter()
                        .position(|pane| {
                            matches!(pane.session.kind, SessionKind::Local(_))
                                && !pane.session.pending()
                                && pane.session.link() != SessionStatus::Live
                        })
                        .unwrap();
                    self.tabs[index].focused = focused;
                    self.execute(Action::Restart, ctx);
                }
            }
            Action::QuickConnect(target) => {
                zeroize::Zeroize::zeroize(&mut self.connection_filter);
                self.connection_candidate = None;
                self.execute(Action::New(SessionKind::Ssh(target.profile)), ctx);
                if let Some(login) = &mut self.login {
                    login.prepare_quick(target.password, target.prompt);
                }
            }
            Action::SaveConnection(kind) => {
                let key = recent_connection_key(&kind);
                let saved = self
                    .settings
                    .profiles
                    .iter()
                    .cloned()
                    .map(SessionKind::Ssh)
                    .chain(
                        self.settings
                            .serial_profiles
                            .iter()
                            .cloned()
                            .map(SessionKind::Serial),
                    )
                    .any(|profile| recent_connection_key(&profile) == key);
                if saved {
                    self.notify("连接已在列表中");
                } else {
                    let validation = match &kind {
                        SessionKind::Ssh(p) | SessionKind::Sftp(p) => p.validate(),
                        SessionKind::Serial(p) => p.validate(),
                        SessionKind::Local(_) => return,
                    };
                    if let Err(error) = validation {
                        self.error = Some(error.to_string());
                        return;
                    }
                    match kind {
                        SessionKind::Ssh(p) | SessionKind::Sftp(p) => {
                            self.settings.profiles.push(p)
                        }
                        SessionKind::Serial(p) => self.settings.serial_profiles.push(p),
                        SessionKind::Local(_) => {}
                    }
                    self.persist();
                    self.notify("已保存到连接列表");
                }
            }
            Action::Exit => self.request_exit(ctx),
            Action::MoveConnection(saved, group) => {
                let valid = match saved {
                    sidebar::SavedConnection::Ssh(index) => index < self.settings.profiles.len(),
                    sidebar::SavedConnection::Serial(index) => {
                        index < self.settings.serial_profiles.len()
                    }
                };
                if !valid {
                    return;
                }
                let group = group.unwrap_or_else(|| sidebar::next_group_name(&self.settings));
                if !group.is_empty() && !self.settings.groups.contains(&group) {
                    self.settings.groups.push(group.clone());
                }
                match saved {
                    sidebar::SavedConnection::Ssh(index) => {
                        self.settings.profiles[index].group = group
                    }
                    sidebar::SavedConnection::Serial(index) => {
                        self.settings.serial_profiles[index].group = group
                    }
                }
                self.persist();
            }
            Action::ReconnectTab(index) => {
                if let Some(tab) = self.tabs.get(index)
                    && let Some(focused) = tab
                        .panes
                        .iter()
                        .enumerate()
                        .cycle()
                        .skip(tab.focused)
                        .take(tab.panes.len())
                        .find(|(_, pane)| {
                            !pane.session.pending() && pane.session.link() != SessionStatus::Live
                        })
                        .map(|(index, _)| index)
                    && self.login_target != Some((tab.id, tab.panes[focused].id))
                {
                    self.active = index;
                    self.tabs[index].focused = focused;
                    self.execute(Action::Restart, ctx);
                }
            }
            Action::NewWindow => match std::env::current_exe() {
                Ok(exe) => {
                    if let Err(error) = std::process::Command::new(exe).spawn() {
                        self.error = Some(format!("无法新建窗口：{error}"));
                    }
                }
                Err(error) => self.error = Some(format!("无法定位程序：{error}")),
            },
            Action::DuplicateSession(i) => {
                if let Some(pane) = self.tabs.get(i).and_then(Tab::focused_pane) {
                    let kind = pane.session.kind.clone();
                    self.new_session(kind, ctx, false);
                }
            }
            Action::CopyTabInfo(i) => {
                if let Some(tab) = self.tabs.get(i) {
                    ctx.copy_text(tab_info(tab));
                    self.notify("已复制选项卡信息");
                }
            }
            Action::CopyConnectionInfo(kind) => {
                ctx.copy_text(connection_info(&kind));
                self.notify("已复制连接信息");
            }
            Action::CopyConnectionList => {
                let info = connection_list_info(&self.settings);
                if !info.is_empty() {
                    ctx.copy_text(info);
                    self.notify("已复制连接列表");
                }
            }
            Action::NewTab => {
                self.next_id += 1;
                self.tabs.push(Tab {
                    id: self.next_id,
                    panes: Vec::new(),
                    focused: 0,
                    layout: PaneLayout::Leaf(0),
                    seen_output: 0,
                });
                self.active = self.tabs.len() - 1;
                self.new_tab_choice = 0;
                self.search_open = false;
                ctx.memory_mut(|memory| memory.surrender_focus(sidebar::connection_search_id()));
            }
            Action::New(kind) => self.new_session(kind, ctx, true),
            Action::Split(axis) => {
                if self
                    .tabs
                    .get(self.active)
                    .is_some_and(|t| !t.panes.is_empty() && t.panes.len() < 32)
                {
                    let connection = self.tabs[self.active].panes[self.tabs[self.active].focused]
                        .session
                        .remote
                        .clone();
                    let pane = if let Some(c) = connection {
                        self.next_id += 1;
                        Some(Pane::new(
                            self.next_id,
                            Session::from_remote(
                                c,
                                self.settings.scrollback,
                                remote_ui::wake(ctx),
                                None,
                            ),
                        ))
                    } else {
                        self.spawn(SessionKind::Local(self.settings.default_shell.clone()), ctx)
                    };
                    if let Some(p) = pane {
                        let pane_id = p.id;
                        let tab_id = self.tabs[self.active].id;
                        let t = &mut self.tabs[self.active];
                        t.layout.split(t.focused, t.panes.len(), axis);
                        t.focused = t.panes.len();
                        t.panes.push(p);
                        self.split_chooser = Some((tab_id, pane_id));
                    }
                }
            }
            Action::CloseTab(i) => {
                if i < self.tabs.len() {
                    let label = self.tabs[i].label();
                    self.tabs.remove(i);
                    if self.active > i {
                        self.active -= 1;
                    }
                    self.active = self.active.min(self.tabs.len().saturating_sub(1));
                    self.notify(format!("已关闭标签 {label}"));
                }
            }
            Action::CloseOtherTabs(keep) => {
                if keep < self.tabs.len() {
                    let closed = self.tabs.len() - 1;
                    let kept = self.tabs.remove(keep);
                    self.tabs.clear();
                    self.tabs.push(kept);
                    self.active = 0;
                    self.notify(format!("已关闭 {closed} 个其它标签"));
                }
            }
            Action::CloseDisconnectedTabs => {
                let before = self.tabs.len();
                let active_id = self.tabs.get(self.active).map(|tab| tab.id);
                self.tabs
                    .retain(|tab| tab_link(tab) != Some(SessionStatus::Detached));
                self.active = self
                    .tabs
                    .iter()
                    .position(|tab| Some(tab.id) == active_id)
                    .unwrap_or_else(|| self.active.min(self.tabs.len().saturating_sub(1)));
                self.notify(format!("已关闭 {} 个断开的标签", before - self.tabs.len()));
            }
            Action::CheckUpdates => self.check_updates(ctx),
            Action::ClosePane => {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    if t.panes.len() > 1 {
                        t.layout = t.layout.clone().remove(t.focused).unwrap();
                        t.panes.remove(t.focused);
                        t.focused = t.focused.min(t.panes.len() - 1);
                    } else {
                        self.execute(Action::CloseTab(self.active), ctx);
                    }
                }
            }
            Action::Restart => {
                if let Some(t) = self.tabs.get(self.active).filter(|t| !t.panes.is_empty()) {
                    let tab_id = t.id;
                    let kind = t.panes[t.focused].session.kind.clone();
                    let pane_id = t.panes[t.focused].id;
                    // The screen outlives the session so the replacement can
                    // carry the scrollback over; the Arc keeps it alive while
                    // the old session is dropped.
                    let previous = Some(t.panes[t.focused].session.terminal.clone());
                    if let SessionKind::Ssh(p) | SessionKind::Sftp(p) = kind {
                        self.login_target = Some((tab_id, pane_id));
                        self.announce(
                            tab_id,
                            pane_id,
                            Some(&format!("{}:{}", p.destination(), p.port)),
                        );
                        let console = self.terminal_of(tab_id, pane_id);
                        self.login = Some(Login::new(p, console));
                    } else {
                        // Drop the old session before starting the replacement:
                        // a serial device is exclusive, and a shell is killed
                        // so its leftover output cannot land in the screen that
                        // is about to be reused.
                        let index = self.tabs[self.active].focused;
                        self.tabs[self.active].panes[index] = Pane::new(
                            pane_id,
                            Session::disconnected_reusing(
                                kind.clone(),
                                self.settings.scrollback,
                                previous,
                            ),
                        );
                        self.connect_pane(tab_id, pane_id, kind, ctx);
                    }
                }
            }
            Action::Disconnect => {
                if let Some(pane) = self.tabs.get(self.active).and_then(Tab::focused_pane) {
                    let pending = pane.session.pending();
                    let kind = pane.session.kind.clone();
                    let pane_id = pane.id;
                    let terminal = pane.session.terminal.clone();
                    // A pane that has not connected yet is already "disconnected";
                    // a live one is dropped while its screen is kept, so the
                    // output stays readable and Alt+R can bring it back.
                    if !pending {
                        let index = self.tabs[self.active].focused;
                        // Red, like the other end-of-session notices: leaving a
                        // session is worth noticing, and the reconnect hint is
                        // the actionable part.
                        self.tabs[self.active].panes[index]
                            .session
                            .note_error(&format!("已断开（{} 重连）", alt_accel("R")));
                        self.tabs[self.active].panes[index] = Pane::new(
                            pane_id,
                            Session::disconnected_reusing(
                                kind,
                                self.settings.scrollback,
                                Some(terminal),
                            ),
                        );
                    }
                }
            }
            Action::Remote => {
                self.remote = RemoteProfile::new_agent_connection();
                self.serial = SerialProfile::default();
                self.serial_ports = serial::available_ports();
                self.profile_kind = ProfileKind::Ssh;
                self.editing_profile = None;
                self.editing_serial = None;
                self.remote_open = true;
            }
            Action::Edit(i) => {
                self.remote = self.settings.profiles[i].clone();
                self.profile_kind = ProfileKind::Ssh;
                self.editing_profile = Some(i);
                self.editing_serial = None;
                self.remote_open = true;
            }
            Action::EditSerial(i) => {
                self.serial = self.settings.serial_profiles[i].clone();
                self.serial_ports = serial::available_ports();
                self.profile_kind = ProfileKind::Serial;
                self.editing_serial = Some(i);
                self.editing_profile = None;
                self.remote_open = true;
            }
            Action::Remove(i) => {
                self.settings.profiles.remove(i);
                self.persist();
            }
            Action::RemoveSerial(i) => {
                self.settings.serial_profiles.remove(i);
                self.persist();
            }
            Action::Duplicate(i) => {
                if let Some(profile) = self.settings.profiles.get(i).cloned() {
                    let taken: Vec<String> = self
                        .settings
                        .profiles
                        .iter()
                        .map(|profile| profile.name.clone())
                        .collect();
                    let base = if profile.name.trim().is_empty() {
                        profile.label()
                    } else {
                        profile.name.clone()
                    };
                    let mut copy = profile;
                    copy.sync_id = uuid::Uuid::new_v4().to_string();
                    copy.name = unique_copy_name(&base, &taken);
                    self.settings.profiles.push(copy);
                    self.persist();
                }
            }
            Action::DuplicateSerial(i) => {
                if let Some(profile) = self.settings.serial_profiles.get(i).cloned() {
                    let taken: Vec<String> = self
                        .settings
                        .serial_profiles
                        .iter()
                        .map(|profile| profile.name.clone())
                        .collect();
                    let base = if profile.name.trim().is_empty() {
                        profile.label()
                    } else {
                        profile.name.clone()
                    };
                    let mut copy = profile;
                    copy.sync_id = uuid::Uuid::new_v4().to_string();
                    copy.name = unique_copy_name(&base, &taken);
                    self.settings.serial_profiles.push(copy);
                    self.persist();
                }
            }
            Action::AdoptSshConfig(profile) => match profile.validate() {
                Ok(()) => {
                    let label = profile.label();
                    self.settings.profiles.push(profile);
                    self.persist();
                    self.notify(format!("已保存连接 {label}"));
                }
                Err(e) => self.error = Some(e.to_string()),
            },
            Action::SerialPicker => self.serial_picker = Some(SerialPicker::new()),
            Action::FindPortOwner(port) => {
                self.port_owner = Some(PortOwnerWindow::new(port, false, ctx));
            }
            Action::Toolbox => match self.focused_ssh() {
                Some((profile, _)) => self.toolbox = Some(crate::toolbox::Toolbox::new(&profile)),
                None => self.error = Some("服务器工具箱仅用于已连接的 SSH 会话".into()),
            },
            Action::Files => {
                self.ensure_files(ctx);
            }
        }
        self.search_hits.clear();
    }
    fn shortcuts(&mut self, ctx: &egui::Context) -> Option<Action> {
        if self.settings_open
            || self.ssh_keys.is_open()
            || self.remote_open
            || self.groups_open
            || self.help_open
            || self.update_open
            || self.login.is_some()
            || self.files_open
        {
            return None;
        }
        let mut action = None;
        ctx.input_mut(|i| {
            // A handled shortcut also produces a text event — egui-winit only
            // filters those out for Ctrl, not for Alt, so Alt+R arrives as a key
            // *and* as `Text("r")`. Left alone, that text would be typed into the
            // terminal (and, on an ended session, reported as a write error).
            let mut handled = false;
            i.events.retain(|e| {
                let keep = (|| {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } = e
                    {
                        if modifiers.command && modifiers.shift {
                            match key {
                                Key::T => action = Some(Action::NewTab),
                                Key::W => action = Some(Action::ClosePane),
                                Key::D => action = Some(Action::Split(Axis::Horizontal)),
                                Key::E => action = Some(Action::Split(Axis::Vertical)),
                                Key::F => {
                                    self.search_open =
                                        self.active_link().is_some() && !self.search_open;
                                    self.search_focus = self.search_open;
                                }
                                Key::B => self.settings.sidebar = !self.settings.sidebar,
                                _ => return true,
                            }
                            return false;
                        }
                        // Cmd+Tab is the system app switcher on macOS, so the
                        // tab shortcut stays on Ctrl there and accepts either.
                        if (modifiers.ctrl || modifiers.command) && *key == Key::Tab {
                            if !self.tabs.is_empty() {
                                action =
                                    Some(Action::ActivateTab((self.active + 1) % self.tabs.len()));
                            }
                            return false;
                        }
                        if modifiers.command && *key == Key::Comma {
                            self.settings_open = true;
                            return false;
                        }
                        if modifiers.alt && *key == Key::ArrowRight {
                            if let Some(t) = self.tabs.get_mut(self.active)
                                && !t.panes.is_empty()
                            {
                                t.focused = (t.focused + 1) % t.panes.len();
                            }
                            return false;
                        }
                        // Disconnect only applies while something is connected;
                        // a live remote connection cannot be "reconnected",
                        // only a local shell can be restarted from here.
                        if modifiers.alt && *key == Key::C {
                            if self.active_link() == Some(SessionStatus::Live) {
                                action = Some(Action::Disconnect);
                            }
                            return false;
                        }
                        if modifiers.alt && *key == Key::R {
                            let live = self.active_link() == Some(SessionStatus::Live);
                            if !(live && self.active_is_remote()) {
                                action = Some(Action::Restart);
                            }
                            return false;
                        }
                        if modifiers.command
                            && matches!(key, Key::Plus | Key::Equals | Key::Minus | Key::Num0)
                        {
                            self.settings.font_size = match key {
                                Key::Minus => self.settings.font_size - 1.0,
                                Key::Num0 => 15.0,
                                _ => self.settings.font_size + 1.0,
                            }
                            .clamp(10.0, 28.0);
                            return false;
                        }
                        if *key == Key::Escape && self.search_open {
                            self.search_open = false;
                            return false;
                        }
                    }
                    true
                })();
                if !keep {
                    handled = true;
                }
                keep
            });
            if handled {
                i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
            }
        });
        action
    }

    /// The one way out: close now, or ask first while sessions are still live
    /// and the setting wants it. Every exit path 鈥?the titlebar button, the
    /// platform's close request, the dialog's own button 鈥?comes through here.
    pub(super) fn request_exit(&mut self, ctx: &egui::Context) {
        if self.exit_confirmed || !self.settings.confirm_on_exit || !self.has_live_sessions() {
            self.finish_exit(ctx);
        } else {
            self.confirm_exit = true;
        }
    }

    fn finish_exit(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.restart_for_update)
            && let Err(error) = self.launch_prepared_update()
        {
            self.notify(error);
            return;
        }
        self.exit_confirmed = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    fn find(&mut self, next: bool) {
        if let Some(pane) = self.tabs.get(self.active).and_then(Tab::focused_pane) {
            if !next {
                self.search_hits = pane.session.terminal.locked().find_all(&self.search);
                self.search_index = 0;
            } else if !self.search_hits.is_empty() {
                self.search_index = (self.search_index + 1) % self.search_hits.len();
            }
            if let Some((offset, _)) = self.search_hits.get(self.search_index) {
                pane.session
                    .terminal
                    .locked()
                    .parser
                    .screen_mut()
                    .set_scrollback(*offset);
            }
        }
    }
    pub(crate) fn render(&mut self, ctx: &egui::Context) {
        self.tick_cloud_sync(ctx);
        let p = self.palette;
        // While a candidate list is open the Enter belongs to the IME, not to
        // the widget underneath. Letting it through made a text field surrender
        // focus mid-composition, which threw away the characters being composed;
        // the commit itself arrives as its own event and is untouched.
        if editing::ime_composing(ctx) {
            ctx.input_mut(|input| editing::swallow_ime_keys(&mut input.events));
        }
        self.handle_dropped_files(ctx);
        // A platform close (Alt+F4, taskbar, the macOS traffic light) is held
        // back once while sessions are still connected: the platform is told to
        // abort it, and the dialog decides the rest. Without the confirmation
        // the request is answered with a close of our own, because the native
        // integration leaves the decision to the app.
        if self.screenshot.is_none()
            && !self.exit_confirmed
            && ctx.input(|i| i.viewport().close_requested())
        {
            if self.settings.confirm_on_exit && self.has_live_sessions() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.confirm_exit = true;
            } else {
                self.request_exit(ctx);
            }
        }
        self.exit_confirm(ctx);
        // macOS keeps its native resize border; the other platforms are
        // frameless and have to detect the edges themselves.
        if !cfg!(target_os = "macos") {
            self.resize_grips(ctx);
        }
        self.tick_status(ctx);
        self.tick_serial_background_timeout(ctx);
        let mut action = self.shortcuts(ctx);
        self.topbar(ctx, &mut action);
        self.mark_active_seen();
        self.update_window_title(ctx);
        self.drop_overlay(ctx, p);
        self.status_bar(ctx, &mut action, p);
        if self.settings.sidebar {
            if self.settings.auto_hide_sidebar && !self.sidebar_pinned {
                self.sidebar_overlay(ctx, &mut action);
            } else {
                self.sidebar(ctx, &mut action);
            }
        }
        self.split_chooser(ctx, p);
        self.poll_zmodem_offer(ctx);
        self.poll_serial_probe(ctx);
        if let Some(text) = self.panes(ctx, &mut action, p) {
            self.notify(text);
        }
        self.dialogs(ctx, &mut action);
        if let Some(at) = self.settings_dirty_at {
            if at.elapsed() >= std::time::Duration::from_millis(400) {
                self.settings_dirty_at = None;
                self.persist();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(400));
            }
        }
        if let Some(files) = &mut self.files {
            files.show_question(ctx, p);
            if files.busy() || files.loading() {
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        sidebar::drag_preview(ctx, p);
        if let Some(action) = action {
            self.execute(action, ctx);
        }
        self.error_notification(ctx, p);
        if self.screenshot.is_some()
            && std::env::var("GTERMINAL_SCREENSHOT_VIEW").as_deref() == Ok("icons")
        {
            icon_gallery(ctx, p);
        }
        if let Some(path) = self.screenshot.clone() {
            for e in ctx.input(|i| i.events.clone()) {
                if let egui::Event::Screenshot { image, .. } = e {
                    if let Err(e) = image::save_buffer(
                        &path,
                        image.as_raw(),
                        image.width() as u32,
                        image.height() as u32,
                        image::ColorType::Rgba8,
                    ) {
                        eprintln!("Screenshot: {e}");
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            let elapsed = self.started.elapsed();
            if !self.screenshot_requested && elapsed >= self.screenshot_delay {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                self.screenshot_requested = true;
            }
            let timeout = self.screenshot_delay + std::time::Duration::from_secs(16);
            if elapsed > timeout {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            let next = if self.screenshot_requested {
                timeout
            } else {
                self.screenshot_delay
            };
            ctx.request_repaint_after(next.saturating_sub(elapsed));
        }
        // Last, so every Enter check above saw the composition state as it was
        // when the frame started rather than after this frame's commit.
        editing::track_ime(ctx);
    }

    /// A serial pane remains visible in a split active tab. Only a hidden tab
    /// or an unfocused window counts as background time.
    fn tick_serial_background_timeout(&mut self, ctx: &egui::Context) {
        let enabled = self.settings.serial_background_timeout_enabled;
        let timeout = std::time::Duration::from_secs(
            u64::from(
                self.settings
                    .serial_background_timeout_minutes
                    .clamp(1, 1440),
            ) * 60,
        );
        let window_focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let now = std::time::Instant::now();
        let mut expired = Vec::new();
        let mut waiting = false;
        for (tab_index, tab) in self.tabs.iter_mut().enumerate() {
            for (pane_index, pane) in tab.panes.iter_mut().enumerate() {
                if !enabled
                    || (window_focused && tab_index == self.active)
                    || !matches!(pane.session.kind, SessionKind::Serial(_))
                    || pane.session.link() != SessionStatus::Live
                    || pane.session.pending()
                {
                    pane.background_since = None;
                    continue;
                }
                let since = pane.background_since.get_or_insert(now);
                if now.duration_since(*since) >= timeout {
                    expired.push((tab_index, pane_index));
                } else {
                    waiting = true;
                }
            }
        }
        if waiting {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        for (tab_index, pane_index) in expired {
            let pane = &mut self.tabs[tab_index].panes[pane_index];
            let kind = pane.session.kind.clone();
            let terminal = pane.session.terminal.clone();
            let pane_id = pane.id;
            *pane = Pane::new(
                pane_id,
                Session::disconnected_reusing(kind, self.settings.scrollback, Some(terminal)),
            );
            pane.session
                .note_error("串口后台超时，已自动断开（Alt+R 重连）");
            self.notify("串口后台超时，已自动断开");
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.render(ctx);
    }
    fn on_exit(&mut self) {
        if self.screenshot.is_none() {
            self.persist();
        }
    }
}
/// What a connection points at, for its console notice. A local shell starts a
/// program rather than connecting to anything, so it has no target.
fn connect_target(kind: &SessionKind) -> Option<String> {
    match kind {
        SessionKind::Serial(profile) => {
            Some(format!("{} @ {} bps", profile.port.trim(), profile.baud))
        }
        SessionKind::Ssh(profile) | SessionKind::Sftp(profile) => {
            Some(format!("{}:{}", profile.destination(), profile.port))
        }
        SessionKind::Local(_) => None,
    }
}

/// A tab shows the state of its least healthy pane.
fn tab_link(tab: &Tab) -> Option<SessionStatus> {
    tab.focused_pane()?;
    let mut worst = SessionStatus::Live;
    for pane in &tab.panes {
        match pane.session.link() {
            SessionStatus::Lost => return Some(SessionStatus::Lost),
            SessionStatus::Detached => worst = SessionStatus::Detached,
            SessionStatus::Live => {}
        }
    }
    Some(worst)
}

/// A name for a duplicated connection: `<base> 副本`, numbered when that name
/// is already in use.
fn unique_copy_name(base: &str, taken: &[String]) -> String {
    let candidate = format!("{base} 副本");
    if !taken.iter().any(|name| name == &candidate) {
        return candidate;
    }
    for index in 2.. {
        let candidate = format!("{base} 副本 {index}");
        if !taken.iter().any(|name| name == &candidate) {
            return candidate;
        }
    }
    unreachable!()
}

#[cfg(test)]
mod helper_tests;
#[cfg(test)]
mod sidebar_drag_tests;
#[cfg(all(test, windows))]
mod tests;

/// Every glyph at the sizes the UI uses, for `--screenshot` review of the icon
/// set (`GTERMINAL_SCREENSHOT_VIEW=icons`).
fn icon_gallery(ctx: &egui::Context, p: Palette) {
    egui::Area::new(egui::Id::new("icon-gallery"))
        .fixed_pos(egui::pos2(380.0, 80.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            crate::dialog::frame(p).show(ui, |ui| {
                for scale in [16.0_f32, 24.0, 40.0] {
                    ui.horizontal_wrapped(|ui| {
                        ui.set_max_width(1100.0);
                        for icon in icons::Icon::ALL {
                            let (rect, response) = ui.allocate_exact_size(
                                egui::Vec2::splat(scale + 8.0),
                                Sense::hover(),
                            );
                            icons::draw(
                                ui.painter(),
                                rect.shrink(4.0),
                                icon,
                                p.text,
                                1.4 * scale / 16.0,
                            );
                            response.on_hover_text(format!("{icon:?}"));
                        }
                    });
                    ui.add_space(8.0);
                }
            });
        });
}
