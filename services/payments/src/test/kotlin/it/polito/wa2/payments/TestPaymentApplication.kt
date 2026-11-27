package it.polito.wa2.payment

import org.springframework.boot.fromApplication
import org.springframework.boot.with
import it.polito.wa2.payments.PaymentsApplication


fun main(args: Array<String>) {
    fromApplication<PaymentsApplication>().with(TestcontainersConfiguration::class).run(*args)
}
