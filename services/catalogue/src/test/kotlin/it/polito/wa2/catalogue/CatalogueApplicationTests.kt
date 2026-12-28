package it.polito.wa2.catalogue

import org.junit.jupiter.api.Test
import org.springframework.boot.test.context.SpringBootTest
import org.springframework.context.annotation.Import

@Import(TestcontainersConfiguration::class)
@SpringBootTest
class CatalogueApplicationTests {

    @Test
    fun contextLoads() {
        // Arrange: Spring uses the test configuration.

        // Act: Spring loads the application context.

        // Assert: startup must complete without an exception.
    }

}
