import SwiftUI
import T3BotCore

/// The list of bots beside the conversation. Picking one puts you through to it.
struct BotList: View {
    @ObservedObject var bot: Bot
    @Binding var isMaking: Bool
    @State private var leaving: Profile?

    var body: some View {
        List(selection: Binding(get: { bot.roster.currentId }, set: { if let id = $0 { bot.switchTo(id) } })) {
            ForEach(bot.roster.bots) { one in
                HStack(spacing: 10) {
                    Face(mood: one.id == bot.roster.currentId ? bot.mood : .awake, icon: bot.icons[one.id], color: one.faceColor)
                        .frame(width: 34)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(one.name).fontWeight(.medium).lineLimit(1)
                        if !one.job.isEmpty { Text(one.job).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
                    }
                }
                .padding(.vertical, 3)
                .accessibilityElement(children: .combine)
                .contextMenu { Button("Delete…", role: .destructive) { leaving = one }.disabled(bot.roster.bots.count < 2) }
                .tag(one.id)
            }
        }
        .disabled(!bot.isUsable)
        .safeAreaInset(edge: .bottom) {
            Button { isMaking = true } label: { Label("New Bot", systemImage: "plus").frame(maxWidth: .infinity) }
                .controlSize(.large).padding(12).disabled(!bot.isUsable)
        }
        .confirmationDialog(
            "Delete \(leaving?.name ?? "this bot")?", isPresented: Binding(get: { leaving != nil }, set: { if !$0 { leaving = nil } }),
            presenting: leaving
        ) { one in
            Button("Delete", role: .destructive) { bot.delete(one.id) }
        } message: { _ in Text("This can't be undone. Its conversation stays in T3 Code's archive.") }
    }
}

struct NewBotForm: View {
    @ObservedObject var bot: Bot
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var job = ""
    @State private var voice = ""

    var body: some View {
        Form {
            Section("New Bot") {
                TextField("Name", text: $name)
                TextField("What it does", text: $job, prompt: Text("Help me plan dinner"), axis: .vertical).lineLimit(2...5)
                Picker("Voice", selection: $voice) {
                    Text("Pick one for me").tag("")
                    ForEach(bot.voices, id: \.self) { Text($0).tag($0) }
                }
                if isTaken { Text("You already have a bot with that name.").font(.callout).foregroundStyle(.red) }
            }
        }
        .formStyle(.grouped)
        .frame(width: 400)
        .fixedSize(horizontal: false, vertical: true)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
            ToolbarItem(placement: .confirmationAction) {
                Button("Create") {
                    if let new = bot.make(name, job: job, voice: voice.isEmpty ? nil : voice) { bot.switchTo(new) }
                    dismiss()
                }
                .disabled(Look.tidy(name).isEmpty || isTaken)
            }
        }
    }

    private var isTaken: Bool { bot.roster.named(Look.tidy(name)) != nil }
}
