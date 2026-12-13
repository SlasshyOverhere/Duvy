package dev.duvy.cs3;

import kotlin.coroutines.Continuation;
import kotlin.coroutines.CoroutineContext;
import kotlin.coroutines.EmptyCoroutineContext;
import kotlin.coroutines.intrinsics.IntrinsicsKt;
import kotlin.Result;

import java.lang.reflect.*;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** Bridges Java host code with Kotlin suspend functions and lambdas. */
public final class Bridge {
    private Bridge() {}

    public static final class Box implements Continuation<Object> {
        final CountDownLatch latch = new CountDownLatch(1);
        volatile Object value;
        volatile Throwable failure;

        @Override public CoroutineContext getContext() { return EmptyCoroutineContext.INSTANCE; }

        @Override public void resumeWith(Object result) {
            if (result instanceof Result.Failure failure) {
                this.failure = ((Result.Failure) result).exception;
            } else {
                this.value = result;
            }
            latch.countDown();
        }
    }

    public static Object failureInstance(Throwable t) {
        try {
            Constructor<Result.Failure> ctor = Result.Failure.class.getConstructor(Throwable.class);
            ctor.setAccessible(true);
            return ctor.newInstance(t);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    /** Completes a continuation with a value (success is the value itself). */
    public static void complete(Continuation<?> cont, Object value) {
        @SuppressWarnings("unchecked")
        Continuation<Object> c = (Continuation<Object>) cont;
        c.resumeWith(value);
    }

    public static void fail(Continuation<?> cont, Throwable t) {
        complete(cont, failureInstance(t));
    }

    /**
     * Invokes a suspend function reflectively, blocking until it completes.
     * Used by the host to drive provider search/load/loadLinks.
     */
    public static Object callSuspend(Method method, Object target, Object... args) throws Exception {
        Box box = new Box();
        Object[] all = new Object[args.length + 1];
        System.arraycopy(args, 0, all, 0, args.length);
        all[args.length] = box;
        method.setAccessible(true);
        Object returned;
        try {
            returned = method.invoke(target, all);
        } catch (InvocationTargetException e) {
            throw unwrap(e);
        }
        if (returned == IntrinsicsKt.getCOROUTINE_SUSPENDED()) {
            if (!box.latch.await(120, TimeUnit.SECONDS)) {
                throw new IllegalStateException("suspend call timed out: " + method.getName());
            }
            if (box.failure != null) throw asException(box.failure);
            return box.value;
        }
        return returned;
    }

    static Exception unwrap(InvocationTargetException e) {
        Throwable cause = e.getCause();
        return cause instanceof Exception ? (Exception) cause : new IllegalStateException(cause);
    }

    static Exception asException(Throwable t) {
        return t instanceof Exception ? (Exception) t : new IllegalStateException(t);
    }

    /**
     * Runs a Kotlin lambda that may be suspend: suspend lambdas take a trailing
     * Continuation, plain ones do not. Visible args are the non-continuation ones.
     */
    public static Object callSuspendFn(Object fn, Object... visibleArgs) throws Exception {
        Box box = new Box();
        Object[] withBox = new Object[visibleArgs.length + 1];
        System.arraycopy(visibleArgs, 0, withBox, 0, visibleArgs.length);
        withBox[visibleArgs.length] = box;
        try {
            Object returned = invokeFunctionN(fn, withBox);
            return finish(returned, box);
        } catch (IllegalStateException | IllegalArgumentException e) {
            Object returned = invokeFunctionN(fn, visibleArgs);
            return finish(returned, box);
        }
    }

    private static Object invokeFunctionN(Object fn, Object[] args) throws Exception {
        for (Method m : fn.getClass().getMethods()) {
            if (m.getName().equals("invoke") && m.getParameterCount() == args.length) {
                m.setAccessible(true);
                try {
                    return m.invoke(fn, args);
                } catch (InvocationTargetException e) {
                    throw unwrap(e);
                }
            }
        }
        // Fall back to the Function1/Function2 interface method
        for (Class<?> iface : fn.getClass().getInterfaces()) {
            for (Method im : iface.getMethods()) {
                if (im.getName().equals("invoke") && im.getParameterCount() == args.length) {
                    im.setAccessible(true);
                    try {
                        return im.invoke(fn, args);
                    } catch (InvocationTargetException e) {
                        throw unwrap(e);
                    }
                }
            }
        }
        throw new IllegalStateException("no invoke method on " + fn.getClass().getName());
    }

    private static Object finish(Object returned, Box box) throws Exception {
        if (returned == IntrinsicsKt.getCOROUTINE_SUSPENDED()) {
            if (!box.latch.await(120, TimeUnit.SECONDS)) {
                throw new IllegalStateException("lambda timed out");
            }
            if (box.failure != null) throw asException(box.failure);
            return box.value;
        }
        return returned;
    }

    /** Runs a suspend lambda used as a builder init block; rethrows failures. */
    public static void runInit(Object fn, Object receiver) {
        if (fn == null) return;
        try {
            callSuspendFn(fn, receiver);
        } catch (Exception e) {
            throw new IllegalStateException("init block failed: " + e.getMessage(), e);
        }
    }
}
