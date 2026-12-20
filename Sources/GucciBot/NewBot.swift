import SwiftUI
import GucciBotCore

/// The sidebar and the title menu use the same roster and confirmation dialog.
struct BotList: View {
    @ObservedObject var bot: Bot
    @Binding var isMaking: Bool
    var inSidebar = false
    @Environment(\.dismiss) private var dismiss
    @State private var leaving: Profile?

    var body: some View {
        Group {
            if inSidebar { sidebar } else { popover }
        }
        .disabled(!bot.isUsable)
        .confirmationDialog(
            "Delete \(leaving?.name ?? "this bot")?", isPresented: Binding(get: { leaving != nil }, set: { if !$0 { leaving = nil } }),
            presenting: leaving
        ) { one in
            Button("Delete", role: .destructive) { bot.delete(one.id) }
        } message: { _ in Text("This can't be undone. Its conversation stays in T3 Code's archive.") }
    }

    private var sidebar: some View {
        ScrollViewReader { reader in
            List(selection: Binding<String?>(
                get: { bot.roster.currentId },
                set: { if let id = $0 { bot.switchTo(id) } }
            )) {
                ForEach(bot.roster.bots) { profile in
                    HStack(spacing: 8) {
                        Face(mood: .awake, icon: bot.icons[profile.id], color: profile.faceColor, isStill: true)
                            .frame(width: 34, height: 34)
                        Text(profile.name).lineLimit(2).allowsTightening(true)
                            .fontWeight(profile.id == bot.roster.currentId ? .semibold : .regular)
                    }
                    .padding(.vertical, 1)
                    .tag(profile.id)
                    .help(profile.job.isEmpty ? profile.name : "\(profile.name) · \(profile.job)")
                    .contextMenu { actions(for: profile) }
                }
            }
            .accessibilityLabel("Bots")
            .listStyle(.sidebar)
            .padding(.top, 8)
            .onChange(of: bot.roster.currentId, initial: true) { _, id in reader.scrollTo(id) }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            Button { isMaking = true } label: {
                Label("New Bot", systemImage: "plus")
                    .frame(maxWidth: .infinity, minHeight: 34, alignment: .leading)
                    .padding(.horizontal, 12).contentShape(Rectangle())
            }
            .buttonStyle(BotRowStyle(selected: false))
            .keyboardShortcut("n", modifiers: [.command, .shift])
            .padding(10)
        }
    }

    private func actions(for profile: Profile) -> some View {
        Button("Delete…", role: .destructive) { leaving = profile }.disabled(bot.roster.bots.count < 2)
    }

    private var popover: some View {
        VStack(spacing: 5) {
            ScrollView {
                LazyVStack(spacing: 2) {
                    ForEach(bot.roster.bots) { profile in
                        let selected = profile.id == bot.roster.currentId
                        Button {
                            dismiss()
                            bot.switchTo(profile.id)
                        } label: {
                            HStack(spacing: 10) {
                                Face(mood: selected ? bot.mood : .awake, icon: bot.icons[profile.id], color: profile.faceColor)
                                    .frame(width: 38, height: 38)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(profile.name).fontWeight(.medium).lineLimit(1)
                                    if !profile.job.isEmpty { Text(profile.job).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
                                }
                                Spacer(minLength: 0)
                                if selected { Image(systemName: "checkmark").font(.body.weight(.medium)) }
                            }
                            .padding(.horizontal, 10).frame(height: 50)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(BotRowStyle(selected: selected))
                        .accessibilityAddTraits(selected ? .isSelected : [])
                        .contextMenu { actions(for: profile) }
                    }
                }
            }
            .frame(height: min(310, CGFloat(bot.roster.bots.count) * 52))
            Divider()
            Button {
                dismiss()
                isMaking = true
            } label: {
                Label("New Bot", systemImage: "plus").frame(maxWidth: .infinity, minHeight: 34)
                    .contentShape(Rectangle())
            }
            .buttonStyle(BotRowStyle(selected: false))
        }
        .padding(8).frame(width: 254)
    }
}

private struct BotRowStyle: ButtonStyle {
    let selected: Bool
    @State private var hovering = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(.primary.opacity(configuration.isPressed ? 0.13 : hovering || selected ? 0.07 : 0), in: .rect(cornerRadius: 10))
            .onHover { hovering = $0 }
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
