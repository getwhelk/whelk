package app.whelk.settings

import android.content.Context
import app.whelk.core.adapter.UnitPreference
import app.whelk.core.policy.PolicyInForce
import app.whelk.core.policy.policyInForce
import app.whelk.core.sync.SyncedSettings
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.whelk_core.AppearanceChoice
import uniffi.whelk_core.DiffPalette
import uniffi.whelk_core.RoutingPreference
import uniffi.whelk_core.SetupApprovals
import uniffi.whelk_core.TeamPolicy
import uniffi.whelk_core.UnitSystem
import uniffi.whelk_core.appearanceFromWire
import uniffi.whelk_core.appearanceWire
import uniffi.whelk_core.diffPaletteFromWire
import uniffi.whelk_core.diffPaletteWire
import uniffi.whelk_core.routingPreferenceFromStored
import uniffi.whelk_core.routingPreferenceStored
import uniffi.whelk_core.seatHighWaterAfter
import uniffi.whelk_core.setupApprovalsFromStored
import uniffi.whelk_core.setupApprovalsStored
import uniffi.whelk_core.unitSystemFromWire
import uniffi.whelk_core.unitSystemWire

class WhelkSettings(
    context: Context,
) : SyncedSettings {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    var onSyncedChange: (() -> Unit)? = null

    override fun syncedValue(key: String): String? = prefs.getString(key, null)

    override fun applySynced(
        key: String,
        value: String,
    ) {
        when (key) {
            APPEARANCE -> setAppearance(appearanceFromWire(value))
            DEFAULT_PROMPT -> setDefaultSystemPrompt(value)
            DIFF_PALETTE -> setDiffPalette(diffPaletteFromWire(value))
            UNIT_SYSTEM -> setUnits(unitSystemFromWire(value))
        }
    }

    init {
        UnitPreference.stored = prefs.getString(UNIT_SYSTEM, null)
    }

    private val _appearance = MutableStateFlow(appearanceFromWire(migratedAppearance()))
    val appearance: StateFlow<AppearanceChoice> = _appearance.asStateFlow()

    fun setAppearance(value: AppearanceChoice) {
        prefs.edit().putString(APPEARANCE, appearanceWire(value)).apply()
        _appearance.value = value
        onSyncedChange?.invoke()
    }

    private val _diffPalette = MutableStateFlow(diffPaletteFromWire(prefs.getString(DIFF_PALETTE, null)))
    val diffPalette: StateFlow<DiffPalette> = _diffPalette.asStateFlow()

    fun setDiffPalette(value: DiffPalette) {
        prefs.edit().putString(DIFF_PALETTE, diffPaletteWire(value)).apply()
        _diffPalette.value = value
        onSyncedChange?.invoke()
    }

    private val _unitSystem = MutableStateFlow(unitSystemFromWire(prefs.getString(UNIT_SYSTEM, null)))
    val unitSystem: StateFlow<UnitSystem> = _unitSystem.asStateFlow()

    fun setUnits(value: UnitSystem) {
        val wire = unitSystemWire(value)
        prefs.edit().putString(UNIT_SYSTEM, wire).apply()
        _unitSystem.value = value
        UnitPreference.stored = wire
        onSyncedChange?.invoke()
    }

    private fun migratedAppearance(): String? {
        val stored = prefs.getString(APPEARANCE, null)
        val migrated = appearanceValueFor(stored, upgrading = prefs.getBoolean(ONBOARDED, false))
        if (migrated != stored) prefs.edit().putString(APPEARANCE, migrated).apply()
        return migrated
    }

    private val _defaultSystemPrompt = MutableStateFlow(prefs.getString(DEFAULT_PROMPT, "") ?: "")
    val defaultSystemPrompt: StateFlow<String> = _defaultSystemPrompt.asStateFlow()

    fun setDefaultSystemPrompt(value: String) {
        prefs.edit().putString(DEFAULT_PROMPT, value).apply()
        _defaultSystemPrompt.value = value
        onSyncedChange?.invoke()
    }

    private val _routing =
        MutableStateFlow(routingPreferenceFromStored(prefs.getString(ROUTING, null)))
    val routing: StateFlow<RoutingPreference> = _routing.asStateFlow()

    fun setRouting(value: RoutingPreference) {
        prefs.edit().putString(ROUTING, routingPreferenceStored(value)).apply()
        _routing.value = value
    }

    private val _automaticRouting =
        MutableStateFlow(
            automaticRoutingFor(prefs.takeIf { it.contains(AUTOMATIC_ROUTING) }?.getBoolean(AUTOMATIC_ROUTING, false)),
        )
    val automaticRouting: StateFlow<Boolean> = _automaticRouting.asStateFlow()

    fun setAutomaticRouting(value: Boolean) {
        prefs.edit().putBoolean(AUTOMATIC_ROUTING, value).apply()
        _automaticRouting.value = value
    }

    private val _approvals =
        MutableStateFlow(setupApprovalsFromStored(prefs.getString(APPROVAL_POLICY, null)))
    val approvals: StateFlow<SetupApprovals> = _approvals.asStateFlow()

    fun setApprovals(value: SetupApprovals) {
        prefs.edit().putString(APPROVAL_POLICY, setupApprovalsStored(value)).apply()
        _approvals.value = value
    }

    private val _routingRules = MutableStateFlow(prefs.getString(ROUTING_RULES, "") ?: "")
    val routingRules: StateFlow<String> = _routingRules.asStateFlow()

    fun setRoutingRules(json: String) {
        prefs.edit().putString(ROUTING_RULES, json).apply()
        _routingRules.value = json
    }

    val lastUsedModel: String?
        get() = prefs.getString(LAST_USED_MODEL, null)

    fun setLastUsedModel(model: String) {
        prefs.edit().putString(LAST_USED_MODEL, model).apply()
    }

    private val _blockScreenCapture = MutableStateFlow(prefs.getBoolean(BLOCK_SCREEN_CAPTURE, true))
    val blockScreenCapture: StateFlow<Boolean> = _blockScreenCapture.asStateFlow()

    fun setBlockScreenCapture(value: Boolean) {
        prefs.edit().putBoolean(BLOCK_SCREEN_CAPTURE, value).apply()
        _blockScreenCapture.value = value
    }

    private val _alertQuestion = MutableStateFlow(prefs.getBoolean(ALERT_QUESTION, true))

    val alertQuestion: StateFlow<Boolean> = _alertQuestion.asStateFlow()

    fun setAlertQuestion(value: Boolean) {
        prefs.edit().putBoolean(ALERT_QUESTION, value).apply()
        _alertQuestion.value = value
    }

    private val _readAloud = MutableStateFlow(prefs.getBoolean(READ_ALOUD, true))

    val readAloud: StateFlow<Boolean> = _readAloud.asStateFlow()

    fun setReadAloud(value: Boolean) {
        prefs.edit().putBoolean(READ_ALOUD, value).apply()
        _readAloud.value = value
    }

    private val _haptics = MutableStateFlow(prefs.getBoolean(HAPTICS, true))

    val haptics: StateFlow<Boolean> = _haptics.asStateFlow()

    fun setHaptics(value: Boolean) {
        prefs.edit().putBoolean(HAPTICS, value).apply()
        _haptics.value = value
    }

    private val _completedSetupFlow = MutableStateFlow(prefs.getBoolean(COMPLETED_SETUP_FLOW, false))

    val completedSetupFlow: StateFlow<Boolean> = _completedSetupFlow.asStateFlow()

    fun setCompletedSetupFlow(value: Boolean) {
        prefs.edit().putBoolean(COMPLETED_SETUP_FLOW, value).apply()
        _completedSetupFlow.value = value
    }

    private val _firstAnswerMessageId = MutableStateFlow(prefs.getString(FIRST_ANSWER_MESSAGE_ID, null))

    val firstAnswerMessageId: StateFlow<String?> = _firstAnswerMessageId.asStateFlow()

    fun setFirstAnswerMessageId(value: String) {
        prefs.edit().putString(FIRST_ANSWER_MESSAGE_ID, value).apply()
        _firstAnswerMessageId.value = value
    }

    private val _syncEnabled = MutableStateFlow(prefs.getBoolean(SYNC_ENABLED, false))

    val syncEnabled: StateFlow<Boolean> = _syncEnabled.asStateFlow()

    fun setSyncEnabled(value: Boolean) {
        prefs.edit().putBoolean(SYNC_ENABLED, value).apply()
        _syncEnabled.value = value
    }

    private val _syncInviteDismissed = MutableStateFlow(prefs.getBoolean(SYNC_INVITE_DISMISSED, false))

    val syncInviteDismissed: StateFlow<Boolean> = _syncInviteDismissed.asStateFlow()

    fun setSyncInviteDismissed(value: Boolean) {
        prefs.edit().putBoolean(SYNC_INVITE_DISMISSED, value).apply()
        _syncInviteDismissed.value = value
    }

    var teamPolicyJson: String?
        get() = prefs.getString(TEAM_POLICY, null)
        set(value) {
            val json = value?.takeIf { it.isNotEmpty() }
            prefs.edit().apply { if (json == null) remove(TEAM_POLICY) else putString(TEAM_POLICY, json) }.apply()
            refreshPolicy()
        }

    var managedPolicyEnvelope: String?
        get() = prefs.getString(MANAGED_POLICY, null)
        set(value) {
            val editor = prefs.edit()
            if (value == null) editor.remove(MANAGED_POLICY) else editor.putString(MANAGED_POLICY, value)
            editor.apply()
            refreshPolicy()
        }

    private val inForce = readPolicy()
    private val _policy = MutableStateFlow(inForce.effective)
    val policy: StateFlow<TeamPolicy> = _policy.asStateFlow()
    private val _managedPolicy = MutableStateFlow(inForce.managed?.policy)
    val managedPolicy: StateFlow<TeamPolicy?> = _managedPolicy.asStateFlow()

    private fun refreshPolicy() {
        val read = readPolicy()
        _managedPolicy.value = read.managed?.policy
        _policy.value = read.effective
    }

    private fun readPolicy(): PolicyInForce =
        policyInForce(
            prefs.getString(TEAM_POLICY, null),
            prefs.getString(MANAGED_POLICY, null),
            System.currentTimeMillis() / 1000,
        )

    var imageServerUrl: String
        get() = prefs.getString(IMAGE_SERVER, "") ?: ""
        set(value) = prefs.edit().putString(IMAGE_SERVER, value.trim()).apply()

    var imageDialect: String
        get() = prefs.getString(IMAGE_DIALECT, "") ?: ""
        set(value) = prefs.edit().putString(IMAGE_DIALECT, value).apply()

    var imageModel: String
        get() = prefs.getString(IMAGE_MODEL, "") ?: ""
        set(value) = prefs.edit().putString(IMAGE_MODEL, value.trim()).apply()

    var hasCompletedOnboarding: Boolean
        get() = prefs.getBoolean(ONBOARDED, false)
        set(value) = prefs.edit().putBoolean(ONBOARDED, value).apply()

    val seatHighWater: Long
        get() = prefs.getLong(SEAT_HIGHWATER, 0)

    fun bumpSeatHighWater(now: Long) {
        val next = nextHighWater(seatHighWater, now)
        if (next != seatHighWater) prefs.edit().putLong(SEAT_HIGHWATER, next).apply()
    }

    // The last time this device showed the while-you-were-away summary, kept per
    // device, so each device sees what changed since it last opened (WHK-1913).
    val awayLastSeen: Long
        get() = prefs.getLong(AWAY_LAST_SEEN, 0)

    fun markAwaySeen(now: Long) {
        prefs.edit().putLong(AWAY_LAST_SEEN, now).apply()
    }

    var seatHolder: String?
        get() = prefs.getString(SEAT_HOLDER, null)
        set(value) {
            val trimmed = value?.trim()?.takeIf { it.isNotEmpty() }
            prefs.edit().apply { if (trimmed == null) remove(SEAT_HOLDER) else putString(SEAT_HOLDER, trimmed) }.apply()
        }

    var seatServerId: String?
        get() = prefs.getString(SEAT_SERVER, null)
        set(value) {
            val trimmed = value?.takeIf { it.isNotEmpty() }
            prefs.edit().apply { if (trimmed == null) remove(SEAT_SERVER) else putString(SEAT_SERVER, trimmed) }.apply()
        }

    companion object {
        internal fun nextHighWater(
            stored: Long,
            now: Long,
        ): Long = seatHighWaterAfter(now, stored)

        internal fun appearanceValueFor(
            stored: String?,
            upgrading: Boolean,
        ): String? {
            if (stored == null) {
                return if (upgrading) appearanceWire(AppearanceChoice.DARK) else null
            }
            val legacy = runCatching { AppearanceChoice.valueOf(stored) }.getOrNull()
            return if (legacy == null) stored else appearanceWire(legacy)
        }

        internal fun automaticRoutingFor(stored: Boolean?): Boolean = stored ?: false

        private const val PREFS = "whelk.settings"
        private const val APPEARANCE = "appearance"
        private const val DEFAULT_PROMPT = "defaultSystemPrompt"
        private const val DIFF_PALETTE = "diffPalette"
        private const val UNIT_SYSTEM = "unit_system"
        private const val ROUTING = "routing"
        private const val ROUTING_RULES = "routingRules"
        private const val LAST_USED_MODEL = "lastUsedModelID"
        private const val AUTOMATIC_ROUTING = "automaticRouting"
        private const val APPROVAL_POLICY = "approvalPolicy"
        private const val BLOCK_SCREEN_CAPTURE = "blockScreenCapture"
        private const val ONBOARDED = "onboarded"
        private const val HAPTICS = "hapticsEnabled"
        private const val ALERT_QUESTION = "alertQuestion"
        private const val READ_ALOUD = "readAloud"
        private const val COMPLETED_SETUP_FLOW = "completedSetupFlow"
        private const val SYNC_ENABLED = "syncEnabled"
        private const val SYNC_INVITE_DISMISSED = "syncInviteDismissed"
        private const val FIRST_ANSWER_MESSAGE_ID = "first_answer_message_id"

        private const val TEAM_POLICY = "app.whelk.team-policy"
        const val MANAGED_POLICY = "app.whelk.managed-policy"
        private const val SEAT_HIGHWATER = "app.whelk.seat-highwater"
        private const val AWAY_LAST_SEEN = "app.whelk.away-last-seen"
        private const val SEAT_HOLDER = "app.whelk.seat-holder"
        private const val SEAT_SERVER = "app.whelk.seat-server"
        private const val IMAGE_SERVER = "imageServerURL"
        private const val IMAGE_DIALECT = "imageDialect"
        private const val IMAGE_MODEL = "imageModel"
    }
}
