import Foundation
import Testing
@testable import GucciBotCore

@Test func newBotsLookAndSoundDifferent() throws {
    var first = Profile(id: "first", name: "Overlord", voice: "Zoey")
    first.model = "claudeAgent/x"
    var roster = Roster(first)
    let max = roster.add(name: "Max", job: "Cook", voices: ["Alfie", "Zoey"])
    let zed = roster.add(name: "Zed", voices: ["Alfie", "Zoey"])
    #expect(max.voice == "Alfie" && max.model == "claudeAgent/x")
    #expect(Set(roster.bots.map(\.color)).count == 3)
    #expect(roster.current.id == "first" && roster.others.map(\.name) == ["Max", "Zed"])
    #expect(roster.named("max")?.id == max.id && roster.named("Ma") == nil)
    roster.choose(zed.id)
    #expect(try JSONDecoder().decode(Roster.self, from: JSONEncoder().encode(roster)) == roster)
    roster.remove(zed.id)
    #expect(roster.current.id == "first")
    roster.remove(max.id)
    roster.remove("first")
    #expect(roster.bots.map(\.id) == ["first"])
}

@Test func ordersForBots() {
    #expect(Order.read("(new bot Chef Max: Help the user cook, quickly)\n(icon https://a.b/c.svg)\n(switch Chef Max)\nHere's Max.", final: true)
        == .init(speech: "Here's Max.", orders: [
            .create(name: "Chef Max", job: "Help the user cook, quickly"), .icon("https://a.b/c.svg"), .switch("Chef Max"),
        ]))
    #expect(Order.read("(new bot Zed) Made it.", final: true) == .init(speech: "Made it.", orders: [.create(name: "Zed", job: "")]))
    #expect(Order.read("(job Plan trips: cheap ones)\nOkay.", final: true).orders == [.job("Plan trips: cheap ones")])
    #expect(Order.read("(new bot Max: Help the", final: false).speech.isEmpty)
}

/// The floating bar names the bot again as soon as it answers for itself, without waiting for "(back)".
@Test(arguments: [
    ("Thanks, man. We're cooking.", true),
    ("(send Potato)\nPlease fix the voice bug.", true),
    ("(watch t1)\nI'll tell you when it's done.", true),
    ("(tell t1)\nMake the button bigger.", false),
    ("Sure.\n(tell t1)\nMake the button bigger.", false),
    ("(tell t1)", false),
    ("(not for me)", false),
    ("", false),
])
func onlyAnAnswerOfItsOwnBringsTheUserBackToTheBot(reply: String, isOwn: Bool) {
    let outcome = Brain.Outcome(text: reply, status: "completed", orders: Order.read(reply, final: true).orders)
    #expect(outcome.isForBot == isOwn)
}

@Test func aNewJobIsTaughtAgain() {
    #expect(Brain.lesson(job: "Cook") != Brain.lesson(job: ""))
    #expect(Brain.instructions(job: "Plan dinner").contains("Plan dinner"))
    #expect(Brain.instructions(job: "").hasSuffix("Reply now with only: Ready."))
}

@Test func messagesBetweenBots() {
    #expect(Order.read("(send Dr. Eggbot)\nHow many eggs?\nThanks.\n(send Max) Hi.", final: true).orders
        == [.send(to: "Dr. Eggbot", "How many eggs?\nThanks."), .send(to: "Max", "Hi.")])
    #expect(Order.read("(send Max)\nHow many", final: false) == .init(isPassingOn: true))
    let lines = Brain.lines([
        .init(role: "user", runId: "1", text: "[Message from another bot]\nOverlord: Eggs: how many?\n\n[Your name]\nMax"),
        .init(role: "assistant", runId: "1", text: "Two."),
        .init(role: "user", runId: "2", text: "[Answer from another bot]\nZed answered your message."),
        .init(role: "assistant", runId: "2", text: "Zed says hi."),
    ])
    #expect(lines.map(\.text) == ["Overlord sent: “Eggs: how many?”", "Two. Zed says hi."])
}

@Test func workABotStartsGoesWithItsProject() {
    let bots = Shelf.Group(id: "b", name: "Bots"), potato = Shelf.Group(id: "p", name: "Potato")
    let app = Shelf.Group(id: "a", name: "GucciBot"), side = Shelf.Group(id: "s", name: "Side")
    func thread(_ id: String, _ group: Shelf.Group?, by: String = "agent", at: String = "2026-12-17T15:14:36.254Z") -> Shelf.Started {
        .init(threadId: id, projectId: "x", createdBy: by, createdAt: at, group: group)
    }
    let all = [thread("1", bots), thread("2", potato), thread("3", app), thread("4", nil), thread("5", side),
               thread("6", app), thread("7", bots, by: "user"), thread("8", bots, at: "2026-12-17T14:00:00.000Z")]
    let since = try! Date("2026-12-17T15:00:00Z", strategy: .iso8601)
    #expect(Shelf.strays(all, group: "b", bots: ["Potato"], after: since).map(\.threadId) == ["1", "2"])
    #expect(Shelf.home(all, group: "b", bots: ["Potato"]) == app)
    #expect(Shelf.home([thread("1", bots), thread("4", nil)], group: "b", bots: []) == nil)
}

@Test func anOrderToDeleteBots() {
    #expect(Order.read("(delete Dr. Eggbot)\n(delete Max) Sure.", final: true)
        == .init(speech: "Sure.", orders: [.delete("Dr. Eggbot"), .delete("Max")]))
    #expect(Order.read("(delete Ma", final: false).speech.isEmpty)
    #expect(Order.read("(send Max)\nThanks.\n(delete Chef)", final: true).orders == [.send(to: "Max", "Thanks."), .delete("Chef")])
    #expect(Brain.instructions(job: "").contains("(delete NAME)"))
}

@Suite struct DeletionTests {
    private func deletion(_ names: String...) -> Deletion {
        .init(of: names.map { .init(name: $0, voice: "Zoey") }, by: "first")
    }

    @Test(arguments: ["Yes.", "yes", "Yes, please.", "Yes, delete Max and Chef.", "Yeah, delete them both.", "Um, yes.", "Yep, do it.",
                      "Go ahead and delete them.", "Do it.", "Sure, go for it.", "Okay, please do."])
    func aClearYes(_ words: String) { #expect(deletion("Max", "Chef").answer(words) == .yes) }

    /// A noise often comes through as one of these, and the bot's own question could come back as an echo.
    @Test(arguments: ["Yeah.", "Okay. Yeah.", "Mm-hmm, sure.", "Delete Max and Chef.", "Uh.", "Oh, please.", "Okay, go.", "Huh, delete Max and Chef."])
    func tooVague(_ words: String) { #expect(deletion("Max", "Chef").answer(words) == .unclear) }

    @Test(arguments: ["", "No.", "No, don't do it.", "Yes, but keep Max.", "Yes, delete Max.", "Yes, only Chef.", "Yes?", "Do not delete them.",
                      "Yes, delete Zed.", "Wait, yes or no?", "Yeah, so what's the weather?", "Okay, that's it, stop."])
    func notAYes(_ words: String) { #expect(deletion("Max", "Chef").answer(words) == .other) }

    @Test func namesOfSeveralWords() {
        #expect(deletion("Chef Max", "Chef Zed").answer("Yes, delete Chef Max.") == .other)
        #expect(deletion("Chef Max", "Chef Zed").answer("Yes, delete Chef Max and Chef Zed.") == .yes)
        #expect(deletion("Dr. Eggbot").answer("Yes, delete Eggbot.") == .yes)
        #expect(deletion("Chef", "Chef Max").answer("Yes, delete Chef Max.") == .other)
        #expect(deletion("Chef", "Max", "Zed").answer("Yes, both.") == .other)
    }

    /// A bot's name can also be a no. When it's not clear which one they mean, the answer must not be yes.
    @Test(arguments: [
        ("Dr. No", "Okay, no, please."), ("Dr. No", "No."), ("Dr. No", "Yes... no."), ("Dr. No", "No, don't delete Dr. No."),
        ("Dr. No", "Yes, delete Dr. No. No!"), ("Dr. No", "Yes, no, delete Dr. No."), ("Keep", "Yes, keep them."), ("Keep", "Keep."),
        ("Keep Max", "Yes, keep Max."), ("Not", "Yes, do not delete it."), ("Do Not", "Yes, do not delete that bot."),
        ("Never mind", "Okay, never mind, thanks. Please."), ("Don't", "Okay, don’t do it, please."), ("Don’t", "Yes, don't."),
        ("Wait", "Yes, wait."), ("Stop", "Go ahead and stop."), ("Cancel", "Okay, cancel that, please."), ("But", "Yes, but."),
        ("Leave", "Yes, leave them."), ("Nah", "Okay, nah, please."), ("Max, Stop", "Yes, stop. Delete Max."),
    ])
    func aNoThatIsAlsoAName(name: String, words: String) { #expect(deletion(name).answer(words) == .other) }

    /// They may have changed their mind half way, so the bot asks for a plain yes.
    @Test(arguments: [
        ("Stop", "Yes, delete. Stop!"), ("Stop", "Yes, delete, stop."), ("Stop", "Yes, delete... Stop."), ("Wait", "Yes, delete wait."),
        ("wait", "Yes, delete wait."), ("No", "Sure, delete\nNo"), ("Never mind", "Yes, delete never mind."), ("Dr. No", "Yes, delete dr no"),
        ("Keep", "YES DELETE KEEP"),
    ])
    func aNameThatMayBeANo(name: String, words: String) { #expect(deletion(name).answer(words) == .unclear) }

    @Test(arguments: ["Dr. No", "Keep", "Not", "Never mind", "Don't", "Don’t", "Wait", "Stop", "Cancel", "But"])
    func aNameThatIsWrittenLikeInTheQuestion(name: String) {
        #expect(deletion(name).answer("Yes, delete \(name).") == .yes)
        #expect(deletion(name).answer("Okay, please remove \(name)") == .yes)
        #expect(deletion(name).answer("Yes.") == .yes)
        #expect(deletion(name, "Max").answer("Yes, delete \(name) and Max!") == .yes)
        #expect(deletion(name, "Max").answer("Yes, delete Max.") == .other)
        #expect(deletion(name).answer("Yes, delete \(name)?") == .other)
    }

    @Test(arguments: ["Yes？", "Yes؟", "Yes, delete Max\u{37E}", "¿Yes", "Yes⁇", "Yes⁉️", "Yes❓", "Yes?\u{FE0F}"])
    func aQuestionInAnyScript(_ words: String) { #expect(deletion("Max").answer(words) == .other) }

    @Test func theQuestionNamesEveryBotAndEndsWithIt() {
        #expect(deletion("Max", "Chef", "Zed").question.last == "Should I delete Max, Chef, and Zed?")
    }
}
