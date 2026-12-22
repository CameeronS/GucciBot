//! What the Swift app kept in UserDefaults, so this app can take over from it. Only read, never changed, so the
//! user can go back to the Swift app.

use objc2::{rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSData, NSDictionary, NSNumber, NSString, NSUserDefaults};
use serde_json::{Map, Value};

/// The app's identifier, the Swift app's too.
pub const DOMAIN: &str = "dev.guccibot.app";
/// The identifier from when the app was T3Bot, which settings may still be saved under.
const OLD_DOMAIN: &str = "dev.t3bot.app";

pub struct Saved(Retained<NSDictionary<NSString, AnyObject>>);

/// What was saved under the app's identifier, or else under its old one.
pub fn saved() -> Option<Saved> {
    Saved::read(DOMAIN).or_else(|| Saved::read(OLD_DOMAIN))
}

impl Saved {
    /// Nothing when nothing was saved under this name.
    pub fn read(domain: &str) -> Option<Self> {
        NSUserDefaults::standardUserDefaults().persistentDomainForName(&NSString::from_str(domain)).map(Self)
    }

    /// The same, from a file such as `defaults export` writes, so tests needn't write any. Those are in `home`.
    #[cfg(test)]
    #[allow(dead_code)]
    pub fn open(file: &std::path::Path) -> Option<Self> {
        let path = NSString::from_str(&file.to_string_lossy());
        // SAFETY: Whatever its values are, the keys of a dictionary in a property list are strings.
        let saved = unsafe { objc2_foundation::NSMutableDictionary::<NSString, AnyObject>::dictionaryWithContentsOfFile(&path) };
        saved.map(|saved| Self(Retained::into_super(saved)))
    }

    /// What this app can use. What was kept as data is JSON, and any that isn't is left out.
    pub fn settings(&self) -> Map<String, Value> {
        let json = |key| Some((key, serde_json::from_slice(&self.data(key)?).ok()?));
        let data = ["bots", "hotkey", "watches"].into_iter().filter_map(json);
        let texts = ["name", "voice", "model", "thread", "group"];
        let texts = texts.into_iter().filter_map(|key| Some((key, self.text(key)?.into())));
        let numbers = ["replyPause", "speaksUp", "showInMenuBar"];
        let numbers = numbers.into_iter().filter_map(|key| Some((key, self.number(key)?.into())));
        data.chain(texts).chain(numbers).map(|(key, value): (&str, Value)| (key.into(), value)).collect()
    }

    fn get(&self, key: &str) -> Option<Retained<AnyObject>> {
        self.0.objectForKey(&NSString::from_str(key))
    }

    fn data(&self, key: &str) -> Option<Vec<u8>> {
        Some(self.get(key)?.downcast::<NSData>().ok()?.to_vec())
    }

    fn text(&self, key: &str) -> Option<String> {
        Some(self.get(key)?.downcast::<NSString>().ok()?.to_string())
    }

    /// Also a yes or no, as 1 or 0.
    fn number(&self, key: &str) -> Option<f64> {
        Some(self.get(key)?.downcast::<NSNumber>().ok()?.doubleValue())
    }
}

/// Where the user left the call bar: its bottom left corner, the way AppKit counts from the bottom of the main screen.
pub fn call_bar() -> Option<(f64, f64)> {
    let spot = saved()?.text("callBarPosition")?;
    let (x, y) = spot.trim_matches(['{', '}']).split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}
