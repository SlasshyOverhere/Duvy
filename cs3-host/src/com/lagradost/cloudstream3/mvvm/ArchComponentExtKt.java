package com.lagradost.cloudstream3.mvvm;

import dev.duvy.cs3.Bridge;
import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function1;

public final class ArchComponentExtKt {
    private ArchComponentExtKt() {}

    public static void logError(Throwable throwable) {
        if (throwable != null) {
            System.err.println("[error] " + throwable);
        }
    }

    public static Object safeApiCall(Function1<? super Continuation<Object>, Object> call,
                                     Continuation<? super Resource<?>> cont) {
        try {
            Object value = Bridge.callSuspendFn(call);
            return new Resource.Success<>(value);
        } catch (Exception e) {
            return new Resource.Failure<>(e);
        }
    }
}
