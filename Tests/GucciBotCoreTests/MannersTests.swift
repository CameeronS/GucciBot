import Testing
@testable import GucciBotCore

@Test func pausesMidSentenceAreNotTheEnd() {
    for text in ["Can you check the", "Start a thread and.", "So", "Um just", "I want, um", ""] { #expect(Manners.soundsUnfinished(text)) }
    for text in ["What's running?", "Yeah.", "Tell Bot Builder to stop!"] { #expect(!Manners.soundsUnfinished(text)) }
}

@Test func nodsAndEchoesDoNotInterrupt() {
    for text in ["Mm. Yeah.", "Okay.", "Mm-hmm. Yeah, right.", ""] { #expect(!Manners.isCuttingIn(text)) }
    for text in ["Stop.", "Yeah, but wait.", "No.", "Yeah, do that now.", "Don't."] { #expect(Manners.isCuttingIn(text)) }
    #expect(Manners.isCuttingIn("Wait.") && Manners.isCuttingIn("Can you also") && !Manners.isCuttingIn("Old Martyr"))
    let spoken = "I started a thread called Fix login bug, using Codex."
    #expect(Manners.isEcho("a thread called fixed login bug", of: spoken) && Manners.isEcho("Codex.", of: spoken))
    #expect(Manners.isEcho("Old Merritt", of: "Old Marit kept the light.") && !Manners.isEcho("No.", of: "In an hour."))
    #expect(!Manners.isEcho("Stop.", of: spoken) && !Manners.isEcho("No, use Claude for that thread", of: spoken))
}
