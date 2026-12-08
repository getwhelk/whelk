package app.whelk.core.storage

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.whelk_record.ProjectFileRow
import uniffi.whelk_record.ProjectRow
import java.util.UUID

data class Project(
    val id: String = UUID.randomUUID().toString(),
    val name: String,
    val systemPrompt: String = "",
    val createdAt: Long = System.currentTimeMillis(),
    val workspace: String? = null,
)

data class ProjectFile(
    val id: String = UUID.randomUUID().toString(),
    val projectId: String,
    val filename: String,
    val content: String,
    val createdAt: Long = System.currentTimeMillis(),
)

class ProjectStore(
    private val record: WhelkRecord,
) {
    private val store get() = record.store

    suspend fun projects(): List<Project> = withContext(Dispatchers.IO) { store.projects().map { it.project() } }

    suspend fun project(id: String): Project? = withContext(Dispatchers.IO) { store.project(id)?.project() }

    suspend fun save(project: Project) =
        withContext(Dispatchers.IO) {
            store.saveProject(
                ProjectRow(project.id, project.name, project.systemPrompt, project.createdAt, project.workspace),
            )
        }

    suspend fun delete(id: String) = withContext(Dispatchers.IO) { store.deleteProject(id) }

    suspend fun files(projectId: String): List<ProjectFile> =
        withContext(Dispatchers.IO) {
            store.projectFiles(projectId).map {
                ProjectFile(
                    id = it.id,
                    projectId = it.projectId,
                    filename = it.filename,
                    content = it.content,
                    createdAt = it.createdAt,
                )
            }
        }

    suspend fun addFile(file: ProjectFile) =
        withContext(Dispatchers.IO) {
            store.addProjectFile(ProjectFileRow(file.id, file.projectId, file.filename, file.content, file.createdAt))
        }

    suspend fun removeFile(id: String) = withContext(Dispatchers.IO) { store.removeProjectFile(id) }
}

private fun ProjectRow.project(): Project =
    Project(id = id, name = name, systemPrompt = systemPrompt, createdAt = createdAt, workspace = workspace)
