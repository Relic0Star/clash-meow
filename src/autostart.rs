use std::io;

#[cfg(windows)]
use winreg::{enums::*, RegKey};

#[cfg(windows)]
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const NAME: &str = "Clash Meow";

#[cfg(windows)]
fn command(exe: &std::path::Path) -> io::Result<String> {
    let path = exe.to_str().ok_or(io::ErrorKind::InvalidData)?;
    let cmd = format!(r#""{path}" --tray"#);
    if cmd.encode_utf16().count() >= 260 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(cmd)
}

#[cfg(windows)]
fn registered(key: &RegKey, cmd: &str) -> io::Result<bool> {
    match key.get_value::<String, _>(NAME) {
        Ok(value) => Ok(value.eq_ignore_ascii_case(cmd)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(windows)]
fn update(key: &RegKey, cmd: &str, enable: bool) -> io::Result<bool> {
    if enable {
        key.set_value(NAME, &cmd)?;
    } else if registered(key, cmd)? {
        // A portable copy may have taken over since Settings was opened.
        key.delete_value(NAME)?;
    }
    registered(key, cmd)
}

#[cfg(windows)]
pub fn enabled() -> io::Result<bool> {
    let cmd = command(&std::env::current_exe()?)?;
    match RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN) {
        Ok(key) => registered(&key, &cmd),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(windows)]
pub fn set(enable: bool) -> io::Result<bool> {
    let cmd = command(&std::env::current_exe()?)?;
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN)?;
    update(&key, &cmd, enable)
}

#[cfg(not(windows))]
pub fn enabled() -> io::Result<bool> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(windows))]
pub fn set(_: bool) -> io::Result<bool> {
    enabled()
}

#[cfg(all(test, windows))]
#[test]
fn autostart_quotes_paths_and_only_removes_its_own_entry() -> io::Result<()> {
    let cmd = command(std::path::Path::new(r"C:\应用\Clash Meow\clash-meow.exe"))?;
    assert_eq!(cmd, r#""C:\应用\Clash Meow\clash-meow.exe" --tray"#);
    let root = RegKey::predef(HKEY_CURRENT_USER);
    let path = format!(r"Software\ClashMeow-Test-{}", std::process::id());
    let (key, _) = root.create_subkey(&path)?;
    assert!(!registered(&key, &cmd)?);
    assert!(update(&key, &cmd, true)?);
    assert!(registered(&root.open_subkey(&path)?, &cmd)?);
    assert!(!update(&key, "other copy", false)?);
    assert!(registered(&key, &cmd)?);
    assert!(!update(&key, &cmd, false)?);
    drop(key);
    root.delete_subkey(&path)
}
