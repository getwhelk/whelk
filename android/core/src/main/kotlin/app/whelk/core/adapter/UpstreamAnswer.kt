package app.whelk.core.adapter

import java.net.HttpURLConnection

data class UpstreamAnswer(
    val upstream: String?,
    val cloud: Boolean,
) {
    companion object {
        fun from(connection: HttpURLConnection): UpstreamAnswer? =
            from(
                exposure = connection.getHeaderField("X-Whelk-Exposure"),
                upstream = connection.getHeaderField("X-Whelk-Upstream"),
            )

        fun from(
            exposure: String?,
            upstream: String?,
        ): UpstreamAnswer? {
            val said = exposure?.trim()?.takeIf { it.isNotEmpty() } ?: return null
            return UpstreamAnswer(
                upstream = upstream?.trim()?.takeIf { it.isNotEmpty() },
                cloud = said.equals("cloud", ignoreCase = true),
            )
        }
    }
}
