//! Linux's update: a new AppImage, checked for its format, swapped in where this one is, and opened
//! again once this one has quit.

use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use super::{NEW, OLD, UpdateError};

/// Whether `appimage` is a type 2 AppImage for this processor. The release's checksum has already
/// shown the download arrived unchanged; this keeps another file offered by mistake out.
pub fn check(appimage: &Path) -> Result<(), UpdateError> {
    let bad = |why: &str| UpdateError::NotSidelight(why.into());
    let mut header = [0; 64];
    fs::File::open(appimage)
        .and_then(|mut f| f.read_exact(&mut header))
        .map_err(|_| bad("too short"))?;
    if header[..4] != b"\x7fELF"[..] || header[4] != 2 || header[5] != 1 {
        return Err(bad("not a 64-bit Linux program"));
    }
    if header[8..11] != b"AI\x02"[..] {
        return Err(bad("not a type 2 AppImage"));
    }
    let kind = u16::from_le_bytes([header[16], header[17]]);
    if kind != 2 && kind != 3 {
        return Err(bad("not a program"));
    }
    let machine = u16::from_le_bytes([header[18], header[19]]);
    let expected = if cfg!(target_arch = "x86_64") {
        62
    } else if cfg!(target_arch = "aarch64") {
        183
    } else {
        machine
    };
    match machine == expected {
        true => Ok(()),
        false => Err(bad("for another processor")),
    }
}

fn suffixed(path: &Path, ending: &str) -> std::path::PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(ending);
    path.with_file_name(name)
}

/// Swaps `new` in for `appimage` through names beside it; if the second step fails, the old one
/// goes back. Linux lets the running program be renamed away.
pub fn put_in_place(new: &Path, appimage: &Path) -> Result<(), UpdateError> {
    let replacing = |e: std::io::Error| UpdateError::Replacing(e.to_string());
    let (newer, old) = (suffixed(appimage, NEW), suffixed(appimage, OLD));
    let _ = fs::remove_file(&newer);
    fs::copy(new, &newer).map_err(replacing)?;
    let made_executable = fs::set_permissions(&newer, fs::Permissions::from_mode(0o755));
    if let Err(e) = made_executable {
        let _ = fs::remove_file(&newer);
        return Err(replacing(e));
    }
    let _ = fs::remove_file(&old);
    fs::rename(appimage, &old).map_err(replacing)?;
    if let Err(e) = fs::rename(&newer, appimage) {
        let _ = fs::rename(&old, appimage);
        return Err(replacing(e));
    }
    if let Err(e) = fs::remove_file(&old) {
        log::warn!("The old AppImage wasn't removed: {e}");
    }
    Ok(())
}

/// Opens `program` once the process `pid` (this one) has gone, from a shell of its own.
pub fn open_once_gone(pid: u32, program: &Path) -> std::io::Result<()> {
    let wait = r#"i=0; while kill -0 "$1" 2>/dev/null && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done; shift; exec "$@""#;
    Command::new("/bin/sh")
        .args(["-c", wait, "sh", &pid.to_string()])
        .arg(program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}
