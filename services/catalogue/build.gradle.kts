plugins {
    kotlin("jvm") version "2.4.21"
    kotlin("plugin.spring") version "2.4.21"
    kotlin("plugin.jpa") version "2.4.21"
    id("org.springframework.boot") version "4.2.0"
    id("io.spring.dependency-management") version "1.1.7"
    id("org.openapi.generator") version "7.14.0"
    jacoco
}

/** The OpenAPI documents of the services, committed at the root of the repository (L14). */
val openApiDir = layout.projectDirectory.dir("../../docs/openapi")
val generatedInventoryClient = layout.buildDirectory.dir("generated/inventory-orders-client")

group = "it.polito.wa2"
version = "0.0.1-SNAPSHOT"
description = "catalogue"

java {
    toolchain {
        languageVersion = JavaLanguageVersion.of(17)
    }
}

repositories {
    mavenCentral()
}

dependencies {
    implementation("org.springframework.boot:spring-boot-starter-actuator")
    implementation("org.springframework.boot:spring-boot-starter-data-jpa")
    implementation("org.springframework.boot:spring-boot-starter-flyway")
    implementation("org.springframework.boot:spring-boot-starter-oauth2-client")
    implementation("org.springframework.boot:spring-boot-starter-oauth2-resource-server")
    implementation("org.springframework.boot:spring-boot-starter-validation")
    implementation("org.springframework.boot:spring-boot-starter-webmvc")
    implementation("org.flywaydb:flyway-database-postgresql")
    implementation("org.jetbrains.kotlin:kotlin-reflect")
    implementation("tools.jackson.module:jackson-module-kotlin")
    runtimeOnly("org.postgresql:postgresql")
    testImplementation("org.springframework.boot:spring-boot-starter-data-jpa-test")
    testImplementation("org.springframework.boot:spring-boot-starter-flyway-test")
    testImplementation("org.springframework.boot:spring-boot-starter-validation-test")
    testImplementation("org.springframework.boot:spring-boot-starter-webmvc-test")
    testImplementation("org.springframework.boot:spring-boot-testcontainers")
    testImplementation("org.jetbrains.kotlin:kotlin-test-junit5")
    testImplementation("org.mockito.kotlin:mockito-kotlin:5.4.0")
    testImplementation("org.testcontainers:testcontainers-junit-jupiter")
    testImplementation("org.testcontainers:testcontainers-postgresql")
    // JSON Schema 2020-12, the dialect of OpenAPI 3.1 schemas: responses are validated against docs/openapi
    testImplementation("com.networknt:json-schema-validator:1.5.6")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher")
}

kotlin {
    compilerOptions {
        freeCompilerArgs.addAll("-Xjsr305=strict", "-Xemit-jvm-type-annotations")
    }
}

/*
 * Client of Inventory & Orders generated from its OpenAPI document at every build (L14, "Cross-service
 * clients"): an @HttpExchange interface and its models, never edited by hand. When the Rust team changes the
 * contract in the document, the catalogue stops compiling instead of failing at run time.
 */
openApiGenerate {
    // The Java generator offers an @HttpExchange interface; Kotlin calls the generated Java sources directly
    generatorName = "spring"
    this.library.set("spring-http-interface")
    // As a file: URI, so that a Windows path is not read as a URI with a drive-letter scheme
    inputSpec = openApiDir.file("inventory-orders-api.yaml").asFile.toURI().toString()
    outputDir = generatedInventoryClient.get().asFile.path
    apiPackage = "it.polito.wa2.catalogue.adapters.outbound.http.inventory.generated.api"
    modelPackage = "it.polito.wa2.catalogue.adapters.outbound.http.inventory.generated.model"
    // Only the service-to-service operations (tag Internal) and the schemas they use; no supporting files
    apiFilesConstrainedTo.set(listOf("Internal"))
    modelFilesConstrainedTo.set(
        listOf("ProvisionInventoryRequest", "InventorySeat", "Money", "InventoryConfiguration", "TicketOrderContext", "Problem", "FieldError")
    )
    supportingFilesConstrainedTo.set(emptyList())
    generateApiTests.set(false)
    generateModelTests.set(false)
    generateApiDocumentation.set(false)
    generateModelDocumentation.set(false)
    configOptions = mapOf(
        "useSpringBoot3" to "true",
        "useJakartaEe" to "true",
        "useTags" to "true",
        "useBeanValidation" to "false",
        "openApiNullable" to "false",
        "documentationProvider" to "none",
        "annotationLibrary" to "none",
        "sourceFolder" to "src/main/java"
    )
}

sourceSets.main {
    java.srcDir(generatedInventoryClient.map { it.dir("src/main/java") })
}

tasks.compileKotlin {
    dependsOn(tasks.openApiGenerate)
}

tasks.compileJava {
    dependsOn(tasks.openApiGenerate)
}

tasks.withType<Test> {
    useJUnitPlatform()
    // Contract tests read the committed OpenAPI documents: a change to them reruns the tests
    inputs.dir(openApiDir).withPropertyName("openApiDocuments")
    systemProperty("openapi.dir", openApiDir.asFile.absolutePath)
}

tasks.test {
    useJUnitPlatform {
        excludeTags("e2e")
    }
    finalizedBy(tasks.jacocoTestReport)
}

tasks.register<Test>("e2eTest") {
    description = "Runs cross-service end-to-end tests against a started local stack."
    group = "verification"
    testClassesDirs = sourceSets["test"].output.classesDirs
    classpath = sourceSets["test"].runtimeClasspath
    dependsOn(tasks.testClasses)
    useJUnitPlatform {
        includeTags("e2e")
    }
    shouldRunAfter(tasks.test)
}

tasks.jacocoTestReport {
    dependsOn(tasks.test)
    classDirectories.setFrom(
        sourceSets.main.get().output.asFileTree.matching {
            exclude("it/polito/wa2/catalogue/CatalogueApplicationKt.class")
            // Generated from the OpenAPI document of Inventory & Orders, not written by us
            exclude("it/polito/wa2/catalogue/adapters/outbound/http/inventory/generated/**")
        }
    )
    reports {
        xml.required = true
        html.required = true
    }
}

tasks.named<JacocoCoverageVerification>("jacocoTestCoverageVerification") {
    dependsOn(tasks.test)
    classDirectories.setFrom(tasks.jacocoTestReport.get().classDirectories)
    sourceDirectories.setFrom(tasks.jacocoTestReport.get().sourceDirectories)
    executionData.setFrom(tasks.jacocoTestReport.get().executionData)
    violationRules {
        rule {
            element = "BUNDLE"
            limit {
                counter = "LINE"
                value = "COVEREDRATIO"
                // Coverage is a diagnostic, not a target (L21): the margin leaves out the accessors Kotlin
                // generates for request DTO properties, which the application never calls
                minimum = "0.99".toBigDecimal()
            }
        }
    }
}