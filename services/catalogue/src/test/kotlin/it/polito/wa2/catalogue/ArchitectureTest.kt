package it.polito.wa2.catalogue

import java.nio.file.Files
import java.nio.file.Path
import kotlin.test.Test
import kotlin.test.assertTrue

class ArchitectureTest {
    @Test
    fun `domain and application do not import transport or persistence adapters`() {
        val sourceRoot = Path.of("src/main/kotlin/it/polito/wa2/catalogue")
        val forbiddenImport =
            Regex(
                """^\s*import\s+(it\.polito\.wa2\.catalogue\.adapters|org\.springframework\.web|org\.springframework\.http|jakarta\.servlet|jakarta\.persistence|java\.sql)\.""",
            )
        val violations = mutableListOf<String>()

        // Keep dependencies pointing toward the application core (L15).
        for (layer in listOf("domain", "application")) {
            Files.walk(sourceRoot.resolve(layer)).use { files ->
                files
                    .filter { Files.isRegularFile(it) && it.toString().endsWith(".kt") }
                    .forEach { file ->
                        Files.readAllLines(file).forEachIndexed { index, line ->
                            if (forbiddenImport.containsMatchIn(line)) {
                                violations.add("${sourceRoot.relativize(file)}:${index + 1}: ${line.trim()}")
                            }
                        }
                    }
            }
        }

        assertTrue(violations.isEmpty(), violations.joinToString("\n"))
    }
}
