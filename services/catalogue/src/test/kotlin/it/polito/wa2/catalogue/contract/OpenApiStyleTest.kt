package it.polito.wa2.catalogue.contract

import kotlin.test.Test
import kotlin.test.assertEquals
import org.junit.jupiter.api.DynamicTest
import org.junit.jupiter.api.DynamicTest.dynamicTest
import org.junit.jupiter.api.TestFactory

/**
 * The third style rule of `docs/openapi/catalogue-api.yaml` checked at the project review (L14):
 * every response has an `example`, and the example is a valid instance of the response's schema, so the
 * document never shows a body the service could not send.
 */
class OpenApiStyleTest {

    private val responses = Contracts.catalogue.responseExamples

    @Test
    fun `every response body has an example`() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        val actualValue = responses.filter { it.example == null }.map { it.label }

        // Assert
        assertEquals(emptyList(), actualValue)
    }

    @TestFactory
    fun `every example matches the schema of its response`(): List<DynamicTest> =
        responses
            .mapNotNull { response -> response.example?.let { response to it } }
            .map { (response, example) ->
                dynamicTest(response.label) {
                    // Arrange (inline inputs or shared fixtures)

                    // Act + Assert
                    Contracts.catalogue.validate(response.schemaPointer, example.toString(), response.label)
                }
            }
}
