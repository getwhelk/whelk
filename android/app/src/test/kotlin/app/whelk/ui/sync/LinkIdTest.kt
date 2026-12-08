package app.whelk.ui.sync

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LinkIdTest {
    @Test
    fun aScannedIdAndATypedIdReachTheSameJoinerId() {
        assertEquals(LinkId.normalize("  abc-123\n"), LinkId.normalize("abc-123"))
    }

    @Test
    fun anEmptyScanOrEntryStartsNoJoin() {
        assertNull(LinkId.normalize(" \n"))
    }
}
