package com.lagradost.nicehttp;

import com.fasterxml.jackson.annotation.JsonAutoDetect;
import com.fasterxml.jackson.annotation.PropertyAccessor;
import com.fasterxml.jackson.databind.DeserializationFeature;
import com.fasterxml.jackson.databind.json.JsonMapper;
import kotlin.reflect.KClass;
import kotlinx.serialization.KSerializer;
import kotlinx.serialization.SerializersKt;
import kotlinx.serialization.json.Json;

public interface ResponseParser {
    Object parseSafe(String text, KClass<?> kClass);

    JsonMapper JACKSON = JsonMapper.builder()
        .configure(DeserializationFeature.FAIL_ON_UNKNOWN_PROPERTIES, false)
        .visibility(PropertyAccessor.FIELD, JsonAutoDetect.Visibility.ANY)
        .addModule(new com.fasterxml.jackson.module.kotlin.KotlinModule.Builder().build())
        .build();

    ResponseParser DEFAULT = (text, kClass) -> {
        try {
            @SuppressWarnings("unchecked")
            KSerializer<Object> serializer = (KSerializer<Object>) SerializersKt.serializer(kClass);
            return Json.Default.decodeFromString(serializer, text);
        } catch (Exception kotlinxFailure) {
            try {
                Class<?> javaClass = kotlin.jvm.JvmClassMappingKt.getJavaClass(kClass);
                return JACKSON.readValue(text, javaClass);
            } catch (Exception jacksonFailure) {
                throw new IllegalStateException(
                    "failed to parse response as " + kClass.getQualifiedName()
                        + ": " + jacksonFailure.getMessage(), jacksonFailure);
            }
        }
    };
}
