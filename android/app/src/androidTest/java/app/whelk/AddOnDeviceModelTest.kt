package app.whelk

import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test

class AddOnDeviceModelTest {
    private val container = InstrumentationRegistry.getInstrumentation().targetContext.whelk

    @After
    fun removeWhatThisWrote() =
        runBlocking {
            container.servers.all().filter { it.kind.isOnDevice }.forEach {
                container.servers.delete(it.id)
            }
        }

    @Test
    fun twoConcurrentCallsWriteOneRow() =
        runBlocking {
            val added =
                withContext(Dispatchers.IO) {
                    List(8) { async { container.addOnDeviceModel() } }.awaitAll()
                }

            val rows = container.servers.all().filter { it.kind.isOnDevice }
            assertEquals("the roster must hold one on-device row, not $rows", 1, rows.size)
            assertEquals(
                "every caller must be handed the row that was actually written",
                setOf(rows.single().id),
                added.map { it.id }.toSet(),
            )
        }

    @Test
    fun aSecondCallReturnsTheRowAlreadyThere() =
        runBlocking {
            val first = container.addOnDeviceModel()
            val second = container.addOnDeviceModel()

            assertEquals(first.id, second.id)
            assertEquals(1, container.servers.all().count { it.kind.isOnDevice })
        }
}
