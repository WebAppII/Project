package it.polito.wa2.catalogue.config

import org.springframework.beans.factory.config.BeanFactoryPostProcessor
import org.springframework.context.annotation.Bean
import org.springframework.context.annotation.Configuration
import org.springframework.core.env.Environment

/**
 * Secrets that application.yaml takes from the environment without a default value (L01, L24).
 *
 * Spring Boot binds an unresolvable `${...}` placeholder as literal text: without this check, a missing
 * variable would start the service with the text `${CATALOGUE_CLIENT_SECRET}` as its secret. The
 * [Environment] instead refuses unresolvable placeholders, so a missing secret stops the start-up and
 * names its variable (fail fast, L06).
 */
object RequiredSecrets {

    /** Property key -> environment variable that provides it. */
    val PROPERTIES = mapOf(
        "spring.security.oauth2.client.registration.inventory-orders.client-secret" to "CATALOGUE_CLIENT_SECRET",
        "spring.datasource.password" to "CATALOGUE_DB_PASSWORD"
    )

    /** Throws, naming every missing variable, when a required secret is absent or blank. */
    fun verify(environment: Environment) {
        val missing = PROPERTIES.filter { (key, _) ->
            runCatching { environment.getRequiredProperty(key) }.getOrNull().isNullOrBlank()
        }.values
        check(missing.isEmpty()) { "Missing required secrets: set ${missing.joinToString()}" }
    }
}

@Configuration(proxyBeanMethods = false)
class RequiredSecretsConfig {

    companion object {
        /** Runs before any bean is created, so the check precedes the datasource and the HTTP clients. */
        @JvmStatic
        @Bean
        fun requiredSecretsCheck(environment: Environment) = BeanFactoryPostProcessor {
            RequiredSecrets.verify(environment)
        }
    }
}
