package com.lagradost.cloudstream3.utils;

import com.lagradost.cloudstream3.MainActivityKt;
import com.lagradost.nicehttp.NiceResponse;
import kotlin.coroutines.Continuation;

import java.util.*;
import java.util.regex.*;

/** Minimal HLS variant expansion, matching the upstream helper's shape. */
public class M3u8Helper {
    public static final Companion Companion = new Companion();

    public static final class Companion {
        private static final Pattern RESOLUTION = Pattern.compile("RESOLUTION=(\\d+)x(\\d+)");
        private static final Pattern CODECS = Pattern.compile("CODECS=\"([^\"]+)\"");

        @SuppressWarnings("unchecked")
        public Object generateM3u8(String first, String second, String third, Integer quality,
                                   Map<String, String> headers, String last,
                                   Continuation<? super List<ExtractorLink>> cont) {
            String playlistUrl = pickUrl(first, second, third, last);
            String referer = pickReferer(playlistUrl, first, second, third, last);
            String name = second != null && !second.startsWith("http") ? second : "M3U8";
            List<ExtractorLink> links = new ArrayList<>();
            if (playlistUrl == null) return links;
            try {
                NiceResponse response = (NiceResponse) MainActivityKt.getApp().get(
                    playlistUrl, headers, referer, null, null, true, 0,
                    java.util.concurrent.TimeUnit.SECONDS, 0L, null, false, null, null);
                String text = response == null ? "" : response.getText();
                if (text == null || text.isEmpty()) return links;
                String[] lines = text.split("\\R");
                int nextQuality = quality == null ? Qualities.Unknown.getValue() : quality;
                for (int i = 0; i < lines.length; i++) {
                    String line = lines[i].trim();
                    if (!line.startsWith("#EXT-X-STREAM-INF") && !line.startsWith("#EXTINF")) continue;
                    int q = nextQuality;
                    Matcher rm = RESOLUTION.matcher(line);
                    if (rm.find()) {
                        try { q = Integer.parseInt(rm.group(2)); } catch (NumberFormatException ignored) {}
                    }
                    String variant = null;
                    for (int j = i + 1; j < lines.length; j++) {
                        String candidate = lines[j].trim();
                        if (!candidate.isEmpty() && !candidate.startsWith("#")) { variant = candidate; break; }
                    }
                    if (variant == null) continue;
                    String resolved = resolve(playlistUrl, variant);
                    ExtractorLink link = new ExtractorLink(name, name + " " + q + "p", resolved, ExtractorLinkType.M3U8);
                    link.setQuality(q);
                    link.setReferer(referer);
                    if (headers != null) link.setHeaders(headers);
                    links.add(link);
                    nextQuality = Qualities.Unknown.getValue();
                }
                if (links.isEmpty() && text.contains("#EXTM3U")) {
                    ExtractorLink link = new ExtractorLink(name, name, playlistUrl, ExtractorLinkType.M3U8);
                    if (quality != null) link.setQuality(quality);
                    link.setReferer(referer);
                    if (headers != null) link.setHeaders(headers);
                    links.add(link);
                }
            } catch (Exception e) {
                System.err.println("[m3u8] " + e.getMessage());
            }
            return links;
        }

        public static Object generateM3u8$default(Companion self, String first, String second, String third,
                                                    Integer quality, Map<String, String> headers, String last,
                                                    Continuation<? super List<ExtractorLink>> cont,
                                                    int mask, Object marker) {
            return self.generateM3u8(first, second, third, quality, headers, last, cont);
        }

        private static String pickUrl(String... candidates) {
            for (String c : candidates) {
                if (c != null && (c.contains(".m3u8") || c.startsWith("http"))) return c;
            }
            return null;
        }

        private static String pickReferer(String playlistUrl, String... candidates) {
            for (String c : candidates) {
                if (c != null && c.startsWith("http") && !c.equals(playlistUrl)) return c;
            }
            return playlistUrl;
        }

        private static String resolve(String base, String value) {
            try {
                return java.net.URI.create(base).resolve(value).toString();
            } catch (Exception e) {
                return value;
            }
        }
    }
}
