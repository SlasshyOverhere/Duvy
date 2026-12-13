package com.lagradost.cloudstream3;

import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function1;
import java.util.Collections;
import java.util.List;
import java.util.Set;

/**
 * Clean-room stand-in for the upstream provider base class. Providers subclass
 * it and override the suspend entry points; the host drives those overrides.
 * Method signatures match the JVM shape Kotlin compiles suspend functions to.
 */
public abstract class MainAPI {
    protected String name = "";
    protected String mainUrl = "";
    protected String lang = "en";
    protected Set<TvType> supportedTypes = Collections.singleton(TvType.Movie);
    protected boolean hasMainPage = false;
    protected boolean hasDownloadSupport = false;
    protected boolean hasQuickSearch = false;
    protected List<MainPageData> mainPage = Collections.emptyList();
    protected boolean instantLinkLoading = false;

    public String getName() { return name; }
    public void setName(String name) { this.name = name; }
    public String getMainUrl() { return mainUrl; }
    public void setMainUrl(String mainUrl) { this.mainUrl = mainUrl; }
    public String getLang() { return lang; }
    public void setLang(String lang) { this.lang = lang; }
    public Set<TvType> getSupportedTypes() { return supportedTypes; }
    public void setSupportedTypes(Set<TvType> supportedTypes) { this.supportedTypes = supportedTypes; }
    public boolean getHasMainPage() { return hasMainPage; }
    public void setHasMainPage(boolean hasMainPage) { this.hasMainPage = hasMainPage; }
    public boolean getHasDownloadSupport() { return hasDownloadSupport; }
    public void setHasDownloadSupport(boolean v) { this.hasDownloadSupport = v; }
    public boolean getHasQuickSearch() { return hasQuickSearch; }
    public void setHasQuickSearch(boolean v) { this.hasQuickSearch = v; }
    public List<MainPageData> getMainPage() { return mainPage; }
    public void setMainPage(List<MainPageData> mainPage) { this.mainPage = mainPage; }
    public boolean getInstantLinkLoading() { return instantLinkLoading; }
    public void setInstantLinkLoading(boolean v) { this.instantLinkLoading = v; }

    // Derived helpers providers read.
    public String getApiName() { return name; }
    public TvType getType() {
        if (supportedTypes != null) {
            for (TvType t : supportedTypes) return t;
        }
        return TvType.Movie;
    }

    public Object search(String query, Continuation<? super List<? extends SearchResponse>> cont) {
        return null;
    }

    public Object quickSearch(String query, Continuation<? super List<? extends SearchResponse>> cont) {
        return search(query, cont);
    }

    public Object load(String url, Continuation<? super LoadResponse> cont) {
        return null;
    }

    public Object loadLinks(String data, boolean isCrawl,
                            Function1<? super SubtitleFile, kotlin.Unit> subtitleCallback,
                            Function1<? super com.lagradost.cloudstream3.utils.ExtractorLink, kotlin.Unit> callback,
                            Continuation<? super Boolean> cont) {
        return Boolean.FALSE;
    }

    public Object getMainPage(int page, MainPageRequest request, Continuation<? super HomePageResponse> cont) {
        return null;
    }
}
