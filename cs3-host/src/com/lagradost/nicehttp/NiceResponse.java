package com.lagradost.nicehttp;

import okhttp3.Headers;
import okhttp3.Response;
import org.jsoup.Jsoup;
import org.jsoup.nodes.Document;

import java.util.Collections;
import java.util.Map;

public class NiceResponse {
    private final String text;
    private final int code;
    private final String url;
    private final Headers headers;
    private final Map<String, String> cookies;
    private final Response response;
    private final ResponseParser parser;
    private Document document;

    public NiceResponse(String text, int code, String url, Headers headers,
                        Map<String, String> cookies, Response response) {
        this.text = text == null ? "" : text;
        this.code = code;
        this.url = url == null ? "" : url;
        this.headers = headers == null ? Headers.of() : headers;
        this.cookies = cookies == null ? Collections.emptyMap() : cookies;
        this.response = response;
        this.parser = ResponseParser.DEFAULT;
    }

    public String getText() { return text; }
    public int getCode() { return code; }
    public String getUrl() { return url; }
    public Headers getHeaders() { return headers; }
    public Map<String, String> getCookies() { return cookies; }
    public Response getResponse() { return response; }
    public ResponseParser getParser() { return parser; }

    public synchronized Document getDocument() {
        if (document == null) {
            document = Jsoup.parse(text, url);
        }
        return document;
    }

    public Object parsed(kotlin.reflect.KClass<?> kClass) {
        return parser.parseSafe(text, kClass);
    }
}
