import Testing
@testable import GucciBotCore

@Suite struct PendingTests {
    private func two() -> Pending<String> {
        var news = Pending<String>()
        news.add("pstack is done")
        news.add("login is done")
        return news
    }

    @Test func newsTalkedOverBeforeItMadeASoundIsToldAgainFirst() {
        var news = two()
        news.written(aloud: true)
        news.stopped(heard: false)
        #expect(news.waiting == ["pstack is done", "login is done"])
    }

    @Test func newsThatWasHeardIsNotRepeated() {
        var news = two()
        news.written(aloud: true)
        news.stopped(heard: true)
        news.stopped(heard: false)
        #expect(news.waiting == ["login is done"])
    }

    @Test func newsThatIsOnlyShownCountsOnceWritten() {
        var news = two()
        news.written(aloud: false)
        news.stopped(heard: false)
        #expect(news.waiting == ["login is done"])
    }

    @Test func newsInterruptedBeforeItWasWrittenStillWaits() {
        var news = two()
        news.stopped(heard: false)
        #expect(news.waiting == ["pstack is done", "login is done"])
    }

    @Test func onlyTheAnswerThatWasWrittenGoes() {
        var answers = two()
        answers.written(aloud: true) { $0.hasPrefix("login") }
        answers.stopped(heard: true)
        #expect(answers.waiting == ["pstack is done"])
    }
}
