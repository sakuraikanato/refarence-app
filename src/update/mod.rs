//! The release body carries a signed index. URLs and file names are derived locally,
//! never taken from an untrusted release field.
mod install;
use crate::{VERSION, storage::Store};
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    net::UdpSocket,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub use install::{confirm, recover, startup};
const REPO: &str = "sakuraikanato/refarence-app";
const TARGET: &str = if cfg!(target_os = "macos") {
    "macos-arm64.pkg"
} else {
    "windows-x64.msi"
};
const PREFIX: &str = "<!-- reference-viewer-update ";
const MAX_SIZE: u64 = 256_000_000;
const DOWNLOAD_ERROR: &str =
    "更新を取得できません。ネットワークと空き容量を確認し、次回起動時に再試行してください。";
const VERIFY_ERROR: &str =
    "更新の署名または内容を確認できません。適用を中止しました。次回起動時に再試行してください。";
const INSTALL_ERROR: &str =
    "更新を適用できません。インストール先の書き込み権限と空き容量を確認してください。";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    body: String,
}
#[derive(Deserialize)]
struct Manifest {
    repository: String,
    tag: String,
    notes: String,
    files: Vec<FileInfo>,
}
#[derive(Deserialize)]
struct FileInfo {
    name: String,
    size: u64,
    sha256: String,
    signature: String,
}
struct Offer {
    tag: String,
    notes: String,
    file: FileInfo,
    key: VerifyingKey,
    envelope: String,
}
fn public_key() -> Option<VerifyingKey> {
    let raw = STANDARD
        .decode(option_env!("UPDATE_PUBLIC_KEY")?.trim())
        .ok()?;
    VerifyingKey::from_bytes(&raw.try_into().ok()?).ok()
}
fn valid_signature(key: &VerifyingKey, bytes: &[u8], signature: &str) -> bool {
    STANDARD
        .decode(signature)
        .ok()
        .and_then(|s| Signature::from_slice(&s).ok())
        .is_some_and(|s| key.verify_strict(bytes, &s).is_ok())
}
fn signed_offer(envelope: &str, key: VerifyingKey, current: &str) -> Option<Offer> {
    let (payload, signature) = envelope.split_once('.')?;
    let bytes = STANDARD.decode(payload).ok()?;
    if !valid_signature(&key, &bytes, signature) {
        return None;
    }
    let index: Manifest = serde_json::from_slice(&bytes).ok()?;
    let version = Version::parse(index.tag.strip_prefix('v')?).ok()?;
    if index.repository != REPO
        || version <= Version::parse(current).ok()?
        || !version.pre.is_empty()
        || !version.build.is_empty()
    {
        return None;
    }
    let name = format!("reference-viewer-{}-{TARGET}", index.tag);
    let file = index
        .files
        .into_iter()
        .find(|f| f.name == name && (1..=MAX_SIZE).contains(&f.size))?;
    Some(Offer {
        tag: index.tag,
        notes: index.notes,
        file,
        key,
        envelope: envelope.to_owned(),
    })
}
impl Offer {
    fn verify(&self, data: &[u8]) -> bool {
        data.len() as u64 == self.file.size
            && format!("{:x}", Sha256::digest(data)) == self.file.sha256
            && valid_signature(&self.key, data, &self.file.signature)
    }
}

fn connected() -> bool {
    // UDP connect selects a route locally. No packet is sent.
    [
        ("0.0.0.0:0", "192.0.2.1:443"),
        ("[::]:0", "[2001:db8::1]:443"),
    ]
    .iter()
    .any(|(local, addr)| UdpSocket::bind(local).and_then(|s| s.connect(addr)).is_ok())
}

fn system_tool(tool: &str) -> Command {
    #[cfg(target_os = "macos")]
    let cmd = Command::new(Path::new("/usr/bin").join(tool));
    #[cfg(target_os = "windows")]
    let cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(
            std::path::PathBuf::from(
                std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()),
            )
            .join("System32")
            .join(format!("{tool}.exe")),
        );
        cmd.creation_flags(0x08000000);
        cmd
    };
    cmd
}

fn transfer(
    url: &str,
    path: &Path,
    size: u64,
    timeout: Duration,
) -> io::Result<std::process::Child> {
    system_tool("curl")
        .args([
            "-q",
            "--silent",
            "--fail",
            "--location",
            "--max-redirs",
            "4",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--user-agent",
            "ReferenceViewer",
            "--max-filesize",
            &size.to_string(),
            "--max-time",
            &timeout.as_secs_f32().to_string(),
            "--output",
        ])
        .arg(path)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

fn check(store: &Store, first: bool) -> Option<Offer> {
    let timeout = Duration::from_millis(if first { 500 } else { 2000 });
    let start = Instant::now();
    if !connected() {
        return None;
    }
    let temp = tempfile::NamedTempFile::new_in(&store.dir)
        .ok()?
        .into_temp_path();
    let mut child = transfer(
        &format!("https://api.github.com/repos/{REPO}/releases/latest"),
        &temp,
        512_000,
        timeout,
    )
    .ok()?;
    loop {
        if let Some(status) = child.try_wait().ok()? {
            if !status.success() {
                return None;
            }
            break;
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        thread::sleep(Duration::from_millis(5).min(timeout.saturating_sub(start.elapsed())));
    }
    if fs::metadata(&temp).ok()?.len() > 512_000 {
        return None;
    }
    let release: Release = serde_json::from_slice(&fs::read(temp).ok()?).ok()?;
    if release.prerelease || release.draft {
        return None;
    }
    let envelope = release
        .body
        .lines()
        .find_map(|line| line.strip_prefix(PREFIX)?.strip_suffix(" -->"))?;
    let offer = signed_offer(envelope, public_key()?, VERSION)?;
    (offer.tag == release.tag_name).then_some(offer)
}

pub struct Prompt {
    offer: Offer,
    transfer: Option<(std::process::Child, tempfile::TempDir)>,
}
impl Drop for Prompt {
    fn drop(&mut self) {
        if let Some((child, _)) = &mut self.transfer {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
impl Prompt {
    pub fn new(store: &Store) -> Option<Self> {
        let first = !store.dir.join("session.json").exists();
        check(store, first).map(|offer| Self {
            offer,
            transfer: None,
        })
    }
    fn download(&mut self, store: &Store) -> Result<(), &'static str> {
        let install_dir = store.dir.parent().ok_or(INSTALL_ERROR)?;
        if fs2::available_space(install_dir).unwrap_or_default()
            < self.offer.file.size * 5 + 200_000_000
        {
            return Err("更新用の空き容量が不足しています。ディスクの空きを増やしてください。");
        }
        tempfile::NamedTempFile::new_in(install_dir).map_err(|_| INSTALL_ERROR)?;
        let dir = tempfile::Builder::new()
            .prefix("download-")
            .tempdir_in(&store.dir)
            .map_err(|_| INSTALL_ERROR)?;
        let url = format!(
            "https://github.com/{REPO}/releases/download/{}/{}",
            self.offer.tag, self.offer.file.name
        );
        let child = transfer(
            &url,
            &dir.path().join(TARGET),
            self.offer.file.size,
            Duration::from_secs(180),
        )
        .map_err(|_| DOWNLOAD_ERROR)?;
        self.transfer = Some((child, dir));
        Ok(())
    }
    // Returns true while the update UI owns the root viewport.
    pub fn show(&mut self, ui: &mut egui::Ui, store: &Store) -> Result<bool, &'static str> {
        ui.add_space(12.);
        ui.heading("新しいバージョンがあります");
        ui.label(format!(
            "v{VERSION}  →  {}    {:.1} MB",
            self.offer.tag,
            self.offer.file.size as f64 / 1e6
        ));
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height(245.)
            .show(ui, |ui| {
                ui.label(&self.offer.notes);
            });
        ui.separator();
        if let Some((child, dir)) = &mut self.transfer {
            let path = dir.path().join(TARGET);
            let n = fs::metadata(&path).map(|m| m.len()).unwrap_or_default();
            ui.add(
                egui::ProgressBar::new(n as f32 / self.offer.file.size as f32).show_percentage(),
            );
            if ui.button("キャンセル").clicked() {
                return Ok(false);
            }
            if let Some(status) = child.try_wait().map_err(|_| DOWNLOAD_ERROR)? {
                if !status.success() || n != self.offer.file.size {
                    return Err(DOWNLOAD_ERROR);
                }
                let bytes = fs::read(path).map_err(|_| DOWNLOAD_ERROR)?;
                if !self.offer.verify(&bytes) {
                    return Err(VERIFY_ERROR);
                }
                let (_, dir) = self.transfer.take().unwrap();
                install::handoff(&store.dir, dir, &self.offer.envelope)
                    .map_err(|_| INSTALL_ERROR)?;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                return Ok(false);
            }
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        } else {
            if ui.button("更新する").clicked() {
                self.download(store)?;
                ui.ctx().request_repaint();
            }
            if ui.button("今回は見送る").clicked() {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn only_signed_newer_stable_build_for_this_target_is_accepted() {
        let key = SigningKey::from_bytes(&[23; 32]);
        let sign = |bytes: &[u8]| STANDARD.encode(key.sign(bytes).to_bytes());
        let package = b"sample installer";
        let envelope = |tag: &str, target: &str| {
            let bytes = serde_json::to_vec(&serde_json::json!({
                "repository":REPO,"tag":tag,"notes":"修正","files":[{
                    "name":format!("reference-viewer-{tag}-{target}"),"size":package.len(),
                    "sha256":format!("{:x}",Sha256::digest(package)),"signature":sign(package)
                }]
            }))
            .unwrap();
            format!("{}.{}", STANDARD.encode(&bytes), sign(&bytes))
        };
        let parse = |s: &str| signed_offer(s, key.verifying_key(), "1.2.3");
        for tag in ["v1.2.3", "v0.9.0", "v1.3.0-beta", "v1.3.0+test", "other"] {
            assert!(parse(&envelope(tag, TARGET)).is_none());
        }
        assert!(parse(&envelope("v1.3.0", "wrong")).is_none());
        let good = envelope("v1.3.0", TARGET);
        assert!(parse(&format!("{good}x")).is_none());
        let offer = parse(&good).unwrap();
        assert!(offer.verify(package));
        assert!(!offer.verify(b"sample Installer"));
        assert!(!offer.verify(b"short"));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod distribution_tests {
    use super::*;
    // Run against an actual locally built package and a disposable test key.
    #[test]
    #[ignore = "requires RV_TEST_NOTES and RV_TEST_PACKAGE"]
    fn workflow_signature_and_packaged_application() {
        let notes = fs::read_to_string(std::env::var_os("RV_TEST_NOTES").unwrap()).unwrap();
        let envelope = notes
            .lines()
            .next()
            .unwrap()
            .strip_prefix(PREFIX)
            .unwrap()
            .strip_suffix(" -->")
            .unwrap();
        let key = STANDARD
            .decode(std::env::var("RV_TEST_KEY").unwrap())
            .unwrap();
        let offer = signed_offer(
            envelope,
            VerifyingKey::from_bytes(&key.try_into().unwrap()).unwrap(),
            "0.0.0",
        )
        .unwrap();
        let package = fs::read(std::env::var_os("RV_TEST_PACKAGE").unwrap()).unwrap();
        assert!(offer.verify(&package));
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(TARGET), package).unwrap();
        let app = install::unpack(dir.path()).unwrap();
        assert!(app.join("Contents/MacOS/reference-viewer").is_file());
    }
}
