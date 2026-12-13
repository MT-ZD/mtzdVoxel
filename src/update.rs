//! Updates for the Windows and macOS builds from GitHub Releases.
//!
//! CI stamps each build with its commit (`MTZD_COMMIT`, see build.rs).
//! On start the app asks GitHub whether the latest release's tag is ahead of
//! that commit; if so it downloads the release's zip for this platform and
//! checks it against the SHA-256 GitHub lists for the asset. Then:
//!
//! - Windows: the new exe goes in place of the running one (Windows lets a
//!   running exe be renamed, not overwritten: it becomes
//!   `mtzd-voxel.exe.old`, deleted on the next start).
//! - macOS: the zip holds the signed `mtzdVoxel.app`; it's unpacked next to
//!   the running bundle and swapped in by renaming (the old bundle is
//!   deleted right away; the running process keeps its open files).
//!
//! The new version runs after a restart. Local builds have no commit and
//! never update themselves; Linux updates come from the package (Flatpak…).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use serde_json::Value;

pub const REPO: &str = "MT-ZD/mtzdVoxel";
/// The release asset with this platform's build.
const ASSET_SUFFIX: &str = if cfg!(target_os = "macos") { "-macos-universal.zip" } else { "-windows-x86_64.zip" };
const PLATFORM: &str = if cfg!(target_os = "macos") { "macOS" } else { "Windows" };
const EXE: &str = "mtzd-voxel.exe";
/// The bundle in the macOS zip.
const APP: &str = "mtzdVoxel.app";
/// Hidden folders next to the bundle while it's being replaced.
const STAGE_PREFIX: &str = ".mtzdVoxel-update-";

/// The commit this binary was built from (CI builds only).
pub fn commit() -> Option<&'static str> {
    option_env!("MTZD_COMMIT").filter(|c| !c.is_empty())
}

/// This build can update itself: a Windows build from CI, or a macOS one
/// running from its app bundle.
pub fn supported() -> bool {
    commit().is_some() && (cfg!(windows) || (cfg!(target_os = "macos") && std::env::current_exe().ok().and_then(|e| bundle_of(&e)).is_some()))
}

/// The `.app` an executable runs from (`X.app/Contents/MacOS/exe`).
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    (macos.file_name()? == "MacOS" && contents.file_name()? == "Contents" && app.extension()? == "app").then(|| app.to_path_buf())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub tag: String,
    /// The release page.
    pub page: String,
    pub asset: Option<Asset>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub url: String,
    pub size: u64,
    /// Hex, from GitHub's `digest` ("sha256:…") when it lists one.
    pub sha256: Option<String>,
}

/// A release from the GitHub API (`/releases/latest`).
pub fn parse_release(v: &Value) -> Option<Release> {
    let tag = v["tag_name"].as_str()?.to_string();
    let page = v["html_url"].as_str().unwrap_or_default().to_string();
    let asset = v["assets"].as_array().into_iter().flatten().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(ASSET_SUFFIX))).and_then(|a| {
        Some(Asset {
            url: a["browser_download_url"].as_str()?.to_string(),
            size: a["size"].as_u64().unwrap_or(0),
            sha256: a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(|d| d.to_ascii_lowercase()),
        })
    });
    Some(Release { tag, page, asset })
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate(String),
    Downloading(String),
    /// Installed: the version runs after a restart.
    Ready(String),
    /// What went wrong, and the release page to get it by hand (if known).
    Failed(String, Option<String>),
}

#[derive(Default)]
pub struct Updater {
    pub status: Status,
    rx: Option<Receiver<Status>>,
    /// Started from the menu: report "up to date" and errors too.
    pub manual: bool,
    /// Start the new version when this one exits.
    pub restart: bool,
}

impl Updater {
    pub fn busy(&self) -> bool {
        matches!(self.status, Status::Checking | Status::Downloading(_))
    }

    /// Check (and update) in the background; `wake` repaints the window.
    pub fn start(&mut self, manual: bool, wake: impl Fn() + Send + 'static) {
        let Some(own) = commit().filter(|_| supported()) else { return };
        if self.busy() || matches!(self.status, Status::Ready(_)) {
            return;
        }
        self.manual = manual;
        self.status = Status::Checking;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let exe = std::env::current_exe();
        std::thread::spawn(move || {
            let send = |s: Status| {
                let _ = tx.send(s);
                wake();
            };
            match exe.map_err(|e| (e.to_string(), None)).and_then(|exe| run(own, &exe, &tx)) {
                Ok(s) => send(s),
                Err((e, page)) => send(Status::Failed(e, page)),
            }
        });
    }

    /// New statuses since the last frame (the last one, if several).
    pub fn poll(&mut self) -> Option<Status> {
        let last = self.rx.as_ref()?.try_iter().last()?;
        self.status = last.clone();
        Some(last)
    }
}

type Failure = (String, Option<String>);

fn run(own: &str, exe: &Path, tx: &Sender<Status>) -> Result<Status, Failure> {
    let latest: Value = serde_json::from_slice(&get(&format!("https://api.github.com/repos/{REPO}/releases/latest"), 1 << 20).map_err(|e| (e, None))?).map_err(|e| (e.to_string(), None))?;
    let rel = parse_release(&latest).ok_or(("GitHub sent an unexpected answer".to_string(), None))?;
    let page = Some(rel.page.clone());
    // How the release's tag relates to this build's commit.
    let cmp: Value = serde_json::from_slice(&get(&format!("https://api.github.com/repos/{REPO}/compare/{own}...{}", rel.tag), 4 << 20).map_err(|e| (e, page.clone()))?).map_err(|e| (e.to_string(), page.clone()))?;
    if cmp["status"].as_str() != Some("ahead") {
        return Ok(Status::UpToDate(rel.tag));
    }
    let asset = rel.asset.ok_or((format!("{} has no {PLATFORM} build", rel.tag), page.clone()))?;
    let _ = tx.send(Status::Downloading(rel.tag.clone()));
    let zip = get(&asset.url, (asset.size + (1 << 20)).max(64 << 20)).map_err(|e| (e, page.clone()))?;
    if let Some(want) = &asset.sha256
        && sha256_hex(&zip) != *want
    {
        return Err(("the download is damaged (checksum mismatch)".into(), page));
    }
    if cfg!(target_os = "macos") {
        let app = bundle_of(exe).ok_or(("mtzdVoxel isn't running from its app bundle".to_string(), page.clone()))?;
        install_app(&app, &zip).map_err(|e| (format!("couldn't replace the app: {e}"), page))?;
    } else {
        let new = extract_exe(&zip).map_err(|e| (e, page.clone()))?;
        install(exe, &new).map_err(|e| (format!("couldn't replace the program file: {e}"), page))?;
    }
    Ok(Status::Ready(rel.tag))
}

#[cfg(any(windows, target_os = "macos"))]
pub fn get(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut resp = ureq::get(url)
        .header("User-Agent", "mtzd-voxel-updater")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("couldn't reach GitHub: {e}"))?;
    resp.body_mut().with_config().limit(limit).read_to_vec().map_err(|e| e.to_string())
}

/// Only the Windows and macOS builds update themselves (and need an HTTP
/// client).
#[cfg(not(any(windows, target_os = "macos")))]
pub fn get(_url: &str, _limit: u64) -> Result<Vec<u8>, String> {
    Err("updates are only built into the Windows and macOS versions".into())
}

pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// `mtzd-voxel.exe` out of the release zip (it sits in a folder).
pub fn extract_exe(zip: &[u8]) -> Result<Vec<u8>, String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| format!("not a zip: {e}"))?;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        if f.name().is_ok_and(|n| n.rsplit('/').next() == Some(EXE)) {
            let mut out = Vec::with_capacity(f.size() as usize);
            std::io::copy(&mut f, &mut out).map_err(|e| e.to_string())?;
            return Ok(out);
        }
    }
    Err(format!("{EXE} is missing from the download"))
}

fn sibling(exe: &Path, ext: &str) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(ext);
    exe.with_file_name(name)
}

/// The running exe, moved aside by [`install`].
pub fn old_path(exe: &Path) -> PathBuf {
    sibling(exe, ".old")
}

/// Put `new` in place of `exe`; the old one becomes `exe.old`. Undone when a
/// step fails.
pub fn install(exe: &Path, new: &[u8]) -> std::io::Result<()> {
    let staged = sibling(exe, ".new");
    std::fs::write(&staged, new)?;
    let old = old_path(exe);
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&staged);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&staged, exe) {
        let _ = std::fs::rename(&old, exe);
        let _ = std::fs::remove_file(&staged);
        return Err(e);
    }
    Ok(())
}

/// Put the `mtzdVoxel.app` from the release zip in place of `app`: unpacked
/// into a hidden folder beside it (same volume, so the swap is two renames),
/// then swapped, and the old bundle deleted. Undone when a step fails.
pub fn install_app(app: &Path, zip: &[u8]) -> Result<(), String> {
    let parent = app.parent().ok_or("the app has no folder")?;
    let stage = parent.join(format!("{STAGE_PREFIX}{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir(&stage).map_err(|e| e.to_string())?;
    let result = (|| {
        unzip(zip, &stage)?;
        let new = stage.join(APP);
        if !new.join("Contents/MacOS/mtzd-voxel").is_file() {
            return Err(format!("{APP} is missing from the download"));
        }
        let old = stage.join("old.app");
        std::fs::rename(app, &old).map_err(|e| e.to_string())?;
        if let Err(e) = std::fs::rename(&new, app) {
            let _ = std::fs::rename(&old, app);
            return Err(e.to_string());
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&stage);
    result
}

/// Unpack a zip made by `ditto -c -k` under `dir`, keeping the executable
/// bits and symlinks of an app bundle.
fn unzip(zip: &[u8], dir: &Path) -> Result<(), String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| format!("not a zip: {e}"))?;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = f.enclosed_name() else { return Err(format!("unsafe path in the download: {:?}", f.name())) };
        let path = dir.join(rel);
        if f.is_dir() {
            std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let mode = f.unix_mode();
        let mut data = Vec::with_capacity(f.size() as usize);
        std::io::copy(&mut f, &mut data).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if mode.is_some_and(|m| m & 0o170000 == 0o120000) {
                let target = String::from_utf8(data).map_err(|e| e.to_string())?;
                std::os::unix::fs::symlink(target, &path).map_err(|e| e.to_string())?;
                continue;
            }
            std::fs::write(&path, &data).map_err(|e| e.to_string())?;
            if let Some(m) = mode {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(m & 0o7777)).map_err(|e| e.to_string())?;
            }
        }
        #[cfg(not(unix))]
        {
            let _ = mode;
            std::fs::write(&path, &data).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Remove what a previous update left behind: the old exe (Windows can't
/// delete a running one), or an interrupted bundle swap's folder (macOS).
pub fn cleanup() {
    let Ok(exe) = std::env::current_exe() else { return };
    let _ = std::fs::remove_file(old_path(&exe));
    if let Some(dir) = bundle_of(&exe).as_deref().and_then(Path::parent)
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with(STAGE_PREFIX) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

/// Start the (updated) app after this process exits, with `files` open.
/// It waits for this process first so it becomes the single instance.
pub fn relaunch(files: &[PathBuf]) {
    let Ok(exe) = std::env::current_exe() else { return };
    let mut cmd = match bundle_of(&exe) {
        // Through Launch Services, as a new instance of the swapped bundle.
        Some(app) if cfg!(target_os = "macos") => {
            let mut c = std::process::Command::new("open");
            c.arg("-n").arg(app).arg("--args");
            c
        }
        _ => std::process::Command::new(exe),
    };
    cmd.arg("--wait-pid").arg(std::process::id().to_string()).args(files);
    if let Err(e) = cmd.spawn() {
        eprintln!("restart after update failed: {e}");
    }
}

impl crate::app::App {
    /// Help › Check for Updates.
    pub fn check_updates(&mut self, ctx: &egui::Context) {
        match &self.updater.status {
            Status::Ready(tag) => return self.notify(format!("{tag} is installed: restart to use it")),
            Status::Checking | Status::Downloading(_) => {
                self.updater.manual = true;
                return self.notify("Already checking for updates…");
            }
            _ => {}
        }
        let ctx = ctx.clone();
        self.updater.start(true, move || ctx.request_repaint());
        self.notify("Checking for updates…");
    }

    /// Per frame: report what the updater did (quietly unless asked for).
    pub fn update_tick(&mut self) {
        let Some(s) = self.updater.poll() else { return };
        let manual = self.updater.manual;
        match s {
            Status::Ready(tag) => self.notify(format!("mtzdVoxel {tag} is installed: restart to use it")),
            Status::Downloading(tag) if manual => self.notify(format!("Downloading {tag}…")),
            Status::UpToDate(tag) if manual => self.notify(format!("mtzdVoxel is up to date ({tag})")),
            Status::Failed(e, _) if manual => self.notify(format!("Update failed: {e}")),
            Status::Failed(e, _) => eprintln!("update check failed: {e}"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_platforms_asset_of_a_release() {
        let v = serde_json::json!({
            "tag_name": "v0.2.1", "html_url": "https://github.com/x/y/releases/tag/v0.2.1",
            "assets": [
                {"name": "mtzd-voxel-v0.2.1-x86_64.AppImage", "browser_download_url": "https://a/app", "size": 5},
                {"name": "mtzd-voxel-v0.2.1-macos-universal.dmg", "browser_download_url": "https://a/mac.dmg", "size": 9},
                {"name": "mtzd-voxel-v0.2.1-macos-universal.zip", "browser_download_url": "https://a/mac.zip", "size": 8, "digest": "sha256:EF01"},
                {"name": "mtzd-voxel-v0.2.1-windows-x86_64.zip", "browser_download_url": "https://a/win.zip", "size": 7, "digest": "sha256:ABCD"},
            ]
        });
        let r = parse_release(&v).unwrap();
        assert_eq!(r.tag, "v0.2.1");
        let want = if cfg!(target_os = "macos") { Asset { url: "https://a/mac.zip".into(), size: 8, sha256: Some("ef01".into()) } } else { Asset { url: "https://a/win.zip".into(), size: 7, sha256: Some("abcd".into()) } };
        assert_eq!(r.asset, Some(want));
        // No Windows build: no asset, still a release.
        assert_eq!(parse_release(&serde_json::json!({"tag_name": "v1.0.0", "assets": []})).unwrap().asset, None);
        assert!(parse_release(&serde_json::json!({"message": "Not Found"})).is_none());
    }

    #[test]
    fn hashes_like_sha256sum() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn takes_the_exe_out_of_the_release_zip() {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        for (name, data) in [("mtzd-voxel-windows-x86_64/README.md", &b"readme"[..]), ("mtzd-voxel-windows-x86_64/mtzd-voxel.exe", b"MZ new")] {
            z.start_file(name, o).unwrap();
            z.write_all(data).unwrap();
        }
        let zip = z.finish().unwrap().into_inner();
        assert_eq!(extract_exe(&zip).unwrap(), b"MZ new");
        assert!(extract_exe(b"not a zip").is_err());
    }

    #[test]
    fn swaps_the_exe_and_keeps_the_old_one_aside() {
        let dir = std::env::temp_dir().join(format!("mtzd-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("mtzd-voxel.exe");
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(old_path(&exe), b"older").unwrap();
        install(&exe, b"new").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(old_path(&exe)).unwrap(), b"old");
        assert!(!dir.join("mtzd-voxel.exe.new").exists());
        // A missing exe: nothing changes, nothing left behind.
        let gone = dir.join("missing.exe");
        assert!(install(&gone, b"x").is_err());
        assert!(!gone.exists() && !dir.join("missing.exe.new").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The whole flow against the real latest release (network; run by hand
    /// with --ignored): an old commit gets the release's exe, the release's
    /// own commit is up to date.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn updates_from_github() {
        let dir = std::env::temp_dir().join(format!("mtzd-update-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(EXE);
        std::fs::write(&exe, b"old").unwrap();
        let (tx, rx) = channel();
        let old = std::env::var("OLD_COMMIT").unwrap();
        match run(&old, &exe, &tx) {
            Ok(Status::Ready(tag)) => eprintln!("installed {tag}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(rx.try_recv(), Ok(Status::Downloading(_))));
        let new = std::fs::read(&exe).unwrap();
        assert_eq!(&new[..2], b"MZ", "a Windows exe");
        assert_eq!(std::fs::read(old_path(&exe)).unwrap(), b"old");
        let same = std::env::var("RELEASED_COMMIT").unwrap();
        assert!(matches!(run(&same, &exe, &tx), Ok(Status::UpToDate(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_builds_do_not_update() {
        // Tests are built without GITHUB_SHA (outside CI).
        if std::env::var_os("GITHUB_SHA").is_none() {
            assert!(commit().is_none() && !supported());
        }
    }

    #[test]
    fn finds_the_app_bundle() {
        let exe = Path::new("/Applications/mtzdVoxel.app/Contents/MacOS/mtzd-voxel");
        assert_eq!(bundle_of(exe), Some(PathBuf::from("/Applications/mtzdVoxel.app")));
        assert_eq!(bundle_of(Path::new("/usr/bin/mtzd-voxel")), None);
        assert_eq!(bundle_of(Path::new("/x/Contents/MacOS/mtzd-voxel")), None);
    }

    /// The bundle swap, on a fake app made like CI's `ditto -c -k --keepParent`.
    #[test]
    #[cfg(unix)]
    fn swaps_the_app_bundle() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("mtzd-update-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = dir.join("Applications/mtzdVoxel.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/MacOS/mtzd-voxel"), b"old").unwrap();
        std::fs::write(app.join("Contents/Old.txt"), b"only in the old one").unwrap();

        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let opts = |mode| zip::write::SimpleFileOptions::default().unix_permissions(mode);
            z.add_directory("mtzdVoxel.app/Contents/MacOS/", opts(0o755)).unwrap();
            z.start_file("mtzdVoxel.app/Contents/MacOS/mtzd-voxel", opts(0o755)).unwrap();
            z.write_all(b"new").unwrap();
            z.start_file("mtzdVoxel.app/Contents/Info.plist", opts(0o644)).unwrap();
            z.write_all(b"<plist/>").unwrap();
            z.add_symlink("mtzdVoxel.app/Contents/Link", "Info.plist", opts(0o777)).unwrap();
            z.finish().unwrap();
        }
        install_app(&app, buf.get_ref()).unwrap();

        let exe = app.join("Contents/MacOS/mtzd-voxel");
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::metadata(&exe).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(std::fs::read(app.join("Contents/Link")).unwrap(), b"<plist/>");
        assert!(!app.join("Contents/Old.txt").exists(), "the old bundle is gone, not merged");
        let left: Vec<_> = std::fs::read_dir(dir.join("Applications")).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, vec![std::ffi::OsString::from("mtzdVoxel.app")], "no staging folder left");

        // A zip without the app changes nothing.
        let mut empty = std::io::Cursor::new(Vec::new());
        zip::ZipWriter::new(&mut empty).finish().unwrap();
        assert!(install_app(&app, empty.get_ref()).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
