package com.lagradost.cloudstream3;

import dev.duvy.cs3.Bridge;
import kotlin.Pair;
import kotlin.Unit;
import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function1;
import kotlin.jvm.functions.Function2;
import kotlinx.serialization.json.Json;
import com.fasterxml.jackson.databind.json.JsonMapper;
import com.fasterxml.jackson.databind.DeserializationFeature;

import java.net.URI;
import java.util.*;

/**
 * Top-level helpers providers call as extensions on MainAPI. Signatures mirror
 * the descriptors in compiled providers, including the `$default` synthetics
 * Kotlin generates for default arguments.
 */
public final class MainAPIKt {
    private MainAPIKt() {}

    private static final Json JSON = Json.Default;
    private static volatile JsonMapper mapper;

    public static Json getJson() {
        return JSON;
    }

    public static JsonMapper getMapper() {
        JsonMapper local = mapper;
        if (local == null) {
            local = JsonMapper.builder()
                .configure(DeserializationFeature.FAIL_ON_UNKNOWN_PROPERTIES, false)
                .visibility(com.fasterxml.jackson.annotation.PropertyAccessor.FIELD,
                    com.fasterxml.jackson.annotation.JsonAutoDetect.Visibility.ANY)
                .addModule(new com.fasterxml.jackson.module.kotlin.KotlinModule.Builder().build())
                .build();
            mapper = local;
        }
        return local;
    }

    public static String fixUrl(MainAPI api, String url) {
        if (url == null) return null;
        String trimmed = url.trim();
        if (trimmed.startsWith("http://") || trimmed.startsWith("https://")
            || trimmed.startsWith("magnet:")) return trimmed;
        String base = api != null ? api.getMainUrl() : null;
        if (base == null || base.isEmpty()) return trimmed;
        if (trimmed.startsWith("//")) {
            String scheme = base.startsWith("https") ? "https:" : "http:";
            return scheme + trimmed;
        }
        try {
            return URI.create(base).resolve(trimmed).toString();
        } catch (Exception e) {
            return trimmed;
        }
    }

    public static String fixUrlNull(MainAPI api, String url) {
        if (url == null || url.isBlank()) return null;
        return fixUrl(api, url);
    }

    public static List<MainPageData> mainPageOf(Pair<String, String>[] pairs) {
        List<MainPageData> out = new ArrayList<>();
        if (pairs != null) {
            for (Pair<String, String> p : pairs) {
                out.add(new MainPageData(p.getFirst(), p.getSecond()));
            }
        }
        return out;
    }

    public static String base64Decode(String text) {
        if (text == null) return null;
        try {
            return new String(Base64.getMimeDecoder().decode(text.trim()));
        } catch (Exception e) {
            return text;
        }
    }

    public static String base64Encode(String text) {
        if (text == null) return null;
        return Base64.getEncoder().encodeToString(text.getBytes());
    }

    public static SearchQuality getQualityFromString(String text) {
        if (text == null) return SearchQuality.Hd;
        String lower = text.toLowerCase(Locale.ROOT);
        if (lower.contains("cam")) return SearchQuality.Cam;
        if (lower.contains("blu")) return SearchQuality.BluRay;
        if (lower.contains("hq")) return SearchQuality.HQ;
        if (lower.contains("sd") || lower.contains("480")) return SearchQuality.SD;
        return SearchQuality.Hd;
    }

    public static HomePageResponse newHomePageResponse(List<HomePageList> lists, Boolean hasNext) {
        return new HomePageResponse(lists, hasNext);
    }

    public static HomePageResponse newHomePageResponse(HomePageList list, Boolean hasNext) {
        List<HomePageList> lists = new ArrayList<>();
        lists.add(list);
        return new HomePageResponse(lists, hasNext);
    }

    public static Episode newEpisode(MainAPI api, Object data, Function1<? super Episode, Unit> init) {
        String dataText = data == null ? "" : data.toString();
        Episode episode = new Episode(dataText);
        if (init != null) {
            try {
                Bridge.callSuspendFn(init, episode);
            } catch (Exception e) {
                throw new IllegalStateException(e);
            }
        }
        return episode;
    }

    public static void addDate(Episode episode, String date, String airTime) {
        if (episode == null) return;
        String value = date;
        if (airTime != null && !airTime.isBlank()) {
            value = (value == null ? "" : value) + " " + airTime;
        }
        episode.setDate(value);
    }

    public static void addDate$default(Episode episode, String date, String airTime, int mask, Object marker) {
        addDate(episode, (mask & 1) != 0 ? null : date, (mask & 2) != 0 ? null : airTime);
    }

    // --- Search response builders -------------------------------------------

    public static MovieSearchResponse newMovieSearchResponse(
            MainAPI api, String name, String url, TvType type, boolean fixUrl,
            Function1<? super MovieSearchResponse, Unit> init) {
        String fixed = fixUrl ? fixUrl(api, url) : url;
        MovieSearchResponse response = new MovieSearchResponse(
            name, fixed, api.getName(), type, null, null, null, null, null, null);
        if (init != null) {
            try { Bridge.callSuspendFn(init, response); } catch (Exception e) { throw new IllegalStateException(e); }
        }
        return response;
    }

    public static MovieSearchResponse newMovieSearchResponse$default(
            MainAPI api, String name, String url, TvType type, boolean fixUrl,
            Function1<? super MovieSearchResponse, Unit> init, int mask, Object marker) {
        TvType actualType = (mask & 4) != 0 ? TvType.Movie : type;
        boolean actualFix = (mask & 8) != 0 || fixUrl;
        return newMovieSearchResponse(api, name, url, actualType, actualFix, init);
    }

    public static TvSeriesSearchResponse newTvSeriesSearchResponse(
            MainAPI api, String name, String url, TvType type, boolean fixUrl,
            Function1<? super TvSeriesSearchResponse, Unit> init) {
        String fixed = fixUrl ? fixUrl(api, url) : url;
        TvSeriesSearchResponse response = new TvSeriesSearchResponse(
            name, fixed, api.getName(), type, null, null, null, null, null, null);
        if (init != null) {
            try { Bridge.callSuspendFn(init, response); } catch (Exception e) { throw new IllegalStateException(e); }
        }
        return response;
    }

    public static TvSeriesSearchResponse newTvSeriesSearchResponse$default(
            MainAPI api, String name, String url, TvType type, boolean fixUrl,
            Function1<? super TvSeriesSearchResponse, Unit> init, int mask, Object marker) {
        TvType actualType = (mask & 4) != 0 ? TvType.TvSeries : type;
        boolean actualFix = (mask & 8) != 0 || fixUrl;
        return newTvSeriesSearchResponse(api, name, url, actualType, actualFix, init);
    }

    public static AnimeSearchResponse newAnimeSearchResponse(
            MainAPI api, String name, String url, TvType type, boolean fixUrl,
            Function1<? super AnimeSearchResponse, Unit> init) {
        String fixed = fixUrl ? fixUrl(api, url) : url;
        AnimeSearchResponse response = new AnimeSearchResponse(
            name, fixed, api.getName(), type, null, null, null, null, null, null);
        if (init != null) {
            try { Bridge.callSuspendFn(init, response); } catch (Exception e) { throw new IllegalStateException(e); }
        }
        return response;
    }

    public static AnimeSearchResponse newAnimeSearchResponse$default(
            MainAPI api, String name, String url, TvType type, boolean fixUrl,
            Function1<? super AnimeSearchResponse, Unit> init, int mask, Object marker) {
        TvType actualType = (mask & 4) != 0 ? TvType.Anime : type;
        boolean actualFix = (mask & 8) != 0 || fixUrl;
        return newAnimeSearchResponse(api, name, url, actualType, actualFix, init);
    }

    // --- Load response builders (suspend in upstream; init may suspend) -----

    public static Object newMovieLoadResponse(
            MainAPI api, String name, String url, TvType type, String data,
            Function2<? super MovieLoadResponse, ? super Continuation<? super Unit>, Object> init,
            Continuation<? super MovieLoadResponse> cont) {
        MovieLoadResponse response = new MovieLoadResponse(name, url, api.getName(), type, data);
        if (init != null) Bridge.runInit(init, response);
        return response;
    }

    public static Object newTvSeriesLoadResponse(
            MainAPI api, String name, String url, TvType type, List<Episode> episodes,
            Function2<? super TvSeriesLoadResponse, ? super Continuation<? super Unit>, Object> init,
            Continuation<? super TvSeriesLoadResponse> cont) {
        TvSeriesLoadResponse response = new TvSeriesLoadResponse(name, url, api.getName(), type, url, episodes);
        if (init != null) Bridge.runInit(init, response);
        return response;
    }

    public static Object newAnimeLoadResponse(
            MainAPI api, String name, String url, TvType type, List<Episode> episodes,
            Function2<? super AnimeLoadResponse, ? super Continuation<? super Unit>, Object> init,
            Continuation<? super AnimeLoadResponse> cont) {
        AnimeLoadResponse response = new AnimeLoadResponse(name, url, api.getName(), type, url, episodes);
        if (init != null) Bridge.runInit(init, response);
        return response;
    }

    public static Object newSubtitleFile(
            String url, String lang,
            Function2<? super SubtitleFile, ? super Continuation<? super Unit>, Object> init,
            Continuation<? super SubtitleFile> cont) {
        SubtitleFile file = new SubtitleFile(url, lang);
        if (init != null) Bridge.runInit(init, file);
        return file;
    }

    public static Object newSubtitleFile$default(
            String url, String lang,
            Function2<? super SubtitleFile, ? super Continuation<? super Unit>, Object> init,
            Continuation<? super SubtitleFile> cont, int mask, Object marker) {
        return newSubtitleFile(url, lang, init, cont);
    }
}
