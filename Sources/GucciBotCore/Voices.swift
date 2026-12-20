import Foundation

/// The voices Phonon comes with, sorted the way its makers list them, because a name alone doesn't tell
/// a bot how it sounds: https://huggingface.co/gradium/phonon-voices
public enum Voices {
    public static let americanWomen = ["Zoey", "Juniper", "Everly", "Harper", "Hadley", "Delia", "Marlowe", "Brooklyn"]
    public static let americanMen = ["Easton", "Micah", "Trevor", "Russell", "Preston", "Miles", "Sterling"]
    public static let britishWomen = ["Maeve", "Freya", "Pippa", "Elodie-Rose", "Imogen", "Lottie", "Bryony", "Tilly"]
    public static let britishMen = ["Alfie", "Hugh", "Edwin", "Spencer", "Toby", "Teddy", "Reuben"]
    public static let characters = [
        "Azgorath", "Captain Silas Blackwater", "Fairy Godmother", "Fennick the Young Elf", "Grub the Ogre", "Master Aldric",
        "Morwenna of the Deep", "Old Mortlake", "Sir Bramwell", "The Snow Queen", "The Thing Under the Stairs", "Vyrmathrax the Ancient",
    ]
    public static let all = americanWomen + americanMen + britishWomen + britishMen + characters

    /// The voice with this name, however the bot wrote it.
    public static func named(_ name: String) -> String? {
        all.first { $0.compare(name, options: [.caseInsensitive, .diacriticInsensitive]) == .orderedSame }
    }
}
