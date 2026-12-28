package it.polito.wa2.catalogue.common.adapters.web


/**
 * Names and values of API-level HTTP headers. The version is validated centrally by
 * [it.polito.wa2.catalogue.config.ApiVersionConfig], not by the handlers.
 */
object ApiHeaders {
    const val X_API_VERSION = "X-API-Version"
    const val SUPPORTED_VERSION = "1.0"
    const val IDEMPOTENCY_KEY = "Idempotency-Key"
}
