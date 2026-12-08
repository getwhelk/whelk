package app.whelk.ui.chat

import android.content.ClipData
import android.content.ClipDescription
import android.net.Uri
import android.view.View
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.draganddrop.dragAndDropSource
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.DragAndDropTransferData
import androidx.compose.ui.draganddrop.mimeTypes
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import uniffi.whelk_core.DroppedItem
import uniffi.whelk_core.classifyDroppedItem
import uniffi.whelk_core.draggedLink
import uniffi.whelk_core.insertDroppedText

const val CLIP_LABEL = "Whelk"

data class ComposerDrops(
    val attachments: List<String>,
    val text: List<String>,
)

fun sortDrops(items: List<String>): ComposerDrops {
    val attachments = mutableListOf<String>()
    val text = mutableListOf<String>()
    items.forEach { item ->
        when (classifyDroppedItem(item)) {
            DroppedItem.ATTACHMENT -> attachments += item.trim()
            DroppedItem.COMPOSER_TEXT -> text += item
            DroppedItem.IGNORED -> Unit
        }
    }
    return ComposerDrops(attachments, text)
}

fun TextFieldValue.withDropped(dropped: String): TextFieldValue {
    val start = text.utf8Length(selection.min)
    val end = text.utf8Length(selection.max)
    val edit = insertDroppedText(text, start.toUInt(), end.toUInt(), dropped)
    val bytes = edit.text.toByteArray(Charsets.UTF_8)
    val caret = String(bytes, 0, edit.caret.toInt().coerceIn(0, bytes.size), Charsets.UTF_8).length
    return TextFieldValue(edit.text, TextRange(caret))
}

private fun String.utf8Length(utf16: Int): Int {
    val prefix = substring(0, utf16.coerceIn(0, length))
    return prefix.toByteArray(Charsets.UTF_8).size
}

fun draggedClip(
    label: String,
    text: String,
): ClipData {
    val link = draggedLink(text) ?: return ClipData.newPlainText(label, text)
    return ClipData(
        label,
        arrayOf(ClipDescription.MIMETYPE_TEXT_PLAIN, ClipDescription.MIMETYPE_TEXT_URILIST),
        ClipData.Item(link, null, Uri.parse(link)),
    )
}

fun Modifier.dragTextOut(
    label: String,
    text: String,
): Modifier =
    dragAndDropSource { _ ->
        DragAndDropTransferData(
            clipData = draggedClip(label, text),
            flags = View.DRAG_FLAG_GLOBAL,
        )
    }

private val acceptedMimeTypes = listOf("text/", "image/", "application/")

private fun DragAndDropEvent.droppedItems(): List<String> {
    val clip = toAndroidDragEvent().clipData ?: return emptyList()
    return (0 until clip.itemCount).mapNotNull { index ->
        val item = clip.getItemAt(index)
        item.uri?.toString() ?: item.text?.toString()
    }
}

fun Modifier.composerDropTarget(
    onText: (String) -> Unit,
    onFiles: (List<Uri>) -> Unit,
): Modifier =
    composed {
        val activity = LocalActivity.current
        val currentOnText = rememberUpdatedState(onText)
        val currentOnFiles = rememberUpdatedState(onFiles)
        val target =
            remember(activity) {
                object : DragAndDropTarget {
                    override fun onDrop(event: DragAndDropEvent): Boolean {
                        val drops = sortDrops(event.droppedItems())
                        if (drops.attachments.isNotEmpty()) {
                            activity?.requestDragAndDropPermissions(event.toAndroidDragEvent())
                            currentOnFiles.value(drops.attachments.map(Uri::parse))
                        }
                        drops.text.forEach { currentOnText.value(it) }
                        return drops.attachments.isNotEmpty() || drops.text.isNotEmpty()
                    }
                }
            }
        dragAndDropTarget(
            shouldStartDragAndDrop = { event ->
                event.mimeTypes().any { mime -> acceptedMimeTypes.any { mime.startsWith(it) } }
            },
            target = target,
        )
    }
