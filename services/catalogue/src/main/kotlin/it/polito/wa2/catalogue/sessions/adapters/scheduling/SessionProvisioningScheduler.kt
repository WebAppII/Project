package it.polito.wa2.catalogue.sessions.adapters.scheduling

import it.polito.wa2.catalogue.common.adapters.scheduling.withRunCorrelationId
import it.polito.wa2.catalogue.sessions.application.SessionProvisioningService
import org.springframework.scheduling.annotation.Scheduled
import org.springframework.stereotype.Component

/**
 * Scheduled trigger adapter that periodically invokes [SessionProvisioningService]
 * to drain pending session provisioning tasks from the outbox.
 * Each run gets its own correlation id (`provisioning-<uuid>`), so the records of the polling, written before
 * any task is claimed, can be found together; each task then runs under the id of its own publication request.
 */
@Component
class SessionProvisioningScheduler(
    private val provisioningService: SessionProvisioningService
) {
    /** Triggers a polling pass over due outbox provisioning entries. */
    @Scheduled(fixedDelayString = "\${catalogue.provisioning-worker.fixed-delay-ms:1000}")
    fun triggerProvisioningPoll() {
        withRunCorrelationId(JOB) { provisioningService.processPendingTasks() }
    }

    private companion object {
        const val JOB = "provisioning"
    }
}
