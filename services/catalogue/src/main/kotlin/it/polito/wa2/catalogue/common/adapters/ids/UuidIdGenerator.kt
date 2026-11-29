package it.polito.wa2.catalogue.common.adapters.ids

import it.polito.wa2.catalogue.common.application.ports.IdGenerator
import java.util.UUID
import org.springframework.stereotype.Component

/** [IdGenerator] backed by random UUIDs. */
@Component
class UuidIdGenerator : IdGenerator {

    override fun newId(prefix: String): String = "${prefix}_${UUID.randomUUID()}"
}
