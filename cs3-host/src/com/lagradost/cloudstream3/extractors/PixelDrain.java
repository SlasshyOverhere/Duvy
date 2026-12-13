package com.lagradost.cloudstream3.extractors;

import com.lagradost.cloudstream3.SubtitleFile;
import com.lagradost.cloudstream3.utils.ExtractorApi;
import com.lagradost.cloudstream3.utils.ExtractorLink;
import com.lagradost.cloudstream3.utils.ExtractorLinkType;
import kotlin.Unit;
import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function1;

import java.util.regex.Matcher;
import java.util.regex.Pattern;

public class PixelDrain extends ExtractorApi {
    private static final Pattern ID = Pattern.compile("(?:file|u)/([A-Za-z0-9]+)");

    public PixelDrain() {
        this.name = "PixelDrain";
    }

    @Override public boolean canHandle(String url) {
        return url != null && url.contains("pixeldrain");
    }

    @Override public Object loadLinks(String url, String referer,
                                      Function1<? super SubtitleFile, Unit> subtitleCallback,
                                      Function1<? super ExtractorLink, Unit> callback,
                                      Continuation<? super Boolean> cont) {
        Matcher m = ID.matcher(url);
        String id = m.find() ? m.group(1) : url.substring(url.lastIndexOf('/') + 1);
        ExtractorLink link = new ExtractorLink(getName(), getName(), "https://pixeldrain.com/api/file/" + id, ExtractorLinkType.VIDEO);
        callback.invoke(link);
        return Boolean.TRUE;
    }
}
