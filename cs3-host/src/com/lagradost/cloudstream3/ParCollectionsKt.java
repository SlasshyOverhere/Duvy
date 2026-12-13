package com.lagradost.cloudstream3;

import dev.duvy.cs3.Bridge;
import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function2;

import java.util.ArrayList;
import java.util.List;

/** Sequential stand-ins for upstream parallel-map helpers. */
public final class ParCollectionsKt {
    private ParCollectionsKt() {}

    public static Object amap(List<?> list, Function2<?, ? super Continuation<?>, Object> transform,
                              Continuation<? super List<?>> cont) {
        List<Object> out = new ArrayList<>();
        if (list != null) {
            for (Object item : list) {
                try {
                    out.add(Bridge.callSuspendFn(transform, item));
                } catch (Exception e) {
                    throw new IllegalStateException(e);
                }
            }
        }
        return out;
    }

    public static Object apmap(List<?> list, Function2<?, ? super Continuation<?>, Object> transform,
                               Continuation<? super List<?>> cont) {
        return amap(list, transform, cont);
    }
}
