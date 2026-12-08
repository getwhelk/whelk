package app.whelk.core.storage

import uniffi.whelk_core.SpeakerLabels
import java.io.File
import java.nio.file.Files

internal object TestStrings : RecordStrings {
    override val untitledArtifact = "Untitled artifact"
    override val speakers =
        SpeakerLabels(user = "You", assistant = "Assistant", system = "System", toolResult = "Result")
    override val logUnreadable = "This conversation can't be read."
}

internal val testSeed: ByteArray get() = ByteArray(32) { 7 }

internal val testKey: ByteArray get() = ByteArray(32) { (it * 11).toByte() }

internal fun scratchRecordPath(): String {
    val directory = Files.createTempDirectory("whelk-record-test").toFile()
    directory.deleteOnExit()
    return File(directory, WhelkRecord.FILE_NAME).path
}
