package it.polito.wa2.catalogue.config

import it.polito.wa2.catalogue.common.adapters.web.ApiHeaders
import org.springframework.context.annotation.Configuration
import org.springframework.web.servlet.config.annotation.ApiVersionConfigurer
import org.springframework.web.servlet.config.annotation.WebMvcConfigurer

/**
 * Declares API versioning once for every endpoint (Spring Framework 7, L07; ADR-006): the version travels in
 * `X-API-Version`, [ApiHeaders.SUPPORTED_VERSION] is the only supported one and the default when the header is
 * omitted. The framework resolves and validates the version before any handler runs: an unsupported or
 * malformed value raises `InvalidApiVersionException`, mapped to a 400 `unsupported_api_version` problem.
 * Handlers declare no version of their own until the contract forks (`version = "1.1"` on the mapping).
 */
@Configuration
class ApiVersionConfig : WebMvcConfigurer {

    override fun configureApiVersioning(configurer: ApiVersionConfigurer) {
        configurer
            .useRequestHeader(ApiHeaders.X_API_VERSION)
            .addSupportedVersions(ApiHeaders.SUPPORTED_VERSION)
            .setDefaultVersion(ApiHeaders.SUPPORTED_VERSION)
    }
}
