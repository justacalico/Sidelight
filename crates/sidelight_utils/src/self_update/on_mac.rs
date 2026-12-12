//! The Mac's update: the app from the release's disk image, checked to be Sidelight from the same developer and
//! accepted by Gatekeeper, swapped in where this app is, and opened again once this one has quit.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::UpdateError;

/// The new app copied out of `dmg`, beside `app` (or into `work` if `app`'s folder needs a password), and checked:
/// signed whole by the same team as `app`, accepted by Gatekeeper, the same app and the version offered.
pub fn checked_copy(
    dmg: &Path,
    work: &Path,
    app: &Path,
    version: &str,
) -> Result<PathBuf, UpdateError> {
    let place = app.to_string_lossy();
    if place.contains("/AppTranslocation/") || place.starts_with("/Volumes/") && read_only(app) {
        return Err(UpdateError::MoveFirst);
    }
    let folder = app.parent().ok_or(UpdateError::MoveFirst)?;
    let new = match writable(folder) {
        true => folder.join(".Sidelight-update.app"),
        false => work.join("Sidelight.app"),
    };
    let _ = fs::remove_dir_all(&new);
    let mount = work.join("mount");
    fs::create_dir_all(&mount).map_err(|e| UpdateError::Saving(e.to_string()))?;
    run(Command::new("/usr/bin/hdiutil")
        .args([
            "attach",
            "-nobrowse",
            "-readonly",
            "-noautoopen",
            "-quiet",
            "-mountpoint",
        ])
        .arg(&mount)
        .arg(dmg))
    .map_err(UpdateError::NotSidelight)?;
    let copied = run(Command::new("/usr/bin/ditto")
        .arg(mount.join("Sidelight.app"))
        .arg(&new));
    let _ = run(Command::new("/usr/bin/hdiutil")
        .args(["detach", "-quiet", "-force"])
        .arg(&mount));
    let checked = copied
        .map_err(UpdateError::Saving)
        .and_then(|()| check(&new, app, version));
    if checked.is_err() {
        let _ = fs::remove_dir_all(&new);
    }
    checked.map(|()| new)
}

fn check(new: &Path, app: &Path, version: &str) -> Result<(), UpdateError> {
    let failed = UpdateError::NotSidelight;
    run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(new))
    .map_err(|why| failed(format!("signature: {why}")))?;
    match (team(app), team(new)) {
        (Some(ours), Some(theirs)) if ours == theirs => {}
        (None, _) => return Err(failed("this copy has no team".into())),
        _ => return Err(failed("another team".into())),
    }
    run(Command::new("/usr/sbin/spctl")
        .args(["--assess", "--type", "exec"])
        .arg(new))
    .map_err(|why| failed(format!("Gatekeeper: {why}")))?;
    let ours = read(app, "CFBundleIdentifier");
    if ours.is_none() || ours != read(new, "CFBundleIdentifier") {
        return Err(failed("another app".into()));
    }
    if read(new, "CFBundleShortVersionString").as_deref() != Some(version) {
        return Err(failed("another version".into()));
    }
    // Sidelight 1.0.0's download lacked it, and macOS won't open such an app.
    match runnable(new) {
        true => Ok(()),
        false => Err(failed("its program can't be run".into())),
    }
}

/// The app's own program, as its Info.plist names it, is marked as one that can be run.
pub fn runnable(app: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    read(app, "CFBundleExecutable").is_some_and(|name| {
        fs::metadata(app.join("Contents/MacOS").join(name))
            .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
    })
}

/// Swaps `new` in for `app`: `app` renamed out of the way, `new` into its place, and the old one removed; if the
/// second step fails, `app` goes back. A folder this user can't change asks for an administrator's password.
pub fn put_in_place(new: &Path, app: &Path, asking: &str) -> Result<(), UpdateError> {
    let folder = app.parent().ok_or(UpdateError::MoveFirst)?;
    let old = folder.join(format!(".Sidelight-old-{}.app", std::process::id()));
    if new.parent() == Some(folder) {
        fs::rename(app, &old).map_err(|e| UpdateError::Replacing(e.to_string()))?;
        if let Err(e) = fs::rename(new, app) {
            let _ = fs::rename(&old, app);
            return Err(UpdateError::Replacing(e.to_string()));
        }
        // This copy keeps running from the removed files until it quits.
        if let Err(e) = fs::remove_dir_all(&old) {
            log::warn!("The old app wasn't removed: {e}");
        }
        return Ok(());
    }
    // As root, through macOS's own password box. Paths are passed as arguments, never put into the script.
    let swap = r#"mv "$1" "$2" || exit 1
if /usr/bin/ditto "$3" "$1"; then rm -rf "$2"; else rm -rf "$1"; mv "$2" "$1"; exit 1; fi"#;
    let script = [
        "on run argv",
        "do shell script \"/bin/sh -c \" & quoted form of (item 1 of argv) & \" sh \" & quoted form of (item 2 of argv) & \" \" & quoted form of (item 3 of argv) & \" \" & quoted form of (item 4 of argv) with administrator privileges with prompt (item 5 of argv)",
        "end run",
    ];
    let mut osascript = Command::new("/usr/bin/osascript");
    for line in script {
        osascript.args(["-e", line]);
    }
    let output = osascript
        .arg(swap)
        .arg(app)
        .arg(&old)
        .arg(new)
        .arg(asking)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| UpdateError::Replacing(e.to_string()))?;
    let said = String::from_utf8_lossy(&output.stderr);
    match output.status.success() {
        true => Ok(()),
        false if said.contains("-128") => Err(UpdateError::NotAllowed), // the password box's Cancel
        false => Err(UpdateError::Replacing(said.trim().to_string())),
    }
}

/// Opens `app` once the process `pid` (this one) has gone, so its own changes don't matter. A test copy's own settings
/// folder goes with it.
pub fn open_once_gone(pid: u32, app: &Path) -> std::io::Result<()> {
    let mut open = super::once_gone(pid);
    open.arg("/usr/bin/open");
    if let Some(folder) = std::env::var_os("XDG_CONFIG_HOME") {
        let mut env = std::ffi::OsString::from("--env=XDG_CONFIG_HOME=");
        env.push(folder);
        open.arg(env);
    }
    open.arg(app).spawn().map(|_| ())
}

/// The program's answer, or why it failed (its last line of error).
fn run(command: &mut Command) -> Result<(), String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    match output.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8_lossy(&output.stderr)
            .lines()
            .last()
            .unwrap_or("failed")
            .to_string()),
    }
}

/// The team an app is signed by, as codesign reports it; none for an app signed without one.
fn team(app: &Path) -> Option<String> {
    let output = Command::new("/usr/bin/codesign")
        .args(["-d", "--verbose=2"])
        .arg(app)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let said = String::from_utf8_lossy(&output.stderr);
    let team = said
        .lines()
        .find_map(|l| l.strip_prefix("TeamIdentifier="))?;
    (team != "not set" && !team.is_empty()).then(|| team.to_string())
}

/// One text from the app's Info.plist.
fn read(app: &Path, key: &str) -> Option<String> {
    let plist = plist::Value::from_file(app.join("Contents/Info.plist")).ok()?;
    Some(plist.as_dictionary()?.get(key)?.as_string()?.to_string())
}

/// Whether this user can make files in `folder`.
fn writable(folder: &Path) -> bool {
    let probe = folder.join(format!(".sidelight-probe-{}", std::process::id()));
    let made = fs::File::create_new(&probe).is_ok();
    let _ = fs::remove_file(&probe);
    made
}

fn read_only(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.permissions().readonly())
        || !writable(path.parent().unwrap_or(path))
}
