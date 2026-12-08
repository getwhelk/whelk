package app.whelk.export

import android.content.Context
import android.net.Uri
import androidx.core.content.FileProvider
import uniffi.whelk_core.safeFileName
import java.io.File

object TranscriptExportFile {
    private const val DIRECTORY = "exports"

    fun clear(context: Context) {
        File(context.cacheDir, DIRECTORY).listFiles()?.forEach { it.delete() }
    }

    fun write(
        context: Context,
        title: String,
        markdown: String,
    ): Uri {
        val directory = File(context.cacheDir, DIRECTORY)
        clear(context)
        directory.mkdirs()
        val file = File(directory, "${safeName(title)}.md")
        file.writeText(markdown)
        return FileProvider.getUriForFile(context, "${context.packageName}.exports", file)
    }

    private fun safeName(title: String): String = safeFileName(title)
}
