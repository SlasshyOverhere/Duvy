package com.lagradost.cloudstream3.extractors;

import com.lagradost.cloudstream3.SubtitleFile;
import com.lagradost.cloudstream3.utils.ExtractorApi;
import com.lagradost.cloudstream3.utils.ExtractorLink;
import kotlin.Unit;
import kotlin.coroutines.Continuation;
import kotlin.jvm.functions.Function1;

public class VidHidePro extends ExtractorApi {
    public VidHidePro() { this.name = "VidHidePro"; }

    @Override public boolean canHandle(String url) { return true; }

    @Override public Object loadLinks(String url, String referer,
                                    Function1<? super SubtitleFile, Unit> subtitleCallback,
                                    Function1<? super ExtractorLink, Unit> callback,
                                    Continuation<? super Boolean> cont) {
        return GenericExtractor.tryGeneric("VidHidePro", url, referer, subtitleCallback, callback);
    }
}
