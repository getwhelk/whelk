package app.whelk.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import app.whelk.R
import app.whelk.core.storage.Project
import app.whelk.core.storage.ProjectFile
import app.whelk.ui.components.AccentButton
import app.whelk.ui.components.HairlineDivider
import app.whelk.ui.components.LedgerLabel
import app.whelk.ui.components.LedgerTextField
import app.whelk.ui.components.OutlineButton
import app.whelk.ui.components.TextLink
import app.whelk.ui.theme.WhelkSpacing
import app.whelk.ui.theme.WhelkTheme
import uniffi.whelk_core.BoardCard

@Composable
fun ProjectsScreen(
    projects: List<Project>,
    filesFor: (String) -> List<ProjectFile>,
    onStart: (Project) -> Unit,
    onSave: (Project) -> Unit,
    onDelete: (Project) -> Unit,
    onAddFile: (Project, String, String) -> Unit,
    onRemoveFile: (ProjectFile) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    loadBoard: suspend (String) -> List<BoardCard> = { emptyList() },
    editBoard: suspend (BoardCard, Int, String) -> Unit = { _, _, _ -> },
) {
    var editing by remember { mutableStateOf<Project?>(null) }
    var boarding by remember { mutableStateOf<String?>(null) }

    fun addProject() {
        val fresh = Project(name = "")
        onSave(fresh)
        editing = fresh
    }

    boarding?.let { id ->
        BoardScreen(id, loadBoard, editBoard, onBack = { boarding = null })
        return
    }

    editing?.let { draft ->
        ProjectEditor(
            project = draft,
            files = filesFor(draft.id),
            onSave = {
                onSave(it)
                editing = null
            },
            onAddFile = { name, content -> onAddFile(draft, name, content) },
            onRemoveFile = onRemoveFile,
            onCancel = { editing = null },
        )
        return
    }

    Column(
        modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(WhelkSpacing.large),
            horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextLink(text = stringResource(R.string.back), onClick = onBack)
            Text(
                text = stringResource(R.string.projects_title),
                style = WhelkTheme.type.ui(17),
                color = WhelkTheme.colors.foreground,
            )
        }
        HairlineDivider()

        if (projects.isEmpty()) {
            Column(
                Modifier.padding(WhelkSpacing.large),
                verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
            ) {
                Text(
                    text = stringResource(R.string.projects_empty),
                    style = WhelkTheme.type.ui(15),
                    color = WhelkTheme.colors.foreground,
                )
                AccentButton(
                    label = stringResource(R.string.projects_empty_create),
                    onClick = { addProject() },
                    modifier = Modifier.testTag("empty-create-project"),
                )
            }
        } else {
            LazyColumn(Modifier.weight(1f)) {
                items(projects, key = { it.id }) { project ->
                    ProjectRow(
                        project = project,
                        fileCount = filesFor(project.id).size,
                        onStart = { onStart(project) },
                        onEdit = { editing = project },
                        onBoard = { boarding = project.id },
                        onDelete = { onDelete(project) },
                    )
                    HairlineDivider()
                }
            }
        }

        Column(Modifier.padding(WhelkSpacing.large)) {
            AccentButton(
                label = stringResource(R.string.projects_new),
                onClick = { addProject() },
            )
        }
    }
}

@Composable
private fun ProjectRow(
    project: Project,
    fileCount: Int,
    onStart: () -> Unit,
    onEdit: () -> Unit,
    onDelete: () -> Unit,
    onBoard: () -> Unit,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(onClick = onStart, role = Role.Button)
            .padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.small),
    ) {
        Text(
            text = project.name.ifBlank { stringResource(R.string.projects_untitled) },
            style = WhelkTheme.type.ui(17),
            color = WhelkTheme.colors.foreground,
        )
        Text(
            text = pluralStringResource(R.plurals.projects_file_count, fileCount, fileCount),
            style = WhelkTheme.type.data(11),
            color = WhelkTheme.colors.secondary,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
            Text(
                text = stringResource(R.string.board_title),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.accent,
                modifier = Modifier.clickable(onClick = onBoard, role = Role.Button),
            )
            Text(
                text = stringResource(R.string.presets_edit),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.accent,
                modifier = Modifier.clickable(onClick = onEdit, role = Role.Button),
            )
            Text(
                text = stringResource(R.string.presets_delete),
                style = WhelkTheme.type.ui(13),
                color = WhelkTheme.colors.failure,
                modifier = Modifier.clickable(onClick = onDelete, role = Role.Button),
            )
        }
    }
}

@Composable
private fun ProjectEditor(
    project: Project,
    files: List<ProjectFile>,
    onSave: (Project) -> Unit,
    onAddFile: (String, String) -> Unit,
    onRemoveFile: (ProjectFile) -> Unit,
    onCancel: () -> Unit,
) {
    var name by remember { mutableStateOf(project.name) }
    var prompt by remember { mutableStateOf(project.systemPrompt) }
    var fileName by remember { mutableStateOf("") }
    var fileBody by remember { mutableStateOf("") }

    Column(
        Modifier
            .fillMaxSize()
            .background(WhelkTheme.colors.background)
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .verticalScroll(rememberScrollState())
            .padding(WhelkSpacing.large),
        verticalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
    ) {
        LedgerLabel(stringResource(R.string.presets_name))
        LedgerTextField(
            value = name,
            onValueChange = { name = it },
            placeholder = stringResource(R.string.projects_name_hint),
            modifier = Modifier.fillMaxWidth(),
        )

        LedgerLabel(stringResource(R.string.presets_prompt))
        LedgerTextField(
            value = prompt,
            onValueChange = { prompt = it },
            placeholder = stringResource(R.string.projects_prompt_hint),
            singleLine = false,
            modifier = Modifier.fillMaxWidth(),
        )

        LedgerLabel(stringResource(R.string.projects_files))
        Text(
            text = stringResource(R.string.projects_files_note),
            style = WhelkTheme.type.ui(13),
            color = WhelkTheme.colors.foreground,
        )
        for (file in files) {
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = file.filename,
                    style = WhelkTheme.type.data(12),
                    color = WhelkTheme.colors.foreground,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = stringResource(R.string.projects_remove_file),
                    style = WhelkTheme.type.ui(13),
                    color = WhelkTheme.colors.failure,
                    modifier =
                        Modifier.clickable(
                            onClick = { onRemoveFile(file) },
                            role = Role.Button,
                        ),
                )
            }
        }
        LedgerTextField(
            value = fileName,
            onValueChange = { fileName = it },
            // lint-copy: not-user-facing an example file name
            placeholder = "spec.md",
            mono = true,
            modifier = Modifier.fillMaxWidth(),
        )
        LedgerTextField(
            value = fileBody,
            onValueChange = { fileBody = it },
            placeholder = stringResource(R.string.projects_file_body_hint),
            singleLine = false,
            mono = true,
            modifier = Modifier.fillMaxWidth(),
        )
        OutlineButton(
            label = stringResource(R.string.projects_add_file),
            enabled = fileName.isNotBlank() && fileBody.isNotBlank(),
            onClick = {
                onAddFile(fileName.trim(), fileBody)
                fileName = ""
                fileBody = ""
            },
        )

        Row(horizontalArrangement = Arrangement.spacedBy(WhelkSpacing.medium)) {
            AccentButton(
                label = stringResource(R.string.presets_save),
                enabled = name.isNotBlank(),
                onClick = { onSave(project.copy(name = name.trim(), systemPrompt = prompt)) },
            )
            OutlineButton(label = stringResource(R.string.presets_cancel), onClick = onCancel)
        }
    }
}
