package it.polito.wa2.catalogue

import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.extension
import kotlin.io.path.invariantSeparatorsPathString
import kotlin.test.Test
import kotlin.test.assertTrue

/**
 * The code is packaged by feature (L06): `<feature>/domain`, `<feature>/application` and `<feature>/adapters`,
 * plus `common` and `idempotency` for what the features share. The dependency rule (L15) is checked per feature.
 */
class ArchitectureTest {
    @Test
    fun `domain and application do not import transport or persistence adapters`() {
        // Arrange
        val sourceRoot = Path.of("src/main/kotlin/it/polito/wa2/catalogue")
        val forbiddenImport =
            Regex(
                """^\s*import\s+(it\.polito\.wa2\.catalogue\.\w+\.adapters|org\.springframework\.web|org\.springframework\.http|jakarta\.servlet|jakarta\.persistence|java\.sql)\.""",
            )
        val coreFiles =
            Files.walk(sourceRoot).use { files ->
                files
                    .filter { Files.isRegularFile(it) && it.extension == "kt" }
                    .filter { file ->
                        // <feature>/domain/... or <feature>/application/...
                        sourceRoot.relativize(file).invariantSeparatorsPathString.split("/").getOrNull(1) in CORE_LAYERS
                    }
                    .toList()
            }
        val violations = mutableListOf<String>()

        // Keep dependencies pointing toward the application core (L15).

        // Act
        for (file in coreFiles) {
            Files.readAllLines(file).forEachIndexed { index, line ->
                if (forbiddenImport.containsMatchIn(line)) {
                    violations.add("${sourceRoot.relativize(file)}:${index + 1}: ${line.trim()}")
                }
            }
        }

        // Assert
        assertTrue(coreFiles.isNotEmpty(), "No domain or application sources found under $sourceRoot")
        assertTrue(violations.isEmpty(), violations.joinToString("\n"))
    }

    private companion object {
        val CORE_LAYERS = setOf("domain", "application")
    }
}
