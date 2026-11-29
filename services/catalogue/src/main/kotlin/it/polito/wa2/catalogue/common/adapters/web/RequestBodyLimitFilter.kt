package it.polito.wa2.catalogue.common.adapters.web

import it.polito.wa2.catalogue.config.CatalogueProperties
import jakarta.servlet.FilterChain
import jakarta.servlet.ReadListener
import jakarta.servlet.ServletInputStream
import jakarta.servlet.http.HttpServletRequest
import jakarta.servlet.http.HttpServletRequestWrapper
import jakarta.servlet.http.HttpServletResponse
import org.springframework.core.Ordered
import org.springframework.core.annotation.Order
import org.springframework.stereotype.Component
import org.springframework.web.filter.OncePerRequestFilter
import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader
import java.nio.charset.Charset

/**
 * Thrown while reading a request body that exceeds the configured limit; [ProblemDetailsHandler]
 * turns it into a 413. It is an [IOException] so that it surfaces from the message converters.
 */
class RequestBodyTooLargeException(
    maxBytes: Long,
) : IOException("The request body exceeds the limit of $maxBytes bytes")

/**
 * Enforces the maximum request body size while the body is read, never after buffering it (L12).
 * A declared `Content-Length` above the limit is rejected at once with 413; a body of unknown length
 * (chunked) is counted as it arrives and reading stops as soon as the limit is crossed.
 * Runs after [CorrelationIdFilter] and rejects requests whose declared Content-Length
 * exceeds the limit before authentication.
 */
@Component
@Order(Ordered.HIGHEST_PRECEDENCE + 1)
class RequestBodyLimitFilter(
    properties: CatalogueProperties,
    private val problems: ProblemResponseWriter,
) : OncePerRequestFilter() {
    private val maxBytes: Long = properties.http.maxRequestBody.toBytes()

    override fun doFilterInternal(
        request: HttpServletRequest,
        response: HttpServletResponse,
        filterChain: FilterChain,
    ) {
        val declaredLength = request.contentLengthLong
        if (declaredLength > maxBytes) {
            problems.write(
                request,
                response,
                ProblemTypes.CONTENT_TOO_LARGE,
                "The request body of $declaredLength bytes exceeds the limit of $maxBytes bytes",
            )
            return
        }
        // With a declared length the container already stops at that length; only unknown lengths need counting
        val guarded = if (declaredLength < 0) LimitedBodyRequest(request, maxBytes) else request
        filterChain.doFilter(guarded, response)
    }

    /** Request whose body streams fail with [RequestBodyTooLargeException] past [maxBytes]. */
    private class LimitedBodyRequest(
        request: HttpServletRequest,
        private val maxBytes: Long,
    ) : HttpServletRequestWrapper(request) {
        private val limitedStream: ServletInputStream by lazy { LimitedInputStream(super.getInputStream(), maxBytes) }

        override fun getInputStream(): ServletInputStream = limitedStream

        override fun getReader(): BufferedReader {
            val charset = characterEncoding?.let { Charset.forName(it) } ?: Charsets.UTF_8
            return BufferedReader(InputStreamReader(limitedStream, charset))
        }
    }

    private class LimitedInputStream(
        private val delegate: ServletInputStream,
        private val maxBytes: Long,
    ) : ServletInputStream() {
        private var count = 0L

        override fun read(): Int {
            val value = delegate.read()
            if (value >= 0) record(1)
            return value
        }

        override fun read(
            buffer: ByteArray,
            offset: Int,
            length: Int,
        ): Int {
            val read = delegate.read(buffer, offset, length)
            if (read > 0) record(read.toLong())
            return read
        }

        private fun record(bytes: Long) {
            count += bytes
            if (count > maxBytes) throw RequestBodyTooLargeException(maxBytes)
        }

        override fun isFinished(): Boolean = delegate.isFinished

        override fun isReady(): Boolean = delegate.isReady

        override fun setReadListener(readListener: ReadListener) = delegate.setReadListener(readListener)
    }
}
