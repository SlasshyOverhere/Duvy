package android.net;

import java.net.URI;
import java.util.LinkedHashMap;
import java.util.Map;

/** Minimal Uri over java.net.URI with the accessors providers use. */
public class Uri {
    private final String raw;
    private final URI uri;

    private Uri(String raw) {
        this.raw = raw == null ? "" : raw;
        URI parsed = null;
        try { parsed = URI.create(this.raw); } catch (Exception ignored) {}
        this.uri = parsed;
    }

    public static Uri parse(String uriString) {
        return new Uri(uriString);
    }

    public String getScheme() { return uri == null ? null : uri.getScheme(); }
    public String getHost() { return uri == null ? null : uri.getHost(); }
    public int getPort() { return uri == null ? -1 : uri.getPort(); }
    public String getPath() { return uri == null ? null : uri.getPath(); }
    public String getQuery() { return uri == null ? null : uri.getQuery(); }
    public String getFragment() { return uri == null ? null : uri.getFragment(); }
    public String getLastPathSegment() {
        String path = getPath();
        if (path == null || path.isEmpty()) return null;
        int slash = path.lastIndexOf('/');
        return slash >= 0 ? path.substring(slash + 1) : path;
    }

    public String getQueryParameter(String key) {
        Map<String, String> query = queryParameters();
        return query.get(key);
    }

    public Map<String, String> queryParameters() {
        Map<String, String> out = new LinkedHashMap<>();
        String q = getQuery();
        if (q == null) return out;
        for (String pair : q.split("&")) {
            int eq = pair.indexOf('=');
            if (eq > 0) out.put(pair.substring(0, eq), pair.substring(eq + 1));
        }
        return out;
    }

    public Builder buildUpon() {
        return new Builder(raw);
    }

    @Override public String toString() { return raw; }

    public static final class Builder {
        private final String base;
        private final Map<String, String> params = new LinkedHashMap<>();
        private String fragment;

        private Builder(String base) { this.base = base; }

        public Builder appendQueryParameter(String key, String value) {
            params.put(key, value);
            return this;
        }

        public Builder fragment(String fragment) {
            this.fragment = fragment;
            return this;
        }

        public Uri build() {
            StringBuilder out = new StringBuilder(base);
            if (!params.isEmpty()) {
                out.append(base.contains("?") ? "&" : "?");
                boolean first = true;
                for (Map.Entry<String, String> e : params.entrySet()) {
                    if (!first) out.append('&');
                    out.append(e.getKey()).append('=').append(e.getValue());
                    first = false;
                }
            }
            if (fragment != null) out.append('#').append(fragment);
            return new Uri(out.toString());
        }
    }
}
