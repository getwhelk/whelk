package app.whelk.core.adapter

import android.content.Context
import app.whelk.core.event.ErrorCode
import app.whelk.core.event.ErrorReason
import app.whelk.core.event.SessionError
import app.whelk.core.event.SessionEvent
import app.whelk.core.event.WhelkJson
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import uniffi.whelk_core.ApprovalRung
import uniffi.whelk_core.ClientFailure
import uniffi.whelk_core.ConnectorEgress
import uniffi.whelk_core.CouncilSeatOption
import uniffi.whelk_core.HubAway
import uniffi.whelk_core.HubCall
import uniffi.whelk_core.HubConnector
import uniffi.whelk_core.HubCouncilSeat
import uniffi.whelk_core.HubGitSource
import uniffi.whelk_core.HubHandshake
import uniffi.whelk_core.HubSessionAsk
import uniffi.whelk_core.SetupApprovals
import uniffi.whelk_core.SseFrame
import uniffi.whelk_core.SseFrameDecoder
import uniffi.whelk_core.approvalRungFromWire
import uniffi.whelk_core.approvalRungWire
import uniffi.whelk_core.connectorEgressFromWire
import uniffi.whelk_core.hubAbortCall
import uniffi.whelk_core.hubAuthUrl
import uniffi.whelk_core.hubAway
import uniffi.whelk_core.hubAwayCall
import uniffi.whelk_core.hubBrought
import uniffi.whelk_core.hubBroughtCall
import uniffi.whelk_core.hubCatalogCall
import uniffi.whelk_core.hubChangeDiffCall
import uniffi.whelk_core.hubChangesCall
import uniffi.whelk_core.hubCheckpoints
import uniffi.whelk_core.hubCheckpointsCall
import uniffi.whelk_core.hubConnectSeconds
import uniffi.whelk_core.hubConnectorAccessCall
import uniffi.whelk_core.hubConnectorAuthCall
import uniffi.whelk_core.hubConnectors
import uniffi.whelk_core.hubCouncilCall
import uniffi.whelk_core.hubCouncilSeatsCall
import uniffi.whelk_core.hubDescribeToolCall
import uniffi.whelk_core.hubDevices
import uniffi.whelk_core.hubDevicesCall
import uniffi.whelk_core.hubDiff
import uniffi.whelk_core.hubDiffCall
import uniffi.whelk_core.hubEventsCall
import uniffi.whelk_core.hubExpectedProtocol
import uniffi.whelk_core.hubHandshake
import uniffi.whelk_core.hubHandshakeCall
import uniffi.whelk_core.hubImagesWithheld
import uniffi.whelk_core.hubIncompatibility
import uniffi.whelk_core.hubIsRefusal
import uniffi.whelk_core.hubLoopStatus
import uniffi.whelk_core.hubLoopStatusCall
import uniffi.whelk_core.hubLoopStopped
import uniffi.whelk_core.hubMcpServers
import uniffi.whelk_core.hubMcpServersCall
import uniffi.whelk_core.hubMentions
import uniffi.whelk_core.hubMentionsCall
import uniffi.whelk_core.hubMessageCall
import uniffi.whelk_core.hubMintCall
import uniffi.whelk_core.hubMintFallsThrough
import uniffi.whelk_core.hubModelCall
import uniffi.whelk_core.hubPatch
import uniffi.whelk_core.hubPermissionCall
import uniffi.whelk_core.hubPickedMcpServers
import uniffi.whelk_core.hubRefsCall
import uniffi.whelk_core.hubRefusal
import uniffi.whelk_core.hubRetryBearer
import uniffi.whelk_core.hubRewindCall
import uniffi.whelk_core.hubRollbackToolCall
import uniffi.whelk_core.hubSessionConnectorsCall
import uniffi.whelk_core.hubSessionGroups
import uniffi.whelk_core.hubSessionId
import uniffi.whelk_core.hubSessions
import uniffi.whelk_core.hubSessionsCall
import uniffi.whelk_core.hubSetConnectorCall
import uniffi.whelk_core.hubSetToolCall
import uniffi.whelk_core.hubShareCall
import uniffi.whelk_core.hubSkills
import uniffi.whelk_core.hubSkillsCall
import uniffi.whelk_core.hubStartLoopCall
import uniffi.whelk_core.hubStopLoopCall
import uniffi.whelk_core.hubToolReviewCall
import uniffi.whelk_core.hubUnshareCall
import uniffi.whelk_core.hubVerdictCall
import uniffi.whelk_core.hubWatchCall
import uniffi.whelk_core.hubWatchEventsCall
import uniffi.whelk_core.hubWireRequest
import uniffi.whelk_core.hubWorkspaces
import uniffi.whelk_core.hubWorkspacesCall
import uniffi.whelk_core.hubWriteChangesCall
import uniffi.whelk_core.modelGapFromApp
import uniffi.whelk_core.parseCouncilSeats
import uniffi.whelk_core.parseHubShare
import uniffi.whelk_core.parseHubWatch
import uniffi.whelk_core.setupApprovalsStartingRung
import java.io.ByteArrayOutputStream
import java.net.HttpURLConnection
import uniffi.whelk_core.HubMcpServer as CoreMcpServer

/** The rung a setup preset starts on, read from the one core ladder. */
fun startingRungFor(choice: SetupApprovals): ApprovalRung =
    approvalRungFromWire(setupApprovalsStartingRung(choice)) ?: ApprovalRung.EVERY_ACTION

class WhelkHubAdapter(
    private val context: Context,
    private val baseUrl: String,
    private val bearerToken: String? = null,
    private val member: String? = null,
) {
    suspend fun createSession(
        workspace: String,
        modelEndpoint: String,
        model: String,
        systemPrompt: String? = null,
        path: String = "session",
        mcpServers: List<String> = emptyList(),
        skills: List<String> = emptyList(),
        policy: ApprovalRung? = null,
        git: HubGitSource? = null,
    ): String =
        withContext(Dispatchers.IO) {
            try {
                requireCompatible(handshake())
            } catch (refused: AdapterException) {
                if (!mintFallsThrough(refused.error)) throw refused
            }
            val call =
                hubMintCall(
                    HubSessionAsk(
                        workspace,
                        model,
                        modelEndpoint,
                        systemPrompt,
                        policy?.let { approvalRungWire(it) },
                        mcpServers,
                        skills,
                        git,
                    ),
                    path,
                )
            val attempt = withCredentialRetry(bearerToken, member, { isRefusal(it.status) }) { run(call, it) }
            if (attempt.status !in 200..299) throw refusalException(attempt.status, attempt.body)
            hubSessionId(attempt.body)
                ?: throw AdapterException(AdapterError.Http(attempt.status, "no session_id in the response"))
        }

    data class Received(
        val event: SessionEvent,
        val raw: String,
        val seq: Long?,
    )

    fun events(
        sessionId: String,
        sinceSeq: Long? = null,
    ): Flow<Received> = stream(hubEventsCall(sessionId, sinceSeq ?: REPLAY_FROM_START), watching = false)

    fun watchEvents(
        share: String,
        sinceSeq: Long? = null,
    ): Flow<Received> = stream(hubWatchEventsCall(share, sinceSeq ?: REPLAY_FROM_START), watching = true)

    private fun stream(
        call: HubCall,
        watching: Boolean,
    ): Flow<Received> =
        flow {
            var connection = openStream(call, bearerToken)
            val decoder = SseFrameDecoder()
            coroutineScope {
                val closer = launch(start = CoroutineStart.UNDISPATCHED) { disconnectOnCancel { connection } }
                try {
                    if (!watching) {
                        retryBearer(connection.responseCode, bearerToken, member)?.let { retry ->
                            connection.disconnect()
                            connection = openStream(call, retry)
                        }
                        if (isRefusal(connection.responseCode)) nameSkewIfRefused(connection.responseCode)
                    }
                    val code = connection.responseCode
                    if (code !in 200..299) {
                        throw refusalException(
                            code,
                            connection.errorStream
                                ?.readBytes()
                                ?.decodeToString()
                                .orEmpty(),
                        )
                    }
                    val stream = connection.inputStream
                    val chunk = ByteArray(4096)
                    val line = ByteArrayOutputStream(4096)
                    while (true) {
                        currentCoroutineContext().ensureActive()
                        val read = stream.read(chunk)
                        if (read < 0) break
                        for (index in 0 until read) {
                            val byte = chunk[index]
                            line.write(byte.toInt())
                            if (byte == 0x0A.toByte()) {
                                decoder.push(line.toByteArray()).forEach { emitFrame(it) }
                                line.reset()
                            }
                        }
                        if (decoder.overflowed()) throw AdapterException(AdapterError.from(ClientFailure.FrameTooLarge))
                    }
                    if (line.size() > 0) decoder.push(line.toByteArray()).forEach { emitFrame(it) }
                    decoder.finish().forEach { emitFrame(it) }
                } catch (cancellation: CancellationException) {
                    throw cancellation
                } catch (failure: Throwable) {
                    currentCoroutineContext().ensureActive()
                    throw (failure as? AdapterException)
                        ?: AdapterException(
                            AdapterError.Network(
                                AdapterError.Kind.CONNECTION_LOST,
                                failure.message ?: "the event stream dropped",
                            ),
                        )
                } finally {
                    closer.cancel()
                    decoder.close()
                }
            }
        }.flowOn(Dispatchers.IO)

    private suspend fun disconnectOnCancel(connection: () -> HttpURLConnection) {
        try {
            awaitCancellation()
        } finally {
            connection().disconnect()
        }
    }

    private suspend fun kotlinx.coroutines.flow.FlowCollector<Received>.emitFrame(frame: SseFrame) {
        if (frame.data.isBlank()) return
        rawFrameReceived(frame.data, frame.id?.toLongOrNull())?.let {
            emit(it)
            return
        }
        val fallback =
            SessionEvent.Failure(
                SessionError(
                    code = ErrorCode.DECODE,
                    message = context.getString(app.whelk.core.R.string.error_stream_unreadable),
                    underlying = "hub frame failed to decode: ${frame.data}",
                    messageKey = ErrorReason.STREAM_UNREADABLE,
                ),
            )
        emit(
            Received(
                fallback,
                WhelkJson.encodeToString(SessionEvent.serializer(), fallback),
                frame.id?.toLongOrNull(),
            ),
        )
    }

    suspend fun sendMessage(
        sessionId: String,
        text: String,
        queueId: String? = null,
        images: List<String> = emptyList(),
        messageId: String? = queueId,
    ): Boolean =
        withContext(Dispatchers.IO) {
            hubImagesWithheld(send(hubMessageCall(sessionId, text, queueId, messageId, images, 0u)))
        }

    suspend fun setModel(
        sessionId: String,
        model: String,
    ) = withContext(Dispatchers.IO) { send(hubModelCall(sessionId, model)) }

    suspend fun councilSeats(sessionId: String): List<CouncilSeatOption> =
        withContext(Dispatchers.IO) { parseCouncilSeats(send(hubCouncilSeatsCall(sessionId))) }

    suspend fun startCouncil(
        sessionId: String,
        text: String,
        seats: List<HubCouncilSeat>,
        review: Boolean,
        chairman: String?,
    ) = withContext(Dispatchers.IO) { send(hubCouncilCall(sessionId, text, seats, review, chairman)) }

    suspend fun answerPermission(
        sessionId: String,
        requestId: String,
        optionId: String,
    ) = withContext(Dispatchers.IO) { send(hubPermissionCall(sessionId, requestId, optionId)) }

    suspend fun abort(sessionId: String) = withContext(Dispatchers.IO) { send(hubAbortCall(sessionId)) }

    suspend fun diff(sessionId: String): String =
        withContext(Dispatchers.IO) { hubDiff(send(hubDiffCall(sessionId))).orEmpty() }

    suspend fun changes(sessionId: String): String = withContext(Dispatchers.IO) { send(hubChangesCall(sessionId)) }

    suspend fun changeRefs(sessionId: String): String = withContext(Dispatchers.IO) { send(hubRefsCall(sessionId)) }

    suspend fun changeDiff(
        sessionId: String,
        path: String,
    ): String = withContext(Dispatchers.IO) { hubPatch(send(hubChangeDiffCall(sessionId, path))).orEmpty() }

    suspend fun writeChanges(
        sessionId: String,
        action: String,
        body: Map<String, String>,
    ): String = withContext(Dispatchers.IO) { send(hubWriteChangesCall(sessionId, action, body)) }

    data class Checkpoint(
        val reference: String,
        val commit: String,
        val turn: Long,
        val label: String,
        val createdAt: Long,
    )

    suspend fun checkpoints(sessionId: String): List<Checkpoint> =
        withContext(Dispatchers.IO) {
            hubCheckpoints(send(hubCheckpointsCall(sessionId)))
                .orEmpty()
                .map { Checkpoint(it.reference, it.commit, it.turn, it.label, it.createdAt) }
        }

    suspend fun rewind(
        sessionId: String,
        index: Int,
    ) = withContext(Dispatchers.IO) { send(hubRewindCall(sessionId, index.toLong())) }

    data class LoopStatus(
        val active: Boolean,
        val spentMicros: Long?,
        val spendCapMicros: Long?,
        val loopSpentMicros: Long?,
        val ruleFlags: List<String>,
        val hooksRun: List<String>,
    )

    suspend fun startLoop(
        sessionId: String,
        prompt: String,
        maxIterations: UInt,
        doneMarker: String?,
        maxSpendMicros: ULong,
    ) = withContext(Dispatchers.IO) {
        send(hubStartLoopCall(sessionId, prompt, maxIterations, doneMarker, maxSpendMicros))
    }

    suspend fun verdict(
        sessionId: String,
        messageId: String,
        verdict: String,
        correction: String?,
    ) = withContext(Dispatchers.IO) {
        send(hubVerdictCall(sessionId, messageId, verdict, correction?.takeIf { it.isNotBlank() }))
    }

    suspend fun stopLoop(sessionId: String): Boolean =
        withContext(Dispatchers.IO) { hubLoopStopped(send(hubStopLoopCall(sessionId))) }

    suspend fun loopStatus(sessionId: String): LoopStatus =
        withContext(Dispatchers.IO) { parseLoopStatus(send(hubLoopStatusCall(sessionId))) }

    data class MentionCandidates(
        val candidates: List<String> = emptyList(),
        val total: Int = 0,
    )

    data class ConnectorInfo(
        val id: String,
        val displayName: String,
        val badged: Boolean,
        val enabled: Boolean,
        val auth: String,
        val costMicros: Long? = null,
        val egress: ConnectorEgress = ConnectorEgress.Unknown,
        val access: String? = null,
    )

    data class SessionSummary(
        val sessionId: String,
        val workspace: String,
        val model: String,
        val looping: Boolean,
        val loopRemaining: Int,
        val loopTotal: Int,
        val scheduled: Boolean,
        val intervalSecs: Long?,
        val awaitingYou: Boolean,
        val turns: Int,
        val status: String,
        val parentId: String?,
        val shared: Boolean = false,
    )

    data class SessionGroup(
        val session: SessionSummary,
        val children: List<SessionSummary>,
    )

    suspend fun listSessions(): List<SessionSummary> =
        withContext(Dispatchers.IO) { parseSessions(send(hubSessionsCall())) }

    suspend fun listSessionGroups(): List<SessionGroup> =
        withContext(Dispatchers.IO) { parseSessionGroups(send(hubSessionsCall())) }

    suspend fun share(sessionId: String): String =
        withContext(Dispatchers.IO) {
            parseHubShare(send(hubShareCall(sessionId)))
                ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)
        }

    suspend fun unshare(sessionId: String): Boolean =
        withContext(Dispatchers.IO) { parseRevoked(send(hubUnshareCall(sessionId))) }

    suspend fun watchSummary(share: String): SessionSummary =
        withContext(Dispatchers.IO) {
            val attempt = run(hubWatchCall(share), bearerToken)
            if (attempt.status !in 200..299) throw refusalException(attempt.status, attempt.body)
            parseWatch(attempt.body)
        }

    suspend fun whileAway(since: Long?): HubAway =
        withContext(Dispatchers.IO) {
            hubAway(send(hubAwayCall(since)))
                ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)
        }

    suspend fun connectorAuthUrl(connectorId: String): String =
        withContext(Dispatchers.IO) {
            hubAuthUrl(send(hubConnectorAuthCall(connectorId)), baseUrl.trim())
                ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)
        }

    suspend fun connectors(sessionId: String): List<ConnectorInfo> =
        withContext(Dispatchers.IO) { parseConnectors(send(hubSessionConnectorsCall(sessionId))) }

    suspend fun catalog(): List<ConnectorInfo> = withContext(Dispatchers.IO) { parseConnectors(send(hubCatalogCall())) }

    suspend fun devices(): List<uniffi.whelk_core.HubDevice> =
        withContext(Dispatchers.IO) { hubDevices(send(hubDevicesCall())).orEmpty() }

    suspend fun skills(): List<uniffi.whelk_core.HubSkill> =
        withContext(Dispatchers.IO) { hubSkills(send(hubSkillsCall())).orEmpty() }

    suspend fun mentionCandidates(
        sessionId: String,
        prefix: String,
    ): MentionCandidates =
        withContext(Dispatchers.IO) {
            parseMentionCandidates(send(hubMentionsCall(sessionId, prefix), probeSkew = false))
        }

    suspend fun setConnectorAccess(
        id: String,
        access: String,
    ) = withContext(Dispatchers.IO) { send(hubConnectorAccessCall(id, access)) }

    suspend fun setConnector(
        sessionId: String,
        id: String,
        enabled: Boolean,
    ) = withContext(Dispatchers.IO) { send(hubSetConnectorCall(sessionId, id, enabled)) }

    data class NamedMcpServer(
        val name: String,
        val healthy: Boolean,
        val problem: String? = null,
    )

    suspend fun mcpServers(): List<NamedMcpServer> =
        withContext(Dispatchers.IO) {
            parseNamedMcpServers(send(hubMcpServersCall()))
                ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)
        }

    data class KnownWorkspace(
        val path: String,
        val source: String,
    )

    suspend fun workspaces(): List<KnownWorkspace> =
        withContext(Dispatchers.IO) {
            parseWorkspaces(send(hubWorkspacesCall()))
                ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)
        }

    data class BroughtConnector(
        val id: String,
        val transport: Transport,
        val reaches: String?,
        val program: String?,
        val verified: Boolean,
        val served: Boolean,
        val refusal: String?,
        val tier: String? = null,
        val boundary: String? = null,
    ) {
        enum class Transport {
            REMOTE,
            STDIO,
            UNKNOWN,
            ;

            companion object {
                fun from(raw: String?): Transport =
                    when (raw) {
                        "remote" -> REMOTE
                        "stdio" -> STDIO
                        else -> UNKNOWN
                    }
            }
        }
    }

    data class BroughtConnectors(
        val gatewayEnabled: Boolean,
        val brought: List<BroughtConnector>,
    )

    suspend fun broughtConnectors(): BroughtConnectors =
        withContext(Dispatchers.IO) { parseBroughtConnectors(send(hubBroughtCall())) }

    data class PluginRow(
        val id: String,
        val name: String,
        val summary: String,
        val description: String,
        val category: String,
        val publisher: String,
        val homepage: String?,
        val icon: String?,
        val boundary: String,
        val isPrivate: Boolean,
        val tier: String,
        val license: String,
        val paid: Boolean,
        val reaches: List<String>?,
        val installed: Boolean,
        val enabled: Boolean,
        val approved: Boolean,
    )

    suspend fun pluginCatalog(): List<PluginRow> =
        withContext(Dispatchers.IO) { parsePluginCatalog(send(pluginCatalogCall())) }

    suspend fun installPlugin(id: String): List<PluginRow> =
        withContext(Dispatchers.IO) { parsePluginCatalog(send(pluginInstallCall(id))) }

    suspend fun uninstallPlugin(id: String): List<PluginRow> =
        withContext(Dispatchers.IO) { parsePluginCatalog(send(pluginUninstallCall(id))) }

    private fun pluginCatalogCall(): HubCall =
        HubCall("GET", "plugins/catalog", emptyList(), null, PLUGIN_READ_SECONDS, false)

    private fun pluginInstallCall(id: String): HubCall =
        HubCall("POST", "plugins/install", emptyList(), pluginIdBody(id), PLUGIN_READ_SECONDS, false)

    private fun pluginUninstallCall(id: String): HubCall =
        HubCall("POST", "plugins/uninstall", emptyList(), pluginIdBody(id), PLUGIN_READ_SECONDS, false)

    private fun pluginIdBody(id: String): String = buildJsonObject { put("id", id) }.toString()

    suspend fun toolReview(): ToolReview = withContext(Dispatchers.IO) { ToolReview.parse(send(hubToolReviewCall())) }

    suspend fun setTool(
        name: String,
        enabled: Boolean,
    ): ReviewedTool = withContext(Dispatchers.IO) { ReviewedTool.parse(send(hubSetToolCall(name, enabled))) }

    suspend fun describeTool(
        name: String,
        text: String,
    ): ReviewedTool = withContext(Dispatchers.IO) { ReviewedTool.parse(send(hubDescribeToolCall(name, text))) }

    suspend fun rollbackTool(
        name: String,
        version: Int,
    ): ReviewedTool =
        withContext(Dispatchers.IO) { ReviewedTool.parse(send(hubRollbackToolCall(name, version.toLong()))) }

    data class Handshake(
        val name: String,
        val version: String,
        val wireProtocol: Int?,
        val devicePublicKey: String?,
    )

    suspend fun handshake(): Handshake =
        withContext(Dispatchers.IO) {
            val attempt = run(hubHandshakeCall(), member ?: bearerToken)
            if (attempt.status != 404 && attempt.status !in 200..299) {
                throw AdapterException(AdapterError.Http(attempt.status, attempt.body.takeIf { it.isNotEmpty() }))
            }
            val decoded = hubHandshake(attempt.status.toUShort(), attempt.body)
            Handshake(decoded.name, decoded.version, decoded.wireProtocol?.toInt(), decoded.devicePublicKey)
        }

    suspend fun modelGap(): String? =
        withContext(Dispatchers.IO) {
            val attempt = run(hubHandshakeCall(), member ?: bearerToken)
            if (attempt.status !in 200..299) null else modelGapFromApp(attempt.body)?.notice
        }

    fun requireCompatible(handshake: Handshake) {
        val core =
            HubHandshake(handshake.name, handshake.version, handshake.wireProtocol?.toUInt(), handshake.devicePublicKey)
        hubIncompatibility(core, baseUrl)?.let { throw AdapterException(AdapterError.from(it)) }
    }

    suspend fun enterprisePolicy(): String? =
        withContext(Dispatchers.IO) {
            val call = HubCall("GET", "enterprise/policy", emptyList(), null, ENTERPRISE_POLICY_SECONDS, false)
            val attempt =
                runCatching {
                    withCredentialRetry(bearerToken, member, { isRefusal(it.status) }) { run(call, it) }
                }.getOrNull()
            attempt?.takeIf { it.status == 200 }?.body
        }

    suspend fun ping(): Boolean =
        try {
            requireCompatible(handshake())
            true
        } catch (cancellation: CancellationException) {
            throw cancellation
        } catch (
            @Suppress("TooGenericExceptionCaught") failure: Exception,
        ) {
            false
        }

    private data class Attempt(
        val status: Int,
        val body: String,
    )

    private fun connect(
        call: HubCall,
        bearer: String?,
        readTimeoutMillis: Int,
    ): HttpURLConnection = HttpConnections.open(hubWireRequest(baseUrl.trim(), call, bearer), readTimeoutMillis)

    private fun timeoutMillis(call: HubCall): Int =
        if (call.timeoutSeconds == 0u) HttpConnections.REQUEST_TIMEOUT_MILLIS else call.timeoutSeconds.toInt() * 1000

    private fun run(
        call: HubCall,
        bearer: String?,
    ): Attempt {
        val connection = connect(call, bearer, timeoutMillis(call))
        try {
            val status = connection.responseCode
            val stream = if (status in 200..299) connection.inputStream else connection.errorStream
            return Attempt(status, stream?.readBytes()?.decodeToString().orEmpty())
        } finally {
            connection.disconnect()
        }
    }

    private fun openStream(
        call: HubCall,
        bearer: String?,
    ): HttpURLConnection = connect(call, bearer, STREAM_TIMEOUT)

    private suspend fun nameSkewIfRefused(status: Int) {
        if (!isRefusal(status)) return
        val handshake = runCatching { handshake() }.getOrNull() ?: return
        requireCompatible(handshake)
    }

    private suspend fun send(
        call: HubCall,
        probeSkew: Boolean = true,
    ): String {
        val attempt = withCredentialRetry(bearerToken, member, { isRefusal(it.status) }) { run(call, it) }
        if (probeSkew && isRefusal(attempt.status)) nameSkewIfRefused(attempt.status)
        if (attempt.status !in 200..299) throw refusalException(attempt.status, attempt.body)
        return attempt.body
    }

    private fun refusalException(
        status: Int,
        body: String,
    ): AdapterException = AdapterException(classifyRefusal(status, body))

    companion object {
        internal fun classifyRefusal(
            status: Int,
            body: String,
        ): AdapterError = AdapterError.from(hubRefusal(status.coerceAtLeast(0).toUShort(), body))

        internal fun <T> withCredentialRetry(
            token: String?,
            member: String?,
            isRefusal: (T) -> Boolean,
            attempt: (String?) -> T,
        ): T {
            val first = attempt(token)
            if (isRefusal(first)) {
                hubRetryBearer(401u, token, member)?.let { return attempt(it) }
            }
            return first
        }

        internal fun isRefusal(status: Int) = hubIsRefusal(status.coerceAtLeast(0).toUShort())

        internal fun retryBearer(
            status: Int,
            token: String?,
            member: String?,
        ): String? = hubRetryBearer(status.coerceAtLeast(0).toUShort(), token, member)

        internal fun mintFallsThrough(error: AdapterError): Boolean =
            error is AdapterError.Http && hubMintFallsThrough(error.status.coerceAtLeast(0).toUShort())

        internal fun parseConnectors(body: String): List<ConnectorInfo> =
            (hubConnectors(body) ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)).map(::connectorInfo)

        private fun connectorInfo(connector: HubConnector): ConnectorInfo =
            ConnectorInfo(
                id = connector.id,
                displayName = connector.displayName,
                badged = connector.badged,
                enabled = connector.enabled,
                auth = connector.auth,
                costMicros = connector.costMicros?.toLong(),
                egress =
                    connector.egress?.let { connectorEgressFromWire(it.policy, it.hosts) }
                        ?: ConnectorEgress.Unknown,
                access = connector.access,
            )

        internal fun parseMentionCandidates(body: String): MentionCandidates =
            hubMentions(body).let { MentionCandidates(it.candidates, it.total.toInt()) }

        internal fun parseImagesWithheld(body: String): Boolean = hubImagesWithheld(body)

        fun parseNamedMcpServers(body: String): List<NamedMcpServer>? =
            hubMcpServers(body)?.map { NamedMcpServer(it.name, it.healthy, it.problem) }

        fun parseWorkspaces(body: String): List<KnownWorkspace>? =
            hubWorkspaces(body)?.map { KnownWorkspace(it.path, it.source) }

        fun pickedMcpServers(
            servers: List<NamedMcpServer>,
            picked: Set<String>,
        ): List<String> =
            hubPickedMcpServers(servers.map { CoreMcpServer(it.name, it.healthy, it.problem) }, picked.toList())

        internal fun parseBroughtConnectors(body: String): BroughtConnectors {
            val brought = hubBrought(body) ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)
            return BroughtConnectors(
                gatewayEnabled = brought.gatewayEnabled,
                brought =
                    brought.brought.map {
                        BroughtConnector(
                            id = it.id,
                            transport = BroughtConnector.Transport.from(it.transport),
                            reaches = it.reaches,
                            program = it.program,
                            verified = it.verified,
                            served = it.served,
                            refusal = it.refusal,
                            tier = it.tier,
                            boundary = it.boundary,
                        )
                    },
            )
        }

        internal fun parsePluginCatalog(body: String): List<PluginRow> =
            runCatching { WhelkJson.decodeFromString(PluginCatalogWire.serializer(), body) }
                .getOrElse { throw AdapterException(AdapterError.ServerAnswerUnreadable) }
                .plugins
                .map(::pluginRow)

        private fun pluginRow(wire: PluginRowWire): PluginRow =
            PluginRow(
                id = wire.id,
                name = wire.name.ifEmpty { wire.id },
                summary = wire.summary,
                description = wire.description,
                category = wire.category,
                publisher = wire.publisher,
                homepage = wire.homepage,
                icon = wire.icon,
                boundary = wire.boundary,
                isPrivate = wire.isPrivate,
                tier = wire.tier,
                license = wire.license,
                paid = wire.paid,
                reaches = wire.reaches,
                installed = wire.installed,
                enabled = wire.enabled,
                approved = wire.approved,
            )

        internal fun rawFrameReceived(
            data: String,
            seq: Long?,
        ): Received? {
            val decoded =
                runCatching { WhelkJson.decodeFromString(SessionEvent.serializer(), data) }
                    .getOrNull() ?: return null
            return Received(decoded, data, seq)
        }

        private fun summary(it: uniffi.whelk_core.HubSessionSummary): SessionSummary =
            SessionSummary(
                sessionId = it.sessionId,
                workspace = it.workspace,
                model = it.model,
                looping = it.looping,
                loopRemaining = it.loopRemaining.toInt(),
                loopTotal = it.loopTotal.toInt(),
                scheduled = it.scheduled,
                intervalSecs = it.intervalSecs,
                awaitingYou = it.awaitingYou,
                turns = it.turns.toInt(),
                status = it.status,
                parentId = it.parentId,
                shared = it.shared,
            )

        internal fun parseSessions(body: String): List<SessionSummary> =
            (hubSessions(body) ?: throw AdapterException(AdapterError.ServerAnswerUnreadable))
                .map(::summary)

        internal fun parseSessionGroups(body: String): List<SessionGroup> =
            (hubSessionGroups(body) ?: throw AdapterException(AdapterError.ServerAnswerUnreadable))
                .map { SessionGroup(summary(it.session), it.children.map(::summary)) }

        internal fun parseWatch(body: String): SessionSummary =
            summary(parseHubWatch(body) ?: throw AdapterException(AdapterError.ServerAnswerUnreadable))

        internal fun parseRevoked(body: String): Boolean =
            runCatching {
                WhelkJson
                    .parseToJsonElement(body)
                    .jsonObject["revoked"]
                    ?.jsonPrimitive
                    ?.booleanOrNull
            }.getOrNull() ?: false

        internal fun parseLoopStatus(body: String): LoopStatus {
            val status = hubLoopStatus(body) ?: throw AdapterException(AdapterError.ServerAnswerUnreadable)
            return LoopStatus(
                active = status.active,
                spentMicros = status.spentMicros?.toLong(),
                spendCapMicros = status.spendCapMicros?.toLong(),
                loopSpentMicros = status.loopSpentMicros?.toLong(),
                ruleFlags = status.ruleFlags,
                hooksRun = status.hooksRun,
            )
        }

        const val STREAM_TIMEOUT = 300_000

        private val PLUGIN_READ_SECONDS: UInt = 15u

        private val ENTERPRISE_POLICY_SECONDS: UInt = 15u

        val MINT_TIMEOUT_SECONDS: Long = hubConnectSeconds().toLong()

        val EXPECTED_PROTOCOL: Int = hubExpectedProtocol().toInt()

        const val REPLAY_FROM_START = -1L
    }
}

@Serializable
private data class PluginCatalogWire(
    val plugins: List<PluginRowWire> = emptyList(),
)

@Serializable
private data class PluginRowWire(
    val id: String,
    val name: String = "",
    val summary: String = "",
    val description: String = "",
    val category: String = "",
    val publisher: String = "",
    val homepage: String? = null,
    val icon: String? = null,
    val boundary: String = "",
    @SerialName("private") val isPrivate: Boolean = false,
    val tier: String = "",
    val license: String = "",
    val paid: Boolean = false,
    val reaches: List<String>? = null,
    val installed: Boolean = false,
    val enabled: Boolean = false,
    val approved: Boolean = false,
)
