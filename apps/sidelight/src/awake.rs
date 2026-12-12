//! Keeping the computer awake while a renewal is due and not yet done (docs/refresh-from-anywhere.md).
//! Only with refresh from anywhere on, and only on mains power.

/// Hold the computer awake only while all three are true.
pub fn should_hold(remote_on: bool, due_unrenewed: bool, on_mains: bool) -> bool {
    remote_on && due_unrenewed && on_mains
}

/// Keeps the computer from idle sleep until dropped.
pub struct KeepAwake {
    #[cfg(target_os = "macos")]
    id: u32,
    #[cfg(windows)]
    stop: Option<std::sync::mpsc::Sender<()>>,
    #[cfg(target_os = "linux")]
    child: std::process::Child,
}

#[cfg(target_os = "macos")]
mod mac {
    use core_foundation::base::{CFRelease, CFTypeRef, TCFType};
    use core_foundation::string::{CFString, CFStringRef};

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        pub fn IOPMAssertionCreateWithName(
            kind: CFStringRef,
            level: u32,
            name: CFStringRef,
            id: *mut u32,
        ) -> i32;
        pub fn IOPMAssertionRelease(id: u32) -> i32;
        fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
        fn IOPSGetProvidingPowerSourceType(snapshot: CFTypeRef) -> CFStringRef;
    }

    pub fn on_mains() -> bool {
        unsafe {
            let snapshot = IOPSCopyPowerSourcesInfo();
            if snapshot.is_null() {
                return true; // no power-source information: a desktop Mac
            }
            let kind = IOPSGetProvidingPowerSourceType(snapshot);
            let mains =
                !kind.is_null() && CFString::wrap_under_get_rule(kind).to_string() == "AC Power";
            CFRelease(snapshot);
            mains
        }
    }

    pub fn hold() -> Option<u32> {
        let kind = CFString::new("PreventUserIdleSystemSleep");
        let name = CFString::new("Sidelight is renewing apps");
        let mut id = 0u32;
        let r = unsafe {
            IOPMAssertionCreateWithName(
                kind.as_concrete_TypeRef(),
                255,
                name.as_concrete_TypeRef(),
                &mut id,
            )
        };
        (r == 0).then_some(id)
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    pub fn on_mains() -> bool {
        power_supplies(Path::new("/sys/class/power_supply"))
    }

    /// A battery whose scope is Device belongs to a wireless mouse, keyboard or controller, not the computer.
    pub(super) fn power_supplies(folder: &Path) -> bool {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let read =
                |name: &str| std::fs::read_to_string(entry.path().join(name)).unwrap_or_default();
            if read("type").trim() == "Battery"
                && read("scope").trim() != "Device"
                && read("status").trim() == "Discharging"
            {
                return false;
            }
        }
        true
    }

    /// The lock lasts while `cat` reads a pipe from Sidelight, so it ends with Sidelight however that ends, a crash
    /// or `process::exit` included.
    pub fn hold() -> Option<Child> {
        let mut child = Command::new("systemd-inhibit")
            .args([
                "--what=idle:sleep",
                "--who=Sidelight",
                "--why=Sidelight is renewing apps",
                "cat",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        std::thread::sleep(std::time::Duration::from_millis(100));
        match child.try_wait().ok()? {
            None => Some(child),
            Some(_) => None,
        }
    }
}

/// True on mains power (or when the computer has no battery).
pub fn on_mains() -> bool {
    #[cfg(target_os = "macos")]
    {
        mac::on_mains()
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
        unsafe { GetSystemPowerStatus(&mut status) == 0 || status.ACLineStatus != 0 }
    }
    #[cfg(target_os = "linux")]
    {
        linux::on_mains()
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        true
    }
}

impl KeepAwake {
    pub fn hold() -> Option<KeepAwake> {
        #[cfg(target_os = "macos")]
        {
            let id = mac::hold()?;
            log::info!("Keeping the computer awake until the due apps are renewed");
            Some(KeepAwake { id })
        }
        #[cfg(windows)]
        {
            // SetThreadExecutionState holds only while its thread lives: a thread of its own.
            use windows_sys::Win32::System::Power::{
                ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
            };
            let (stop, wait) = std::sync::mpsc::channel::<()>();
            std::thread::spawn(move || {
                unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
                let _ = wait.recv();
                unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
            });
            log::info!("Keeping the computer awake until the due apps are renewed");
            Some(KeepAwake { stop: Some(stop) })
        }
        #[cfg(target_os = "linux")]
        {
            let child = linux::hold()?;
            log::info!("Keeping the computer awake until the due apps are renewed");
            Some(KeepAwake { child })
        }
        #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
        {
            None
        }
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        unsafe {
            mac::IOPMAssertionRelease(self.id);
        }
        #[cfg(windows)]
        drop(self.stop.take());
        #[cfg(target_os = "linux")]
        {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        log::info!("The computer may sleep again");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_only_when_on_due_and_on_mains() {
        for remote_on in [false, true] {
            for due in [false, true] {
                for mains in [false, true] {
                    assert_eq!(
                        should_hold(remote_on, due, mains),
                        remote_on && due && mains,
                        "{remote_on} {due} {mains}"
                    );
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_power_supplies() {
        let base =
            std::env::temp_dir().join(format!("sidelight-power-test-{}", uuid::Uuid::new_v4()));
        let battery = base.join("BAT0");
        std::fs::create_dir_all(&battery).unwrap();
        std::fs::write(battery.join("type"), "Battery\n").unwrap();
        std::fs::write(battery.join("status"), "Charging\n").unwrap();
        let mouse = base.join("hidpp_battery_0");
        std::fs::create_dir_all(&mouse).unwrap();
        std::fs::write(mouse.join("type"), "Battery\n").unwrap();
        std::fs::write(mouse.join("scope"), "Device\n").unwrap();
        std::fs::write(mouse.join("status"), "Discharging\n").unwrap();
        assert!(linux::power_supplies(&base));
        std::fs::write(battery.join("status"), "Discharging\n").unwrap();
        assert!(!linux::power_supplies(&base));
        std::fs::remove_dir_all(&base).unwrap();
        assert!(linux::power_supplies(&base));
    }

    /// The real assertion or inhibitor lock: `cargo test -p sidelight awake -- --ignored --nocapture`.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    #[ignore]
    fn holds_and_lets_go() {
        let listed = || {
            #[cfg(target_os = "macos")]
            {
                let out = std::process::Command::new("pmset")
                    .args(["-g", "assertions"])
                    .output()
                    .unwrap();
                String::from_utf8_lossy(&out.stdout).contains("Sidelight is renewing apps")
            }
            #[cfg(target_os = "linux")]
            {
                let out = std::process::Command::new("systemd-inhibit")
                    .arg("--list")
                    .output()
                    .unwrap();
                String::from_utf8_lossy(&out.stdout).contains("Sidelight is renewing apps")
            }
        };
        println!("on mains: {}", on_mains());
        let hold = KeepAwake::hold().expect("held");
        assert!(listed());
        drop(hold);
        assert!(!listed());
    }
}
