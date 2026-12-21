use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, RwLock};
use tauri::{AppHandle, Manager, State};

use crate::storage::Storage;

#[cfg(windows)]
mod windows;

pub const SETTING_KEY: &str = "voiceInputAppBlacklist";
const MAX_ENTRIES: usize = 500;
const MAX_IDENTITY_CHARS: usize = 4096;
const MAX_LABEL_CHARS: usize = 256;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AppIdentityKind {
    Executable,
    Packaged,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlacklistEntry {
    pub identity_kind: AppIdentityKind,
    pub identity: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable_name: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppListEntry {
    pub identity_kind: AppIdentityKind,
    pub identity: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executable_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_data_url: Option<String>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct RuntimeIdentity {
    pub(crate) kind: AppIdentityKind,
    pub(crate) value: String,
}

pub(crate) use crate::foreground_window::ForegroundWindowSnapshot as ForegroundSnapshot;

#[derive(Default)]
struct BlacklistSnapshot {
    entries: Vec<BlacklistEntry>,
    identities: HashSet<RuntimeIdentity>,
}

pub struct AppBlacklistState {
    update_lock: Mutex<()>,
    snapshot: RwLock<BlacklistSnapshot>,
}

impl AppBlacklistState {
    pub fn from_storage(storage: &Storage) -> Self {
        let entries = load_entries(storage);
        Self {
            update_lock: Mutex::new(()),
            snapshot: RwLock::new(snapshot_from_entries(entries)),
        }
    }

    fn lock_updates(&self) -> MutexGuard<'_, ()> {
        self.update_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, BlacklistSnapshot> {
        self.snapshot
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, BlacklistSnapshot> {
        self.snapshot
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn entries(&self) -> Vec<BlacklistEntry> {
        self.read().entries.clone()
    }

    fn replace(&self, entries: Vec<BlacklistEntry>) {
        *self.write() = snapshot_from_entries(entries);
    }

    fn blocks(&self, identity: &RuntimeIdentity) -> bool {
        self.read().identities.contains(identity)
    }

    fn is_empty(&self) -> bool {
        self.read().identities.is_empty()
    }
}

impl Default for AppBlacklistState {
    fn default() -> Self {
        Self {
            update_lock: Mutex::new(()),
            snapshot: RwLock::new(BlacklistSnapshot::default()),
        }
    }
}

fn snapshot_from_entries(entries: Vec<BlacklistEntry>) -> BlacklistSnapshot {
    let identities = entries
        .iter()
        .map(|entry| RuntimeIdentity {
            kind: entry.identity_kind,
            value: entry.identity.clone(),
        })
        .collect();
    BlacklistSnapshot {
        entries,
        identities,
    }
}

fn load_entries(storage: &Storage) -> Vec<BlacklistEntry> {
    parse_entries(storage.get(SETTING_KEY, None))
}

fn parse_entries(raw: serde_json::Value) -> Vec<BlacklistEntry> {
    let Some(items) = raw.as_array() else {
        return Vec::new();
    };
    let parsed = items
        .iter()
        .filter_map(|item| serde_json::from_value::<BlacklistEntry>(item.clone()).ok())
        .collect();
    normalize_entries(parsed)
}

fn clipped(value: &str, max_chars: usize) -> String {
    value.trim().chars().take(max_chars).collect()
}

pub(crate) fn normalize_identity(kind: AppIdentityKind, value: &str) -> String {
    let trimmed = clipped(value, MAX_IDENTITY_CHARS);
    match kind {
        AppIdentityKind::Executable => {
            let mut path = trimmed.replace('/', "\\");
            if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
                path = format!(r"\\{rest}");
            } else if let Some(rest) = path.strip_prefix(r"\\?\") {
                path = rest.to_string();
            }
            path.to_lowercase()
        }
        AppIdentityKind::Packaged => trimmed.to_lowercase(),
    }
}

fn fallback_executable_name(identity: &str) -> Option<String> {
    let name = identity
        .rsplit(['\\', '/', '!'])
        .next()
        .unwrap_or("")
        .trim();
    if name.is_empty() {
        None
    } else {
        Some(clipped(name, MAX_LABEL_CHARS))
    }
}

pub(crate) fn normalize_entries(input: Vec<BlacklistEntry>) -> Vec<BlacklistEntry> {
    let mut normalized = Vec::new();
    let mut seen = HashSet::new();

    for raw in input.into_iter().take(MAX_ENTRIES) {
        let identity = normalize_identity(raw.identity_kind, &raw.identity);
        if identity.is_empty() {
            continue;
        }
        let runtime = RuntimeIdentity {
            kind: raw.identity_kind,
            value: identity.clone(),
        };
        if !seen.insert(runtime) {
            continue;
        }

        let executable_name = raw
            .executable_name
            .as_deref()
            .map(|value| clipped(value, MAX_LABEL_CHARS))
            .filter(|value| !value.is_empty())
            .or_else(|| fallback_executable_name(&identity));
        let display_name = clipped(&raw.display_name, MAX_LABEL_CHARS);
        let display_name = if display_name.is_empty() {
            executable_name.clone().unwrap_or_else(|| identity.clone())
        } else {
            display_name
        };

        normalized.push(BlacklistEntry {
            identity_kind: raw.identity_kind,
            identity,
            display_name,
            executable_name,
        });
    }

    normalized
}

fn runtime_identity(entry: &BlacklistEntry) -> RuntimeIdentity {
    RuntimeIdentity {
        kind: entry.identity_kind,
        value: entry.identity.clone(),
    }
}

fn enrich_entries(entries: Vec<BlacklistEntry>) -> Vec<AppListEntry> {
    let running = platform::list_running_apps();
    let running_by_identity: std::collections::HashMap<RuntimeIdentity, AppListEntry> = running
        .into_iter()
        .map(|item| {
            let key = RuntimeIdentity {
                kind: item.identity_kind,
                value: item.identity.clone(),
            };
            (key, item)
        })
        .collect();

    entries
        .into_iter()
        .map(|entry| {
            let key = runtime_identity(&entry);
            let current = running_by_identity.get(&key);
            AppListEntry {
                identity_kind: entry.identity_kind,
                identity: entry.identity.clone(),
                display_name: current
                    .map(|item| item.display_name.clone())
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| entry.display_name.clone()),
                executable_name: current
                    .and_then(|item| item.executable_name.clone())
                    .or(entry.executable_name.clone()),
                icon_data_url: current
                    .and_then(|item| item.icon_data_url.clone())
                    .or_else(|| platform::resolve_entry_icon(&entry)),
            }
        })
        .collect()
}

fn is_snapshot_blocked(state: &AppBlacklistState, snapshot: Option<ForegroundSnapshot>) -> bool {
    if state.is_empty() {
        return false;
    }
    let Some(identity) = snapshot.and_then(platform::resolve_snapshot_identity) else {
        return false;
    };
    state.blocks(&identity)
}

pub fn current_activation_blocked(app: &AppHandle) -> bool {
    let state = app.state::<AppBlacklistState>();
    is_snapshot_blocked(&state, ForegroundSnapshot::capture())
}

pub fn snapshot_activation_blocked(app: &AppHandle, snapshot: Option<ForegroundSnapshot>) -> bool {
    let state = app.state::<AppBlacklistState>();
    is_snapshot_blocked(&state, snapshot)
}

#[tauri::command]
pub fn get_voice_input_blacklist(state: State<AppBlacklistState>) -> Vec<AppListEntry> {
    enrich_entries(state.entries())
}

#[tauri::command]
pub fn list_blacklist_apps() -> Vec<AppListEntry> {
    platform::list_running_apps()
}

#[tauri::command]
pub fn save_voice_input_blacklist(
    entries: Vec<BlacklistEntry>,
    storage: State<Storage>,
    state: State<AppBlacklistState>,
) -> Result<Vec<AppListEntry>, String> {
    let _update = state.lock_updates();
    let normalized = normalize_entries(entries);
    let value = serde_json::to_value(&normalized).map_err(|error| error.to_string())?;
    storage
        .set(SETTING_KEY, &value)
        .map_err(|error| error.to_string())?;
    state.replace(normalized.clone());
    Ok(enrich_entries(normalized))
}

#[tauri::command]
pub fn is_voice_input_activation_blocked(app: AppHandle) -> bool {
    current_activation_blocked(&app)
}

#[cfg(windows)]
mod platform {
    pub(super) use super::windows::{
        list_running_apps, resolve_entry_icon, resolve_snapshot_identity,
    };
}

#[cfg(not(windows))]
mod platform {
    use super::{AppListEntry, BlacklistEntry, ForegroundSnapshot, RuntimeIdentity};

    pub(super) fn resolve_snapshot_identity(
        _snapshot: ForegroundSnapshot,
    ) -> Option<RuntimeIdentity> {
        None
    }

    pub(super) fn list_running_apps() -> Vec<AppListEntry> {
        Vec::new()
    }

    pub(super) fn resolve_entry_icon(_entry: &BlacklistEntry) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: AppIdentityKind, identity: &str, name: &str) -> BlacklistEntry {
        BlacklistEntry {
            identity_kind: kind,
            identity: identity.to_string(),
            display_name: name.to_string(),
            executable_name: None,
        }
    }

    #[test]
    fn executable_identity_is_case_and_separator_insensitive() {
        let normalized = normalize_identity(
            AppIdentityKind::Executable,
            r"\\?\C:/Program Files/Example/App.EXE",
        );
        assert_eq!(normalized, r"c:\program files\example\app.exe");
    }

    #[test]
    fn entries_are_normalized_and_deduplicated() {
        let entries = normalize_entries(vec![
            entry(AppIdentityKind::Executable, r"C:\Apps\Demo.exe", "Demo"),
            entry(
                AppIdentityKind::Executable,
                r"c:/apps/demo.EXE",
                "Duplicate",
            ),
            entry(AppIdentityKind::Packaged, "Contoso.Demo!App", "Packaged"),
            entry(AppIdentityKind::Executable, "", "Empty"),
        ]);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].identity, r"c:\apps\demo.exe");
        assert_eq!(entries[1].identity, "contoso.demo!app");
    }

    #[test]
    fn invalid_or_empty_snapshots_never_block() {
        let state = AppBlacklistState::default();
        let identity = RuntimeIdentity {
            kind: AppIdentityKind::Executable,
            value: r"c:\apps\demo.exe".to_string(),
        };
        assert!(!state.blocks(&identity));

        state.replace(normalize_entries(vec![entry(
            AppIdentityKind::Executable,
            r"C:\Apps\Demo.exe",
            "Demo",
        )]));
        assert!(state.blocks(&identity));
        assert!(!state.blocks(&RuntimeIdentity {
            kind: AppIdentityKind::Executable,
            value: r"c:\apps\other.exe".to_string(),
        }));
    }

    #[test]
    fn malformed_stored_values_are_ignored() {
        let parsed = parse_entries(serde_json::json!([
            {
                "identityKind": "executable",
                "identity": r"C:\Apps\Demo.exe",
                "displayName": "Demo"
            },
            {
                "identityKind": "executable",
                "identity": ""
            },
            {
                "identityKind": "not-a-kind",
                "identity": "bad"
            },
            "not-an-object"
        ]));
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].identity, r"c:\apps\demo.exe");
        assert!(parse_entries(serde_json::json!({ "broken": true })).is_empty());
    }

    #[test]
    fn replacing_the_snapshot_updates_matching_without_touching_other_state() {
        let state = AppBlacklistState::default();
        let identity = RuntimeIdentity {
            kind: AppIdentityKind::Executable,
            value: r"c:\apps\demo.exe".to_string(),
        };

        state.replace(normalize_entries(vec![entry(
            AppIdentityKind::Executable,
            r"C:\Apps\Demo.exe",
            "Demo",
        )]));
        assert!(state.blocks(&identity));

        state.replace(Vec::new());
        assert!(!state.blocks(&identity));
        assert!(state.entries().is_empty());
    }
}
