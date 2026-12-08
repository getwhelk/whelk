package app.whelk.core.usage

import uniffi.whelk_core.ModelMetrics
import uniffi.whelk_core.estimatedSpendUsd
import uniffi.whelk_core.pricesLastChecked
import java.util.Locale

object Usage {
    fun averageMillis(
        total: Long,
        samples: UInt,
    ): Long? = if (samples > 0u) total / samples.toLong() else null

    fun errorRate(model: ModelMetrics): Double =
        if (model.turns > 0u) model.erroredTurns.toDouble() / model.turns.toDouble() else 0.0

    fun spend(model: ModelMetrics): Double? = estimatedSpendUsd(model.model, model.promptTokens, model.completionTokens)

    fun totalSpend(metrics: List<ModelMetrics>): Double? {
        val total = metrics.mapNotNull { spend(it) }.sum()
        return if (total > 0) total else null
    }

    fun currency(value: Double): String =
        if (value < 0.01) {
            String.format(Locale.US, "~$%.4f", value)
        } else {
            String.format(Locale.US, "~$%.2f", value)
        }

    fun percentLabel(model: ModelMetrics): String = "${Math.round(errorRate(model) * 100)}%"

    fun pricesCheckedYear(): Int = pricesLastChecked()[0].toInt()

    fun pricesCheckedMonth(): Int = pricesLastChecked()[1].toInt()
}
