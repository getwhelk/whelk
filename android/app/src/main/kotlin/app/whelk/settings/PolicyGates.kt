package app.whelk.settings

import app.whelk.core.adapter.WhelkHubAdapter
import app.whelk.core.storage.ServerConfig
import uniffi.whelk_core.TeamPolicy
import uniffi.whelk_core.policyAllowsConnector
import uniffi.whelk_core.policyAllowsEndpoint

fun cloudRefuses(
    policy: TeamPolicy,
    server: ServerConfig,
): Boolean = !policyAllowsEndpoint(policy, server.kind.wire, server.baseUrl)

fun serversAllowedBy(
    policy: TeamPolicy,
    servers: List<ServerConfig>,
): List<ServerConfig> = servers.filterNot { cloudRefuses(policy, it) }

fun serverListOpen(managed: TeamPolicy?): Boolean = managed?.lockServers != true

fun serverSaveAllowed(
    managed: TeamPolicy?,
    policy: TeamPolicy,
    server: ServerConfig,
): Boolean = serverListOpen(managed) && !cloudRefuses(policy, server)

fun managedAllowsSave(
    settings: WhelkSettings,
    server: ServerConfig,
): Boolean = serverSaveAllowed(settings.managedPolicy.value, settings.policy.value, server)

fun allowedConnectors(
    policy: TeamPolicy,
    catalog: List<WhelkHubAdapter.ConnectorInfo>,
): List<WhelkHubAdapter.ConnectorInfo> = catalog.filter { policyAllowsConnector(policy, it.id) }
