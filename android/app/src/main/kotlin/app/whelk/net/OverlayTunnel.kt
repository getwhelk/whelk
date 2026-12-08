package app.whelk.net

import android.content.Context
import com.wireguard.android.backend.Backend
import com.wireguard.android.backend.GoBackend
import com.wireguard.android.backend.Tunnel
import com.wireguard.config.Config
import java.io.ByteArrayInputStream

class OverlayTunnel(
    context: Context,
) {
    private val context = context.applicationContext

    fun bringUp(wgQuick: String): Result<Unit> =
        runCatching {
            val config = Config.parse(ByteArrayInputStream(wgQuick.toByteArray()))
            backend(context).setState(TUNNEL, Tunnel.State.UP, config)
            Unit
        }

    fun takeDown(): Result<Unit> =
        runCatching {
            backend(context).setState(TUNNEL, Tunnel.State.DOWN, null)
            Unit
        }

    fun isUp(): Boolean =
        runCatching { backend(context).getState(TUNNEL) == Tunnel.State.UP }
            .getOrDefault(false)

    companion object {
        const val NAME = "whelk"

        private val TUNNEL =
            object : Tunnel {
                override fun getName() = NAME

                override fun onStateChange(newState: Tunnel.State) = Unit
            }

        @Volatile private var shared: Backend? = null

        private fun backend(context: Context): Backend =
            shared ?: synchronized(this) {
                shared ?: GoBackend(context.applicationContext).also { shared = it }
            }
    }
}
