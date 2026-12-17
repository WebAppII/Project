package it.polito.wa2.catalogue.common.adapters.scheduling

import it.polito.wa2.catalogue.common.adapters.web.CorrelationIdFilter
import java.util.UUID
import org.slf4j.LoggerFactory
import org.slf4j.MDC

/** Name of the logger that records the failed scheduled runs. */
internal const val SCHEDULED_RUN_LOGGER = "it.polito.wa2.catalogue.common.adapters.scheduling.ScheduledRuns"

private val log = LoggerFactory.getLogger(SCHEDULED_RUN_LOGGER)

/**
 * Runs one execution of the scheduled job [job] under a fresh correlation id, `<job>-<uuid>`.
 *
 * A scheduled run serves no request, so nobody hands it an id: it generates its own (L02, L06), and every log
 * record of the run carries it, as the records of a request carry the request's. The previous value of the MDC
 * is restored in a `finally`, because scheduler threads are pooled and reused: a leftover id would label the
 * records of the next, unrelated run.
 *
 * A failed run is logged here, once, at ERROR (L13), while its id is still in the MDC, and is not rethrown:
 * the scheduler would log it a second time, after the `finally` has removed the id. The job is retried by its
 * next scheduled run.
 */
fun withRunCorrelationId(job: String, block: () -> Unit) {
    val key = CorrelationIdFilter.REQUEST_ID_MDC_KEY
    val previous = MDC.get(key)
    MDC.put(key, "$job-${UUID.randomUUID()}")
    try {
        block()
    } catch (ex: Exception) {
        log.error("Scheduled job '{}' failed, it will be retried at its next run", job, ex)
    } finally {
        if (previous == null) MDC.remove(key) else MDC.put(key, previous)
    }
}
