package com.lagradost.cloudstream3.utils;

import com.lagradost.cloudstream3.SubtitleFile;
import com.lagradost.cloudstream3.extractors.*;
import com.lagradost.cloudstream3.plugins.BasePlugin;
import dev.duvy.cs3.Bridge;
import kotlin.Unit;
import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function1;
import kotlin.jvm.functions.Function2;

import java.util.*;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

public final class ExtractorApiKt {
    private static final ExtractorLinkType INFER_TYPE_VALUE = ExtractorLinkType.INFER_TYPE;

    private static final List<ExtractorApi> BUILTINS = buildBuiltins();

    private ExtractorApiKt() {}

    private static List<ExtractorApi> buildBuiltins() {
        List<ExtractorApi> list = new ArrayList<>();
        list.add(new StreamWishExtractor());
        list.add(new VidHidePro());
        list.add(new StreamSB());
        list.add(new Vidmoly());
        list.add(new Filesim());
        list.add(new ByseSX());
        list.add(new VidStack());
        list.add(new PixelDrain());
        return list;
    }

    public static ExtractorLinkType getINFER_TYPE() {
        return INFER_TYPE_VALUE;
    }

    private static final Pattern QUALITY = Pattern.compile("(\\d{3,4})");

    public static int getQualityFromName(String name) {
        if (name == null) return Qualities.Unknown.getValue();
        Matcher m = QUALITY.matcher(name);
        if (m.find()) {
            try {
                int q = Integer.parseInt(m.group(1));
                if (q <= 4320) return q;
            } catch (NumberFormatException ignored) {}
        }
        String lower = name.toLowerCase(Locale.ROOT);
        if (lower.contains("4k") || lower.contains("2160")) return 2160;
        if (lower.contains("1440")) return 1440;
        if (lower.contains("1080")) return 1080;
        if (lower.contains("720")) return 720;
        if (lower.contains("480")) return 480;
        if (lower.contains("360")) return 360;
        return Qualities.Unknown.getValue();
    }

    public static Object newExtractorLink(
            String source, String name, String url, ExtractorLinkType type,
            Function2<? super ExtractorLink, ? super Continuation<? super Unit>, Object> init,
            Continuation<? super ExtractorLink> cont) {
        ExtractorLink link = new ExtractorLink(source, name, url, type);
        if (init != null) Bridge.runInit(init, link);
        return link;
    }

    public static Object newExtractorLink$default(
            String source, String name, String url, ExtractorLinkType type,
            Function2<? super ExtractorLink, ? super Continuation<? super Unit>, Object> init,
            Continuation<? super ExtractorLink> cont, int mask, Object marker) {
        ExtractorLinkType actual = (mask & 8) != 0 ? INFER_TYPE_VALUE : type;
        return newExtractorLink(source, name, url, actual, init, cont);
    }

    public static Object loadExtractor(
            String url, String referer,
            Function1<? super SubtitleFile, Unit> subtitleCallback,
            Function1<? super ExtractorLink, Unit> callback,
            Continuation<? super Boolean> cont) {
        AtomicBoolean fired = new AtomicBoolean(false);
        Function1<ExtractorLink, Unit> tracking = link -> {
            fired.set(true);
            return callback.invoke(link);
        };
        try {
            // Direct media and playlists first.
            String lower = url.toLowerCase(Locale.ROOT);
            if (lower.contains(".m3u8")) {
                List<ExtractorLink> links = (List<ExtractorLink>) M3u8Helper.Companion.generateM3u8(
                    "M3U8", "M3U8", url, null, null, referer, null);
                for (ExtractorLink link : links) tracking.invoke(link);
                if (fired.get()) return Boolean.TRUE;
            }
            // Provider-registered extractors that claim the URL.
            for (ExtractorApi extractor : BasePlugin.registeredExtractors) {
                boolean handles;
                try { handles = extractor.canHandle(url); } catch (Exception e) { handles = false; }
                if (handles) {
                    Object result = extractor.loadLinks(url, referer, subtitleCallback, tracking, null);
                    if (Boolean.TRUE.equals(result) || fired.get()) return Boolean.TRUE;
                }
            }
            // Built-in upstream extractors by host keyword.
            for (ExtractorApi extractor : BUILTINS) {
                boolean wants = extractor.getName() != null
                    && lower.contains(extractorKeyword(extractor));
                if (!wants && !extractor.getClass().getSimpleName().toLowerCase(Locale.ROOT).contains("pixel")) continue;
                if (extractor instanceof PixelDrain && !lower.contains("pixeldrain")) continue;
                Object result = extractor.loadLinks(url, referer, subtitleCallback, tracking, null);
                if (Boolean.TRUE.equals(result) || fired.get()) return Boolean.TRUE;
            }
            // Generic packed/player page handling.
            boolean generic = GenericExtractor.tryGeneric("Extractor", url, referer, subtitleCallback, tracking);
            if (generic || fired.get()) return Boolean.TRUE;
        } catch (Exception e) {
            System.err.println("[loadExtractor] " + url + ": " + e.getMessage());
        }
        return fired.get();
    }

    private static String extractorKeyword(ExtractorApi extractor) {
        String name = extractor.getClass().getSimpleName().toLowerCase(Locale.ROOT);
        if (name.contains("streamwish")) return "streamwish";
        if (name.contains("vidhide")) return "vidhide";
        if (name.contains("streamsb")) return "streamsb";
        if (name.contains("vidmoly")) return "vidmoly";
        if (name.contains("filesim")) return "filesim";
        if (name.contains("byse")) return "byse";
        if (name.contains("vidstack")) return "vidstack";
        return name;
    }
}
