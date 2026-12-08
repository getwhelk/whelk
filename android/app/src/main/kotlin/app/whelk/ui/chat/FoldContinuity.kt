package app.whelk.ui.chat

object FoldContinuity {
    fun scrollsToEnd(
        initialScrollDone: Boolean,
        isStreaming: Boolean,
        restedAtEnd: Boolean,
    ): Boolean = !initialScrollDone || (isStreaming && restedAtEnd)

    fun followsOwnSend(
        sentFromSize: Int?,
        currentSize: Int,
    ): Boolean = sentFromSize != null && currentSize > sentFromSize
}
