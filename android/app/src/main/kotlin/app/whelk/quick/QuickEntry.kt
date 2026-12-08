package app.whelk.quick

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.service.quicksettings.TileService
import android.widget.RemoteViews
import app.whelk.R
import app.whelk.WhelkActivity
import app.whelk.settings.AppIcon
import app.whelk.settings.AppIconSwitch

const val NEW_CHAT_LINK = "whelk://new"

fun newChatIntent(context: Context): Intent =
    Intent(Intent.ACTION_VIEW, Uri.parse(NEW_CHAT_LINK), context, WhelkActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

private fun newChatPendingIntent(context: Context): PendingIntent =
    PendingIntent.getActivity(
        context,
        0,
        newChatIntent(context),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

class NewChatTileService : TileService() {
    override fun onClick() {
        super.onClick()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startActivityAndCollapse(newChatPendingIntent(this))
        } else {
            @Suppress("DEPRECATION", "StartActivityAndCollapseDeprecated")
            startActivityAndCollapse(newChatIntent(this))
        }
    }
}

class NewChatWidget : AppWidgetProvider() {
    override fun onUpdate(
        context: Context,
        manager: AppWidgetManager,
        ids: IntArray,
    ) {
        val layout =
            if (AppIconSwitch.installed(context) == AppIcon.TUCK) {
                R.layout.widget_new_chat_tuck
            } else {
                R.layout.widget_new_chat
            }
        val views = RemoteViews(context.packageName, layout)
        views.setOnClickPendingIntent(R.id.widget_new_chat, newChatPendingIntent(context))
        manager.updateAppWidget(ids, views)
    }

    companion object {
        fun refresh(context: Context) {
            val manager = AppWidgetManager.getInstance(context)
            val ids = manager.getAppWidgetIds(ComponentName(context, NewChatWidget::class.java))
            if (ids.isNotEmpty()) {
                NewChatWidget().onUpdate(context, manager, ids)
            }
        }
    }
}
