package it.polito.wa2.catalogue.common.adapters.web

import it.polito.wa2.catalogue.common.application.Caller
import it.polito.wa2.catalogue.common.domain.OrganiserId
import it.polito.wa2.catalogue.config.CatalogueProperties
import jakarta.servlet.ReadListener
import jakarta.servlet.ServletInputStream
import java.io.ByteArrayInputStream
import java.io.IOException
import java.time.Instant
import java.time.OffsetDateTime
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import org.mockito.kotlin.mock
import org.slf4j.MDC
import org.springframework.http.HttpHeaders
import org.springframework.mock.web.MockHttpServletRequest
import org.springframework.mock.web.MockHttpServletResponse
import org.springframework.security.authentication.UsernamePasswordAuthenticationToken
import org.springframework.security.core.authority.SimpleGrantedAuthority
import org.springframework.util.unit.DataSize
import tools.jackson.databind.json.JsonMapper

class WebBoundaryTest {
    @Test
    fun `If-Match accepts only the strong ETag of the version`() {
        // Arrange
        val stale = it.polito.wa2.catalogue.common.domain.ConcurrentModificationException::class

        // Act + Assert
        assertEquals("\"4\"", HttpPreconditions.etagOf(4))
        assertEquals(4L, HttpPreconditions.expectedVersion("\"4\""))
        assertEquals(4L, HttpPreconditions.expectedVersion(" \"4\" "))
        listOf("W/\"4\"", "\"04\"", "4", "*", "\"3\", \"4\"", "invalid").forEach { ifMatch ->
            assertFailsWith(stale, "If-Match: $ifMatch") { HttpPreconditions.expectedVersion(ifMatch) }
        }
        assertFailsWith<MissingPreconditionException> { HttpPreconditions.expectedVersion(null) }
        assertFailsWith<MissingPreconditionException> { HttpPreconditions.expectedVersion("  ") }
        assertTrue(MissingPreconditionException().message.orEmpty().contains(HttpHeaders.IF_MATCH))
    }

    @Test
    fun `If-None-Match compares a single ETag weakly`() {
        // Arrange
        val current = HttpPreconditions.etagOf(4)

        // Act + Assert
        assertTrue(HttpPreconditions.matchesIfNoneMatch("\"4\"", current))
        assertTrue(HttpPreconditions.matchesIfNoneMatch(" W/\"4\" ", current))
        listOf(null, "", "\"3\"", "\"04\"", "4", "*", "\"3\", \"4\"").forEach { ifNoneMatch ->
            assertFalse(HttpPreconditions.matchesIfNoneMatch(ifNoneMatch, current), "If-None-Match: $ifNoneMatch")
        }
    }

    @Test
    fun `request parsing helpers distinguish parameter field and timestamp errors`() {
        // Arrange (inline inputs or shared fixtures)

        // Act + Assert
        assertEquals("value", parseParameter("key") { "value" })
        assertFailsWith<InvalidRequestParameterException> {
            parseParameter("key") { throw IllegalArgumentException("bad key") }
        }
        assertEquals("value", parseField("field") { "value" })
        assertFailsWith<InvalidRequestFieldException> {
            parseField("field") { throw IllegalArgumentException("bad field") }
        }
        assertEquals(
            OffsetDateTime.parse("2027-07-10T21:00:00+02:00"),
            parseOffsetDateTime("startsAt", "2027-07-10T21:00:00+02:00")
        )
        assertEquals(
            Instant.parse("2027-07-10T19:00:00Z"),
            parseInstant("salesCloseAt", "2027-07-10T21:00:00+02:00")
        )
        assertFailsWith<InvalidRequestFieldException> { parseOffsetDateTime("startsAt", "bad") }
        assertEquals(EventState.DRAFT, parseEnum<EventState>("state", "DRAFT"))
        assertFailsWith<InvalidRequestFieldException> { parseEnum<EventState>("state", "unknown") }
        assertFailsWith<InvalidRequestParameterException> {
            parseParameter<String>("key") { throw IllegalArgumentException(null as String?) }
        }
        assertFailsWith<InvalidRequestFieldException> {
            parseField<String>("field") { throw IllegalArgumentException(null as String?) }
        }
        assertEquals("field", assertFailsWith<InvalidRequestFieldException> {
            parseOffsetDateTime("field", "not-a-timestamp")
        }.field)
        assertEquals("field", assertFailsWith<InvalidRequestFieldException> {
            parseInstant("field", "not-a-timestamp")
        }.field)
    }

    @Test
    fun `caller mapping requires an authenticated identity and recognizes owner and administrator`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = optionalCallerOf(null)

        // Assert
        assertEquals(null, actualValue)
        assertEquals(null, optionalCallerOf(java.security.Principal { "principal-only" }))
        assertEquals(null, optionalCallerOf(UsernamePasswordAuthenticationToken("", "n/a", emptyList())))
        assertFailsWith<AuthenticationRequiredException> { callerOf(null) }

        val owner = callerOf(UsernamePasswordAuthenticationToken("organiser", "n/a", emptyList()))
        assertEquals(Caller("organiser", false), owner)
        assertTrue(owner.canManage(OrganiserId("organiser")))
        val admin = callerOf(
            UsernamePasswordAuthenticationToken(
                "admin",
                "n/a",
                listOf(SimpleGrantedAuthority("ROLE_ADMIN"))
            )
        )
        assertTrue(admin.canManage(OrganiserId("someone-else")))
        assertEquals(null, optionalCallerOf(
            UsernamePasswordAuthenticationToken("user", "n/a", listOf(SimpleGrantedAuthority("USER")))
        )?.takeIf { it.isAdmin })
    }

    @Test
    fun `correlation filter replaces non ASCII identifiers before propagation`() {
        // Arrange
        val filter = CorrelationIdFilter()
        val request = MockHttpServletRequest().apply {
            addHeader(CorrelationIdFilter.REQUEST_ID_HEADER, "client-café-123")
        }
        val response = MockHttpServletResponse()
        var idSeenInChain: String? = null

        // Act
        filter.doFilter(request, response) { _, _ ->
            idSeenInChain = MDC.get(CorrelationIdFilter.REQUEST_ID_MDC_KEY)
        }

        // Assert
        val generated = assertNotNull(response.getHeader(CorrelationIdFilter.REQUEST_ID_HEADER))
        assertEquals(36, generated.length)
        assertEquals(generated, java.util.UUID.fromString(generated).toString())
        assertEquals(generated, idSeenInChain)
        assertEquals(null, MDC.get(CorrelationIdFilter.REQUEST_ID_MDC_KEY))
    }

    @Test
    fun `correlation filter preserves only safe ids and always clears MDC`() {
        // Arrange
        val filter = CorrelationIdFilter()
        val request = MockHttpServletRequest().apply {
            addHeader(CorrelationIdFilter.REQUEST_ID_HEADER, "  client-id_1.2  ")
        }
        val response = MockHttpServletResponse()
        var idSeenInChain: String? = null

        // Act
        filter.doFilter(request, response) { _, _ ->
            idSeenInChain = MDC.get(CorrelationIdFilter.REQUEST_ID_MDC_KEY)
        }

        // Assert
        assertEquals("client-id_1.2", response.getHeader(CorrelationIdFilter.REQUEST_ID_HEADER))
        assertEquals("client-id_1.2", idSeenInChain)
        assertEquals(null, MDC.get(CorrelationIdFilter.REQUEST_ID_MDC_KEY))

        val invalidRequest = MockHttpServletRequest().apply {
            addHeader(CorrelationIdFilter.REQUEST_ID_HEADER, "unsafe\nid")
        }
        val invalidResponse = MockHttpServletResponse()
        filter.doFilter(invalidRequest, invalidResponse) { _, _ -> }
        val generated = invalidResponse.getHeader(CorrelationIdFilter.REQUEST_ID_HEADER).toString()
        assertEquals(36, generated.length)
        assertNotNull(runCatching { java.util.UUID.fromString(generated) }.getOrNull())

        val blankRequest = MockHttpServletRequest().apply {
            addHeader(CorrelationIdFilter.REQUEST_ID_HEADER, "   ")
        }
        val blankResponse = MockHttpServletResponse()
        filter.doFilter(blankRequest, blankResponse) { _, _ -> }
        val blankId = blankResponse.getHeader(CorrelationIdFilter.REQUEST_ID_HEADER).toString()
        assertEquals(36, blankId.length)
        assertNotNull(runCatching { java.util.UUID.fromString(blankId) }.getOrNull())

        assertFailsWith<IOException> {
            filter.doFilter(MockHttpServletRequest(), MockHttpServletResponse()) { _, _ ->
                throw IOException("chain failed")
            }
        }
        assertEquals(null, MDC.get(CorrelationIdFilter.REQUEST_ID_MDC_KEY))
    }

    @Test
    fun `body limit filter rejects declared and streamed oversize bodies`() {
        // Arrange
        val properties = CatalogueProperties(
            inventoryOrders = CatalogueProperties.InventoryOrders("http://inventory"),
            http = CatalogueProperties.Http(DataSize.ofBytes(3))
        )
        val filter = RequestBodyLimitFilter(properties, ProblemResponseWriter(JsonMapper.builder().build()))

        val oversized = MockHttpServletRequest().apply {
            requestURI = "/events"
            setContent(ByteArray(4))
        }
        val oversizedResponse = MockHttpServletResponse()
        var chainCalled = false

        // Act
        filter.doFilter(oversized, oversizedResponse) { _, _ -> chainCalled = true }

        // Assert
        assertEquals(413, oversizedResponse.status)
        assertFalse(chainCalled)

        val declaredWithinLimit = MockHttpServletRequest().apply {
            requestURI = "/events"
            setContent(byteArrayOf(1, 2, 3))
        }
        filter.doFilter(declaredWithinLimit, MockHttpServletResponse()) { wrapped, _ ->
            assertSame(declaredWithinLimit, wrapped)
        }

        val unknownLength = object : MockHttpServletRequest() {
            override fun getContentLengthLong(): Long = -1
        }.apply {
            requestURI = "/events"
            setContent(byteArrayOf(1, 2, 3, 4))
        }
        assertFailsWith<RequestBodyTooLargeException> {
            filter.doFilter(unknownLength, MockHttpServletResponse()) { wrapped, _ ->
                wrapped.getInputStream().readBytes()
            }
        }

        val readerRequest = object : MockHttpServletRequest() {
            override fun getContentLengthLong(): Long = -1
        }.apply {
            characterEncoding = "UTF-8"
            setContent("ok".toByteArray())
        }
        filter.doFilter(readerRequest, MockHttpServletResponse()) { wrapped, _ ->
            assertEquals("ok", wrapped.getReader().readText())
        }
        val defaultCharsetRequest = object : MockHttpServletRequest() {
            override fun getContentLengthLong(): Long = -1
        }.apply {
            setContent("ok".toByteArray())
        }
        filter.doFilter(defaultCharsetRequest, MockHttpServletResponse()) { wrapped, _ ->
            assertEquals("ok", wrapped.getReader().readText())
        }

        val singleByteRequest = object : MockHttpServletRequest() {
            override fun getContentLengthLong(): Long = -1
        }.apply {
            setContent(byteArrayOf(7))
        }
        filter.doFilter(singleByteRequest, MockHttpServletResponse()) { wrapped, _ ->
            val stream = wrapped.getInputStream()
            assertEquals(7, stream.read())
            assertEquals(-1, stream.read())
            assertTrue(stream.isFinished)
            assertTrue(stream.isReady)
        }

        var registeredListener: ReadListener? = null
        val delegate = object : ServletInputStream() {
            private val bytes = ByteArrayInputStream(byteArrayOf(7))
            override fun read(): Int = bytes.read()
            override fun isFinished(): Boolean = bytes.available() == 0
            override fun isReady(): Boolean = true
            override fun setReadListener(readListener: ReadListener) {
                registeredListener = readListener
            }
        }
        val asyncRequest = object : MockHttpServletRequest() {
            override fun getContentLengthLong(): Long = -1
            override fun getInputStream(): ServletInputStream = delegate
        }
        val listener = mock<ReadListener>()
        filter.doFilter(asyncRequest, MockHttpServletResponse()) { wrapped, _ ->
            wrapped.getInputStream().setReadListener(listener)
        }
        assertSame(listener, registeredListener)
    }

    private enum class EventState {
        DRAFT
    }
}
