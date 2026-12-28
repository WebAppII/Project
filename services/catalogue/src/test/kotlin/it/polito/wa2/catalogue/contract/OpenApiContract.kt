package it.polito.wa2.catalogue.contract

import com.fasterxml.jackson.databind.JsonNode
import com.fasterxml.jackson.databind.ObjectMapper
import com.fasterxml.jackson.dataformat.yaml.YAMLFactory
import com.networknt.schema.JsonSchema
import com.networknt.schema.JsonSchemaFactory
import com.networknt.schema.SchemaLocation
import com.networknt.schema.SchemaValidatorsConfig
import com.networknt.schema.SpecVersion
import java.nio.file.Path
import java.util.concurrent.ConcurrentHashMap

/**
 * A committed OpenAPI 3.1 document used as an executable contract (L14 Part 03, L22 slide 61): the responses
 * a test receives, and the request bodies it sends successfully, are checked against it.
 *
 * Option A of the project: the document describes the whole API the team is building, so only the operations
 * that exist are checked; requests to operations the document does not describe are ignored here and caught by
 * the route-table tests instead.
 *
 * Checked for a documented operation: the status is documented (explicitly, by range or by `default`), the
 * media type of the body is one of the documented ones, the body matches its schema (JSON Schema 2020-12,
 * formats included), and every header the document marks `required` is present.
 */
class OpenApiContract(
    private val name: String,
    file: Path,
) {
    private val document: JsonNode = ObjectMapper(YAMLFactory()).readTree(file.toFile())
    private val documentUri = file.toUri().toString()
    private val schemaFactory = JsonSchemaFactory.getInstance(SpecVersion.VersionFlag.V202012)
    private val schemaConfig = SchemaValidatorsConfig.builder().formatAssertionsEnabled(true).build()
    private val schemas = ConcurrentHashMap<String, JsonSchema>()
    private val json = ObjectMapper()

    /** Every documented operation, as `METHOD /path/{template}`. */
    val operations: Set<String> =
        document
            .path("paths")
            .properties()
            .flatMap { (path, item) ->
                item
                    .properties()
                    .map { it.key }
                    .filter { it in HTTP_METHODS }
                    .map { "${it.uppercase()} $path" }
            }.toSet()

    /**
     * Documented operations that a caller may reach without a token: their effective `security` (their own, or
     * the global one when absent) is empty or contains the empty requirement `{}` (L14 slide 164).
     */
    val anonymousOperations: Set<String> =
        operations.filterTo(mutableSetOf()) { entry ->
            val method = entry.substringBefore(' ').lowercase()
            val path = entry.substringAfter(' ')
            val own = document.path("paths").path(path).path(method).path("security")
            val effective = if (own.isMissingNode) document.path("security") else own
            effective.isEmpty || effective.any { requirement -> requirement.isEmpty }
        }

    /** The statuses [operation] (`METHOD /path/{template}`) documents explicitly, `default` excluded. */
    fun documentedStatuses(operation: String): Set<String> {
        val method = operation.substringBefore(' ').lowercase()
        val path = operation.substringAfter(' ')
        return document.path("paths").path(path).path(method).path("responses")
            .properties().map { it.key }.filterTo(mutableSetOf()) { it != "default" }
    }

    /**
     * Documented operations that are not marked `x-status: planned` (L14).
     */
    val activeOperations: Set<String> =
        operations.filterTo(mutableSetOf()) { entry ->
            val method = entry.substringBefore(' ').lowercase()
            val path = entry.substringAfter(' ')
            document
                .path("paths")
                .path(path)
                .path(method)
                .path("x-status")
                .asText() != "planned"
        }

    /** Checks a received response, if the operation is documented. */
    fun verifyResponse(
        method: String,
        path: String,
        status: Int,
        contentType: String?,
        header: (String) -> String?,
        body: String,
    ) {
        val (operation, operationPointer) = operation(method, path) ?: return
        val label = "$name: $method $path -> $status"
        val (response, responsePointer) =
            documentedResponse(operation, "$operationPointer/responses", status)
                ?: fail("$label: status $status is not documented")

        response.path("headers").properties().forEach { (headerName, declared) ->
            val (headerNode, _) = resolve(declared, "")
            if (headerNode.path("required").asBoolean(false) && header(headerName) == null) {
                fail("$label: required header $headerName is missing")
            }
        }

        val content = response.path("content")
        if (body.isBlank()) {
            if (!content.isEmpty && status !in NO_BODY_STATUSES) fail("$label: the document describes a body, but none was sent")
            return
        }
        val mediaType =
            contentType?.substringBefore(';')?.trim()
                ?: fail("$label: a body was sent without Content-Type")
        if (!content.has(mediaType)) {
            fail("$label: media type $mediaType is not documented (documented: ${content.properties().map { it.key }})")
        }
        validate("$responsePointer/content/${escape(mediaType)}/schema", body, label)
    }

    /** Checks a request body that the service accepted, if the operation is documented. */
    fun verifyRequestBody(
        method: String,
        path: String,
        contentType: String?,
        body: String,
    ) {
        val (operation, operationPointer) = operation(method, path) ?: return
        // A body on an operation that documents none (e.g. the {} a client sends with a GET) is not checked
        if (body.isBlank() || !operation.has("requestBody")) return
        val label = "$name: request of $method $path"
        val (requestBody, requestPointer) = resolve(operation.path("requestBody"), "$operationPointer/requestBody")
        val mediaType = contentType?.substringBefore(';')?.trim() ?: fail("$label: no Content-Type")
        if (!requestBody.path("content").has(mediaType)) fail("$label: media type $mediaType is not documented")
        validate("$requestPointer/content/${escape(mediaType)}/schema", body, label)
    }

    /** A documented response body: where it is, the pointer of its schema and its `example` (`null` if none). */
    data class ResponseExample(val label: String, val schemaPointer: String, val example: JsonNode?)

    /**
     * Every response body of every operation, shared responses (`$ref`) resolved: one entry per operation,
     * status and media type, so a shared response without an example is reported for each operation using it.
     */
    val responseExamples: List<ResponseExample> =
        operations.flatMap { entry ->
            val method = entry.substringBefore(' ').lowercase()
            val path = entry.substringAfter(' ')
            val operationPointer = "/paths/${escape(path)}/$method"
            document.at(operationPointer).path("responses").properties().flatMap { (status, declared) ->
                val (response, responsePointer) = resolve(declared, "$operationPointer/responses/${escape(status)}")
                response.path("content").properties().map { (mediaType, content) ->
                    ResponseExample(
                        label = "$entry -> $status $mediaType",
                        schemaPointer = "$responsePointer/content/${escape(mediaType)}/schema",
                        example = content.get("example"),
                    )
                }
            }
        }

    /** Validates [body] against the schema at [pointer] in this document. */
    fun validate(
        pointer: String,
        body: String,
        label: String = "$name $pointer",
    ) {
        val schema =
            schemas.computeIfAbsent(pointer) {
                schemaFactory.getSchema(SchemaLocation.of("$documentUri#$pointer"), schemaConfig)
            }
        val errors = schema.validate(json.readTree(body))
        if (errors.isNotEmpty()) {
            fail("$label: the body does not match the documented schema\n  ${errors.joinToString("\n  ")}\n  body: $body")
        }
    }

    // ---------------------------------------------------------------- navigation

    /** The documented operation for a concrete [path], and its JSON pointer; `null` if it is not documented. */
    private fun operation(
        method: String,
        path: String,
    ): Pair<JsonNode, String>? {
        val template =
            document
                .path("paths")
                .properties()
                .map { it.key }
                .filter { templateRegex(it).matches(path) }
                .minByOrNull { template -> template.count { it == '{' } }
                ?: return null
        val operation = document.path("paths").path(template).path(method.lowercase())
        if (operation.isMissingNode) return null
        return operation to "/paths/${escape(template)}/${method.lowercase()}"
    }

    private fun documentedResponse(
        operation: JsonNode,
        responsesPointer: String,
        status: Int,
    ): Pair<JsonNode, String>? {
        val responses = operation.path("responses")
        val key = listOf(status.toString(), "${status / 100}XX", "default").firstOrNull { responses.has(it) } ?: return null
        return resolve(responses.path(key), "$responsesPointer/$key")
    }

    /** Follows a local `$ref`, returning the target node and its pointer. */
    private fun resolve(
        node: JsonNode,
        pointer: String,
    ): Pair<JsonNode, String> {
        val ref = node.path("\$ref").asText("")
        if (!ref.startsWith("#/")) return node to pointer
        val target = ref.removePrefix("#")
        return resolve(document.at(target), target)
    }

    private fun templateRegex(template: String) =
        Regex("^" + template.split(Regex("\\{[^}]+}")).joinToString("[^/]+") { Regex.escape(it) } + "$")

    private fun escape(token: String) = token.replace("~", "~0").replace("/", "~1")

    private fun fail(message: String): Nothing = throw AssertionError(message)

    companion object {
        private val HTTP_METHODS = setOf("get", "put", "post", "delete", "patch", "head", "options", "trace")
        private val NO_BODY_STATUSES = setOf(204, 304)

        /** Loads `docs/openapi/<fileName>`; Gradle passes the folder in the system property `openapi.dir`. */
        fun load(fileName: String): OpenApiContract {
            val directory =
                System.getProperty("openapi.dir")
                    ?: error("System property 'openapi.dir' is not set: run the tests through Gradle")
            return OpenApiContract(fileName, Path.of(directory, fileName))
        }
    }
}

/** The contracts of the two services of the M3 slice, loaded once per test JVM. */
object Contracts {
    val catalogue: OpenApiContract by lazy { OpenApiContract.load("catalogue-api.yaml") }
    val inventoryOrders: OpenApiContract by lazy { OpenApiContract.load("inventory-orders-api.yaml") }
}
