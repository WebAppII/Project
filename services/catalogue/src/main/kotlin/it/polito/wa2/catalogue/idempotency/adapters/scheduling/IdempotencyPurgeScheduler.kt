package it.polito.wa2.catalogue.idempotency.adapters.scheduling

import it.polito.wa2.catalogue.common.adapters.scheduling.withRunCorrelationId
import it.polito.wa2.catalogue.idempotency.application.IdempotencyRetentionService
import org.springframework.scheduling.annotation.Scheduled
import org.springframework.stereotype.Component

/**
 * Scheduled trigger adapter that periodically removes expired idempotency records.
 * Each run gets its own correlation id (`purge-<uuid>`), so its log records can be found together.
 */
@Component
class IdempotencyPurgeScheduler(
    private val retentionService: IdempotencyRetentionService
) {
    @Scheduled(fixedDelayString = "\${catalogue.idempotency.purge-fixed-delay-ms:3600000}")
    fun triggerPurge() {
        withRunCorrelationId(JOB) { retentionService.purgeExpired() }
    }

    private companion object {
        const val JOB = "purge"
    }
}
