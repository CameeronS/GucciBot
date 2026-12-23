//! The voices Phonon comes with, sorted the way its makers list them, because a name alone doesn't tell
//! a bot how it sounds: https://huggingface.co/gradium/phonon-voices

use crate::roster::plain;

pub const AMERICAN_WOMEN: &[&str] = &["Zoey", "Juniper", "Everly", "Harper", "Hadley", "Delia", "Marlowe", "Brooklyn"];
pub const AMERICAN_MEN: &[&str] = &["Easton", "Micah", "Trevor", "Russell", "Preston", "Miles", "Sterling"];
pub const BRITISH_WOMEN: &[&str] = &["Maeve", "Freya", "Pippa", "Elodie-Rose", "Imogen", "Lottie", "Bryony", "Tilly"];
pub const BRITISH_MEN: &[&str] = &["Alfie", "Hugh", "Edwin", "Spencer", "Toby", "Teddy", "Reuben"];
pub const CHARACTERS: &[&str] = &[
    "Azgorath",
    "Captain Silas Blackwater",
    "Fairy Godmother",
    "Fennick the Young Elf",
    "Grub the Ogre",
    "Master Aldric",
    "Morwenna of the Deep",
    "Old Mortlake",
    "Sir Bramwell",
    "The Snow Queen",
    "The Thing Under the Stairs",
    "Vyrmathrax the Ancient",
];

pub fn all() -> impl Iterator<Item = &'static str> {
    [AMERICAN_WOMEN, AMERICAN_MEN, BRITISH_WOMEN, BRITISH_MEN, CHARACTERS].into_iter().flatten().copied()
}

/// The voice with this name, however the bot wrote it.
pub fn named(name: &str) -> Option<&'static str> {
    let name = plain(name);
    all().find(|voice| plain(voice) == name)
}

/// The one of these that sounds most like this voice, which may be the voice itself. None when there are none.
pub fn nearest<'a>(name: &str, known: &'a [String]) -> Option<&'a str> {
    // Each group, and the one to look in after it.
    let alike = [
        [AMERICAN_WOMEN, BRITISH_WOMEN],
        [BRITISH_WOMEN, AMERICAN_WOMEN],
        [AMERICAN_MEN, BRITISH_MEN],
        [BRITISH_MEN, AMERICAN_MEN],
        [CHARACTERS, BRITISH_MEN],
    ];
    let one_of = |group: &[&str]| known.iter().find(|it| group.contains(&it.as_str()));
    let same = known.iter().find(|it| *it == name);
    let groups = || alike.iter().find(|[own, _]| own.contains(&name));
    same.or_else(|| groups()?.iter().find_map(|group| one_of(group))).or(known.first()).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_voice_has_one_that_sounds_like_it() {
        let known = ["Harper", "Alfie", "Zoey"].map(String::from);
        let nearest = |name| nearest(name, &known).unwrap();
        assert_eq!(
            ["Zoey", "Juniper", "Maeve", "Hugh", "Micah", "Old Mortlake", "Nobody"].map(nearest),
            ["Zoey", "Harper", "Harper", "Alfie", "Alfie", "Alfie", "Harper"]
        );
        assert_eq!(super::nearest("Zoey", &[]), None);
    }
}
