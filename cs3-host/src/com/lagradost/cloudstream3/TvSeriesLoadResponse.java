package com.lagradost.cloudstream3;

import java.util.List;

public class TvSeriesLoadResponse extends LoadResponse {
    protected List<Episode> episodes;

    public TvSeriesLoadResponse(String name, String url, String apiName, TvType type,
                                String data, List<Episode> episodes) {
        super(name, url, apiName, type, data);
        this.episodes = episodes;
    }

    public List<Episode> getEpisodes() { return episodes; }
    public void setEpisodes(List<Episode> episodes) { this.episodes = episodes; }
}
