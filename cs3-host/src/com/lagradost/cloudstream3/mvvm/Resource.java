package com.lagradost.cloudstream3.mvvm;

public abstract class Resource<T> {
    protected final T data;
    protected final Throwable exception;

    protected Resource(T data, Throwable exception) {
        this.data = data;
        this.exception = exception;
    }

    public T getData() { return data; }
    public Throwable getException() { return exception; }

    public static final class Success<T> extends Resource<T> {
        public Success(T data) { super(data, null); }
    }

    public static final class Failure<T> extends Resource<T> {
        public Failure(Throwable exception) { super(null, exception); }
        public Failure(Throwable exception, T data) { super(data, exception); }
    }
}
