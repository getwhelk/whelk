package app.whelk.settings

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager

enum class AppIcon(
    val alias: String,
) {
    MARK("app.whelk.MainActivity"),
    TUCK("app.whelk.TuckLauncher"),
    ;

    companion object {
        fun installed(state: (AppIcon) -> Int): AppIcon =
            if (state(TUCK) == PackageManager.COMPONENT_ENABLED_STATE_ENABLED) TUCK else MARK

        fun switchTo(choice: AppIcon): List<Pair<AppIcon, Int>> =
            listOf(choice to PackageManager.COMPONENT_ENABLED_STATE_ENABLED) +
                entries.filter { it != choice }.map { it to PackageManager.COMPONENT_ENABLED_STATE_DISABLED }
    }
}

object AppIconSwitch {
    fun installed(context: Context): AppIcon =
        AppIcon.installed { context.packageManager.getComponentEnabledSetting(component(context, it)) }

    fun apply(
        context: Context,
        choice: AppIcon,
    ) {
        for ((icon, state) in AppIcon.switchTo(choice)) {
            context.packageManager.setComponentEnabledSetting(
                component(context, icon),
                state,
                PackageManager.DONT_KILL_APP,
            )
        }
    }

    private fun component(
        context: Context,
        icon: AppIcon,
    ) = ComponentName(context.packageName, icon.alias)
}
