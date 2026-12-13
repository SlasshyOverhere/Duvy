package com.lagradost.cloudstream3;

import java.util.List;

public class AnimeLoadResponse extends TvSeriesLoadResponse {
    private String engName;
    private String japName;

    public AnimeLoadResponse(String name, String url, String apiName, TvType type,
                             String data, List<Episode> episodes) {
        super(name, url, apiName, type, data, episodes);
    }

    public String getEngName() { return engName; }
    public void setEngName(String engName) { this.engName = engName; }
    public String getJapName() { return japName; }
    public void setJapName(String japName) { this.japName = japName; }
}
