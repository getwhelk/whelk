package app.whelk.ui

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStoreOwner
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class ConversationModelsTest {
    private class Tracker : ViewModel() {
        var cleared = false

        override fun onCleared() {
            cleared = true
        }
    }

    private val factory =
        object : ViewModelProvider.Factory {
            override fun <T : ViewModel> create(modelClass: Class<T>): T {
                @Suppress("UNCHECKED_CAST")
                return Tracker() as T
            }
        }

    private fun tracker(owner: ViewModelStoreOwner): Tracker = ViewModelProvider(owner, factory)[Tracker::class.java]

    @Test
    fun releasingTheLastHolderClearsTheStore() {
        val models = ConversationModels()
        val owner = models.owner("c1")
        val tracker = tracker(owner)

        models.hold("c1")
        models.release("c1")

        assertTrue("the released store did not clear its view model", tracker.cleared)
        assertNotSame(
            "a cleared conversation reused its old store",
            owner.viewModelStore,
            models.owner("c1").viewModelStore,
        )
    }

    @Test
    fun aStillHeldStoreSurvivesOneRelease() {
        val models = ConversationModels()
        val owner = models.owner("c1")
        val tracker = tracker(owner)

        models.hold("c1")
        models.hold("c1")
        models.release("c1")

        assertFalse("a store with a remaining holder must not clear", tracker.cleared)
        assertSame(owner.viewModelStore, models.owner("c1").viewModelStore)
    }

    @Test
    fun aConversationThatLeavesTheShownSetClears() {
        val models = ConversationModels()
        val owner = models.owner("c1")
        val tracker = tracker(owner)

        models.show(setOf("c1"))
        models.show(setOf("c2"))

        assertTrue("an unshown, unheld conversation must clear", tracker.cleared)
    }
}
