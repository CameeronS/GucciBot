//! What the Swift app kept in UserDefaults, so this app can take over from it. Only read, never changed, so the
//! user can go back to the Swift app.

use objc2::{rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSData, NSDictionary, NSNumber, NSString, NSUserDefaults};

/// The Swift app's identifier, which this app has too. It's from when the app was T3Bot and stays: macOS ties the
/// microphone permission, the Keychain items and the login item to it.
pub const DOMAIN: &str = "dev.t3bot.app";

pub struct Saved(Retained<NSDictionary<NSString, AnyObject>>);

impl Saved {
    /// Nothing when nothing was saved under this name.
    pub fn read(domain: &str) -> Option<Self> {
        NSUserDefaults::standardUserDefaults().persistentDomainForName(&NSString::from_str(domain)).map(Self)
    }

    /// The same, from a file such as `defaults export` writes, so tests needn't write any.
    #[cfg(test)]
    pub fn open(file: &std::path::Path) -> Option<Self> {
        let path = NSString::from_str(&file.to_string_lossy());
        // SAFETY: Whatever its values are, the keys of a dictionary in a property list are strings.
        let saved = unsafe { objc2_foundation::NSMutableDictionary::<NSString, AnyObject>::dictionaryWithContentsOfFile(&path) };
        saved.map(|saved| Self(Retained::into_super(saved)))
    }

    fn get(&self, key: &str) -> Option<Retained<AnyObject>> {
        self.0.objectForKey(&NSString::from_str(key))
    }

    pub fn data(&self, key: &str) -> Option<Vec<u8>> {
        Some(self.get(key)?.downcast::<NSData>().ok()?.to_vec())
    }

    pub fn text(&self, key: &str) -> Option<String> {
        Some(self.get(key)?.downcast::<NSString>().ok()?.to_string())
    }

    /// Also a yes or no, as 1 or 0.
    pub fn number(&self, key: &str) -> Option<f64> {
        Some(self.get(key)?.downcast::<NSNumber>().ok()?.doubleValue())
    }
}

/// Where the user left the call bar: its bottom left corner, the way AppKit counts from the bottom of the main screen.
pub fn call_bar() -> Option<(f64, f64)> {
    let spot = Saved::read(DOMAIN)?.text("callBarPosition")?;
    let (x, y) = spot.trim_matches(['{', '}']).split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}
