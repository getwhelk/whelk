package app.whelk.core.storage

import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.whelk_core.PinnedFile
import uniffi.whelk_core.SystemPromptParts
import uniffi.whelk_core.composeSystemPrompt

class ProjectStoreTest {
    private lateinit var record: WhelkRecord
    private lateinit var store: ProjectStore
    private lateinit var conversations: ConversationStore

    @Before
    fun setUp() {
        record = WhelkRecord.inMemory(testSeed)
        store = ProjectStore(record)
        conversations = ConversationStore(record, TestStrings)
    }

    @After
    fun tearDown() = record.close()

    @Test
    fun aFileCannotBePinnedToAProjectThatWasNeverSaved() =
        runTest {
            val unsaved = Project(name = "Never saved")
            var threw = false
            try {
                store.addFile(
                    ProjectFile(projectId = unsaved.id, filename = "notes.md", content = "hi"),
                )
            } catch (e: uniffi.whelk_record.RecordException.Sqlite) {
                threw = true
            }
            assertTrue("a file pinned to an unsaved project must be refused", threw)

            store.save(unsaved)
            store.addFile(
                ProjectFile(projectId = unsaved.id, filename = "notes.md", content = "hi"),
            )
            assertEquals(1, store.files(unsaved.id).size)
        }

    @Test
    fun aProjectRoundTripsAndEditsInPlace() =
        runTest {
            val project = Project(name = "Whelk", systemPrompt = "Be terse.")
            store.save(project)
            assertEquals("Be terse.", store.project(project.id)?.systemPrompt)

            store.save(project.copy(systemPrompt = "Be exact."))
            assertEquals("Be exact.", store.project(project.id)?.systemPrompt)
            assertEquals(1, store.projects().size)
        }

    @Test
    fun filesAddAndRemove() =
        runTest {
            val project = Project(name = "Whelk")
            store.save(project)
            val file = ProjectFile(projectId = project.id, filename = "spec.md", content = "hello")
            store.addFile(file)

            assertEquals(listOf("spec.md"), store.files(project.id).map { it.filename })
            store.removeFile(file.id)
            assertTrue(store.files(project.id).isEmpty())
        }

    @Test
    fun theStoredFileOrderReachesTheCoresComposition() =
        runTest {
            val project = Project(name = "Whelk", systemPrompt = "Be terse.")
            store.save(project)
            store.addFile(
                ProjectFile(
                    projectId = project.id,
                    filename = "spec.md",
                    content = "one",
                    createdAt = 1_000,
                ),
            )
            store.addFile(
                ProjectFile(
                    projectId = project.id,
                    filename = "notes.md",
                    content = "two",
                    createdAt = 2_000,
                ),
            )

            val composed =
                composeSystemPrompt(
                    SystemPromptParts(
                        conversation = null,
                        appDefault = "App default.",
                        project = project.systemPrompt,
                        files = store.files(project.id).map { PinnedFile(it.filename, it.content) },
                    ),
                )

            assertEquals(
                "Be terse.\n\n" +
                    "<file name=\"spec.md\">\none\n</file>\n\n" +
                    "<file name=\"notes.md\">\ntwo\n</file>\n\n" +
                    "App default.",
                composed,
            )
        }

    @Test
    fun deletingAProjectUnlinksItsConversationsRatherThanDeletingThem() =
        runTest {
            val project = Project(name = "Whelk")
            store.save(project)
            store.addFile(ProjectFile(projectId = project.id, filename = "f", content = "c"))
            val conversation = conversations.create(Conversation(title = "In the project"))
            conversations.linkToProject(conversation.id, project.id)

            store.delete(project.id)

            assertEquals(1, conversations.conversations().first().size)
            assertTrue(store.files(project.id).isEmpty())
            assertNull(store.project(project.id))
        }
}
