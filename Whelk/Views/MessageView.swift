import SwiftUI
import WhelkKit

struct MessageView: View, Equatable {
  let message: TranscriptMessage
  var isBusy: Bool
  var attachments: [MessageAttachment] = []
  var onCopy: () -> Void
  var onRegenerate: (() -> Void)?
  var onEditResend: (() -> Void)?
  var onFork: (() -> Void)?
  var onJudge: ((VerdictKind) -> Void)?
  var brainCalls: [BrainCall] = []
  var onOpenChild: ((TranscriptMessage.ChildSessionView) -> Void)?
  var shownSteps: [UInt32]?
  var showsFooter = true
  var answer: String?
  var awaitingPermissionCallID: ToolCallID?
  var askedByOwner = false

  @State private var viewing: MessageAttachment?
  @State private var showingAbsoluteTime = false
  @State private var footerExpanded = false

  nonisolated static func == (lhs: MessageView, rhs: MessageView) -> Bool {
    lhs.message == rhs.message && lhs.isBusy == rhs.isBusy && lhs.attachments == rhs.attachments
      && lhs.brainCalls == rhs.brainCalls
      && (lhs.onRegenerate == nil) == (rhs.onRegenerate == nil)
      && (lhs.onEditResend == nil) == (rhs.onEditResend == nil)
      && (lhs.onFork == nil) == (rhs.onFork == nil)
      && (lhs.onJudge == nil) == (rhs.onJudge == nil)
      && (lhs.onOpenChild == nil) == (rhs.onOpenChild == nil)
      && lhs.shownSteps == rhs.shownSteps && lhs.showsFooter == rhs.showsFooter
      && lhs.answer == rhs.answer
      && lhs.awaitingPermissionCallID == rhs.awaitingPermissionCallID
      && lhs.askedByOwner == rhs.askedByOwner
  }

  var body: some View {
    Group {
      if message.role == .user {
        userBubble
      } else {
        assistantBody
      }
    }
    .draggable(DraggedText(text: answer ?? message.text)) {
      DragPreviewCard(text: answer ?? message.text)
    }
    .contextMenu {
      Button(action: onCopy) {
        Label("Copy", systemImage: "doc.on.doc")
      }
      if let answer, !answer.isEmpty {
        ShareLink(item: answer) {
          Label("Share", systemImage: "square.and.arrow.up")
        }
      }
      if let onRegenerate, !isBusy {
        Button(action: onRegenerate) {
          Label("Regenerate", systemImage: "arrow.clockwise")
        }
      }
      if let onEditResend, !isBusy {
        Button(action: onEditResend) {
          Label("Edit & Resend", systemImage: "pencil")
        }
      }
      if let onFork, !isBusy {
        Button(action: onFork) {
          Label("Fork From Here", systemImage: "arrow.triangle.branch")
        }
      }
      if let onJudge, !isBusy {
        Divider()
        Button {
          onJudge(.accept)
        } label: {
          Label("Mark Good", systemImage: "hand.thumbsup")
        }
        Button {
          onJudge(.reject)
        } label: {
          Label("Mark Bad", systemImage: "hand.thumbsdown")
        }
        Button {
          onJudge(.corrected)
        } label: {
          Label("Correct…", systemImage: "pencil.line")
        }
      }
    }
  }

  private var userBubble: some View {
    VStack(alignment: .trailing, spacing: 6) {
      if !attachments.isEmpty {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 64), spacing: 6)], spacing: 6) {
          ForEach(attachments) { attachment in
            Button {
              viewing = attachment
            } label: {
              AttachmentThumbnail(attachment: attachment, size: 72)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Attachment \(attachment.filename ?? "image")")
          }
        }
      }
      if !message.text.isEmpty {
        HStack(spacing: 6) {
          Group {
            if askedByOwner {
              SwiftUI.Text("OWNER")
            } else {
              SwiftUI.Text("YOU")
            }
          }
          .tracking(1.6)
          .accessibilityHidden(true)
          if let startedAt = message.startedAt {
            messageTime(startedAt, leading: "")
          }
        }
        .font(WhelkFont.data(10))
        .foregroundStyle(WhelkColor.secondary)
        SwiftUI.Text(message.text)
          .textSelection(.enabled)
          .foregroundStyle(WhelkColor.sealText)
          .padding(.horizontal, 14)
          .padding(.vertical, 10)
          .frame(minWidth: 44)
          .background(WhelkColor.seal, in: RoundedRectangle(cornerRadius: 4))
          .overlay(
            RoundedRectangle(cornerRadius: 4)
              .strokeBorder(WhelkColor.hairlineEmphasis, lineWidth: 1)
          )
        mentionBadges
      }
    }
    .frame(maxWidth: .infinity, alignment: .trailing)
    .padding(.leading, 48)
    .ledgerSheet(item: $viewing) { AttachmentViewer(attachment: $0) }
    .accessibilityElement(children: .combine)
    .accessibilityLabel("You said: \(message.text)")
  }

  private func snapshotLimitSentence(_ limit: SnapshotLimit) -> String {
    switch limit {
    case .none: return ""
    case .bytes:
      return String(
        localized: "truncated: larger than one mention may carry",
        comment: "Mention badge: the byte budget ran out.")
    case .files:
      return String(
        localized: "truncated: more files than one mention may carry",
        comment: "Mention badge: the file-count budget ran out.")
    case .binary:
      return String(
        localized: "some files left out because they are not text",
        comment: "Mention badge: binary files were skipped.")
    case .excluded:
      return String(
        localized: "some folders left out, such as version-control directories",
        comment: "Mention badge: an exclusion rule skipped a folder.")
    case .unknown:
      return String(
        localized: "some of the folder was left out",
        comment: "Mention badge: a limit this build does not recognize.")
    }
  }

  @ViewBuilder
  private var mentionBadges: some View {
    if !message.mentions.isEmpty {
      VStack(alignment: .trailing, spacing: 2) {
        ForEach(message.mentions.indices, id: \.self) { index in
          let snapshot = message.mentions[index]
          let limit = snapshotLimitSentence(snapshot.limit)
          SwiftUI.Text(
            limit.isEmpty
              ? "@\(snapshot.mention) · \(snapshot.files.count) file(s)"
              : "@\(snapshot.mention) · \(snapshot.files.count) file(s) · \(limit)"
          )
          .font(WhelkFont.data(10))
          .foregroundStyle(WhelkColor.secondary)
        }
      }
      .accessibilityElement(children: .combine)
    }
  }

  private var assistantBody: some View {
    VStack(alignment: .leading, spacing: 8) {
      ForEach(shownIndices, id: \.self) { index in
        segmentView(message.segments[index], isLastSegment: index == message.segments.indices.last)
      }

      if message.role == .assistant, message.isStreaming, shownSteps == nil,
        case .text = message.segments.last
      {
        StreamingCaret()
          .padding(.top, -6)
      }

      let cited = message.citedBrainFacts(in: brainCalls)
      if !cited.isEmpty {
        BrainFactsView(facts: cited, cited: true)
      }

      if message.segments.isEmpty, message.isStreaming, shownSteps == nil {
        ThinkingIndicator(
          label: message.model.map {
            String(
              localized: "Waiting for \($0)…",
              comment:
                "Shown while a turn waits for its first words. The placeholder is the model id.")
          }
            ?? String(
              localized: "Waiting for the model…",
              comment: "Shown while a turn waits for its first words and names no model."))
      }

      if message.role == .assistant, message.isStreaming {
        TimelineView(.periodic(from: .now, by: 1)) { context in
          let nowMs = Int64(context.date.timeIntervalSince1970 * 1000)
          if let label = message.progressLabel(nowMs: nowMs) {
            SwiftUI.Text(label)
              .font(WhelkFont.data(10))
              .foregroundStyle(WhelkColor.secondary)
              .accessibilityIdentifier("turn-progress")
          }
        }
      }

      if let error = message.error {
        ErrorRow(message: error.displayMessage)
      }

      if showsFooter {
        sourceRow
        footer
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .textSelection(.enabled)
    .accessibilityElement(children: .contain)
  }

  private var shownIndices: [Int] {
    shownSteps.map { $0.map(Int.init) } ?? Array(message.segments.indices)
  }

  @ViewBuilder
  private func segmentView(_ segment: TranscriptMessage.Segment, isLastSegment: Bool) -> some View {
    switch segment {
    case .text(let text):
      MarkdownView(text: text)
    case .reasoning(let text):
      ReasoningView(
        text: text,
        isActive: message.isStreaming && isLastSegment
      )
    case .toolCall(let view):
      ToolCallCard(
        toolCall: view, isLive: message.isStreaming && isLastSegment,
        awaitingPermissionCallID: awaitingPermissionCallID, onOpenChild: onOpenChild)
    }
  }

  @ViewBuilder
  private func messageTime(_ startedAt: Date, leading: String = "· ") -> some View {
    Button {
      showingAbsoluteTime.toggle()
    } label: {
      Group {
        if showingAbsoluteTime {
          SwiftUI.Text(verbatim: leading)
            + SwiftUI.Text(
              "\(startedAt, format: .dateTime.year().month().day().hour().minute())")
        } else {
          TimelineView(.periodic(from: .now, by: 60)) { _ in
            SwiftUI.Text(verbatim: leading)
              + SwiftUI.Text("\(startedAt, format: .relative(presentation: .named))")
          }
        }
      }
      .lineLimit(1)
      .fixedSize(horizontal: true, vertical: false)
      .expandedHitRegion(.all)
    }
    .buttonStyle(.plain)
    .collapsedHitRegionLayout(.all)
    .textCase(nil)
    .accessibilityLabel(
      Text(
        "Recorded on this device \(startedAt, format: .relative(presentation: .named))",
        comment: "Reads a message's time aloud. The value is a relative time such as 2 hours ago."
      )
    )
    .accessibilityHint(
      Text(
        "Shows the exact date and time.",
        comment: "Hint for the control that swaps a relative message time for an absolute one."
      )
    )
    .accessibilityIdentifier("message-time")
  }

  private var sourceCount: Int {
    var ids = Set<String>()
    for segment in message.segments {
      if case .toolCall(let view) = segment, let source = view.source, source.badged {
        ids.insert(source.connectorID)
      }
    }
    return ids.count
  }

  private func actionButton(
    _ label: LocalizedStringKey, systemImage: String, action: @escaping () -> Void
  ) -> some View {
    Button(action: action) {
      Image(systemName: systemImage)
        .font(WhelkFont.system(.footnote))
        .frame(minWidth: 32, minHeight: 32)
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .foregroundStyle(WhelkColor.secondary)
    .accessibilityLabel(label)
  }

  @ViewBuilder
  private var sourceRow: some View {
    if !message.isStreaming {
      HStack(spacing: 12) {
        actionButton("Copy", systemImage: "doc.on.doc", action: onCopy)
        if let answer, !answer.isEmpty {
          ShareLink(item: answer) {
            Image(systemName: "square.and.arrow.up")
              .font(WhelkFont.system(.footnote))
              .frame(minWidth: 32, minHeight: 32)
              .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .foregroundStyle(WhelkColor.secondary)
          .accessibilityLabel("Share")
        }
        if let onRegenerate, !isBusy {
          actionButton("Regenerate", systemImage: "arrow.clockwise", action: onRegenerate)
        }
        Spacer(minLength: 0)
        if sourceCount > 0 {
          HStack(spacing: 4) {
            Image(systemName: "puzzlepiece.extension")
            SwiftUI.Text(verbatim: "\(sourceCount)")
          }
          .font(WhelkFont.data(10))
          .foregroundStyle(WhelkColor.secondary)
          .accessibilityElement(children: .ignore)
          .accessibilityLabel(
            Text(
              "\(sourceCount) sources",
              comment: "Accessibility label for the count of connector sources a reply used.")
          )
          .accessibilityIdentifier("source-count")
        }
      }
      .accessibilityIdentifier("source-row")
    }
  }

  private var completionRate: Int? {
    guard let completion = message.usage?.completionTokens,
      let first = message.firstDeltaAtMs, let ended = message.endedAtMs, ended > first
    else { return nil }
    return Int((Double(completion) / (Double(ended - first) / 1000.0)).rounded())
  }

  private var footerToggle: some View {
    Button {
      withAnimation(.easeInOut(duration: 0.15)) { footerExpanded.toggle() }
    } label: {
      HStack(spacing: 3) {
        SwiftUI.Text("Details")
        Image(systemName: footerExpanded ? "chevron.up" : "chevron.down")
      }
      .frame(minHeight: 44)
      .fixedSize(horizontal: true, vertical: false)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityLabel(
      footerExpanded ? "Hide model and token detail" : "Show model and token detail"
    )
    .accessibilityIdentifier("footer-detail-toggle")
  }

  @ViewBuilder
  private var footer: some View {
    if !message.isStreaming {
      Group {
        if footerExpanded {
          VStack(alignment: .leading, spacing: 2) {
            if let model = message.model {
              SwiftUI.Text(model)
            }
            if let server = message.server {
              SwiftUI.Text("· on \(server)")
            }
            if let completion = message.usage?.completionTokens {
              HStack(spacing: 6) {
                SwiftUI.Text("· \(completion) tokens")
                if let rate = completionRate {
                  SwiftUI.Text(verbatim: "· \(rate) tok/s")
                }
              }
            }
            if message.stopReason == .cancelled {
              SwiftUI.Text("· stopped")
            }
            if message.stopReason == .length {
              SwiftUI.Text("· hit length limit")
            }
            HStack(spacing: 6) {
              if let startedAt = message.startedAt {
                messageTime(startedAt)
              }
              footerToggle
            }
          }
        } else {
          HStack(spacing: 6) {
            if let model = message.model {
              SwiftUI.Text(model)
                .lineLimit(1)
                .truncationMode(.middle)
                .layoutPriority(1)
            }
            if message.stopReason == .cancelled {
              SwiftUI.Text("· stopped")
            }
            if let startedAt = message.startedAt {
              messageTime(startedAt)
            }
            footerToggle
          }
        }
      }
      .font(WhelkFont.data(10))
      .textCase(.uppercase)
      .tracking(0.6)
      .foregroundStyle(WhelkColor.secondary)
    }
  }
}

private struct ReasoningView: View {
  let text: String
  let isActive: Bool

  @State private var expanded = false
  @State private var userChose = false

  var body: some View {
    DisclosureGroup(isExpanded: expansion) {
      MarkdownView(text: text)
        .foregroundStyle(WhelkColor.foreground)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.top, 4)
    } label: {
      HStack(spacing: 6) {
        Image(systemName: "brain")
          .symbolEffect(.pulse, isActive: isActive)
        SwiftUI.Text(isActive ? "thinking" : "reasoning")
      }
      .font(WhelkFont.data(11))
      .textCase(.uppercase)
      .tracking(0.66)
      .foregroundStyle(WhelkColor.secondary)
    }
    .accessibilityLabel(
      isActive ? "Model is thinking" : "Thought process, \(expanded ? "expanded" : "collapsed")"
    )
    .onChange(of: isActive) { _, active in
      guard !userChose else { return }
      expanded = active
    }
    .onAppear {
      guard !userChose else { return }
      expanded = isActive
    }
  }

  private var expansion: Binding<Bool> {
    Binding(
      get: { expanded },
      set: { newValue in
        userChose = true
        expanded = newValue
      }
    )
  }
}

private struct ModelViewNote: View {
  let modelView: ModelView

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      ForEach(modelView.lines, id: \.self) { line in
        SwiftUI.Text(caption(line))
          .font(WhelkFont.text(.caption))
          .foregroundStyle(WhelkColor.foreground)
        SwiftUI.Text(line.value)
          .font(WhelkFont.mono(.caption2))
          .foregroundStyle(WhelkColor.secondary)
          .textSelection(.enabled)
      }
    }
    .accessibilityElement(children: .combine)
  }

  private func caption(_ line: ModelViewLine) -> LocalizedStringKey {
    switch line {
    case .fields: return "Only these fields of the result reached the model."
    case .file: return "Only a workspace file path and the first lines reached the model."
    case .redactions: return "These rules removed text before the result reached the model."
    }
  }
}

private struct ToolCallCard: View {
  let toolCall: TranscriptMessage.ToolCallView
  var isLive: Bool
  var awaitingPermissionCallID: ToolCallID?
  var onOpenChild: ((TranscriptMessage.ChildSessionView) -> Void)?
  @State private var showOutput = false

  private var isAwaitingPermission: Bool { awaitingPermissionCallID == toolCall.id }
  @State private var argumentHighlights = HighlightCache()

  var body: some View {
    let summary = describeToolArgs(name: toolCall.name, arguments: toolCall.arguments).summary
    VStack(alignment: .leading, spacing: 6) {
      HStack(spacing: 6) {
        Image(systemName: statusIcon)
          .foregroundStyle(statusTint)
          .symbolEffect(.pulse, isActive: isInFlight)
        VStack(alignment: .leading, spacing: 1) {
          SwiftUI.Text(toolCall.name)
            .font(WhelkFont.mono(.callout))
          if let summary {
            SwiftUI.Text(summary)
              .font(WhelkFont.mono(.caption))
              .foregroundStyle(WhelkColor.secondary)
              .lineLimit(1)
              .truncationMode(.middle)
          }
        }
        if let source = toolCall.source, source.badged {
          ConnectorBadge(connectorID: source.connectorID, tier: source.tier)
        }
        Spacer()
        SwiftUI.Text(statusLabel)
          .font(WhelkFont.text(.caption2))
          .foregroundStyle(statusTint)
      }
      .accessibilityElement(children: .ignore)
      .accessibilityLabel(accessibilityLabel(summary))
      if !toolCall.arguments.isEmpty {
        SwiftUI.Text(argumentHighlights.highlighted(toolCall.arguments, language: "json"))
          .font(WhelkFont.mono(.caption))
          .lineLimit(3)
          .textSelection(.enabled)
          .frame(maxWidth: .infinity, alignment: .leading)
      }
      if !toolCall.liveOutput.isEmpty {
        LiveOutputLines(output: toolCall.liveOutput)
      }
      if !toolCall.children.isEmpty {
        ChildSessionList(children: toolCall.children, onOpen: onOpenChild)
      }
      if !toolCall.parts.isEmpty {
        let shown = ToolResultLayout(parts: toolCall.parts)
        ForEach(Array(shown.open.enumerated()), id: \.offset) { _, part in
          resultPart(part)
        }
        if !shown.folded.isEmpty {
          DisclosureGroup(isExpanded: $showOutput) {
            VStack(alignment: .leading, spacing: 8) {
              ForEach(Array(shown.folded.enumerated()), id: \.offset) { _, part in
                resultPart(part)
              }
            }
            .padding(.top, 2)
            .frame(maxWidth: .infinity, alignment: .leading)
          } label: {
            SwiftUI.Text("Output")
              .font(WhelkFont.text(.caption))
              .foregroundStyle(WhelkColor.secondary)
          }
        }
      } else if let result = toolCall.result,
        let answer = brainAnswer(name: toolCall.name, result: result)
      {
        BrainFactsView(
          facts: answer.facts, entities: answer.entities, abstained: answer.abstained,
          reason: answer.reason)
      } else if let result = toolCall.result, !result.isEmpty {
        DisclosureGroup(isExpanded: $showOutput) {
          ScrollView(.horizontal, showsIndicators: false) {
            SwiftUI.Text(result)
              .font(WhelkFont.mono(.caption))
              .foregroundStyle(WhelkColor.secondary)
              .textSelection(.enabled)
              .padding(.top, 2)
          }
        } label: {
          SwiftUI.Text("Output")
            .font(WhelkFont.text(.caption))
            .foregroundStyle(WhelkColor.secondary)
        }
      }
      if let modelView = toolCall.modelView {
        ModelViewNote(modelView: modelView)
      }
    }
    .padding(10)
    .ledgerCard()
    .overlay(alignment: .leading) {
      if let rule = statusRule {
        Rectangle().fill(rule).frame(width: 2)
      }
    }
    .accessibilityElement(children: .contain)
  }

  private var statusRule: Color? {
    if isAwaitingPermission { return WhelkColor.accent }
    return toolCall.status == .failed ? WhelkColor.danger : nil
  }

  @ViewBuilder
  private func resultPart(_ part: ToolResultPart) -> some View {
    switch part {
    case .text(let text):
      ScrollView(.horizontal, showsIndicators: false) {
        SwiftUI.Text(text)
          .font(WhelkFont.mono(.caption))
          .foregroundStyle(WhelkColor.secondary)
          .textSelection(.enabled)
      }

    case .diff(let path, let diff):
      VStack(alignment: .leading, spacing: 4) {
        SwiftUI.Text(path)
          .font(WhelkFont.mono(.caption2))
          .foregroundStyle(WhelkColor.secondary)
        ScrollView(.horizontal, showsIndicators: false) {
          PatchText(patch: diff)
        }
      }

    case .terminal(let command, let output, let exitCode):
      VStack(alignment: .leading, spacing: 4) {
        if let command {
          SwiftUI.Text(command)
            .font(WhelkFont.mono(.caption2))
            .foregroundStyle(WhelkColor.secondary)
        }
        ScrollView(.horizontal, showsIndicators: false) {
          SwiftUI.Text(output)
            .font(WhelkFont.mono(.caption))
            .foregroundStyle(WhelkColor.secondary)
            .textSelection(.enabled)
        }
        if let exitCode, exitCode != 0 {
          SwiftUI.Text("exit \(exitCode)")
            .font(WhelkFont.mono(.caption2))
            .foregroundStyle(WhelkColor.danger)
        }
      }

    case .image(let mediaType, let data):
      imageResultPart(mediaType: mediaType, data: data)
    }
  }

  @ViewBuilder
  private func imageResultPart(mediaType: String, data: String) -> some View {
    if let bytes = Data(base64Encoded: data), let image = decodedImage(bytes) {
      image
        .resizable()
        .scaledToFit()
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(WhelkColor.surface)
        .overlay(Rectangle().strokeBorder(WhelkColor.hairlineEmphasis, lineWidth: 1))
        .accessibilityLabel(
          SwiftUI.Text(
            "Tool result image, \(mediaType)",
            comment: "The accessibility label for an image that a tool returned."))
    } else {
      SwiftUI.Text(
        "Can't show this \(mediaType) image. The data did not decode. Open the raw result to read it.",
        comment: "The fallback text when a tool result image does not decode."
      )
      .font(WhelkFont.mono(.caption))
      .foregroundStyle(WhelkColor.secondary)
    }
  }

  private var wasExecuted: Bool {
    switch toolCall.status {
    case .completed: toolCall.result != nil
    case .failed, .cancelled: true
    case .unknown, nil: false
    }
  }

  private var isInFlight: Bool { toolCall.status == nil && isLive }

  private var statusLabel: String {
    if isAwaitingPermission {
      return String(
        localized: "waiting on permission",
        comment: "The state of a tool call that waits for the person to approve it.")
    }
    if isInFlight {
      return String(
        localized: "calling…", comment: "The state of a tool call that has not finished.")
    }
    let notExecuted = String(
      localized: "not executed", comment: "The state of a tool call that ended without running.")
    return switch toolCall.status {
    case .completed:
      wasExecuted
        ? String(localized: "done", comment: "The state of a tool call that ran and finished.")
        : notExecuted
    case .failed:
      String(localized: "failed", comment: "The state of a tool call that ran and failed.")
    case .cancelled:
      String(
        localized: "cancelled",
        comment: "The state of a tool call that was stopped before it finished.")
    case .unknown, nil: notExecuted
    }
  }

  private var statusIcon: String {
    if isAwaitingPermission { return "hand.raised.fill" }
    if isInFlight { return "wrench.and.screwdriver" }
    return switch toolCall.status {
    case .completed: wasExecuted ? "checkmark.circle.fill" : "wrench.and.screwdriver"
    case .failed: "exclamationmark.octagon.fill"
    case .cancelled: "stop.circle"
    case .unknown, nil: "wrench.and.screwdriver"
    }
  }

  private var statusTint: Color {
    if isAwaitingPermission { return WhelkColor.accent }
    return switch toolCall.status {
    case .completed where wasExecuted: WhelkColor.success
    case .failed: WhelkColor.danger
    default: WhelkColor.inFlight
    }
  }

  private func accessibilityLabel(_ summary: String?) -> String {
    let details = [summary, connectorPhrase, statusLabel].compactMap { $0 }
    return String(
      localized:
        "Tool call \(toolCall.name): \(details.formatted(.list(type: .and, width: .narrow)))",
      comment:
        "The VoiceOver label of a tool call. The first placeholder is the tool name, the second a list of its summary, connector and state."
    )
  }

  private var connectorPhrase: String? {
    guard let source = toolCall.source, source.badged else { return nil }
    guard let tier = source.tier.flatMap(connectorTierLabel) else {
      return String(
        localized: "via the \(source.connectorID) connector, which leaves your network",
        comment: "Part of the VoiceOver label of a tool call. The placeholder is the connector id.")
    }
    return String(
      localized: "via the \(source.connectorID) connector, \(tier) tier, which leaves your network",
      comment:
        "Part of the VoiceOver label of a tool call. The placeholders are the connector id and its trust tier."
    )
  }

}

private struct ChildSessionList: View {
  let children: [TranscriptMessage.ChildSessionView]
  var onOpen: ((TranscriptMessage.ChildSessionView) -> Void)?

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      Text("Child sessions")
        .ledgerSectionLabel()
        .padding(.bottom, 4)
      ForEach(children) { child in
        Button {
          onOpen?(child)
        } label: {
          ChildSessionRow(child: child, canOpen: onOpen != nil)
        }
        .buttonStyle(.plain)
        .disabled(onOpen == nil)
        .accessibilityIdentifier("child-session-\(child.sessionID)")
      }
    }
    .padding(.leading, 10)
    .overlay(alignment: .leading) {
      Rectangle().fill(WhelkColor.hairline).frame(width: 1)
    }
  }
}

private struct ChildSessionRow: View {
  let child: TranscriptMessage.ChildSessionView
  var canOpen: Bool

  var body: some View {
    HStack(alignment: .top, spacing: 8) {
      Image(systemName: icon)
        .foregroundStyle(tint)
        .symbolEffect(.pulse, isActive: child.status == nil)
      VStack(alignment: .leading, spacing: 2) {
        Text(child.prompt)
          .font(WhelkFont.text(.callout))
          .foregroundStyle(WhelkColor.foreground)
          .lineLimit(2)
        if let answer = child.answer, !answer.isEmpty {
          Text(answer)
            .font(WhelkFont.text(.caption))
            .foregroundStyle(WhelkColor.foreground)
            .lineLimit(3)
        }
      }
      Spacer(minLength: 8)
      Text(label)
        .font(WhelkFont.text(.caption2))
        .foregroundStyle(tint)
      if canOpen {
        Image(systemName: "chevron.right")
          .font(WhelkFont.system(.caption))
          .foregroundStyle(WhelkColor.secondary)
      }
    }
    .padding(.vertical, 6)
    .contentShape(Rectangle())
    .accessibilityElement(children: .combine)
    .accessibilityHint(canOpen ? "Opens the transcript of this child session" : "")
  }

  private var isWaiting: Bool { child.status == nil && child.waiting }

  private var label: String {
    if isWaiting {
      return String(
        localized: "Waiting for you", comment: "A child session that needs the person to act.")
    }
    switch child.status {
    case nil: return String(localized: "working", comment: "A child session that still runs.")
    case .completed: return String(localized: "done", comment: "A child session that answered.")
    case .failed: return String(localized: "failed", comment: "A child session that failed.")
    case .cancelled:
      return String(localized: "cancelled", comment: "A child session that was cancelled.")
    case .unknown:
      return String(localized: "stopped", comment: "A child session with an unknown end.")
    }
  }

  private var icon: String {
    if isWaiting { return "hand.raised.fill" }
    switch child.status {
    case nil: return "arrow.triangle.branch"
    case .completed: return "checkmark.circle.fill"
    case .failed: return "exclamationmark.octagon.fill"
    case .cancelled, .unknown: return "stop.circle"
    }
  }

  private var tint: Color {
    if isWaiting { return WhelkColor.accent }
    switch child.status {
    case .completed: return WhelkColor.success
    case .failed: return WhelkColor.danger
    default: return WhelkColor.inFlight
    }
  }
}

private struct ConnectorBadge: View {
  let connectorID: String
  var tier: String?

  var body: some View {
    HStack(spacing: 3) {
      Image(systemName: "cloud")
      SwiftUI.Text(connectorID)
      if let tier, let label = connectorTierLabel(tier) {
        SwiftUI.Text(label)
          .foregroundStyle(WhelkColor.secondary)
      }
    }
    .font(WhelkFont.text(.caption2))
    .foregroundStyle(WhelkColor.foreground)
    .padding(.horizontal, 6)
    .padding(.vertical, 2)
    .background(WhelkColor.surface, in: Rectangle())
    .overlay(Rectangle().strokeBorder(WhelkColor.hairlineEmphasis, lineWidth: 1))
  }
}

struct ErrorRow: View {
  let message: String

  var body: some View {
    HStack(alignment: .firstTextBaseline, spacing: 6) {
      Image(systemName: "exclamationmark.triangle.fill")
        .foregroundStyle(WhelkColor.danger)
        .accessibilityHidden(true)
      SwiftUI.Text(message)
        .font(WhelkFont.text(.footnote))
        .foregroundStyle(WhelkColor.foreground)
    }
    .padding(.leading, 8)
    .overlay(alignment: .leading) {
      Rectangle().fill(WhelkColor.danger).frame(width: 2)
    }
    .accessibilityElement(children: .combine)
  }
}

struct StreamingCaret: View {
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    TimelineView(.periodic(from: .now, by: 0.5)) { context in
      let on = reduceMotion || Int(context.date.timeIntervalSinceReferenceDate * 2) % 2 == 0
      Rectangle()
        .fill(WhelkColor.foreground)
        .frame(width: 2, height: 16)
        .opacity(on ? 1 : 0)
        .animation(.easeInOut(duration: 0.2), value: on)
    }
    .frame(width: 2, height: 16)
    .accessibilityHidden(true)
    .accessibilityIdentifier("streaming-caret")
  }
}

struct ThinkingIndicator: View {
  var label: String

  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private static let cycle = 1.4

  var body: some View {
    HStack(spacing: 8) {
      TimelineView(.animation(paused: reduceMotion)) { context in
        let t = context.date.timeIntervalSinceReferenceDate
        HStack(spacing: 4) {
          ForEach(0..<3, id: \.self) { index in
            Circle()
              .fill(WhelkColor.secondary)
              .frame(width: 5, height: 5)
              .opacity(reduceMotion ? 0.6 : Self.opacity(at: t, dot: index))
          }
        }
      }
      .frame(width: 25, height: 8)
      .accessibilityHidden(true)
      SwiftUI.Text(label)
        .font(WhelkFont.text(.callout))
        .foregroundStyle(WhelkColor.foreground)
    }
    .frame(minHeight: 20, alignment: .leading)
    .accessibilityLabel(label)
  }

  private static func opacity(at time: TimeInterval, dot: Int) -> Double {
    let phase = (time / cycle - Double(dot) * 0.18).truncatingRemainder(dividingBy: 1)
    let wave = 0.5 - 0.5 * cos(2 * Double.pi * (phase < 0 ? phase + 1 : phase))
    return 0.25 + 0.75 * wave
  }
}

struct ToolResultLayout {
  let open: [ToolResultPart]
  let folded: [ToolResultPart]

  init(parts: [ToolResultPart]) {
    open = parts.filter(\.isDiff)
    folded = parts.filter { !$0.isDiff }
  }
}

extension ToolResultPart {
  var isDiff: Bool {
    if case .diff = self { return true }
    return false
  }

  var isImage: Bool {
    if case .image = self { return true }
    return false
  }
}

private struct LiveOutputLines: View {
  let output: String

  var body: some View {
    ScrollView(.horizontal, showsIndicators: false) {
      SwiftUI.Text(liveOutputTail(output: output, maxLines: liveOutputShownLines()))
        .font(WhelkFont.mono(.caption))
        .foregroundStyle(WhelkColor.secondary)
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
  }
}
