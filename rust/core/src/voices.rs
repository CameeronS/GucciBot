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
