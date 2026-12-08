package app.whelk.ui

import app.whelk.R
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.whelk_core.ConnectorEgress
import uniffi.whelk_core.connectorEgressCopy
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

class ConnectorReachTest {
    private val english: Map<String, String> by lazy {
        val document =
            DocumentBuilderFactory
                .newInstance()
                .newDocumentBuilder()
                .parse(File("src/main/res/values/strings.xml"))
        val nodes = document.getElementsByTagName("string")
        (0 until nodes.length).associate { index ->
            val node = nodes.item(index)
            node.attributes.getNamedItem("name").nodeValue to node.textContent.replace("\\'", "'")
        }
    }

    private val names =
        mapOf(
            R.string.connector_reach_declared to "connector_reach_declared",
            R.string.connector_reach_declared_sentence to "connector_reach_declared_sentence",
            R.string.connector_reach_configured to "connector_reach_configured",
            R.string.connector_reach_configured_sentence to "connector_reach_configured_sentence",
            R.string.connector_reach_caller_named to "connector_reach_caller_named",
            R.string.connector_reach_caller_named_sentence to "connector_reach_caller_named_sentence",
            R.string.connector_reach_none to "connector_reach_none",
            R.string.connector_reach_none_sentence to "connector_reach_none_sentence",
        )

    @Test
    fun each_policy_renders_the_sentence_whelk_core_holds() {
        val cases =
            listOf(
                ConnectorEgress.Declared(listOf("api.github.com", "github.com")),
                ConnectorEgress.Configured,
                ConnectorEgress.CallerNamed,
                ConnectorEgress.NoHost,
            )
        for (egress in cases) {
            val core = connectorEgressCopy(egress)!!
            val reach = connectorReachText(egress)!!
            val label = english.getValue(names.getValue(reach.label))
            val rendered = reach.hosts?.let { label.replace("%1\$s", it) } ?: label
            assertEquals(egress.toString(), core.label, rendered)
            assertEquals(egress.toString(), core.sentence, english.getValue(names.getValue(reach.sentence)))
        }
    }

    @Test
    fun an_unknown_egress_claims_nothing() {
        assertNull(connectorReachText(ConnectorEgress.Unknown))
    }
}
