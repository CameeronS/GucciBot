//! What the home calls this phone in its list of devices.

/// Such as "Google Pixel 9" or "iPhone".
pub fn of_this_phone() -> String {
    found().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| "Phone".into())
}

#[cfg(target_os = "android")]
fn found() -> Option<String> {
    let read = |name: &std::ffi::CStr| {
        let mut value = [0u8; libc::PROP_VALUE_MAX as usize];
        // SAFETY: the name ends with a zero, and the system writes at most PROP_VALUE_MAX bytes with one at the end.
        let length = unsafe { libc::__system_property_get(name.as_ptr(), value.as_mut_ptr().cast()) };
        String::from_utf8(value[..usize::try_from(length).ok()?].to_vec()).ok()
    };
    Some(full(&read(c"ro.product.manufacturer")?, &read(c"ro.product.model")?))
}

/// The system only gives a phone's own name to apps with a special right, so it's the kind.
#[cfg(target_os = "ios")]
fn found() -> Option<String> {
    // SAFETY: `uname` fills in the names, each with a zero at its end.
    let machine = unsafe {
        let mut names = std::mem::zeroed::<libc::utsname>();
        (libc::uname(&mut names) == 0).then(|| std::ffi::CStr::from_ptr(names.machine.as_ptr()).to_string_lossy().into_owned())?
    };
    Some(if machine.starts_with("iPad") { "iPad" } else { "iPhone" }.into())
}

#[cfg(desktop)]
fn found() -> Option<String> {
    None
}

/// The maker and the model, unless the model already says who made it.
#[cfg_attr(not(target_os = "android"), allow(dead_code, reason = "only Android gives them apart"))]
fn full(maker: &str, model: &str) -> String {
    let (maker, model) = (maker.trim(), model.trim());
    if model.to_lowercase().starts_with(&maker.to_lowercase()) {
        return model.into();
    }
    let mut letters = maker.chars();
    let maker: String = letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect();
    format!("{maker} {model}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_the_maker_once() {
        assert_eq!(full("samsung", "SM-S921B"), "Samsung SM-S921B");
        assert_eq!(full("Google", "Pixel 9"), "Google Pixel 9");
        assert_eq!(full("OnePlus", "OnePlus 12"), "OnePlus 12");
        assert_eq!(full("", "Pixel 9"), "Pixel 9");
    }
}
