package com.lagradost.cloudstream3.extractors;

import com.lagradost.cloudstream3.MainActivityKt;
import com.lagradost.cloudstream3.SubtitleFile;
import com.lagradost.cloudstream3.utils.*;
import com.lagradost.nicehttp.NiceResponse;
import kotlin.Unit;
import kotlin.jvm.functions.Function1;

import java.util.*;
import java.util.concurrent.TimeUnit;
import java.util.regex.*;

/**
 * Shared best-effort extraction for the upstream extractor stubs: direct
 * media files, HLS playlists, and packed/player pages.
 */
public final class GenericExtractor {
    private GenericExtractor() {}

    private static final Pattern MEDIA = Pattern.compile("https?://[^\\s\"'<>]+?\\.(?:m3u8|mp4|mkv|webm)(?:\\?[^\\s\"'<>]*)?", Pattern.CASE_INSENSITIVE);
    private static final Pattern FILE_FIELD = Pattern.compile("\"file\"\\s*:\\s*\"([^\"]+)\"");

    public static boolean tryGeneric(String source, String url, String referer,
                                     Function1<? super SubtitleFile, Unit> subtitleCallback,
                                     Function1<? super ExtractorLink, Unit> callback) {
        boolean fired = false;
        try {
            String lower = url.toLowerCase(Locale.ROOT);
            if (lower.contains(".m3u8")) {
                List<ExtractorLink> links = (List<ExtractorLink>) M3u8Helper.Companion.generateM3u8(
                    source, source, url, null, null, referer, null);
                for (ExtractorLink link : links) { callback.invoke(link); fired = true; }
                return fired;
            }
            if (lower.endsWith(".mp4") || lower.endsWith(".mkv") || lower.endsWith(".webm")
                || lower.contains(".mp4?") || lower.contains(".mkv?")) {
                callback.invoke(new ExtractorLink(source, source, url, ExtractorLinkType.VIDEO));
                return true;
            }
            NiceResponse response = (NiceResponse) MainActivityKt.getApp().get(
                url, null, referer, null, null, true, 0, TimeUnit.SECONDS, 0L, null, false, null, null);
            if (response == null) return false;
            String html = response.getText();
            if (html == null) return false;
            String unpacked = new JsUnpacker(html).unpack();
            Set<String> found = new LinkedHashSet<>();
            Matcher fm = FILE_FIELD.matcher(unpacked);
            while (fm.find()) found.add(fm.group(1));
            Matcher mm = MEDIA.matcher(unpacked);
            while (mm.find()) found.add(mm.group());
            for (String item : found) {
                String resolved = item.startsWith("http") ? item : resolve(url, item);
                ExtractorLinkType type = resolved.contains(".m3u8") ? ExtractorLinkType.M3U8 : ExtractorLinkType.VIDEO;
                ExtractorLink link = new ExtractorLink(source, source, resolved, type);
                link.setReferer(url);
                callback.invoke(link);
                fired = true;
            }
        } catch (Exception e) {
            System.err.println("[extractor] " + source + ": " + e.getMessage());
        }
        return fired;
    }

    private static String resolve(String base, String value) {
        try {
            return java.net.URI.create(base).resolve(value).toString();
        } catch (Exception e) {
            return value;
        }
    }
}
