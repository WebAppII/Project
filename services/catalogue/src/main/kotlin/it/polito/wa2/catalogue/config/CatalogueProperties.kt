package it.polito.wa2.catalogue.config

import jakarta.validation.Valid
import jakarta.validation.constraints.NotBlank
import jakarta.validation.constraints.Positive
import java.time.Duration
import java.time.temporal.ChronoUnit
import org.springframework.boot.context.properties.ConfigurationProperties
import org.springframework.boot.convert.DurationUnit
import org.springframework.util.unit.DataSize
import org.springframework.validation.annotation.Validated

/**
 * Typed, validated configuration of the catalogue service (`catalogue.*`).
 * Invalid values make the application fail at start-up instead of at first use.
 */
@Validated
@ConfigurationProperties(prefix = "catalogue")
data class CatalogueProperties(
    @field:Valid val inventoryOrders: InventoryOrders,
    @field:Valid val provisioningWorker: ProvisioningWorker = ProvisioningWorker(),
    @field:Valid val idempotency: Idempotency = Idempotency(),
    @field:Valid val cors: Cors = Cors(),
    @field:Valid val http: Http = Http(),
) {
    init {
        // Validate related settings together at startup (L06).
        val outboundTimeout = inventoryOrders.connectTimeout.plus(inventoryOrders.readTimeout)
        require(provisioningWorker.lease > outboundTimeout) {
            "catalogue.provisioning-worker.lease must exceed the sum of the Inventory & Orders " +
                "connect and read timeouts ($outboundTimeout)"
        }
    }

    /**
     * Limits of the HTTP boundary. The API only accepts JSON commands; the largest is a seating plan
     * with all its seats, so the default leaves room for a few thousand seats (L12).
     */
    data class Http(
        val maxRequestBody: DataSize = DataSize.ofMegabytes(1),
    )

    /**
     * Browser origins allowed to call the API cross-origin (e.g. the web frontend during development).
     * Patterns such as `http://localhost:*` are accepted. Empty disables CORS: behind the API gateway
     * the frontend and the API share one origin and no CORS is needed.
     */
    data class Cors(
        val allowedOriginPatterns: List<String> = emptyList(),
        @DurationUnit(ChronoUnit.SECONDS) val maxAge: Duration = Duration.ofHours(1),
    )

    /** Outbound client towards Inventory & Orders. Plain numbers are read as milliseconds. */
    data class InventoryOrders(
        @field:NotBlank val baseUrl: String,
        @DurationUnit(ChronoUnit.MILLIS) val connectTimeout: Duration = Duration.ofSeconds(2),
        @DurationUnit(ChronoUnit.MILLIS) val readTimeout: Duration = Duration.ofSeconds(5),
    )

    /** Background worker draining the provisioning outbox. */
    data class ProvisioningWorker(
        @field:Positive val fixedDelayMs: Long = 1000,
        @field:Positive val maxAttempts: Int = 5,
        /** Lease of a claimed task; must exceed the Inventory & Orders connect + read timeouts. */
        @DurationUnit(ChronoUnit.MILLIS) val lease: Duration = Duration.ofSeconds(30),
        /** Upper bound of the exponential backoff between attempts (full jitter is applied below it). */
        @DurationUnit(ChronoUnit.MILLIS) val maxBackoff: Duration = Duration.ofSeconds(60),
    )

    /**
     * Retention of idempotency keys (24 hours by contract), purge frequency, and the statement budget of the
     * purge: its bulk delete may outgrow the per-statement budget of request work, so it gets its own.
     */
    data class Idempotency(
        val retention: Duration = Duration.ofHours(24),
        @field:Positive val purgeFixedDelayMs: Long = 3_600_000,
        val purgeStatementTimeout: Duration = Duration.ofSeconds(30),
    ) {
        init {
            require(!purgeStatementTimeout.isNegative && !purgeStatementTimeout.isZero) {
                "catalogue.idempotency.purge-statement-timeout must be positive: zero would disable the timeout"
            }
        }
    }
}
