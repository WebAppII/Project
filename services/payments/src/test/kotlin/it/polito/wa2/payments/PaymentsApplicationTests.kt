package it.polito.wa2.payments

import org.junit.jupiter.api.Test
import org.springframework.boot.test.context.SpringBootTest
import org.springframework.context.annotation.Import
import it.polito.wa2.payment.TestcontainersConfiguration

@Import(TestcontainersConfiguration::class)
@SpringBootTest
class PaymentsApplicationTests {

    @Test
    fun contextLoads() {
    }

}
