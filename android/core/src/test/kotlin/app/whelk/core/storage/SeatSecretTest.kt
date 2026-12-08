package app.whelk.core.storage

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SeatSecretTest {
    private fun store() = InMemorySecretStore()

    @Test
    fun `a seat lease round-trips`() {
        val store = store()
        assertNull(store.seatLeaseToken())
        store.setSeatLeaseToken("lease.1.a.b")
        assertEquals("lease.1.a.b", store.seatLeaseToken())
    }

    @Test
    fun `an org license round-trips`() {
        val store = store()
        assertNull(store.orgLicenseToken())
        store.setOrgLicenseToken("org.1.a.b")
        assertEquals("org.1.a.b", store.orgLicenseToken())
    }

    @Test
    fun `the server device key round-trips for the free roster`() {
        val store = store()
        assertNull(store.seatDeviceKey())
        store.setSeatDeviceKey("server-device-key")
        assertEquals("server-device-key", store.seatDeviceKey())
        store.setSeatDeviceKey(null)
        assertNull(store.seatDeviceKey())
    }

    @Test
    fun `surrounding whitespace is trimmed, not stored`() {
        val store = store()
        store.setSeatLeaseToken("  lease.1.a.b\n")
        store.setOrgLicenseToken("\torg.1.a.b ")
        assertEquals("lease.1.a.b", store.seatLeaseToken())
        assertEquals("org.1.a.b", store.orgLicenseToken())
    }

    @Test
    fun `blank and null both remove the seat tokens`() {
        val store = store()
        store.setSeatLeaseToken("lease.1.a.b")
        store.setOrgLicenseToken("org.1.a.b")
        store.setSeatLeaseToken("")
        store.setOrgLicenseToken(null)
        assertNull(store.seatLeaseToken())
        assertNull(store.orgLicenseToken())
    }

    @Test
    fun `the seat tokens are not an api key`() {
        val store = store()
        store.setSeatLeaseToken("lease.1.a.b")
        store.setOrgLicenseToken("org.1.a.b")
        store.setApiKey("server-1", "sk-secret")

        assertEquals("lease.1.a.b", store.seatLeaseToken())
        assertEquals("org.1.a.b", store.orgLicenseToken())
        assertEquals("sk-secret", store.apiKey("server-1"))
    }
}
