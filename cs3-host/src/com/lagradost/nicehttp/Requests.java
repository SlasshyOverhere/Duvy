package com.lagradost.nicehttp;

import com.fasterxml.jackson.databind.json.JsonMapper;
import okhttp3.*;
import kotlin.coroutines.Continuation;

import java.io.IOException;
import java.net.URI;
import java.util.*;
import java.util.concurrent.TimeUnit;

/**
 * Blocking stand-in for upstream's NiceHttp client. The suspend signatures are
 * preserved so compiled providers link; the work itself runs synchronously and
 * the value comes back directly instead of through the continuation.
 */
public class Requests {
    private final OkHttpClient baseClient;

    public Requests() {
        this.baseClient = Requests.defaultClient();
    }

    public Requests(OkHttpClient baseClient) {
        this.baseClient = baseClient == null ? defaultClient() : baseClient;
    }

    public OkHttpClient getBaseClient() {
        return baseClient;
    }

    static OkHttpClient defaultClient() {
        return new OkHttpClient.Builder()
            .connectTimeout(15, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .writeTimeout(30, TimeUnit.SECONDS)
            .followRedirects(true)
            .followSslRedirects(true)
            .build();
    }

    public Object get(String url, Map<String, String> headers, String referer,
                      Map<String, String> params, Map<String, String> cookies,
                      boolean allowRedirects, int timeout, TimeUnit timeUnit, long timeoutMs,
                      Interceptor interceptor, boolean useOkHttpSafe, ResponseParser parser,
                      Continuation<? super NiceResponse> cont) {
        NiceResponse response = execute("GET", url, headers, referer, params, cookies,
            null, null, null, null, allowRedirects, timeout, timeUnit, timeoutMs, interceptor);
        return response;
    }

    public static Object get$default(Requests self, String url, Map<String, String> headers, String referer,
                                     Map<String, String> params, Map<String, String> cookies,
                                     boolean allowRedirects, int timeout, TimeUnit timeUnit, long timeoutMs,
                                     Interceptor interceptor, boolean useOkHttpSafe, ResponseParser parser,
                                     Continuation<? super NiceResponse> cont, int mask, Object marker) {
        return self.get(url,
            (mask & 2) != 0 ? null : headers,
            (mask & 4) != 0 ? null : referer,
            (mask & 8) != 0 ? null : params,
            (mask & 16) != 0 ? null : cookies,
            (mask & 32) != 0 || allowRedirects,
            (mask & 64) != 0 ? 0 : timeout,
            (mask & 128) != 0 ? TimeUnit.SECONDS : timeUnit,
            (mask & 256) != 0 ? 0L : timeoutMs,
            (mask & 512) != 0 ? null : interceptor,
            (mask & 1024) != 0 ? false : useOkHttpSafe,
            (mask & 2048) != 0 ? null : parser,
            cont);
    }

    public Object head(String url, Map<String, String> headers, String referer,
                       Map<String, String> params, Map<String, String> cookies,
                       boolean allowRedirects, int timeout, TimeUnit timeUnit, long timeoutMs,
                       Interceptor interceptor, boolean useOkHttpSafe, ResponseParser parser,
                       Continuation<? super NiceResponse> cont) {
        return execute("HEAD", url, headers, referer, params, cookies,
            null, null, null, null, allowRedirects, timeout, timeUnit, timeoutMs, interceptor);
    }

    public static Object head$default(Requests self, String url, Map<String, String> headers, String referer,
                                      Map<String, String> params, Map<String, String> cookies,
                                      boolean allowRedirects, int timeout, TimeUnit timeUnit, long timeoutMs,
                                      Interceptor interceptor, boolean useOkHttpSafe, ResponseParser parser,
                                      Continuation<? super NiceResponse> cont, int mask, Object marker) {
        return self.head(url,
            (mask & 2) != 0 ? null : headers,
            (mask & 4) != 0 ? null : referer,
            (mask & 8) != 0 ? null : params,
            (mask & 16) != 0 ? null : cookies,
            (mask & 32) != 0 || allowRedirects,
            (mask & 64) != 0 ? 0 : timeout,
            (mask & 128) != 0 ? TimeUnit.SECONDS : timeUnit,
            (mask & 256) != 0 ? 0L : timeoutMs,
            (mask & 512) != 0 ? null : interceptor,
            (mask & 1024) != 0 ? false : useOkHttpSafe,
            (mask & 2048) != 0 ? null : parser,
            cont);
    }

    public Object post(String url, Map<String, String> headers, String referer,
                       Map<String, String> params, Map<String, String> cookies,
                       Map<String, String> data, List<?> files, Object jsonBody, RequestBody body,
                       boolean allowRedirects, int timeout, TimeUnit timeUnit, long timeoutMs,
                       Interceptor interceptor, boolean useOkHttpSafe, ResponseParser parser,
                       Continuation<? super NiceResponse> cont) {
        return execute("POST", url, headers, referer, params, cookies,
            data, files, jsonBody, body, allowRedirects, timeout, timeUnit, timeoutMs, interceptor);
    }

    public static Object post$default(Requests self, String url, Map<String, String> headers, String referer,
                                      Map<String, String> params, Map<String, String> cookies,
                                      Map<String, String> data, List<?> files, Object jsonBody, RequestBody body,
                                      boolean allowRedirects, int timeout, TimeUnit timeUnit, long timeoutMs,
                                      Interceptor interceptor, boolean useOkHttpSafe, ResponseParser parser,
                                      Continuation<? super NiceResponse> cont, int mask, Object marker) {
        return self.post(url,
            (mask & 2) != 0 ? null : headers,
            (mask & 4) != 0 ? null : referer,
            (mask & 8) != 0 ? null : params,
            (mask & 16) != 0 ? null : cookies,
            (mask & 32) != 0 ? null : data,
            (mask & 64) != 0 ? null : files,
            (mask & 128) != 0 ? null : jsonBody,
            (mask & 256) != 0 ? null : body,
            (mask & 512) != 0 || allowRedirects,
            (mask & 1024) != 0 ? 0 : timeout,
            (mask & 2048) != 0 ? TimeUnit.SECONDS : timeUnit,
            (mask & 4096) != 0 ? 0L : timeoutMs,
            (mask & 8192) != 0 ? null : interceptor,
            (mask & 16384) != 0 ? false : useOkHttpSafe,
            (mask & 32768) != 0 ? null : parser,
            cont);
    }

    private NiceResponse execute(String method, String url, Map<String, String> headers, String referer,
                                 Map<String, String> params, Map<String, String> cookies,
                                 Map<String, String> data, List<?> files, Object jsonBody, RequestBody body,
                                 boolean allowRedirects, int timeout, TimeUnit timeUnit, long timeoutMs,
                                 Interceptor interceptor) {
        OkHttpClient.Builder builder = baseClient.newBuilder()
            .followRedirects(allowRedirects)
            .followSslRedirects(allowRedirects);
        // The long parameter is not a millisecond call timeout (callers pass a
        // small dummy there); only trust it when it looks like a real duration.
        long ms = timeout > 0 ? timeUnit.toMillis(timeout) : (timeoutMs > 1000 ? timeoutMs : 0L);
        if (ms > 0) {
            builder.callTimeout(ms, TimeUnit.MILLISECONDS);
            builder.readTimeout(ms, TimeUnit.MILLISECONDS);
        }
        if (interceptor != null) builder.addInterceptor(interceptor);
        OkHttpClient client = builder.build();

        HttpUrl httpUrl = HttpUrl.get(url);
        if (params != null && !params.isEmpty()) {
            HttpUrl.Builder urlBuilder = httpUrl.newBuilder();
            for (Map.Entry<String, String> e : params.entrySet()) {
                if (e.getKey() != null && e.getValue() != null) urlBuilder.addQueryParameter(e.getKey(), e.getValue());
            }
            httpUrl = urlBuilder.build();
        }

        Request.Builder request = new Request.Builder().url(httpUrl);
        if (headers != null) {
            for (Map.Entry<String, String> e : headers.entrySet()) {
                if (e.getKey() != null && e.getValue() != null) request.header(e.getKey(), e.getValue());
            }
        }
        if (referer != null && !referer.isEmpty()
            && request.build().headers().get("Referer") == null) {
            request.header("Referer", referer);
        }
        if (cookies != null && !cookies.isEmpty()) {
            StringBuilder cookie = new StringBuilder();
            for (Map.Entry<String, String> e : cookies.entrySet()) {
                if (cookie.length() > 0) cookie.append("; ");
                cookie.append(e.getKey()).append('=').append(e.getValue());
            }
            request.header("Cookie", cookie.toString());
        }

        switch (method) {
            case "GET" -> request.get();
            case "HEAD" -> request.head();
            case "DELETE" -> request.delete();
            case "POST" -> request.post(requestBody(data, files, jsonBody, body));
            case "PUT" -> request.put(requestBody(data, files, jsonBody, body));
            default -> throw new IllegalArgumentException("unsupported method " + method);
        }

        try (Response response = client.newCall(request.build()).execute()) {
            String text = response.body() == null ? "" : response.body().string();
            Map<String, String> cookieMap = new HashMap<>();
            for (String setCookie : response.headers().values("Set-Cookie")) {
                String pair = setCookie.split(";", 2)[0];
                int eq = pair.indexOf('=');
                if (eq > 0) cookieMap.put(pair.substring(0, eq).trim(), pair.substring(eq + 1).trim());
            }
            return new NiceResponse(text, response.code(), response.request().url().toString(),
                response.headers(), cookieMap, response);
        } catch (IOException e) {
            throw new IllegalStateException("request failed: " + e.getMessage(), e);
        }
    }

    private static RequestBody requestBody(Map<String, String> data, List<?> files, Object jsonBody, RequestBody body) {
        if (body != null) return body;
        if (jsonBody != null) {
            String text;
            if (jsonBody instanceof String s) {
                text = s;
            } else {
                try {
                    text = JsonMapper.builder().build().writeValueAsString(jsonBody);
                } catch (Exception e) {
                    text = String.valueOf(jsonBody);
                }
            }
            return RequestBody.create(text, MediaType.get("application/json"));
        }
        FormBody.Builder form = new FormBody.Builder();
        if (data != null) {
            for (Map.Entry<String, String> e : data.entrySet()) {
                if (e.getKey() != null) form.add(e.getKey(), e.getValue() == null ? "" : e.getValue());
            }
        }
        return form.build();
    }
}
