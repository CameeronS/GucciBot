use std::{ffi::OsString, io};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "GucciBot";

fn command() -> io::Result<OsString> {
    let mut value = OsString::from("\"");
    value.push(std::env::current_exe()?);
    value.push("\"");
    Ok(value)
}

pub fn enabled() -> bool {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN);
    key.and_then(|key| key.get_value::<OsString, _>(NAME)).is_ok_and(|value| command().is_ok_and(|path| path == value))
}

pub fn set(on: bool) -> Result<(), String> {
    let update = || {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN)?;
        if on {
            key.set_value(NAME, &command()?)
        } else {
            match key.delete_value(NAME) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            }
        }
    };
    update().map_err(|e| format!("Couldn't change launch at login. {e}"))
}
