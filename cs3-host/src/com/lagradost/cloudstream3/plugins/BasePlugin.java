package com.lagradost.cloudstream3.plugins;

import com.lagradost.cloudstream3.MainAPI;
import com.lagradost.cloudstream3.utils.ExtractorApi;

import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;

/** Registration point: plugin load() calls registerMainAPI for each provider. */
public abstract class BasePlugin extends Plugin {
    public static final List<MainAPI> registeredApis = new CopyOnWriteArrayList<>();
    public static final List<ExtractorApi> registeredExtractors = new CopyOnWriteArrayList<>();

    @Override public void load() {}

    public void registerMainAPI(MainAPI api) {
        if (api != null) registeredApis.add(api);
    }

    public void registerExtractorAPI(ExtractorApi extractor) {
        if (extractor != null) registeredExtractors.add(extractor);
    }
}
