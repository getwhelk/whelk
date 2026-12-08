package app.whelk.push

import app.whelk.push.WakeReconcileWorker.Outcome
import app.whelk.push.WakeReconcileWorker.Verdict
import org.junit.Assert.assertEquals
import org.junit.Test

class WakeReconcileVerdictTest {
    private fun verdict(
        outcomes: List<Outcome>,
        attempt: Int = 0,
    ) = WakeReconcileWorker.verdictFor(outcomes, attempt)

    @Test
    fun `every hub accepting is done`() {
        assertEquals(Verdict.DONE, verdict(listOf(Outcome.ACCEPTED, Outcome.ACCEPTED)))
    }

    @Test
    fun `a hub that did not answer is worth waiting for`() {
        assertEquals(Verdict.RETRY, verdict(listOf(Outcome.ACCEPTED, Outcome.UNREACHABLE)))
    }

    @Test
    fun `one hub refusing does not cancel another hub's retry`() {
        assertEquals(
            "a sleeping hub still deserves a retry, whatever the other one said",
            Verdict.RETRY,
            verdict(listOf(Outcome.REFUSED, Outcome.UNREACHABLE)),
        )
    }

    @Test
    fun `nothing left but refusals gives up`() {
        assertEquals(Verdict.GIVE_UP, verdict(listOf(Outcome.ACCEPTED, Outcome.REFUSED)))
        assertEquals(Verdict.GIVE_UP, verdict(listOf(Outcome.REFUSED)))
    }

    @Test
    fun `waiting is bounded`() {
        assertEquals(
            Verdict.RETRY,
            verdict(listOf(Outcome.UNREACHABLE), attempt = WakeReconcileWorker.MAX_ATTEMPTS - 1),
        )
        assertEquals(
            "a server that has never answered is not waited on forever",
            Verdict.GIVE_UP,
            verdict(listOf(Outcome.UNREACHABLE), attempt = WakeReconcileWorker.MAX_ATTEMPTS),
        )
    }
}
