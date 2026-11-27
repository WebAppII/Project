package it.polito.wa2.catalogue.adapters.inbound.web.common

import jakarta.servlet.http.HttpServletRequest
import jakarta.servlet.http.HttpServletResponse
import org.slf4j.event.Level
import org.springframework.http.HttpStatus
import org.springframework.http.MediaType
import org.springframework.stereotype.Component
import tools.jackson.databind.ObjectMapper
import java.net.URI

/** A failure class: its status, documented type, title, stable code and log level. */
data class ProblemClass(
    val status: HttpStatus,
    val type: String,
    val title: String,
    val code: String,
    val level: Level
)

/**
 * Problem types shared by [ProblemDetailsHandler] and by the components that answer before Spring MVC
 * (security filter chain, request body limit), so every failure uses the same RFC 9457 document (L13).
 */
object ProblemTypes {
    private const val BASE_URI = "https://api.example.com/problems"

    /** Documented URI of the problem type [slug]. */
    fun typeUri(slug: String): URI = URI.create("$BASE_URI/$slug")

    val UNAUTHORIZED = ProblemClass(HttpStatus.UNAUTHORIZED, "unauthorized", "Authentication required", "unauthorized", Level.DEBUG)
    val FORBIDDEN = ProblemClass(HttpStatus.FORBIDDEN, "forbidden", "Forbidden", "forbidden", Level.INFO)
    val CONTENT_TOO_LARGE = ProblemClass(HttpStatus.PAYLOAD_TOO_LARGE, "content-too-large", "Content too large", "content_too_large", Level.INFO)
}

/**
 * Writes a problem document directly on the servlet response, for failures detected outside Spring MVC
 * where the `@RestControllerAdvice` cannot intervene.
 */
@Component
class ProblemResponseWriter(
    private val objectMapper: ObjectMapper
) {

    fun write(
        request: HttpServletRequest,
        response: HttpServletResponse,
        problemClass: ProblemClass,
        detail: String
    ) {
        val body = linkedMapOf(
            "type" to problemClass.type.let { ProblemTypes.typeUri(it).toString() },
            "title" to problemClass.title,
            "status" to problemClass.status.value(),
            "detail" to detail,
            "instance" to request.requestURI,
            "code" to problemClass.code
        )
        response.status = problemClass.status.value()
        response.contentType = MediaType.APPLICATION_PROBLEM_JSON_VALUE
        response.characterEncoding = Charsets.UTF_8.name()
        objectMapper.writeValue(response.outputStream, body)
    }
}
