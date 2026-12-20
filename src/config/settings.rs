//! The settings file: its defaults, on-disk location and tolerant parsing.

use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Device-local switch. Credentials are kept in the OS credential store.
    pub onedrive_enabled: bool,
    pub onedrive_auto_sync: bool,
    /// Device-local socket provider override; never included in OneDrive catalogs.
    pub ssh_agent_provider_1p: bool,
    pub font_size: f32,
    pub scrollback: usize,
    pub light_theme: bool,
    pub sidebar: bool,
    pub default_shell: String,
    /// Which web search engine the terminal's selection lookup opens.
    pub search_engine: String,
    pub profiles: Vec<RemoteProfile>,
    pub serial_profiles: Vec<SerialProfile>,
    pub groups: Vec<String>,
    /// Most recently opened saved or imported connections, newest first.
    pub recent_connections: Vec<String>,
    /// Tab tag colours by group name, `#rrggbb`. A connection's own colour wins
    /// over its group's; an empty entry means no colour.
    pub group_colors: std::collections::BTreeMap<String, String>,
    pub copy_on_select: bool,
    /// Disconnect serial sessions after this many minutes in a hidden tab or unfocused window.
    pub serial_background_timeout_enabled: bool,
    pub serial_background_timeout_minutes: u32,
    pub hide_dotfiles: bool,
    /// Restore the tabs that were open when the program last closed, as
    /// disconnected panes: no shell is started and no host is contacted.
    pub restore_tabs: bool,
    pub auto_check_updates: bool,
    /// Ask before closing the window while a session is still connected.
    pub confirm_on_exit: bool,
    /// Keep the navigation bar out of the layout and reveal it on hover.
    pub auto_hide_sidebar: bool,
    pub workspace: Vec<crate::layout::SavedTab>,
    /// Hosts read from `~/.ssh/config` at startup. Never persisted: the file is
    /// re-read on every launch, so an edit there is never shadowed by a stale
    /// copy in `settings.json`.
    #[serde(skip)]
    pub ssh_config_profiles: Vec<RemoteProfile>,
    /// This window's view of the file as of its last load or save. Another
    /// window may have saved since; [`merge`] uses this to tell what *this*
    /// window changed, so only those changes are laid over the file.
    #[serde(skip)]
    #[doc(hidden)]
    pub baseline: Option<serde_json::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            onedrive_enabled: false,
            onedrive_auto_sync: true,
            ssh_agent_provider_1p: false,
            font_size: 15.0,
            scrollback: 10_000,
            light_theme: false,
            sidebar: true,
            default_shell: if cfg!(windows) { "powershell" } else { "shell" }.into(),
            search_engine: DEFAULT_SEARCH_ENGINE.into(),
            profiles: Vec::new(),
            serial_profiles: Vec::new(),
            groups: Vec::new(),
            recent_connections: Vec::new(),
            group_colors: std::collections::BTreeMap::new(),
            copy_on_select: false,
            serial_background_timeout_enabled: false,
            serial_background_timeout_minutes: 5,
            hide_dotfiles: true,
            restore_tabs: true,
            auto_check_updates: true,
            confirm_on_exit: true,
            auto_hide_sidebar: false,
            workspace: Vec::new(),
            ssh_config_profiles: Vec::new(),
            baseline: None,
        }
    }
}

impl Settings {
    pub fn path() -> PathBuf {
        directories::ProjectDirs::from("dev", "gterminal", "G-Terminal")
            .map(|d| d.config_dir().join("settings.json"))
            .unwrap_or_else(|| PathBuf::from("settings.json"))
    }

    /// Reads a settings file field by field. One value that no longer
    /// deserialises — a saved workspace naming a session kind this build does
    /// not know, for instance — is dropped on its own instead of taking every
    /// saved connection down with it. Losing the connections to a stale tab
    /// layout was bad enough to be worth the verbosity.
    pub(super) fn parse(bytes: &[u8]) -> Result<Self> {
        let value: serde_json::Value =
            serde_json::from_slice(bytes).context("设置不是有效的 JSON")?;
        let mut settings = Self::default();
        // Every persisted field except `workspace`, which is read tab by tab below.
        macro_rules! read_fields {
            ($($field:ident),* $(,)?) => {$(
                if let Some(v) = read_field(&value, stringify!($field)) {
                    settings.$field = v;
                }
            )*};
        }
        read_fields!(
            onedrive_enabled,
            onedrive_auto_sync,
            ssh_agent_provider_1p,
            font_size,
            scrollback,
            light_theme,
            sidebar,
            default_shell,
            search_engine,
            profiles,
            serial_profiles,
            groups,
            recent_connections,
            group_colors,
            copy_on_select,
            serial_background_timeout_enabled,
            serial_background_timeout_minutes,
            hide_dotfiles,
            restore_tabs,
            auto_check_updates,
            confirm_on_exit,
            auto_hide_sidebar,
        );
        settings.serial_background_timeout_minutes =
            settings.serial_background_timeout_minutes.clamp(1, 1440);
        if let Some(entries) = value.get("workspace").and_then(|v| v.as_array()) {
            // A tab that cannot be rebuilt is skipped; the others still are.
            settings.workspace = entries
                .iter()
                .filter_map(|entry| serde_json::from_value(entry.clone()).ok())
                .collect();
        }
        Ok(settings)
    }

    pub fn load() -> Result<Self> {
        let path = Self::path();
        let mut settings = if !path.exists() {
            Self::default()
        } else {
            let raw = std::fs::read(&path)?;
            match Self::parse(&raw) {
                Ok(mut settings) => {
                    settings.font_size = settings.font_size.clamp(10.0, 28.0);
                    settings.scrollback = settings.scrollback.clamp(100, 50_000);
                    settings
                }
                Err(e) => {
                    // A file that cannot be read at all must not be replaced by
                    // the defaults this failure returns, so it is put aside for
                    // recovery instead of being overwritten on the next save.
                    let backup = path.with_extension("json.broken");
                    let _ = std::fs::rename(&path, &backup);
                    return Err(e).with_context(|| format!("无法读取设置 {}", path.display()));
                }
            }
        };
        // The SSH config is authoritative and never stored, so it is (re)read
        // here rather than parsed out of the settings file.
        settings.ssh_config_profiles = load_ssh_config();
        settings.baseline = serde_json::to_value(&settings).ok();
        Ok(settings)
    }

    /// A missing or malformed collection must never be interpreted as a cloud deletion.
    pub fn refreshed_for_sync(&self) -> Result<Self> {
        let disk: serde_json::Value = serde_json::from_slice(&std::fs::read(Self::path())?)?;
        let mut updated = self.merge_disk(&disk)?;
        if !updated.onedrive_enabled {
            bail!("同步已在其他窗口断开");
        }
        crate::sync::ensure_ids(&mut updated);
        Ok(updated)
    }

    pub(super) fn merge_disk(&self, disk: &serde_json::Value) -> Result<Self> {
        let base = self.baseline.as_ref().context("未加载本机配置，停止同步")?;
        for key in ["profiles", "serial_profiles", "groups", "group_colors"] {
            if !disk.is_object()
                || (disk.get(key).is_none()
                    && base.get(key).is_some_and(|v| {
                        v.as_array().is_some_and(|a| !a.is_empty())
                            || v.as_object().is_some_and(|m| !m.is_empty())
                    }))
            {
                bail!("本机连接列表不完整，停止同步");
            }
        }
        // Validate the collections strictly, while keeping workspace recovery tolerant.
        fn validate<T: serde::de::DeserializeOwned>(
            disk: &serde_json::Value,
            key: &str,
        ) -> Result<()> {
            if let Some(raw) = disk.get(key) {
                serde_json::from_value::<T>(raw.clone())
                    .with_context(|| format!("本机配置损坏：{key}"))?;
            }
            Ok(())
        }
        validate::<Vec<RemoteProfile>>(disk, "profiles")?;
        validate::<Vec<SerialProfile>>(disk, "serial_profiles")?;
        validate::<Vec<String>>(disk, "groups")?;
        validate::<std::collections::BTreeMap<String, String>>(disk, "group_colors")?;
        let merged = merge(base, &serde_json::to_value(self)?, disk);
        let mut updated = Self::parse(&serde_json::to_vec(&merged)?)?;
        updated
            .ssh_config_profiles
            .clone_from(&self.ssh_config_profiles);
        updated.baseline = Some(disk.clone());
        Ok(updated)
    }

    /// Writes this window's changes over whatever is on disk now.
    ///
    /// Every window is its own process with its own copy of the settings. A
    /// plain overwrite let one window's stale copy erase a connection another
    /// window had just saved, so the file is re-read and only what changed
    /// here since the last load or save is applied on top of it.
    pub fn save(&mut self) -> Result<()> {
        crate::sync::ensure_ids(self);
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Serialize the read/merge/replace sequence across application windows.
        // Atomic rename alone does not prevent two stale readers losing updates.
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_extension("json.lock"))?;
        fs2::FileExt::lock_exclusive(&lock)?;
        let mine = serde_json::to_value(&*self)?;
        let merged = match std::fs::read(&path) {
            Ok(raw) => {
                let disk = serde_json::from_slice(&raw).context("设置损坏，未覆盖原文件")?;
                let base = self
                    .baseline
                    .as_ref()
                    .context("设置未正常加载，未覆盖原文件")?;
                merge(base, &mine, &disk)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => mine,
            Err(error) => return Err(error.into()),
        };
        // Stage a complete file before replacing the previous configuration.
        // The pid keeps two windows saving at once from sharing a staging file.
        let temp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&temp, serde_json::to_vec_pretty(&merged)?)?;
        std::fs::rename(&temp, &path).context("无法保存设置")?;
        let mut updated = Self::parse(&serde_json::to_vec(&merged)?)?;
        updated.ssh_config_profiles = std::mem::take(&mut self.ssh_config_profiles);
        updated.baseline = Some(serde_json::to_value(&updated)?);
        *self = updated;
        Ok(())
    }
}

/// Three-way merge of one window's settings onto the file. A field this window
/// did not touch keeps the file's value; a list it did touch gets this
/// window's additions and removals applied to the file's list, so connections
/// saved by two windows both survive. Ordered or per-window fields
/// (`recent_connections`, `workspace`) and plain values take this window's
/// value when it changed them.
pub(super) fn merge(
    base: &serde_json::Value,
    mine: &serde_json::Value,
    disk: &serde_json::Value,
) -> serde_json::Value {
    use serde_json::Value;
    let (Value::Object(mine_map), Value::Object(disk_map)) = (mine, disk) else {
        return mine.clone();
    };
    let mut out = disk_map.clone();
    // A cleared SSH option is omitted by serde. Preserve unrelated disk-only keys.
    let omitted = ["agent", "agent_fingerprint", "synced_identity"];
    for key in omitted {
        if base.get(key).is_some() && !mine_map.contains_key(key) {
            out.remove(key);
        }
    }
    for (key, mine_value) in mine_map {
        let base_value = base.get(key);
        if base_value == Some(mine_value) {
            // Untouched here: whatever the file has wins, including a value
            // another window wrote.
            if !omitted.contains(&key.as_str()) {
                out.entry(key.clone()).or_insert_with(|| mine_value.clone());
            }
            continue;
        }
        let merged = match (key.as_str(), base_value, mine_value, disk_map.get(key)) {
            ("recent_connections" | "workspace", ..) => mine_value.clone(),
            (
                "profiles" | "serial_profiles",
                Some(Value::Array(base)),
                Value::Array(mine),
                Some(Value::Array(disk)),
            ) => merge_profiles(key, base, mine, disk),
            (_, Some(Value::Array(base)), Value::Array(mine), Some(Value::Array(disk))) => {
                let mut list: Vec<Value> = disk
                    .iter()
                    .filter(|item| mine.contains(item) || !base.contains(item))
                    .cloned()
                    .collect();
                for item in mine {
                    if !base.contains(item) && !list.contains(item) {
                        list.push(item.clone());
                    }
                }
                Value::Array(list)
            }
            (_, Some(Value::Object(base)), Value::Object(mine), Some(Value::Object(disk))) => {
                let mut map = disk.clone();
                for (k, v) in mine {
                    if base.get(k) != Some(v) {
                        map.insert(k.clone(), v.clone());
                    }
                }
                for k in base.keys() {
                    if !mine.contains_key(k) {
                        map.remove(k);
                    }
                }
                Value::Object(map)
            }
            _ => mine_value.clone(),
        };
        out.insert(key.clone(), merged);
    }
    Value::Object(out)
}

/// Merge connections by stable ID instead of treating an edit as deletion plus
/// insertion, which could leave two versions of the same connection on disk.
fn merge_profiles(
    key: &str,
    base: &[serde_json::Value],
    mine: &[serde_json::Value],
    disk: &[serde_json::Value],
) -> serde_json::Value {
    use serde_json::Value;
    let normalize = |values: &[Value]| -> Option<Vec<Value>> {
        let mut settings = Settings::default();
        if key == "profiles" {
            settings.profiles = serde_json::from_value(Value::Array(values.to_vec())).ok()?;
        } else {
            settings.serial_profiles =
                serde_json::from_value(Value::Array(values.to_vec())).ok()?;
        }
        crate::sync::ensure_ids(&mut settings);
        let value = if key == "profiles" {
            serde_json::to_value(settings.profiles).ok()?
        } else {
            serde_json::to_value(settings.serial_profiles).ok()?
        };
        value.as_array().cloned()
    };
    let (Some(base), Some(mine), Some(disk)) = (normalize(base), normalize(mine), normalize(disk))
    else {
        return Value::Array(mine.to_vec());
    };
    let id = |value: &Value| {
        value
            .get("sync_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let mut result = disk.clone();
    for old in &base {
        if !mine.iter().any(|value| id(value) == id(old)) {
            result.retain(|value| id(value) != id(old));
        }
    }
    for value in &mine {
        let old = base.iter().find(|old| id(old) == id(value));
        if old == Some(value) {
            continue;
        }
        if let Some(index) = result.iter().position(|entry| id(entry) == id(value)) {
            // Existing object merge preserves fields changed only by the other
            // window (including this machine's identity path or serial port).
            result[index] = match old {
                Some(old) => merge(old, value, &result[index]),
                None => value.clone(),
            };
        } else {
            result.push(value.clone());
        }
    }
    Value::Array(result)
}

/// One settings field, on its own. A failure is logged and the caller keeps
/// its default rather than the whole file being rejected.
pub(super) fn read_field<T: serde::de::DeserializeOwned>(
    value: &serde_json::Value,
    key: &str,
) -> Option<T> {
    let raw = value.get(key)?;
    match serde_json::from_value(raw.clone()) {
        Ok(parsed) => Some(parsed),
        Err(_) => {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "[设置] 忽略无法解析的字段 {key}");
            None
        }
    }
}
