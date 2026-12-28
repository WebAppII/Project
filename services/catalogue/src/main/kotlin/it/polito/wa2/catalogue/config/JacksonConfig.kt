package it.polito.wa2.catalogue.config

import org.springframework.boot.jackson.autoconfigure.JsonMapperBuilderCustomizer
import org.springframework.context.annotation.Bean
import org.springframework.context.annotation.Configuration
import tools.jackson.databind.DeserializationFeature
import tools.jackson.databind.MapperFeature
import tools.jackson.databind.cfg.CoercionAction
import tools.jackson.databind.cfg.CoercionInputShape
import tools.jackson.databind.type.LogicalType

@Configuration(proxyBeanMethods = false)
class JacksonConfig {
    @Bean
    fun strictJsonTypes(): JsonMapperBuilderCustomizer =
        JsonMapperBuilderCustomizer { builder ->
            // Reject implicit conversion between JSON types (L12).
            builder.disable(MapperFeature.ALLOW_COERCION_OF_SCALARS)
            builder.disable(DeserializationFeature.ACCEPT_FLOAT_AS_INT)
            builder.withCoercionConfig(LogicalType.Textual) { config ->
                config.setCoercion(CoercionInputShape.Integer, CoercionAction.Fail)
                config.setCoercion(CoercionInputShape.Float, CoercionAction.Fail)
                config.setCoercion(CoercionInputShape.Boolean, CoercionAction.Fail)
            }
        }
}
