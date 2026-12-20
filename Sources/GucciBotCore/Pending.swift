/// Things the user didn't ask for but should hear, such as news. Each one waits until it has really
/// reached them: being written isn't enough, because they may talk over it before it makes a sound.
public struct Pending<Item> {
    public private(set) var waiting: [Item] = []
    /// Written, but not a word of it has been heard yet as far as we know.
    private var unheard: Item?

    public init() {}

    public mutating func add(_ item: Item) { waiting.append(item) }

    public mutating func removeAll(where matches: (Item) -> Bool = { _ in true }) {
        waiting.removeAll(where: matches)
        if let item = unheard, matches(item) { unheard = nil }
    }

    /// The bot has put the first match into words. Those are on screen now, but `aloud` they still have to be heard.
    public mutating func written(aloud: Bool, where matches: (Item) -> Bool = { _ in true }) {
        guard let index = waiting.firstIndex(where: matches) else { return }
        let item = waiting.remove(at: index)
        unheard = aloud ? item : nil
    }

    /// Talking stopped. What nobody heard goes back to the front of the line.
    public mutating func stopped(heard: Bool) {
        if !heard, let unheard { waiting.insert(unheard, at: 0) }
        unheard = nil
    }
}
