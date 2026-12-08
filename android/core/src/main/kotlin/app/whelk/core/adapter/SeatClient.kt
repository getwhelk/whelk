package app.whelk.core.adapter

import app.whelk.core.storage.SecretStore
import app.whelk.core.storage.ServerConfig
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.whelk_core.HubCall
import uniffi.whelk_core.SeatInvite
import uniffi.whelk_core.encodeSeatInvite
import uniffi.whelk_core.hubHandshake
import uniffi.whelk_core.hubHandshakeCall
import uniffi.whelk_core.hubWireRequest
import uniffi.whelk_core.licenseCall
import uniffi.whelk_core.licenseInfo
import uniffi.whelk_core.partnerGrant
import uniffi.whelk_core.partnerGrantCall
import uniffi.whelk_core.partnerGrantsCall
import uniffi.whelk_core.renewableGrants
import uniffi.whelk_core.revokePartnerGrantCall
import uniffi.whelk_core.rosterInviteCall
import uniffi.whelk_core.rosterInviteCode
import uniffi.whelk_core.seatAcceptCall
import uniffi.whelk_core.seatLease
import uniffi.whelk_core.seatRenewCall
import uniffi.whelk_core.servedModels
import uniffi.whelk_core.servedModelsCall

data class SeatLicenseInfo(
    val org: String,
    val seats: Int,
    val assigned: Int,
    val expiresAt: Long,
    val licenseToken: String,
)

data class RenewableGrant(
    val id: String,
    val partner: String,
    val allowedModels: List<String>,
    val expiresAt: Long,
)

data class ServedModel(
    val id: String,
    val cloud: Boolean,
)

class SeatClient(
    private val secrets: SecretStore,
) {
    suspend fun accept(
        server: ServerConfig,
        code: String,
        holder: String,
    ): String = lease(send(server, seatAcceptCall(code, holder)))

    suspend fun invite(server: ServerConfig): String =
        rosterInviteCode(send(server, rosterInviteCall()))
            ?: throw AdapterException(AdapterError.Http(200, "no code in the response"))

    fun inviteLink(
        server: ServerConfig,
        code: String,
    ): String = encodeSeatInvite(SeatInvite(server.baseUrl, code, null))

    suspend fun renew(
        server: ServerConfig,
        holder: String,
        bearer: String,
    ): String = lease(send(server, seatRenewCall(holder), bearer))

    suspend fun license(
        server: ServerConfig,
        bearer: String? = null,
    ): SeatLicenseInfo? =
        try {
            licenseInfo(send(server, licenseCall(), bearer))?.let {
                SeatLicenseInfo(it.org, it.seats.toInt(), it.assigned.toInt(), it.exp, it.license)
            }
        } catch (failure: AdapterException) {
            if ((failure.error as? AdapterError.Http)?.status == 404) null else throw failure
        }

    suspend fun deviceKey(
        server: ServerConfig,
        bearer: String? = null,
    ): String? =
        runCatching {
            val handshake = hubHandshake(200u, send(server, hubHandshakeCall(), bearer))
            handshake.devicePublicKey?.trim()?.takeIf { it.isNotEmpty() }
        }.getOrNull()

    suspend fun servedModels(server: ServerConfig): List<ServedModel> =
        servedModels(send(server, servedModelsCall())).map { ServedModel(it.id, it.exposure == "cloud") }

    suspend fun mintPartnerGrant(
        server: ServerConfig,
        partner: String,
        allowedModels: List<String>,
        ratePerMin: Int,
        expiresSeconds: Int,
        renewable: Boolean,
    ): String {
        val call = partnerGrantCall(partner, allowedModels, ratePerMin.toLong(), expiresSeconds.toLong(), renewable)
        return partnerGrant(send(server, call))
            ?: throw AdapterException(AdapterError.Http(200, "no grant in the response"))
    }

    suspend fun renewablePartnerGrants(server: ServerConfig): List<RenewableGrant> =
        parseRenewableGrants(send(server, partnerGrantsCall()))

    suspend fun revokePartnerGrant(
        server: ServerConfig,
        id: String,
    ) {
        send(server, revokePartnerGrantCall(id))
    }

    private fun lease(body: String): String =
        seatLease(body) ?: throw AdapterException(AdapterError.Http(200, "no lease in the response"))

    private suspend fun send(
        server: ServerConfig,
        call: HubCall,
        bearer: String? = null,
    ): String =
        withContext(Dispatchers.IO) {
            val token = (bearer ?: secrets.apiKey(server.id))?.takeIf { it.isNotEmpty() }
            val connection = HttpConnections.open(hubWireRequest(server.baseUrl.trim(), call, token))
            try {
                val status = connection.responseCode
                if (status !in 200..299) {
                    throw AdapterException(
                        AdapterError.Http(status, connection.errorStream?.readBytes()?.decodeToString()),
                    )
                }
                connection.inputStream.readBytes().decodeToString()
            } finally {
                connection.disconnect()
            }
        }
}

fun parseRenewableGrants(body: String): List<RenewableGrant> =
    renewableGrants(body).map { RenewableGrant(it.id, it.partner, it.allowedModels, it.expiresAt) }
