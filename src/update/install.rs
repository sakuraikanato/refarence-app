//! The installed process never overwrites itself. A separate copy owns the transaction
//! until the replacement has loaded the session and drawn its first root frame.
use super::{INSTALL_ERROR, TARGET, public_key, signed_offer, system_tool};
use crate::storage::{self, Instance, atomic};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

const STAGE: &str = "upgrade";
const PENDING: &str = "pending";
const SETTINGS_FILES: [&str; 2] = ["session.json", "previous.json"];
#[cfg(target_os = "macos")]
const APP: &str = "Reference Viewer.app";
#[cfg(target_os = "windows")]
const APP: &str = "reference-viewer.exe";

fn binary(root: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    return root.join(APP).join("Contents/MacOS/reference-viewer");
    #[cfg(target_os = "windows")]
    return root.join(APP);
}
fn helper(stage: &Path) -> PathBuf {
    stage.join(if cfg!(target_os = "windows") {
        "updater.exe"
    } else {
        "updater"
    })
}
fn spawn_helper(stage: &Path, mode: &str) -> io::Result<()> {
    let dest = helper(stage);
    fs::copy(env::current_exe()?, &dest)?;
    Command::new(dest).arg(mode).spawn()?;
    Ok(())
}

pub fn handoff(settings: &Path, download: tempfile::TempDir, envelope: &str) -> io::Result<()> {
    let root = settings.parent().ok_or(io::ErrorKind::InvalidInput)?;
    if binary(root) != env::current_exe()? {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let stage = settings.join(STAGE);
    atomic(&download.path().join("signed"), envelope.as_bytes())?;
    fs::rename(download.path(), &stage)?;
    spawn_helper(&stage, "--apply-update")
}

fn cleanup(stage: &Path) {
    if stage.join("signed").is_file() && !stage.join(PENDING).exists() {
        let _ = fs::remove_dir_all(stage);
    }
}

// Returns true if the helper has taken over.
pub fn startup() -> Result<bool, &'static str> {
    let exe = env::current_exe().map_err(|_| INSTALL_ERROR)?;
    let folder = exe.parent().ok_or(INSTALL_ERROR)?;
    if exe != helper(folder) || folder.file_name().is_none_or(|s| s != STAGE) {
        return Ok(false);
    }
    let settings = folder
        .parent()
        .filter(|p| p.ends_with(storage::SETTINGS))
        .ok_or(INSTALL_ERROR)?;
    let root = settings.parent().ok_or(INSTALL_ERROR)?;
    let mode = env::args_os().nth(1).unwrap_or_default();
    if mode != "--apply-update" && mode != "--recover-update" {
        return Err(INSTALL_ERROR);
    }
    let guard = (0..100)
        .find_map(|_| {
            thread::sleep(Duration::from_millis(100));
            Instance::acquire().ok().flatten()
        })
        .ok_or(INSTALL_ERROR)?;
    if mode == "--apply-update" && prepare(root, folder).is_ok() {
        drop(guard);
        if trial(root, folder) {
            return Ok(true);
        }
    } else {
        drop(guard);
    }
    if folder.join(PENDING).exists() {
        restore(root, folder).map_err(|_| "更新前の状態を復元できません。設定を残したままインストーラーで再インストールしてください。")?;
    }
    Command::new(binary(root))
        .arg("--update-failed")
        .spawn()
        .map_err(|_| INSTALL_ERROR)?;
    Ok(true)
}

pub fn recover(settings: &Path) -> Result<bool, &'static str> {
    let stage = settings.join(STAGE);
    if stage.join(PENDING).exists() {
        if env::args_os()
            .nth(1)
            .is_some_and(|arg| arg == "--trial-update")
        {
            return Ok(false);
        }
        spawn_helper(&stage, "--recover-update").map_err(|_| INSTALL_ERROR)?;
        return Ok(true);
    }
    cleanup(&stage);
    Ok(false)
}

pub fn confirm(settings: &Path) {
    if env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--trial-update")
    {
        let stage = settings.join(STAGE);
        let _ = fs::rename(stage.join(PENDING), stage.join("ready"));
    }
}

fn trial(root: &Path, stage: &Path) -> bool {
    let Ok(mut process) = Command::new(binary(root)).arg("--trial-update").spawn() else {
        return false;
    };
    for _ in 0..300 {
        if stage.join("ready").is_file() {
            return true;
        }
        if process.try_wait().ok().flatten().is_some() {
            return stage.join("ready").is_file();
        }
        thread::sleep(Duration::from_millis(100));
    }
    // Stop only the unresponsive trial instance started here.
    let _ = process.kill();
    let _ = process.wait();
    stage.join("ready").is_file()
}

#[cfg(target_os = "macos")]
pub(super) fn unpack(stage: &Path) -> io::Result<PathBuf> {
    let out = stage.join("expanded");
    let ok = Command::new("/usr/sbin/pkgutil")
        .arg("--expand-full")
        .arg(stage.join(TARGET))
        .arg(&out)
        .status()?
        .success();
    let bundle = out.join("viewer.pkg/Payload").join(APP);
    if !ok
        || !system_tool("codesign")
            .args(["--verify", "--strict"])
            .arg(&bundle)
            .status()?
            .success()
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bundle)
}

#[cfg(target_os = "windows")]
pub(super) fn unpack(stage: &Path) -> io::Result<PathBuf> {
    fn find(dir: &Path, depth: usize) -> Option<PathBuf> {
        if depth == 0 {
            return None;
        }
        for item in fs::read_dir(dir).ok()?.flatten() {
            let kind = item.file_type().ok()?;
            if kind.is_file() && item.file_name() == APP {
                return Some(item.path());
            }
            if kind.is_dir()
                && let Some(found) = find(&item.path(), depth - 1)
            {
                return Some(found);
            }
        }
        None
    }
    let out = stage.join("expanded");
    fs::create_dir(&out)?;
    let ok = system_tool("msiexec")
        .arg("/a")
        .arg(stage.join(TARGET))
        .args(["/qn", "/norestart"])
        .arg(format!("TARGETDIR={}", out.display()))
        .status()?
        .success();
    if !ok {
        return Err(io::ErrorKind::InvalidData.into());
    }
    find(&out, 8).ok_or_else(|| io::ErrorKind::NotFound.into())
}

#[cfg(target_os = "macos")]
fn replace(new: &Path, live: &Path) -> io::Result<()> {
    use std::{
        ffi::{CString, c_char},
        os::unix::ffi::OsStrExt,
    };
    unsafe extern "C" {
        fn renamex_np(a: *const c_char, b: *const c_char, flags: u32) -> i32;
    }
    let a = CString::new(new.as_os_str().as_bytes())?;
    let b = CString::new(live.as_os_str().as_bytes())?;
    // RENAME_SWAP exchanges both complete bundles atomically on the same volume.
    if unsafe { renamex_np(a.as_ptr(), b.as_ptr(), 2) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn replace(new: &Path, live: &Path) -> io::Result<()> {
    fs::rename(new, live)
}

fn snapshot(settings: &Path, stage: &Path) -> io::Result<()> {
    for file in SETTINGS_FILES {
        let path = settings.join(file);
        if path.try_exists()? {
            atomic(&stage.join(file), &fs::read(path)?)?;
        }
    }
    Ok(())
}
fn restore_settings(settings: &Path, stage: &Path) -> io::Result<()> {
    for file in SETTINGS_FILES {
        let path = stage.join(file);
        if path.try_exists()? {
            atomic(&settings.join(file), &fs::read(path)?)?;
        } else if settings.join(file).try_exists()? {
            fs::remove_file(settings.join(file))?;
        }
    }
    Ok(())
}

fn prepare(root: &Path, stage: &Path) -> io::Result<()> {
    let signed = fs::read_to_string(stage.join("signed"))?;
    let offer = public_key()
        .and_then(|key| signed_offer(&signed, key, crate::VERSION))
        .ok_or(io::ErrorKind::InvalidData)?;
    let package = stage.join(TARGET);
    if package.metadata()?.len() != offer.file.size || !offer.verify(&fs::read(package)?) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let new = unpack(stage)?;
    let live = root.join(APP);
    #[cfg(target_os = "macos")]
    if !system_tool("ditto")
        .arg(&live)
        .arg(stage.join("backup.app"))
        .status()?
        .success()
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    #[cfg(target_os = "windows")]
    fs::copy(&live, stage.join("backup.exe"))?;
    snapshot(stage.parent().unwrap(), stage)?;
    atomic(&stage.join(PENDING), offer.tag.as_bytes())?;
    replace(&new, &live)
}

fn restore(root: &Path, stage: &Path) -> io::Result<()> {
    restore_settings(stage.parent().unwrap(), stage)?;
    #[cfg(target_os = "macos")]
    let backup = {
        let copy = stage.join("restore.app");
        if !system_tool("ditto")
            .arg(stage.join("backup.app"))
            .arg(&copy)
            .status()?
            .success()
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        copy
    };
    #[cfg(target_os = "windows")]
    let backup = {
        let copy = stage.join("restore.exe");
        fs::copy(stage.join("backup.exe"), &copy)?;
        copy
    };
    replace(&backup, &root.join(APP))?;
    fs::remove_file(stage.join(PENDING))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_upgrade_restores_only_configuration_files() {
        let root = tempfile::tempdir().unwrap();
        let settings = root.path();
        let stage = settings.join(STAGE);
        fs::create_dir(&stage).unwrap();
        fs::write(settings.join("session.json"), b"old").unwrap();
        fs::write(settings.join("image.png"), b"original").unwrap();
        snapshot(settings, &stage).unwrap();
        fs::write(settings.join("session.json"), b"new").unwrap();
        fs::write(settings.join("previous.json"), b"partial").unwrap();
        restore_settings(settings, &stage).unwrap();
        assert_eq!(fs::read(settings.join("session.json")).unwrap(), b"old");
        assert!(!settings.join("previous.json").exists());
        assert_eq!(fs::read(settings.join("image.png")).unwrap(), b"original");
    }
}
