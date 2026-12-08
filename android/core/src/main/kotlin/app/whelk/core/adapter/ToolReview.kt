package app.whelk.core.adapter

import uniffi.whelk_core.hubReviewedTool
import uniffi.whelk_core.hubToolReview
import uniffi.whelk_core.ApiToolSource as CoreSource
import uniffi.whelk_core.ReviewedTool as CoreTool
import uniffi.whelk_core.ToolVersion as CoreVersion

data class ToolReview(
    val tools: List<ReviewedTool> = emptyList(),
    val sources: List<ApiToolSource> = emptyList(),
) {
    fun replacing(tool: ReviewedTool): ToolReview = copy(tools = tools.map { if (it.name == tool.name) tool else it })

    companion object {
        fun parse(body: String): ToolReview {
            val review = hubToolReview(body) ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)
            return ToolReview(review.tools.map(ReviewedTool::from), review.sources.map(ApiToolSource::from))
        }
    }
}

data class ReviewedTool(
    val name: String,
    val source: String,
    val kind: String,
    val enabled: Boolean,
    val reads: Boolean? = null,
    val description: String,
    val version: Int,
    val versions: List<ToolVersion> = emptyList(),
) {
    companion object {
        const val MCP_KIND = "mcp"
        const val OPENAPI_KIND = "openapi"

        fun parse(body: String): ReviewedTool =
            from(hubReviewedTool(body) ?: throw AdapterException(AdapterError.ServerAnswerUnreadable))

        internal fun from(tool: CoreTool): ReviewedTool =
            ReviewedTool(
                name = tool.name,
                source = tool.source,
                kind = tool.kind,
                enabled = tool.enabled,
                reads = tool.reads,
                description = tool.description,
                version = tool.version.toInt(),
                versions = tool.versions.map(ToolVersion::from),
            )
    }
}

data class ToolVersion(
    val version: Int,
    val kind: String,
    val text: String,
    val at: Long,
    val from: Int? = null,
    val diff: List<ToolDiffLine> = emptyList(),
) {
    companion object {
        internal fun from(version: CoreVersion): ToolVersion =
            ToolVersion(
                version = version.version.toInt(),
                kind = version.kind,
                text = version.text,
                at = version.at,
                from = version.from?.toInt(),
                diff = version.diff.map { ToolDiffLine(it.op, it.text) },
            )
    }
}

data class ToolDiffLine(
    val op: String,
    val text: String,
) {
    companion object {
        const val ADDED = "add"
        const val REMOVED = "remove"
    }
}

data class ApiToolSource(
    val id: String,
    val title: String,
    val document: String,
    val baseUrl: String,
    val credential: Boolean = false,
    val skipped: List<String> = emptyList(),
    val drafting: Boolean = false,
) {
    companion object {
        internal fun from(source: CoreSource): ApiToolSource =
            ApiToolSource(
                id = source.id,
                title = source.title,
                document = source.document,
                baseUrl = source.baseUrl,
                credential = source.credential,
                skipped = source.skipped,
                drafting = source.drafting,
            )
    }
}
