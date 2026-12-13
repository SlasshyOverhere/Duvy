package dev.duvy.cs3;

import com.googlecode.d2j.dex.Dex2jar;
import com.lagradost.cloudstream3.*;
import com.lagradost.cloudstream3.plugins.BasePlugin;
import com.lagradost.cloudstream3.utils.ExtractorLink;
import kotlin.Unit;
import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function1;
import org.json.JSONArray;
import org.json.JSONObject;

import java.io.*;
import java.lang.reflect.Method;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Paths;
import java.util.*;

/**
 * Stdio JSON-lines host for CloudStream plugins.
 *
 * One request per line on stdin, one response per line on stdout; log noise
 * goes to stderr. Requests: convert, loadPlugin, providers, search, load,
 * links. Responses carry {"id":..., "ok":true, ...} or an error object.
 */
public final class Host {
    private Host() {}

    private static final class PluginState {
        URLClassLoader loader;
        com.lagradost.cloudstream3.plugins.Plugin plugin;
        final List<MainAPI> providers = new ArrayList<>();
    }

    private static final Map<String, PluginState> PLUGINS = new HashMap<>();

    public static void main(String[] args) throws Exception {
        if (args.length == 3 && "--convert".equals(args[0])) {
            Dex2jar.from(new File(args[1])).skipDebug(true).to(Paths.get(args[2]));
            return;
        }
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        PrintWriter out = new PrintWriter(new BufferedWriter(new OutputStreamWriter(System.out, StandardCharsets.UTF_8)), true);
        String line;
        while ((line = in.readLine()) != null) {
            if (line.isBlank()) continue;
            JSONObject response;
            Object requestId = null;
            try {
                JSONObject request = new JSONObject(line);
                if (request.has("id")) requestId = request.get("id");
                response = handle(request);
            } catch (Throwable t) {
                t.printStackTrace(System.err);
                response = new JSONObject();
                response.put("ok", false);
                response.put("error", t.getClass().getName() + ": " + t.getMessage());
            }
            if (requestId != null && !response.has("id")) response.put("id", requestId);
            out.println(response.toString());
        }
    }

    private static JSONObject handle(JSONObject req) throws Exception {
        String op = req.optString("op", "");
        switch (op) {
            case "convert": {
                String dex = req.getString("dex");
                String jar = req.getString("out");
                // Keep Kotlin's hyphenated internal names (constructor-impl):
                // sanitizing them breaks linkage against the real stdlib.
                Dex2jar.from(new File(dex)).skipDebug(true).dontSanitizeNames(true).to(Paths.get(jar));
                return ok();
            }
            case "probe": {
                // Unpack a .cs3 bundle, convert its dex, report the plugin class.
                String cs3 = req.getString("cs3");
                String jar = req.getString("out");
                String pluginClass = null;
                File dexFile = null;
                try (java.util.zip.ZipFile zip = new java.util.zip.ZipFile(cs3)) {
                    java.util.zip.ZipEntry manifest = zip.getEntry("manifest.json");
                    if (manifest != null) {
                        String text = new String(zip.getInputStream(manifest).readAllBytes(), java.nio.charset.StandardCharsets.UTF_8);
                        pluginClass = new JSONObject(text).optString("pluginClassName", null);
                    }
                    java.util.zip.ZipEntry dex = zip.getEntry("classes.dex");
                    if (dex == null) throw new IllegalStateException("plugin has no classes.dex");
                    dexFile = File.createTempFile("cs3-", ".dex");
                    try (InputStream in = zip.getInputStream(dex)) {
                        java.nio.file.Files.copy(in, dexFile.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING);
                    }
                }
                Dex2jar.from(dexFile).skipDebug(true).dontSanitizeNames(true).to(Paths.get(jar));
                dexFile.delete();
                JSONObject res = ok();
                res.put("pluginClass", pluginClass == null ? "" : pluginClass);
                return res;
            }
            case "loadPlugin": {
                String jar = req.getString("jar");
                String pluginClass = req.getString("pluginClass");
                PluginState state = loadPlugin(jar, pluginClass);
                JSONObject res = ok();
                res.put("providers", providersJson(state));
                return res;
            }
            case "providers": {
                PluginState state = state(req.getString("pluginClass"));
                JSONObject res = ok();
                res.put("providers", providersJson(state));
                return res;
            }
            case "search": {
                PluginState state = state(req.getString("pluginClass"));
                MainAPI api = findProvider(state, req.optString("provider", ""));
                String query = req.getString("query");
                Method method = api.getClass().getMethod("search", String.class, Continuation.class);
                Object result = Bridge.callSuspend(method, api, query);
                JSONArray arr = new JSONArray();
                if (result instanceof List<?> list) {
                    for (Object item : list) {
                        if (item instanceof SearchResponse sr) arr.put(searchJson(sr));
                    }
                }
                JSONObject res = ok();
                res.put("results", arr);
                return res;
            }
            case "load": {
                PluginState state = state(req.getString("pluginClass"));
                MainAPI api = findProvider(state, req.optString("provider", ""));
                String url = req.getString("url");
                Method method = api.getClass().getMethod("load", String.class, Continuation.class);
                Object result = Bridge.callSuspend(method, api, url);
                JSONObject res = ok();
                if (result instanceof LoadResponse lr) res.put("load", loadJson(lr));
                else res.put("load", JSONObject.NULL);
                return res;
            }
            case "links": {
                PluginState state = state(req.getString("pluginClass"));
                MainAPI api = findProvider(state, req.optString("provider", ""));
                String data = req.getString("data");
                List<ExtractorLink> links = Collections.synchronizedList(new ArrayList<>());
                List<SubtitleFile> subtitles = Collections.synchronizedList(new ArrayList<>());
                Function1<ExtractorLink, Unit> linkCallback = link -> { links.add(link); return Unit.INSTANCE; };
                Function1<SubtitleFile, Unit> subtitleCallback = sub -> { subtitles.add(sub); return Unit.INSTANCE; };
                Method method = api.getClass().getMethod("loadLinks", String.class, boolean.class,
                    Function1.class, Function1.class, Continuation.class);
                Bridge.callSuspend(method, api, data, false, subtitleCallback, linkCallback);
                JSONObject res = ok();
                JSONArray arr = new JSONArray();
                for (ExtractorLink link : links) arr.put(linkJson(link));
                res.put("links", arr);
                JSONArray subs = new JSONArray();
                for (SubtitleFile sub : subtitles) {
                    JSONObject o = new JSONObject();
                    o.put("url", sub.getUrl() == null ? "" : sub.getUrl());
                    o.put("lang", sub.getLang() == null ? "" : sub.getLang());
                    subs.put(o);
                }
                res.put("subtitles", subs);
                return res;
            }
            default: {
                JSONObject res = new JSONObject();
                res.put("ok", false);
                res.put("error", "unknown op: " + op);
                return res;
            }
        }
    }

    private static JSONObject ok() {
        JSONObject res = new JSONObject();
        res.put("ok", true);
        return res;
    }

    private static PluginState state(String pluginClass) throws Exception {
        PluginState state = PLUGINS.get(pluginClass);
        if (state == null) throw new IllegalStateException("plugin not loaded: " + pluginClass);
        return state;
    }

    private static PluginState loadPlugin(String jar, String pluginClass) throws Exception {
        PluginState previous = PLUGINS.get(pluginClass);
        if (previous != null) {
            BasePlugin.registeredApis.removeAll(previous.providers);
            try { previous.loader.close(); } catch (IOException ignored) {}
        }
        int before = BasePlugin.registeredApis.size();
        URLClassLoader loader = new URLClassLoader(
            new URL[]{new File(jar).toURI().toURL()},
            Host.class.getClassLoader());
        Class<?> clazz = Class.forName(pluginClass, true, loader);
        Object instance = clazz.getDeclaredConstructor().newInstance();
        if (!(instance instanceof com.lagradost.cloudstream3.plugins.Plugin plugin)) {
            throw new IllegalStateException(pluginClass + " does not extend Plugin");
        }
        // v1 plugins register providers from load(); v2 overrides load(context).
        try {
            java.lang.reflect.Method contextLoad = clazz.getMethod("load", android.content.Context.class);
            if (contextLoad.getDeclaringClass() != com.lagradost.cloudstream3.plugins.Plugin.class) {
                contextLoad.invoke(plugin, android.content.Context.getInstance());
            } else {
                plugin.load();
            }
        } catch (NoSuchMethodException e) {
            plugin.load();
        }
        PluginState state = new PluginState();
        state.loader = loader;
        state.plugin = plugin;
        List<MainAPI> all = BasePlugin.registeredApis;
        for (int i = before; i < all.size(); i++) state.providers.add(all.get(i));
        PLUGINS.put(pluginClass, state);
        return state;
    }

    private static MainAPI findProvider(PluginState state, String name) {
        if (name == null || name.isEmpty()) {
            if (state.providers.isEmpty()) throw new IllegalStateException("plugin registered no providers");
            return state.providers.get(0);
        }
        for (MainAPI api : state.providers) {
            if (name.equals(api.getName())) return api;
        }
        throw new IllegalStateException("provider not found: " + name);
    }

    private static JSONArray providersJson(PluginState state) {
        JSONArray arr = new JSONArray();
        for (MainAPI api : state.providers) {
            JSONObject o = new JSONObject();
            o.put("name", api.getName() == null ? "" : api.getName());
            o.put("mainUrl", api.getMainUrl() == null ? "" : api.getMainUrl());
            o.put("lang", api.getLang() == null ? "" : api.getLang());
            JSONArray types = new JSONArray();
            if (api.getSupportedTypes() != null) {
                for (TvType t : api.getSupportedTypes()) types.put(t.name());
            }
            o.put("types", types);
            o.put("hasMainPage", api.getHasMainPage());
            arr.put(o);
        }
        return arr;
    }

    private static JSONObject searchJson(SearchResponse sr) {
        JSONObject o = new JSONObject();
        o.put("name", sr.getName() == null ? "" : sr.getName());
        o.put("url", sr.getUrl() == null ? "" : sr.getUrl());
        o.put("apiName", sr.getApiName() == null ? "" : sr.getApiName());
        o.put("type", sr.getType() == null ? "" : sr.getType().name());
        o.put("posterUrl", sr.getPosterUrl() == null ? JSONObject.NULL : sr.getPosterUrl());
        if (sr.getYear() != null) o.put("year", sr.getYear());
        if (sr.getScore() != null) o.put("score", sr.getScore().getValue());
        o.put("quality", sr.getQuality() == null ? "" : sr.getQuality().name());
        return o;
    }

    private static JSONObject loadJson(LoadResponse lr) {
        JSONObject o = new JSONObject();
        o.put("name", lr.getName() == null ? "" : lr.getName());
        o.put("url", lr.getUrl() == null ? "" : lr.getUrl());
        o.put("data", lr.getData() == null ? "" : lr.getData());
        o.put("apiName", lr.getApiName() == null ? "" : lr.getApiName());
        o.put("type", lr.getType() == null ? "" : lr.getType().name());
        if (lr.getYear() != null) o.put("year", lr.getYear());
        o.put("posterUrl", lr.getPosterUrl() == null ? JSONObject.NULL : lr.getPosterUrl());
        o.put("plot", lr.getPlot() == null ? JSONObject.NULL : lr.getPlot());
        JSONArray eps = new JSONArray();
        if (lr instanceof TvSeriesLoadResponse tv) {
            if (tv.getEpisodes() != null) {
                for (Episode ep : tv.getEpisodes()) {
                    JSONObject eo = new JSONObject();
                    eo.put("name", ep.getName() == null ? "" : ep.getName());
                    eo.put("data", ep.getData() == null ? "" : ep.getData());
                    if (ep.getSeason() != null) eo.put("season", ep.getSeason());
                    if (ep.getEpisode() != null) eo.put("episode", ep.getEpisode());
                    eo.put("posterUrl", ep.getPosterUrl() == null ? JSONObject.NULL : ep.getPosterUrl());
                    eps.put(eo);
                }
            }
        }
        o.put("episodes", eps);
        return o;
    }

    private static JSONObject linkJson(ExtractorLink link) {
        JSONObject o = new JSONObject();
        o.put("name", link.getName() == null ? "" : link.getName());
        o.put("source", link.getSource() == null ? "" : link.getSource());
        o.put("url", link.getUrl() == null ? "" : link.getUrl());
        o.put("quality", link.getQuality());
        o.put("referer", link.getReferer() == null ? JSONObject.NULL : link.getReferer());
        o.put("type", link.getType() == null ? "" : link.getType().name());
        JSONObject headers = new JSONObject();
        if (link.getHeaders() != null) {
            for (Map.Entry<String, String> e : link.getHeaders().entrySet()) {
                headers.put(e.getKey(), e.getValue());
            }
        }
        o.put("headers", headers);
        return o;
    }
}
