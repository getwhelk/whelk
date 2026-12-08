import Foundation

public struct ProjectRecord: Codable, Sendable, Equatable, Identifiable {
  public var id: ProjectID
  public var name: String
  public var systemPrompt: String
  public var createdAt: Date
  public var workspace: String?

  public init(
    id: ProjectID = .generate(),
    name: String,
    systemPrompt: String = "",
    createdAt: Date = Date(),
    workspace: String? = nil
  ) {
    self.id = id
    self.name = name
    self.systemPrompt = systemPrompt
    self.createdAt = createdAt
    self.workspace = workspace
  }
}

extension ProjectRecord {
  init(_ row: ProjectRow) {
    self.init(
      id: ProjectID(row.id), name: row.name, systemPrompt: row.systemPrompt,
      createdAt: Date(recordMillis: row.createdAt), workspace: row.workspace)
  }

  var row: ProjectRow {
    ProjectRow(
      id: id.rawValue, name: name, systemPrompt: systemPrompt,
      createdAt: createdAt.recordMillis, workspace: workspace)
  }
}

public struct ProjectFileRecord: Codable, Sendable, Equatable, Identifiable {
  public var id: String
  public var projectId: ProjectID
  public var filename: String
  public var content: String
  public var createdAt: Date

  public init(
    id: String = UUID().uuidString,
    projectId: ProjectID,
    filename: String,
    content: String,
    createdAt: Date = Date()
  ) {
    self.id = id
    self.projectId = projectId
    self.filename = filename
    self.content = content
    self.createdAt = createdAt
  }
}

extension ProjectFileRecord {
  init(_ row: ProjectFileRow) {
    self.init(
      id: row.id, projectId: ProjectID(row.projectId), filename: row.filename,
      content: row.content, createdAt: Date(recordMillis: row.createdAt))
  }

  var row: ProjectFileRow {
    ProjectFileRow(
      id: id, projectId: projectId.rawValue, filename: filename, content: content,
      createdAt: createdAt.recordMillis)
  }
}

public final class ProjectStore: Sendable {
  private let record: WhelkRecord

  public init(record: WhelkRecord) {
    self.record = record
  }

  public func projects() throws -> [ProjectRecord] {
    try record.store.projects().map(ProjectRecord.init)
  }

  public func project(id: ProjectID) throws -> ProjectRecord? {
    try record.store.project(id: id.rawValue).map(ProjectRecord.init)
  }

  public func save(_ project: ProjectRecord) throws {
    try record.store.saveProject(project: project.row)
  }

  public func delete(id: ProjectID) throws {
    try record.store.deleteProject(id: id.rawValue)
  }

  public func files(for projectID: ProjectID) throws -> [ProjectFileRecord] {
    try record.store.projectFiles(projectId: projectID.rawValue).map(ProjectFileRecord.init)
  }

  public func addFile(_ file: ProjectFileRecord) throws {
    try record.store.addProjectFile(file: file.row)
  }

  public func removeFile(id: String) throws {
    try record.store.removeProjectFile(id: id)
  }
}
