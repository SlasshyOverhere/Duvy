package com.lagradost.cloudstream3.utils;

import com.lagradost.cloudstream3.SubtitleFile;
import kotlin.Unit;
import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function1;

public abstract class ExtractorApi {
    protected String name = "";
    protected String mainUrl = "";
    protected Boolean requiresReferer = false;

    public String getName() { return name; }
    public void setName(String name) { this.name = name; }
    public String getMainUrl() { return mainUrl; }
    public void setMainUrl(String mainUrl) { this.mainUrl = mainUrl; }
    public Boolean getRequiresReferer() { return requiresReferer; }
    public void setRequiresReferer(Boolean requiresReferer) { this.requiresReferer = requiresReferer; }

    public boolean canHandle(String url) {
        return false;
    }

    public Object loadLinks(String url, String referer,
                            Function1<? super SubtitleFile, Unit> subtitleCallback,
                            Function1<? super ExtractorLink, Unit> callback,
                            Continuation<? super Boolean> cont) {
        return Boolean.FALSE;
    }
}
