package it.polito.wa2.catalogue.e2e

import it.polito.wa2.catalogue.contract.Contracts
import org.junit.jupiter.api.Tag
import tools.jackson.databind.JsonNode
import tools.jackson.databind.json.JsonMapper
import java.net.URI
import java.net.URLEncoder
import java.net.http.HttpClient
import java.net.http.HttpRequest
import java.net.http.HttpResponse
import java.nio.charset.StandardCharsets
import java.sql.DriverManager
import java.time.Duration
import java.util.Base64
import java.util.UUID
import java.util.concurrent.Callable
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

@Tag("e2e")
class CrossServiceE2ETest {
    private val http = HttpClient.newBuilder().connectTimeout(Duration.ofSeconds(10)).build()
    private val mapper = JsonMapper.builder().build()
    private val catalogueUrl = env("CATALOGUE_URL", "http://localhost:8081").trimEnd('/')
    private val inventoryUrl = env("INVENTORY_URL", "http://localhost:8082").trimEnd('/')
    private val keycloakUrl = env("KEYCLOAK_URL", "http://localhost:8080").trimEnd('/')
    private val realm = env("KEYCLOAK_REALM", "ticketing")
    private val clientId = env("KEYCLOAK_CLIENT_ID", "ticketing-cli")
    private val clientSecret = System.getenv("KEYCLOAK_CLIENT_SECRET")
    private val apiVersion = env("API_VERSION", "1.0")
    private val organiserToken by lazy { token("ORGANISER", "organiser", "organiser") }
    private val customerToken by lazy { token("CUSTOMER", "customer", "customer") }

    @Test
    fun `inventory routes match the active OpenAPI operations`() {
        // Arrange
        val contract = Contracts.inventoryOrders
        val active =
            contract.activeOperations.groupBy(
                keySelector = { it.substringAfter(' ') },
                valueTransform = { it.substringBefore(' ') },
            )

        for (template in contract.operations.map { it.substringAfter(' ') }.toSet()) {
            val path = template.replace(Regex("\\{[^}]+}"), "contract-check")
            val expected = active[template].orEmpty().toSet()
            val request =
                HttpRequest
                    .newBuilder(URI.create(inventoryUrl + path))
                    .timeout(Duration.ofSeconds(10))
                    .method("CONTRACT-CHECK", HttpRequest.BodyPublishers.noBody())
                    .build()

            // Act
            val response = http.send(request, HttpResponse.BodyHandlers.discarding())

            // Assert
            if (expected.isEmpty()) {
                assertEquals(404, response.statusCode(), path)
                continue
            }

            assertEquals(405, response.statusCode(), path)
            val allowed =
                response
                    .headers()
                    .allValues("Allow")
                    .flatMap { it.split(',') }
                    .map { it.trim() }
                    .filter { it.isNotEmpty() }
                    .toSet()

            // Axum also supports HEAD on GET routes.
            val expectedWithHead = if ("GET" in expected) expected + "HEAD" else expected
            assertEquals(expectedWithHead, allowed, path)
        }
    }

    @Test
    fun `Keycloak access tokens have the expected subject and roles`() {
        // Arrange
        val organiser = claims(organiserToken)

        // Act
        val customer = claims(customerToken)

        // Assert
        assertTrue(text(organiser["sub"]).isNotBlank())
        assertTrue(text(customer["sub"]).isNotBlank())
        assertTrue(array(organiser["realm_access"]["roles"]).any { text(it) == "ORGANIZER" })
        assertTrue(array(customer["realm_access"]["roles"]).any { text(it) == "CUSTOMER" })
    }

    @Test
    fun `inventory provisioning rejects missing and customer credentials`() {
        // Arrange
        val path = "/internal/sessions/e2e-permission-test/inventory"

        // Act
        val missing = send("PUT", inventoryUrl + path, null, emptyMap<String, Any>())

        // Assert
        assertProblem(missing, 401, "unauthorized", path)
        assertEquals("Bearer", missing.headers().firstValue("www-authenticate").orElse(null))

        val customer = send("PUT", inventoryUrl + path, customerToken, emptyMap<String, Any>())
        assertProblem(customer, 403, "forbidden", path)
    }

    @Test
    fun `customer completes session provisioning hold and order workflow`() {
        // Arrange
        val sessionId = createAndPublishSession(listOf("seat_a1", "seat_a2", "seat_a3"))

        // Act
        val available = send("GET", "$inventoryUrl/sessions/$sessionId/seats", null, emptyMap<String, Any>())

        // Assert
        assertEquals(200, available.statusCode())
        assertEquals(3, json(available)["items"].size())
        assertTrue(array(json(available)["items"]).all { text(it["status"]) == "FREE" })

        val holdResponse =
            send(
                "POST",
                "$inventoryUrl/sessions/$sessionId/holds",
                customerToken,
                mapOf("seatIds" to listOf("seat_a1", "seat_a2")),
                idempotencyKey = UUID.randomUUID().toString(),
            )
        assertEquals(201, holdResponse.statusCode(), holdResponse.body())
        assertNotNull(holdResponse.headers().firstValue("location").orElse(null))
        val hold = json(holdResponse)
        assertEquals("ACTIVE", text(hold["state"]))
        assertEquals(sessionId, text(hold["sessionId"]))
        assertEquals("24.00", text(hold["total"]["amount"]))
        val holdId = text(hold["holdId"])

        val foundHold = send("GET", "$inventoryUrl/holds/$holdId", customerToken, emptyMap<String, Any>())
        assertEquals(200, foundHold.statusCode())
        assertEquals("ACTIVE", text(json(foundHold)["state"]))

        val afterHold = send("GET", "$inventoryUrl/sessions/$sessionId/seats", null, emptyMap<String, Any>())
        val states = array(json(afterHold)["items"]).associate { text(it["seatId"]) to text(it["status"]) }
        assertEquals(mapOf("seat_a1" to "HELD", "seat_a2" to "HELD", "seat_a3" to "FREE"), states)

        val createdOrder =
            send(
                "POST",
                "$inventoryUrl/orders",
                customerToken,
                mapOf("holdId" to holdId),
                idempotencyKey = UUID.randomUUID().toString(),
            )
        assertEquals(201, createdOrder.statusCode(), createdOrder.body())
        val order = json(createdOrder)
        assertEquals("PENDING_PAYMENT", text(order["state"]))
        val orderId = text(order["orderId"])

        val fetchedOrder = send("GET", "$inventoryUrl/orders/$orderId", customerToken, emptyMap<String, Any>())
        assertEquals(200, fetchedOrder.statusCode())
        assertEquals(holdId, text(json(fetchedOrder)["holdId"]))
        assertEquals("24.00", text(json(fetchedOrder)["total"]["amount"]))
    }

    /**
     * Correlation across the asynchronous hop (M4a): the id of the publication request travels through the
     * Catalogue outbox and its worker to Inventory & Orders, which logs the provisioning call under that id.
     * The logs are the evidence: they are read from the container of the stack started by Compose.
     */
    @Test
    fun `the publication request id reaches Inventory with the provisioning call`() {
        // Arrange
        val requestId = "e2e-correlation-${UUID.randomUUID()}"

        // Act
        createAndPublishSession(listOf("seat_c1"), publicationRequestId = requestId)

        val completed = awaitInventoryRequestLog(requestId)

        // Assert
        assertEquals("PUT", text(completed.path("span").path("method")))
        assertTrue(completed.path("fields").path("status").asInt() in 200..201, completed.toString())
    }

    /**
     * The `request_completed` record Inventory & Orders wrote under [requestId], read with `docker compose logs`.
     * Polls briefly: the session is READY once Inventory answered, but its log line may still be in flight.
     */
    private fun awaitInventoryRequestLog(requestId: String): JsonNode {
        val composeFile = env("COMPOSE_FILE_PATH", "../../infra/compose/compose.yaml")
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
        var lines = emptyList<String>()
        while (System.nanoTime() < deadline) {
            val process =
                ProcessBuilder("docker", "compose", "-f", composeFile, "logs", "--no-color", "--no-log-prefix", "inventory-orders")
                    .redirectErrorStream(true)
                    .start()
            lines = process.inputStream.bufferedReader().readLines()
            assertTrue(process.waitFor(30, TimeUnit.SECONDS), "docker compose logs did not finish")
            assertEquals(0, process.exitValue(), "docker compose logs failed: ${lines.takeLast(5)}")
            lines
                .filter { it.contains(requestId) }
                .mapNotNull { runCatching { mapper.readTree(it) }.getOrNull() }
                .firstOrNull {
                    text(it.path("fields").path("event")) == "request_completed" &&
                        text(it.path("span").path("request_id")) == requestId
                }
                ?.let { return it }
            Thread.sleep(250)
        }
        error("Inventory & Orders logged no request under $requestId (${lines.size} log lines read)")
    }

    @Test
    fun `concurrent holds for one seat produce exactly one order`() {
        // Arrange
        val contestedSeat = "seat_01"
        val sessionId = createAndPublishSession(listOf(contestedSeat, "seat_02"))
        val pool = Executors.newFixedThreadPool(50)

        try {
            val attempts =
                (0 until 50).map {
                    Callable {
                        send(
                            "POST",
                            "$inventoryUrl/sessions/$sessionId/holds",
                            customerToken,
                            mapOf("seatIds" to listOf(contestedSeat)),
                            idempotencyKey = UUID.randomUUID().toString(),
                        )
                    }
                }

            // Act
            val responses =
                pool
                    .invokeAll(attempts, 30, TimeUnit.SECONDS)
                    .map { future -> future.get(35, TimeUnit.SECONDS) }
            val winners = responses.filter { it.statusCode() == 201 }
            val conflicts = responses.filter { it.statusCode() == 409 }

            // Assert
            assertEquals(1, winners.size, "Expected exactly one successful hold")
            assertEquals(49, conflicts.size, "Expected 49 conflicting holds")
            assertTrue(responses.all { it.statusCode() == 201 || it.statusCode() == 409 })
            // A 409 has several meanings (hold limit, inactive hold, key in progress): every loser must have
            // found the seat taken, or the test would pass for the wrong reason (L22 slide 65)
            assertTrue(
                conflicts.all { text(json(it)["code"]) == "seat_already_reserved" },
                "Every conflict must be seat_already_reserved: ${conflicts.map { text(json(it)["code"]) }.toSet()}",
            )

            val winningHold = json(winners.single())
            assertEquals(contestedSeat, text(winningHold["items"][0]["seatId"]))
            val orderResponse =
                send(
                    "POST",
                    "$inventoryUrl/orders",
                    customerToken,
                    mapOf("holdId" to text(winningHold["holdId"])),
                    idempotencyKey = UUID.randomUUID().toString(),
                )
            assertEquals(201, orderResponse.statusCode(), orderResponse.body())
            assertEquals("PENDING_PAYMENT", text(json(orderResponse)["state"]))

            val seatMap = send("GET", "$inventoryUrl/sessions/$sessionId/seats", null, emptyMap<String, Any>())
            val states = array(json(seatMap)["items"]).associate { text(it["seatId"]) to text(it["status"]) }
            assertEquals("HELD", states[contestedSeat])
            assertEquals("FREE", states["seat_02"])
            assertWinningSeatClaim(
                sessionId,
                contestedSeat,
                text(winningHold["holdId"]),
                text(json(orderResponse)["orderId"]),
            )
        } finally {
            pool.shutdownNow()
        }
    }

    /** Checks the persisted assignment after the HTTP race (L22). */
    private fun assertWinningSeatClaim(
        sessionId: String,
        seatId: String,
        winningHoldId: String,
        winningOrderId: String,
    ) {
        val port = env("INVENTORY_DB_HOST_PORT", "5434")
        val database = env("INVENTORY_DB_NAME", "inventory_db")
        val user = env("INVENTORY_DB_USER", "inventory")
        val password = env("INVENTORY_DB_PASSWORD", "password")
        val url = env("INVENTORY_DB_JDBC_URL", "jdbc:postgresql://127.0.0.1:$port/$database")

        DriverManager.getConnection(url, user, password).use { connection ->
            connection.isReadOnly = true
            connection
                .prepareStatement(
                    """
                    SELECT claim.hold_id, o.id AS order_id,
                           claim.expires_at IS NULL AS reserved_for_order
                    FROM seat_claims claim
                    LEFT JOIN orders o ON o.hold_id = claim.hold_id
                    WHERE claim.session_id = ? AND claim.seat_id = ?
                    """.trimIndent(),
                ).use { statement ->
                    statement.setString(1, sessionId)
                    statement.setString(2, seatId)

                    statement.executeQuery().use { rows ->
                        assertTrue(rows.next(), "Expected a persisted claim for $seatId")
                        assertEquals(winningHoldId, "hold_${rows.getLong("hold_id")}")
                        val orderId = assertNotNull(rows.getString("order_id"), "Expected an order linked to the claim")
                        assertEquals(winningOrderId, "ord_$orderId")
                        assertTrue(rows.getBoolean("reserved_for_order"), "The claim should survive hold expiry")
                        assertFalse(rows.next(), "Expected exactly one claim for $seatId")
                    }
                }
        }
    }

    private fun createAndPublishSession(
        seatIds: List<String>,
        publicationRequestId: String? = null,
    ): String {
        val suffix = UUID.randomUUID().toString().take(8)
        val venue =
            send(
                "POST",
                "$catalogueUrl/venues",
                organiserToken,
                mapOf(
                    "name" to "E2E Hall $suffix",
                    "address" to "1 Via Roma, Turin",
                    "timeZone" to "Europe/Rome",
                ),
                idempotencyKey = UUID.randomUUID().toString(),
            )
        assertEquals(201, venue.statusCode(), venue.body())
        val venueId = text(json(venue)["venueId"])
        val seats =
            seatIds.mapIndexed { index, id ->
                mapOf("seatId" to id, "sector" to "Main", "row" to "A", "number" to "${index + 1}")
            }
        val plan =
            send(
                "POST",
                "$catalogueUrl/venues/$venueId/seating-plans",
                organiserToken,
                mapOf("name" to "Screen $suffix", "seats" to seats),
                idempotencyKey = UUID.randomUUID().toString(),
            )
        assertEquals(201, plan.statusCode(), plan.body())
        val planId = text(json(plan)["planId"])
        val event =
            send(
                "POST",
                "$catalogueUrl/events",
                organiserToken,
                mapOf(
                    "title" to "E2E Festival $suffix",
                    "description" to "Cross-service test",
                ),
                idempotencyKey = UUID.randomUUID().toString(),
            )
        assertEquals(201, event.statusCode(), event.body())
        val eventId = text(json(event)["eventId"])
        // Every event is created as a draft: publishing it is a replacement of its publication state
        val publishedEvent =
            send(
                "PUT",
                "$catalogueUrl/events/$eventId",
                organiserToken,
                mapOf(
                    "title" to "E2E Festival $suffix",
                    "description" to "Cross-service test",
                    "publicationState" to "PUBLISHED",
                ),
                ifMatch = event.headers().firstValue("etag").orElseThrow(),
            )
        assertEquals(200, publishedEvent.statusCode(), publishedEvent.body())
        val session =
            send(
                "POST",
                "$catalogueUrl/events/$eventId/sessions",
                organiserToken,
                mapOf(
                    "venueId" to venueId,
                    "planId" to planId,
                    "startsAt" to "2027-07-10T21:00:00+02:00",
                    "endsAt" to "2027-07-10T23:00:00+02:00",
                    "salesOpenAt" to "2026-01-01T10:00:00+01:00",
                    "salesCloseAt" to "2027-07-10T21:00:00+02:00",
                    "priceTiers" to
                        listOf(
                            mapOf(
                                "priceTierId" to "tier_std",
                                "name" to "Standard",
                                "price" to mapOf("amount" to "12.00", "currency" to "EUR"),
                            ),
                        ),
                    "seatPrices" to seatIds.map { mapOf("seatId" to it, "priceTierId" to "tier_std") },
                ),
                idempotencyKey = UUID.randomUUID().toString(),
            )
        assertEquals(201, session.statusCode(), session.body())
        val sessionId = text(json(session)["sessionId"])
        val etag =
            session.headers().firstValue("etag").orElseGet {
                val fetched = send("GET", "$catalogueUrl/sessions/$sessionId", organiserToken, emptyMap<String, Any>())
                assertEquals(200, fetched.statusCode(), fetched.body())
                fetched.headers().firstValue("etag").orElseThrow()
            }
        val published =
            send(
                "POST",
                "$catalogueUrl/sessions/$sessionId/publication",
                organiserToken,
                emptyMap<String, Any>(),
                idempotencyKey = UUID.randomUUID().toString(),
                ifMatch = etag,
                requestId = publicationRequestId,
            )
        assertEquals(202, published.statusCode(), published.body())

        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(15)
        while (System.nanoTime() < deadline) {
            val current = send("GET", "$catalogueUrl/sessions/$sessionId", organiserToken, emptyMap<String, Any>())
            assertEquals(200, current.statusCode(), current.body())
            when (text(json(current)["state"])) {
                "READY" -> return sessionId
                "FAILED" -> error("Session provisioning failed: ${current.body()}")
            }
            Thread.sleep(250)
        }
        error("Session $sessionId did not reach READY")
    }

    private fun send(
        method: String,
        url: String,
        token: String?,
        body: Any,
        idempotencyKey: String? = null,
        ifMatch: String? = null,
        requestId: String? = null,
    ): HttpResponse<String> {
        val builder =
            HttpRequest
                .newBuilder(URI.create(url))
                .timeout(Duration.ofSeconds(35))
                .header("X-API-Version", apiVersion)
                .header("Accept", "application/json")
        if (token != null) builder.header("Authorization", "Bearer $token")
        idempotencyKey?.let { builder.header("Idempotency-Key", it) }
        ifMatch?.let { builder.header("If-Match", it) }
        requestId?.let { builder.header("X-Request-Id", it) }
        val payload = mapper.writeValueAsString(body)
        builder.header("Content-Type", "application/json")
        builder.method(method, HttpRequest.BodyPublishers.ofString(payload))
        val response = http.send(builder.build(), HttpResponse.BodyHandlers.ofString())
        verifyAgainstContract(method, url, payload, response)
        return response
    }

    /**
     * Checks responses from documented Catalogue and Inventory & Orders operations
     * against their OpenAPI contracts (L22). Checks request bodies after a 2xx response.
     */
    private fun verifyAgainstContract(
        method: String,
        url: String,
        payload: String,
        response: HttpResponse<String>,
    ) {
        val contract =
            when {
                url.startsWith(inventoryUrl) -> Contracts.inventoryOrders
                url.startsWith(catalogueUrl) -> Contracts.catalogue
                else -> return
            }
        val path = URI.create(url).path
        val headers = response.headers()
        contract.verifyResponse(
            method,
            path,
            response.statusCode(),
            headers.firstValue("content-type").orElse(null),
            { headers.firstValue(it).orElse(null) },
            response.body(),
        )
        if (response.statusCode() in 200..299) {
            contract.verifyRequestBody(method, path, "application/json", payload)
        }
    }

    private fun token(
        role: String,
        usernameDefault: String,
        passwordDefault: String,
    ): String {
        val environmentToken = System.getenv("${role}_TOKEN")
        if (!environmentToken.isNullOrBlank()) return environmentToken
        val username = env("${role}_USERNAME", usernameDefault)
        val password = env("${role}_PASSWORD", passwordDefault)
        val form =
            mutableListOf(
                "grant_type" to "password",
                "client_id" to clientId,
                "username" to username,
                "password" to password,
            )
        clientSecret?.takeIf { it.isNotBlank() }?.let { form += "client_secret" to it }
        val body =
            form.joinToString("&") { (key, value) ->
                "${encode(key)}=${encode(value)}"
            }
        val request =
            HttpRequest
                .newBuilder(
                    URI.create("$keycloakUrl/realms/$realm/protocol/openid-connect/token"),
                ).timeout(Duration.ofSeconds(10))
                .header("Content-Type", "application/x-www-form-urlencoded")
                .POST(HttpRequest.BodyPublishers.ofString(body))
                .build()
        val response = http.send(request, HttpResponse.BodyHandlers.ofString())
        check(response.statusCode() == 200) {
            "Keycloak token request failed (${response.statusCode()}): ${response.body()}"
        }
        return text(json(response)["access_token"])
    }

    private fun claims(token: String): JsonNode {
        val payload = token.split('.')[1]
        val decoded = String(Base64.getUrlDecoder().decode(payload), StandardCharsets.UTF_8)
        return mapper.readTree(decoded)
    }

    private fun json(response: HttpResponse<String>): JsonNode = mapper.readTree(response.body())

    private fun array(node: JsonNode): List<JsonNode> = node.values().toList()

    private fun text(node: JsonNode): String = node.toString().removeSurrounding("\"")

    private fun assertProblem(
        response: HttpResponse<String>,
        status: Int,
        code: String,
        path: String,
    ) {
        assertEquals(status, response.statusCode(), response.body())
        assertTrue(
            response
                .headers()
                .firstValue("content-type")
                .orElse("")
                .startsWith("application/problem+json"),
        )
        val problem = json(response)
        assertEquals(status, problem["status"].asInt())
        assertEquals(code, text(problem["code"]))
        assertEquals(path, text(problem["instance"]))
    }

    private fun encode(value: String): String = URLEncoder.encode(value, StandardCharsets.UTF_8)

    private fun env(
        name: String,
        default: String,
    ): String = System.getenv(name)?.takeIf { it.isNotBlank() } ?: default
}
