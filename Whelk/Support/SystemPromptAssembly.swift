import WhelkKit

func systemPromptParts(
  conversation: String?,
  appDefault: String,
  project: ProjectRecord?,
  files: [ProjectFileRecord]
) -> SystemPromptParts {
  SystemPromptParts(
    conversation: conversation,
    appDefault: appDefault,
    project: project?.systemPrompt,
    files: files.map { PinnedFile(filename: $0.filename, content: $0.content) }
  )
}
