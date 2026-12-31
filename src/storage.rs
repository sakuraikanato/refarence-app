//! Only durable state crosses this boundary. Decoded pixels, zoom and external windows never do.
use crate::{
    layout::Placement,
    workspace::{WindowId, Workspace},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

pub const SETTINGS: &str = "ReferenceViewer.settings";
const CURRENT: &str = "session.json";
const BACKUP: &str = "previous.json";

#[derive(Default, Serialize, Deserialize)]
pub struct SavedPicture {
    pub path: Option<PathBuf>,
    pub placement: Option<Placement>,
    pub order: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Session {
    pub version: u32,
    pub workspace: Workspace,
    pub root: Option<Placement>,
    pub pictures: BTreeMap<WindowId, SavedPicture>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            version: 1,
            workspace: Workspace::default(),
            root: None,
            pictures: BTreeMap::new(),
        }
    }
}

impl Session {
    fn valid(&self) -> bool {
        self.version == 1
            && self
                .workspace
                .valid(self.pictures.keys().copied().collect())
            && self.root.is_none_or(|p| p.valid())
            && self.pictures.values().all(|p| {
                p.placement.is_none_or(|v| v.valid())
                    && p.path.as_ref().is_none_or(|path| path.is_absolute())
                    && p.order < u64::MAX - 1_000_000
            })
    }
}

pub fn install_dir(exe: &Path) -> &Path {
    if let Some(app) = exe.ancestors().nth(3)
        && app.extension().is_some_and(|e| e == "app")
    {
        return app.parent().unwrap();
    }
    exe.parent().unwrap()
}

pub struct Instance {
    _lock: File,
    wake: PathBuf,
}
impl Instance {
    pub fn acquire() -> io::Result<Option<Self>> {
        let dir = if cfg!(target_os = "windows") {
            PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?)
        } else {
            PathBuf::from(std::env::var_os("HOME").ok_or(io::ErrorKind::NotFound)?)
                .join("Library/Application Support")
        }
        .join("ReferenceViewer");
        Self::acquire_in(&dir)
    }
    pub(crate) fn acquire_in(dir: &Path) -> io::Result<Option<Self>> {
        fs::create_dir_all(dir)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("instance.lock"))?;
        let wake = dir.join("activate");
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self { _lock: lock, wake })),
            Err(std::fs::TryLockError::WouldBlock) => {
                fs::write(wake, [])?;
                Ok(None)
            }
            Err(std::fs::TryLockError::Error(e)) => Err(e),
        }
    }
    pub fn activate(&self) -> bool {
        fs::remove_file(&self.wake).is_ok()
    }
}

pub struct Store {
    pub dir: PathBuf,
    last: Option<Vec<u8>>,
}

pub fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut file = NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

impl Store {
    pub fn open(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        NamedTempFile::new_in(&dir)?;
        let store = Self { dir, last: None };
        store.prune();
        Ok(store)
    }
    pub fn load(&mut self) -> io::Result<(Session, Option<String>)> {
        let mut broken = false;
        for file in [CURRENT, BACKUP] {
            let path = self.dir.join(file);
            if !path.try_exists()? {
                continue;
            }
            if fs::metadata(&path)?.len() <= 8_000_000 {
                let data = fs::read(&path)?;
                if let Ok(session) = serde_json::from_slice::<Session>(&data)
                    && session.valid()
                {
                    if file == BACKUP {
                        atomic(&self.dir.join(CURRENT), &data)?;
                    }
                    self.last = Some(data);
                    return Ok((
                        session,
                        (file == BACKUP).then(|| {
                            "前回の設定が読めないためバックアップから復元しました。".into()
                        }),
                    ));
                }
            }
            let quarantine = tempfile::Builder::new()
                .prefix("invalid-")
                .tempfile_in(&self.dir)?;
            fs::rename(&path, quarantine.into_temp_path().keep()?)?;
            broken = true;
        }
        if broken {
            self.log("settings", "invalid");
        }
        Ok((
            Session::default(),
            broken.then(|| "読み込めない設定を退避しました。初期状態で開始します。".into()),
        ))
    }
    pub fn save(&mut self, state: &Session) -> io::Result<bool> {
        if !state.valid() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let data = serde_json::to_vec_pretty(state)?;
        if self.last.as_ref() == Some(&data) {
            return Ok(false);
        }
        if let Some(last) = &self.last {
            atomic(&self.dir.join(BACKUP), last)?;
        }
        atomic(&self.dir.join(CURRENT), &data)?;
        self.last = Some(data);
        Ok(true)
    }
    pub fn reset(&mut self) -> io::Result<()> {
        remove(&self.dir.join(BACKUP))?;
        remove(&self.dir.join(CURRENT))?;
        self.last = None;
        Ok(())
    }
    fn prune(&self) {
        let today = now() / 86400;
        let Ok(files) = fs::read_dir(&self.dir) else {
            return;
        };
        for file in files.flatten() {
            if let Some(day) = file
                .file_name()
                .to_str()
                .and_then(|name| name.strip_prefix("error-"))
                .and_then(|name| name.strip_suffix(".log"))
                .and_then(|day| day.parse::<u64>().ok())
                && !(today.saturating_sub(6)..=today).contains(&day)
            {
                let _ = fs::remove_file(file.path());
            }
        }
    }
    // Static operation and error identifiers only. Never log paths or window names.
    pub fn log(&self, op: &'static str, code: &'static str) {
        self.prune();
        let path = self.dir.join(format!("error-{}.log", now() / 86400));
        if let Ok(mut log) = File::options().create(true).append(true).open(path)
            && log.metadata().is_ok_and(|m| m.len() < 1_400_000)
        {
            let _ = writeln!(log, "{} {} {op} {code}", now(), crate::VERSION);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disk_round_trip_skips_unchanged_and_recovers_last_good() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::open(tmp.path().to_owned()).unwrap();
        let (mut state, msg) = store.load().unwrap();
        assert!(msg.is_none());
        let id = state.workspace.add_window().unwrap();
        state.pictures.insert(id, SavedPicture::default());
        assert!(store.save(&state).unwrap());
        let path = tmp.path().join(CURRENT);
        let modified = path.metadata().unwrap().modified().unwrap();
        assert!(!store.save(&state).unwrap());
        assert_eq!(modified, path.metadata().unwrap().modified().unwrap());
        state.workspace.rename("人物");
        store.save(&state).unwrap();
        assert_eq!(
            store.load().unwrap().0.workspace.active().unwrap().title(),
            "人物"
        );
        fs::write(&path, "broken").unwrap();
        let (recovered, notice) = store.load().unwrap();
        assert!(notice.is_some());
        assert_eq!(recovered.workspace.active().unwrap().title(), "タブ（1）");
        assert!(!store.save(&recovered).unwrap());
        store.reset().unwrap();
        assert!(!path.exists() && !tmp.path().join(BACKUP).exists());
    }
    #[test]
    fn invalid_references_and_corrupt_files_never_replace_valid_state() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = Store::open(tmp.path().to_owned()).unwrap();
        let mut state = Session::default();
        state.workspace.add_window();
        assert!(store.save(&state).is_err());
        for name in [CURRENT, BACKUP] {
            fs::write(tmp.path().join(name), b"{").unwrap();
        }
        assert!(store.load().unwrap().1.is_some());
        assert!(store.save(&Session::default()).unwrap());
        assert_eq!(
            fs::read_dir(tmp.path())
                .unwrap()
                .filter_map(Result::ok)
                .filter(|e| e.file_name().to_string_lossy().starts_with("invalid-"))
                .count(),
            2
        );
    }
    #[test]
    fn second_launch_wakes_the_lock_owner_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let first = Instance::acquire_in(dir.path()).unwrap().unwrap();
        assert!(Instance::acquire_in(dir.path()).unwrap().is_none());
        assert!(first.activate());
        assert!(!first.activate());
        drop(first);
        assert!(Instance::acquire_in(dir.path()).unwrap().is_some());
    }
    #[test]
    fn bundle_settings_sit_next_to_the_app() {
        assert_eq!(
            install_dir(Path::new("Applications/A.app/Contents/MacOS/viewer")),
            Path::new("Applications")
        );
    }
}
