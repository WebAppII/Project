
# Stage 1: Build
FROM eclipse-temurin:17-jdk AS builder

# Same layout as the repository: the build generates the Inventory & Orders client from ../../docs/openapi.
# The documents come from the additional build context "openapi" (see infra/compose/compose.yaml, or
# docker build --build-context openapi=../../docs/openapi).
WORKDIR /workspace/services/catalogue

COPY --from=openapi . /workspace/docs/openapi
COPY gradlew .
COPY gradle ./gradle
COPY build.gradle.kts settings.gradle.kts ./
COPY src ./src

RUN sed -i 's/\r$//' gradlew && chmod +x gradlew

RUN ./gradlew bootJar --no-daemon

# Stage 2: Runtime
FROM eclipse-temurin:17-jre

RUN apt-get update \
    && apt-get install -y --no-install-recommends curl \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /workspace/services/catalogue/build/libs/*.jar app.jar

EXPOSE 8081

ENTRYPOINT ["java", "-jar", "app.jar"]
